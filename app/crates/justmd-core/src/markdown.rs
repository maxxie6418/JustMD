use std::{collections::HashMap, ops::Range};

use crate::markdown_extras;
use pulldown_cmark::{BlockQuoteKind, BrokenLink, Event, Options, Parser, Tag, TagEnd, html};
use ropey::Rope;
use unicase::UniCase;

const PREVIEW_CHUNK_BYTES: usize = 4 * 1024;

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
    pub(crate) instant: InstantKind,
    pub(crate) metadata: bool,
    nested_tables: usize,
    decorated: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum InstantKind {
    Editable,
    Readonly,
    Hidden,
    Space,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstantPiece {
    pub kind: InstantKind,
    pub raw: String,
    pub html: Option<String>,
    pub nested_tables: usize,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstantPage {
    pub first_line: usize,
    pub end_line: Option<usize>,
    pub last_line: usize,
}

#[derive(serde::Serialize)]
pub struct InstantReference {
    pub label: String,
    pub href: String,
    pub title: String,
}

#[derive(serde::Serialize)]
pub struct InstantLayout {
    pub pages: Vec<InstantPage>,
    pub references: Vec<InstantReference>,
    pub frontmatter: String,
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
    pub line: usize,
    pub level: u8,
    pub title: String,
}

struct Reference {
    destination: String,
    title: String,
}

type References = HashMap<UniCase<String>, Reference>;

pub(crate) struct MarkdownIndex {
    pub blocks: Vec<Block>,
    pub headings: Vec<Heading>,
    pub tables: Vec<Range<usize>>,
    chunks: Vec<Range<usize>>,
    references: References,
    footnotes: markdown_extras::Footnotes,
    pub(crate) obsidian: bool,
    wiki_pipes: Vec<usize>,
}

pub(crate) struct LocalEdit {
    block: usize,
    delta: isize,
}

impl MarkdownIndex {
    // Only for documents certified to have independent, single-line blocks.
    #[cfg(feature = "winlab")]
    pub(crate) fn parse_lab(text: &str, ends: &[usize]) -> Self {
        let mut start = 0;
        let events = ends.iter().flat_map(|&end| {
            let base = start;
            start = end;
            Parser::new_ext(&text[base..end], options(base == 0))
                .into_offset_iter()
                .map(move |(event, range)| (event, base + range.start..base + range.end))
        });
        let (blocks, mut headings, tables) = scan(events);
        assign_heading_ids(&mut headings);
        let chunks = chunk_ranges(&blocks);
        Self {
            blocks,
            headings,
            tables,
            chunks,
            references: Default::default(),
            footnotes: Default::default(),
            obsidian: false,
            wiki_pipes: vec![],
        }
    }

    pub fn parse(text: &str) -> Self {
        Self::with_obsidian(text, false)
    }

    pub fn with_obsidian(text: &str, obsidian: bool) -> Self {
        let mut wiki_pipes = if obsidian {
            markdown_extras::wiki_pipes(text)
        } else {
            Vec::new()
        };
        if !wiki_pipes.is_empty() {
            let shadow = markdown_extras::TableMarkdown::new(text, 0, &wiki_pipes);
            let tables = Parser::new_ext(&shadow.text, options(true))
                .into_offset_iter()
                .filter_map(|(event, range)| {
                    matches!(event, Event::Start(Tag::Table(_))).then(|| shadow.original(range))
                })
                .collect::<Vec<_>>();
            wiki_pipes.retain(|pipe| {
                tables
                    .get(tables.partition_point(|range| range.end <= *pipe))
                    .is_some_and(|range| range.contains(pipe))
            });
        }
        let shadow = markdown_extras::TableMarkdown::new(text, 0, &wiki_pipes);
        let parser = Parser::new_ext(&shadow.text, options(true));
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
        let (blocks, mut headings, tables) = scan(
            parser
                .into_offset_iter()
                .map(|(event, range)| (event, shadow.original(range))),
        );
        let footnotes = if text.contains("[^") {
            markdown_extras::Footnotes::scan(
                Parser::new_ext(&shadow.text, options(true))
                    .into_offset_iter()
                    .map(|(event, range)| (event, shadow.original(range))),
            )
        } else {
            markdown_extras::Footnotes::default()
        };
        assign_heading_ids(&mut headings);
        let chunks = chunk_ranges(&blocks);
        Self {
            blocks,
            headings,
            tables,
            chunks,
            references,
            footnotes,
            obsidian,
            wiki_pipes,
        }
    }

    pub fn local_edit(
        &self,
        span: Range<usize>,
        delta: isize,
        document_end: usize,
    ) -> Option<LocalEdit> {
        if !self.footnotes.is_empty() || !self.wiki_pipes.is_empty() {
            return None;
        }
        let block = self
            .blocks
            .partition_point(|block| block.bytes.start < span.start)
            .checked_sub(1)?;
        let selected = &self.blocks[block];
        let inside = span.end < selected.bytes.end
            || (span.end == selected.bytes.end && selected.bytes.end == document_end);
        (selected.kind != BlockKind::Other && inside).then_some(LocalEdit { block, delta })
    }

    pub fn update_block(&mut self, text: &Rope, edit: LocalEdit) -> bool {
        let old = &self.blocks[edit.block];
        let range = old.bytes.start..old.bytes.end.saturating_add_signed(edit.delta);
        let source = text.byte_slice(range.clone()).to_string();
        if source.contains("[^") || self.obsidian && source.contains("[[") {
            return false;
        }
        let (mut blocks, mut headings, tables) =
            scan(slice_parser(&source, &self.references, range.start).into_offset_iter());
        if !tables.is_empty()
            || blocks.len() != 1
            || blocks[0].kind != old.kind
            || blocks[0].bytes != (0..source.len())
        {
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
        let first_table = self
            .tables
            .partition_point(|table| table.start < old.bytes.end);
        for table in &mut self.tables[first_table..] {
            table.start = table.start.saturating_add_signed(edit.delta);
            table.end = table.end.saturating_add_signed(edit.delta);
        }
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

    pub fn anchors(&self, text: &Rope) -> Vec<PreviewAnchor> {
        self.headings
            .iter()
            .map(|heading| PreviewAnchor {
                id: heading.id.clone(),
                line: text.byte_to_line(heading.byte) + 1,
                level: heading.level,
                title: heading.text.clone(),
                chunk: self
                    .chunks
                    .partition_point(|chunk| chunk.end <= heading.byte),
            })
            .collect()
    }

    pub fn render(&self, text: &Rope, chunk: usize) -> Option<String> {
        let bytes = self.chunks.get(chunk)?.clone();
        let mut html = self.render_range(text, bytes, true, false, &mut |_| None);
        if chunk + 1 == self.chunks.len() {
            html.push_str(&self.render_footnotes(text, &mut |_| None));
        }
        Some(html)
    }

    pub fn render_entire(
        &self,
        text: &Rope,
        mark_lines: bool,
        image: &mut dyn FnMut(&str) -> Option<String>,
    ) -> String {
        let mut html = self.render_range(text, 0..text.len_bytes(), mark_lines, false, image);
        html.push_str(&self.render_footnotes(text, image));
        html
    }

    pub fn instant_layout(&self, text: &Rope) -> InstantLayout {
        let mut starts = vec![1];
        for chunk in self.chunks.iter().skip(1) {
            let line = text.byte_to_line(chunk.start) + 1;
            if starts.last() != Some(&line) {
                starts.push(line);
            }
        }
        let pages = starts
            .iter()
            .enumerate()
            .map(|(index, &first_line)| {
                let end_line = starts.get(index + 1).copied();
                InstantPage {
                    first_line,
                    end_line,
                    last_line: end_line.map_or(text.len_lines(), |line| line - 1),
                }
            })
            .collect();
        let references = self
            .references
            .iter()
            .map(|(label, reference)| InstantReference {
                label: label.to_string(),
                href: reference.destination.clone(),
                title: reference.title.clone(),
            })
            .collect();
        InstantLayout {
            pages,
            references,
            frontmatter: String::new(),
        }
    }

    pub fn instant_pieces(&self, text: &Rope, range: Range<usize>) -> Vec<InstantPiece> {
        let mut pieces = Vec::new();
        let mut position = range.start;
        let first = self
            .blocks
            .partition_point(|block| block.bytes.end <= range.start);
        for block in self.blocks[first..]
            .iter()
            .take_while(|block| block.bytes.start < range.end)
        {
            let start = block.bytes.start.max(range.start);
            let end = block.bytes.end.min(range.end);
            if position < start {
                pieces.push(trivia(text, position..start));
            }
            let raw = normalized(text, start..end);
            let kind = if raw.trim().eq_ignore_ascii_case("[TOC]")
                || (raw.trim().starts_with("$$") && raw.trim().ends_with("$$"))
            {
                InstantKind::Readonly
            } else if (start..end) == block.bytes {
                block.instant
            } else {
                InstantKind::Readonly
            };
            let html =
                (kind == InstantKind::Readonly || block.nested_tables > 0 || block.decorated)
                    .then(|| self.render_range(text, start..end, false, false, &mut |_| None));
            pieces.push(InstantPiece {
                kind,
                raw,
                html,
                nested_tables: block.nested_tables,
            });
            position = end;
        }
        if position < range.end {
            pieces.push(trivia(text, position..range.end));
        }
        if range.end == text.len_bytes() && !self.footnotes.is_empty() {
            pieces.push(InstantPiece {
                kind: InstantKind::Readonly,
                raw: String::new(),
                html: Some(self.render_footnotes(text, &mut |_| None)),
                nested_tables: 0,
            });
        }
        pieces
    }

    fn render_footnotes(
        &self,
        text: &Rope,
        image: &mut dyn FnMut(&str) -> Option<String>,
    ) -> String {
        self.footnotes.section(text, |bytes| {
            self.render_range(text, bytes, false, true, image)
        })
    }

    fn render_range(
        &self,
        text: &Rope,
        bytes: Range<usize>,
        mark_lines: bool,
        note_body: bool,
        image: &mut dyn FnMut(&str) -> Option<String>,
    ) -> String {
        let source = text.byte_slice(bytes.clone()).to_string();
        let shadow = markdown_extras::TableMarkdown::new(&source, bytes.start, &self.wiki_pipes);
        let mut headings = self.headings[self
            .headings
            .partition_point(|heading| heading.byte < bytes.start)..]
            .iter()
            .peekable();
        let mut table_ids = Vec::new();
        let mut depth = 0;
        let mut toc = false;
        let mut note_depth = None;
        let events = slice_parser(&shadow.text, &self.references, bytes.start)
            .into_offset_iter()
            .map(|(event, range)| (event, shadow.original(range)))
            .flat_map(|(event, range)| {
                let starts_note = matches!(event, Event::Start(Tag::FootnoteDefinition(_)));
                let ends_note = matches!(event, Event::End(TagEnd::FootnoteDefinition));
                if starts_note && !note_body {
                    note_depth = Some(depth);
                }
                let start_toc = depth == 0
                    && matches!(event, Event::Start(Tag::Paragraph))
                    && source[range.clone()].trim().eq_ignore_ascii_case("[TOC]");
                let block = depth == 0
                    && matches!(
                        event,
                        Event::Start(ref tag)
                            if !matches!(tag, Tag::HtmlBlock | Tag::MetadataBlock(_))
                    )
                    || depth == 0 && matches!(event, Event::Rule);
                match event {
                    Event::Start(_) => depth += 1,
                    Event::End(_) => depth -= 1,
                    _ => (),
                }
                let marker = (mark_lines && block && note_depth.is_none()).then(|| {
                    let line = text.byte_to_line(bytes.start + range.start) + 1;
                    (
                        Event::Html(format!("<!--justmd-line:{line}-->").into()),
                        range.clone(),
                    )
                });
                let alert = match event {
                    Event::Start(Tag::BlockQuote(Some(kind))) if note_depth.is_none() => {
                        let title = match kind {
                            BlockQuoteKind::Note => "Note",
                            BlockQuoteKind::Tip => "Tip",
                            BlockQuoteKind::Important => "Important",
                            BlockQuoteKind::Warning => "Warning",
                            BlockQuoteKind::Caution => "Caution",
                        };
                        Some((
                            Event::Html(
                                format!("<div class=\"document-alert-title\">{title}</div>").into(),
                            ),
                            range.clone(),
                            true,
                        ))
                    }
                    _ => None,
                };
                let rendered = if let Some(note) = note_depth {
                    if depth == note {
                        note_depth = None;
                    }
                    None
                } else if note_body && (starts_note || ends_note) {
                    None
                } else if start_toc {
                    toc = true;
                    Some((
                        Event::Html(markdown_extras::toc(&self.headings, text).into()),
                        range,
                        true,
                    ))
                } else if toc {
                    if depth == 0 {
                        toc = false;
                    }
                    None
                } else {
                    Some((event, range, false))
                };
                // Generated markers bypass the escaping applied to source HTML below.
                [
                    marker.map(|(marker, range)| (marker, range, true)),
                    rendered,
                    alert,
                ]
                .into_iter()
                .flatten()
            })
            .map(|(event, range, marker)| match event {
                Event::Html(_) if marker => event,
                Event::Html(value) | Event::InlineHtml(value) => Event::Text(value),
                Event::FootnoteReference(_) => {
                    let raw = &source[range.clone()];
                    self.footnotes
                        .reference(bytes.start + range.start, raw, text.len_lines())
                        .map_or_else(
                            || Event::Text(raw.into()),
                            |html| Event::InlineHtml(html.into()),
                        )
                }
                Event::InlineMath(tex) | Event::DisplayMath(tex) => {
                    let display = source[range.clone()].starts_with("$$");
                    let location = markdown_extras::location(
                        text,
                        bytes.start + range.start..bytes.start + range.end,
                    );
                    Event::InlineHtml(
                        markdown_extras::math(&tex, &source[range], display, &location).into(),
                    )
                }
                Event::Start(Tag::Table(alignment)) => {
                    let byte = bytes.start + range.start;
                    table_ids.push(
                        self.tables
                            .binary_search_by_key(&byte, |table| table.start)
                            .ok(),
                    );
                    Event::Start(Tag::Table(alignment))
                }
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
                Event::Start(Tag::Image {
                    link_type,
                    dest_url,
                    title,
                    id,
                }) => {
                    let dest_url = image(&dest_url).map_or(dest_url, Into::into);
                    Event::Start(Tag::Image {
                        link_type,
                        dest_url,
                        title,
                        id,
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
        if table_ids.is_empty() {
            return result;
        }
        let mut parts = result.split("<table>");
        let mut annotated = parts.next().unwrap_or_default().to_owned();
        for (id, rest) in table_ids.into_iter().zip(parts) {
            if let Some(id) = id {
                use std::fmt::Write;
                let _ = write!(annotated, "<table data-md-table=\"{id}\">");
            } else {
                annotated.push_str("<table>");
            }
            annotated.push_str(rest);
        }
        annotated
    }
}

fn normalized(text: &Rope, range: Range<usize>) -> String {
    text.byte_slice(range)
        .to_string()
        .replace("\r\n", "\n")
        .replace('\r', "\n")
}

fn trivia(text: &Rope, range: Range<usize>) -> InstantPiece {
    let raw = normalized(text, range);
    let kind = if raw.trim().is_empty() {
        InstantKind::Space
    } else {
        InstantKind::Hidden
    };
    InstantPiece {
        kind,
        raw,
        html: None,
        nested_tables: 0,
    }
}

fn options(document_start: bool) -> Options {
    let mut options = Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_MATH
        | Options::ENABLE_OLD_FOOTNOTES
        | Options::ENABLE_GFM;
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

fn scan<'a>(
    events: impl Iterator<Item = (Event<'a>, Range<usize>)>,
) -> (Vec<Block>, Vec<Heading>, Vec<Range<usize>>) {
    let mut depth = 0;
    let mut in_table = false;
    let mut blocks = Vec::<Block>::new();
    let mut headings = Vec::new();
    let mut tables = Vec::new();
    let mut heading = None::<Heading>;
    for (event, bytes) in events {
        match event {
            Event::Start(tag) => {
                if matches!(tag, Tag::Table(_)) {
                    tables.push(bytes.clone());
                }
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
                    let instant = match tag {
                        Tag::Paragraph
                        | Tag::Heading { .. }
                        | Tag::BlockQuote(_)
                        | Tag::List(_)
                        | Tag::CodeBlock(_) => InstantKind::Editable,
                        Tag::MetadataBlock(_) | Tag::FootnoteDefinition(_) => InstantKind::Hidden,
                        _ => InstantKind::Readonly,
                    };
                    blocks.push(Block {
                        bytes,
                        kind,
                        instant,
                        metadata: matches!(tag, Tag::MetadataBlock(_)),
                        nested_tables: 0,
                        decorated: false,
                    });
                } else if let Some(block) = blocks.last_mut() {
                    if matches!(tag, Tag::Table(_)) {
                        block.nested_tables += 1;
                    } else if !in_table && matches!(tag, Tag::HtmlBlock) {
                        block.instant = InstantKind::Readonly;
                    }
                }
                in_table |= matches!(tag, Tag::Table(_));
                depth += 1;
            }
            Event::End(tag) => {
                if tag == TagEnd::Table {
                    in_table = false;
                }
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
            Event::InlineMath(tex) | Event::DisplayMath(tex) if depth > 0 => {
                if let Some(block) = blocks.last_mut() {
                    block.decorated = true;
                }
                if let Some(heading) = heading.as_mut() {
                    heading.text.push_str(&tex);
                }
            }
            Event::Html(_) | Event::InlineHtml(_) if depth > 0 && !in_table => {
                if let Some(block) = blocks.last_mut()
                    && block.instant == InstantKind::Editable
                {
                    block.instant = InstantKind::Readonly;
                }
            }
            Event::FootnoteReference(_) if depth > 0 => {
                if let Some(block) = blocks.last_mut() {
                    block.decorated = true;
                }
            }
            _ if depth == 0 => blocks.push(Block {
                bytes,
                kind: BlockKind::Other,
                instant: InstantKind::Readonly,
                metadata: false,
                nested_tables: 0,
                decorated: false,
            }),
            _ => (),
        }
    }
    (blocks, headings, tables)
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
