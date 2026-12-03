use std::{collections::HashMap, ops::Range};

use pulldown_cmark::{BrokenLink, Event, Options, Parser, Tag, TagEnd, html};
use ropey::Rope;
use unicase::UniCase;

const PREVIEW_CHUNK_BYTES: usize = 12 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BlockKind {
    Paragraph,
    Heading,
    Other,
}

#[derive(Debug)]
pub struct Block {
    pub bytes: Range<usize>,
    pub kind: BlockKind,
}

#[derive(Debug)]
pub struct Heading {
    pub byte: usize,
    pub level: u8,
    pub text: String,
    pub id: String,
}

#[derive(Clone, Copy, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewChunk {
    pub first_line: usize,
    pub last_line: usize,
}

#[derive(serde::Serialize)]
pub struct PreviewAnchor {
    pub id: String,
    pub chunk: usize,
}

struct Reference {
    destination: String,
    title: String,
}

type References = HashMap<UniCase<String>, Reference>;

pub(crate) struct MarkdownIndex {
    pub blocks: Vec<Block>,
    pub headings: Vec<Heading>,
    chunks: Vec<Range<usize>>,
    references: References,
}

pub(crate) struct LocalEdit {
    block: usize,
    delta: isize,
}

impl MarkdownIndex {
    pub fn parse(text: &str) -> Self {
        let parser = Parser::new_ext(text, options(true));
        let references = parser
            .reference_definitions()
            .iter()
            .map(|(label, link)| {
                (
                    UniCase::new(label.to_owned()),
                    Reference {
                        destination: link.dest.to_string(),
                        title: link.title.as_deref().unwrap_or_default().to_owned(),
                    },
                )
            })
            .collect();
        let (blocks, mut headings) = scan(parser.into_offset_iter());
        assign_heading_ids(&mut headings);
        let chunks = chunk_ranges(&blocks);
        Self {
            blocks,
            headings,
            chunks,
            references,
        }
    }

    pub fn local_edit(&self, span: Range<usize>, delta: isize) -> Option<LocalEdit> {
        let block = self
            .blocks
            .partition_point(|block| block.bytes.start < span.start)
            .checked_sub(1)?;
        let selected = &self.blocks[block];
        (selected.kind != BlockKind::Other && span.end <= selected.bytes.end)
            .then_some(LocalEdit { block, delta })
    }

    pub fn update_block(&mut self, text: &Rope, edit: LocalEdit) -> bool {
        let old = &self.blocks[edit.block];
        let range = old.bytes.start..old.bytes.end.saturating_add_signed(edit.delta);
        let source = text.byte_slice(range.clone()).to_string();
        let (mut blocks, mut headings) =
            scan(slice_parser(&source, &self.references, range.start).into_offset_iter());
        if blocks.len() != 1 || blocks[0].kind != old.kind || blocks[0].bytes != (0..source.len()) {
            return false;
        }

        blocks[0].bytes = range.clone();
        let old_headings = self
            .headings
            .partition_point(|heading| heading.byte < old.bytes.start)
            ..self
                .headings
                .partition_point(|heading| heading.byte < old.bytes.end);
        for heading in &mut self.headings[old_headings.end..] {
            heading.byte = heading.byte.saturating_add_signed(edit.delta);
        }
        for heading in &mut headings {
            heading.byte += range.start;
        }
        self.headings.splice(old_headings, headings);
        self.blocks[edit.block] = blocks.remove(0);
        for block in &mut self.blocks[edit.block + 1..] {
            block.bytes.start = block.bytes.start.saturating_add_signed(edit.delta);
            block.bytes.end = block.bytes.end.saturating_add_signed(edit.delta);
        }
        if self.blocks[edit.block].kind == BlockKind::Heading {
            assign_heading_ids(&mut self.headings);
        }
        self.chunks = chunk_ranges(&self.blocks);
        true
    }

    pub fn preview_chunks(&self, text: &Rope) -> Vec<PreviewChunk> {
        self.chunks
            .iter()
            .map(|bytes| PreviewChunk {
                first_line: text.byte_to_line(bytes.start) + 1,
                last_line: text.byte_to_line(bytes.end.saturating_sub(1)) + 1,
            })
            .collect()
    }

    pub fn anchors(&self) -> Vec<PreviewAnchor> {
        self.headings
            .iter()
            .map(|heading| PreviewAnchor {
                id: heading.id.clone(),
                chunk: self
                    .chunks
                    .partition_point(|chunk| chunk.end <= heading.byte),
            })
            .collect()
    }

    pub fn render(&self, text: &Rope, chunk: usize) -> Option<String> {
        let bytes = self.chunks.get(chunk)?.clone();
        let source = text.byte_slice(bytes.clone()).to_string();
        let mut headings = self.headings[self
            .headings
            .partition_point(|heading| heading.byte < bytes.start)..]
            .iter()
            .peekable();
        let events = slice_parser(&source, &self.references, bytes.start)
            .into_offset_iter()
            .map(|(event, range)| match event {
                Event::Html(value) | Event::InlineHtml(value) => Event::Text(value),
                Event::Start(Tag::Heading {
                    level,
                    classes,
                    attrs,
                    ..
                }) => {
                    let byte = bytes.start + range.start;
                    while headings.peek().is_some_and(|heading| heading.byte < byte) {
                        headings.next();
                    }
                    let id = headings
                        .next_if(|heading| heading.byte == byte)
                        .map(|heading| heading.id.as_str().into());
                    Event::Start(Tag::Heading {
                        level,
                        id,
                        classes,
                        attrs,
                    })
                }
                Event::Start(Tag::Link {
                    link_type,
                    dest_url,
                    title,
                    id,
                }) => {
                    let dest_url = if preview_href(&dest_url) {
                        dest_url
                    } else {
                        "".into()
                    };
                    Event::Start(Tag::Link {
                        link_type,
                        dest_url,
                        title,
                        id,
                    })
                }
                other => other,
            });
        let mut result = String::new();
        html::push_html(&mut result, events);
        Some(result)
    }
}

fn options(document_start: bool) -> Options {
    let mut options =
        Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    options.set(Options::ENABLE_YAML_STYLE_METADATA_BLOCKS, document_start);
    options
}

fn slice_parser<'a>(
    text: &'a str,
    references: &'a References,
    start: usize,
) -> Parser<'a, impl pulldown_cmark::BrokenLinkCallback<'a>> {
    Parser::new_with_broken_link_callback(
        text,
        options(start == 0),
        Some(move |link: BrokenLink<'a>| {
            references
                .get(&UniCase::new(link.reference.to_string()))
                .map(|definition| {
                    (
                        definition.destination.as_str().into(),
                        definition.title.as_str().into(),
                    )
                })
        }),
    )
}

fn scan<'a>(events: impl Iterator<Item = (Event<'a>, Range<usize>)>) -> (Vec<Block>, Vec<Heading>) {
    let mut depth = 0;
    let mut blocks = Vec::new();
    let mut headings = Vec::new();
    let mut heading = None::<Heading>;
    for (event, bytes) in events {
        match event {
            Event::Start(tag) => {
                let kind = match tag {
                    Tag::Heading { level, .. } => {
                        heading = Some(Heading {
                            byte: bytes.start,
                            level: level as u8,
                            text: String::new(),
                            id: String::new(),
                        });
                        BlockKind::Heading
                    }
                    Tag::Paragraph => BlockKind::Paragraph,
                    _ => BlockKind::Other,
                };
                if depth == 0 {
                    blocks.push(Block { bytes, kind });
                }
                depth += 1;
            }
            Event::End(tag) => {
                if matches!(tag, TagEnd::Heading(_))
                    && let Some(heading) = heading.take()
                {
                    headings.push(heading);
                }
                depth -= 1;
            }
            Event::Text(text) | Event::Code(text) if heading.is_some() => {
                heading.as_mut().unwrap().text.push_str(&text);
            }
            Event::SoftBreak | Event::HardBreak if heading.is_some() => {
                heading.as_mut().unwrap().text.push(' ');
            }
            _ if depth == 0 => blocks.push(Block {
                bytes,
                kind: BlockKind::Other,
            }),
            _ => (),
        }
    }
    (blocks, headings)
}

fn chunk_ranges(blocks: &[Block]) -> Vec<Range<usize>> {
    let mut chunks = Vec::<Range<usize>>::new();
    for block in blocks {
        match chunks.last_mut() {
            Some(chunk) if block.bytes.end - chunk.start <= PREVIEW_CHUNK_BYTES => {
                chunk.end = block.bytes.end
            }
            _ => chunks.push(block.bytes.clone()),
        }
    }
    chunks
}

fn assign_heading_ids(headings: &mut [Heading]) {
    let mut used = std::collections::HashSet::new();
    let mut suffixes = HashMap::<String, usize>::new();
    for heading in headings {
        let slug: String = heading
            .text
            .trim()
            .chars()
            .flat_map(char::to_lowercase)
            .filter_map(|ch| match ch {
                '-' | '_' => Some(ch),
                ch if ch.is_alphanumeric() => Some(ch),
                ch if ch.is_whitespace() => Some('-'),
                _ => None,
            })
            .collect();
        let base = if slug.is_empty() { "heading" } else { &slug };
        let next = suffixes.entry(base.to_owned()).or_default();
        loop {
            let id = if *next == 0 {
                base.to_owned()
            } else {
                format!("{base}-{next}")
            };
            *next += 1;
            if used.insert(id.clone()) {
                heading.id = id;
                break;
            }
        }
    }
}

fn preview_href(url: &str) -> bool {
    url.starts_with('#')
        || url.split_once(':').is_some_and(|(scheme, _)| {
            ["http", "https", "mailto"]
                .iter()
                .any(|allowed| scheme.eq_ignore_ascii_case(allowed))
        })
}
