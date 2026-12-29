use std::ops::Range;

use pulldown_cmark::{Alignment, CodeBlockKind, Event, LinkType, Options, Parser, Tag, TagEnd};

use crate::{CodeBlock, ColumnKind, Elements, Figure, FigureKind, Image, Link, Table};

pub const STRONG: u32 = 8;
pub const EMPHASIS: u32 = 16;
pub const CODE: u32 = 32;
pub const QUOTE: u32 = 64;
pub const ALERT_TITLE: u32 = 1 << 26;
pub const QUOTE_BITS: u32 = QUOTE | (31 << 19) | ALERT_TITLE;
pub const ALERT_NAMES: [&str; 6] = ["", "Note", "Tip", "Important", "Warning", "Caution"];
pub fn quote_depth(flags: u32) -> u32 {
    if flags & QUOTE == 0 {
        0
    } else {
        1 + ((flags >> 19) & 3)
    }
}
pub fn alert(flags: u32) -> usize {
    (((flags >> 21) & 7) as usize).min(5)
}
pub(crate) fn quote_flags(style: u32, kind: Option<pulldown_cmark::BlockQuoteKind>) -> u32 {
    use pulldown_cmark::BlockQuoteKind::*;
    let tone = match kind {
        Some(Note) => 1,
        Some(Tip) => 2,
        Some(Important) => 3,
        Some(Warning) => 4,
        Some(Caution) => 5,
        None => 0,
    };
    (style & !QUOTE_BITS) | QUOTE | (quote_depth(style).min(3) << 19) | (tone << 21)
}
pub const LINK: u32 = 128;
pub const STRIKE: u32 = 256;
pub const BLOCK_CODE: u32 = 512;
pub const REFERENCE: u32 = 1 << 24;
pub const UNDERLINE: u32 = 1 << 18;
pub const HIGHLIGHT: u32 = 1 << 11;
pub const LIST_DEPTH_SHIFT: u32 = 12;

pub(super) fn markdown_options() -> Options {
    Options::ENABLE_GFM
        | Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_MATH
        | Options::ENABLE_FOOTNOTES
}

/// A contiguous UTF-16 style run. The low three bits hold the heading
/// level. Bits 12–15 hold the list nesting level (1 through 15).
pub struct Span {
    pub start: usize,
    pub len: usize,
    pub flags: u32,
    pub source: Range<usize>,
    pub(crate) display_bytes: Range<usize>,
    pub(crate) aligned: bool,
}

struct Output<'a> {
    source: &'a str,
    display: String,
    spans: Vec<Span>,
    elements: Elements,
}

impl Output<'_> {
    fn position(&self) -> usize {
        self.spans.last().map_or(0, |s| s.start + s.len)
    }

    fn append(&mut self, text: &str, flags: u32, source: Range<usize>) {
        if text.is_empty() {
            return;
        }
        let start = self.position();
        let display_start = self.display.len();
        if text.contains('\r') {
            self.display
                .push_str(&text.replace("\r\n", "\n").replace('\r', "\n"));
        } else {
            self.display.push_str(text);
        }
        let displayed = &self.display[display_start..];
        let raw = &self.source[source.clone()];
        // Inline code can replace each CR or LF with a single space
        // without changing the UTF-16 position of any following text.
        let aligned = raw == displayed
            || (flags & CODE != 0
                && raw.len() == displayed.len()
                && raw
                    .bytes()
                    .zip(displayed.bytes())
                    .all(|(a, b)| a == b || (matches!(a, b'\r' | b'\n') && b == b' ')));
        self.spans.push(Span {
            start,
            len: displayed.encode_utf16().count(),
            flags,
            aligned,
            source,
            display_bytes: display_start..self.display.len(),
        });
    }

    // An end-tag event covers the entire block. Match only its first
    // trailing line ending, or use a zero-width anchor at EOF.
    fn finish_line(&mut self, flags: u32, end: usize) {
        if self.display.is_empty() || self.display.ends_with('\n') {
            return;
        }
        let last = self.spans.last().unwrap().source.end;
        let end = end.max(last);
        let tail = &self.source[last..end];
        let anchor = match tail.find(['\r', '\n']) {
            Some(i) => last + i..last + i + if tail[i..].starts_with("\r\n") { 2 } else { 1 },
            None => end..end,
        };
        self.append("\n", flags, anchor);
    }

    fn item(&mut self, range: Range<usize>, style: u32, number: Option<&mut u64>) {
        // A tab-indented child can include the preceding LF in the item event.
        let marker = self.source[range.clone()].trim_start();
        let width = marker.bytes().take_while(u8::is_ascii_digit).count() + 1;
        let start = range.end - marker.len();
        self.finish_line(style, start);
        let bytes = start..start + width;
        if let Some(n) = number {
            self.append(&format!("{n}.  "), style, bytes);
            *n = n.saturating_add(1);
        } else {
            self.append("•  ", style, bytes);
        }
    }

    fn task(&mut self, checked: bool, style: u32, mut range: Range<usize>) {
        // Tight and loose lists both emit the checkbox after the list marker.
        // Replace the bullet, but retain an ordered item's number.
        if let Some(bullet) = self.spans.last()
            && &self.display[bullet.display_bytes.clone()] == "•  "
        {
            range.start = bullet.source.start;
            self.display.truncate(bullet.display_bytes.start);
            self.spans.pop();
        }
        self.append(if checked { "☑  " } else { "☐  " }, style, range);
    }

    fn text(&mut self, text: &str, style: u32, range: Range<usize>) {
        // Pulldown splits the LF half of a CRLF into the following code
        // event. Preserve the real line ending in the copyable code, while
        // both native views display a single line separator.
        let crlf = text.starts_with('\n')
            && self.source[range.clone()].starts_with('\n')
            && self.source[..range.start].ends_with('\r');
        if style & BLOCK_CODE != 0 {
            let code = self.elements.code_blocks.last_mut().unwrap();
            if crlf {
                code.text.push('\r');
            }
            code.text.push_str(text);
        }
        if crlf {
            self.append("\n", style, range.start - 1..range.start + 1);
            self.append(&text[1..], style, range.start + 1..range.end);
        } else {
            self.append(text, style, range);
        }
    }

    fn inline_code(&mut self, text: &str, style: u32, range: Range<usize>) {
        let raw = &self.source[range.clone()];
        let width = raw.len() - raw.trim_start_matches('`').len();
        let mut bytes = range.start + width..range.end - width;
        let content = &self.source[bytes.clone()];
        if content.starts_with([' ', '\r', '\n'])
            && content.ends_with([' ', '\r', '\n'])
            && content.len() >= text.len() + 2
        {
            bytes.start += 1;
            bytes.end -= 1;
        }
        self.append(text, style | CODE, bytes);
    }

    fn cell(&mut self, style: u32, end: usize, row_end: usize) {
        let table = self.elements.tables.last().unwrap();
        let start = table
            .cells
            .last()
            .map_or(table.range.start, |cell| cell.end);
        if (table.cells.len() + 1).is_multiple_of(table.columns) {
            // Missing cells are generated at the byte *after* the row's LF.
            // Never map their placeholder separators backwards into the row.
            let row = &self.source[..row_end];
            let n = if row.ends_with("\r\n") {
                2
            } else {
                usize::from(row.ends_with('\n'))
            };
            self.append("\n", style, end.max(row_end - n)..row_end);
        } else {
            let pipe = end < row_end && self.source.as_bytes()[end] == b'|';
            self.append("\t", style, end..end + usize::from(pipe));
        }
        let end = self.position();
        let table = self.elements.tables.last_mut().unwrap();
        table.cells.push(start..end);
        table.range.end = end;
    }

    // Keep each CRLF in its own span so selecting inside multiline TeX
    // can still map one-to-one to source characters in RichEdit.
    fn literal(&mut self, range: Range<usize>, style: u32) {
        let mut byte = range.start;
        for line in self.source[range.clone()].split_inclusive("\r\n") {
            let end = byte + line.len();
            if let Some(text) = line.strip_suffix("\r\n") {
                self.append(text, style, byte..end - 2);
                self.append("\n", style, end - 2..end);
            } else {
                self.append(line, style, byte..end);
            }
            byte = end;
        }
    }
}

// The document index accepts YAML blocks. Here be conservative about
// hiding text: only skip a closed, leading mapping, never later thematic
// breaks. Ambiguous content still goes through normal Markdown parsing.
pub(super) fn frontmatter_end(source: &str) -> usize {
    if !source.starts_with("---") {
        return 0;
    }
    let mut lines = source.split_inclusive(['\n', '\r']);
    let Some(open) = lines.next().filter(|line| line.trim_end() == "---") else {
        return 0;
    };
    let mut end = open.len();
    let mut mapping = false;
    for raw in lines {
        end += raw.len();
        let line = raw.trim_end();
        if matches!(line, "---" | "...") {
            if !mapping {
                return 0;
            }
            // The splitting above treats CR and LF as separate delimiters.
            return end + usize::from(raw.ends_with('\r') && source[end..].starts_with('\n'));
        }
        if line.is_empty() || line.trim_start().starts_with('#') || mapping {
            continue;
        }
        // Permit quoted keys, flow mappings and multiline continuations.
        // Keep ordinary prose between thematic breaks in the reading view.
        let line = line.trim_start();
        mapping = line.starts_with('{')
            || line.match_indices(':').any(|(i, _)| {
                let value = &line[i + 1..];
                i > 0 && (value.is_empty() || value.starts_with(char::is_whitespace))
            });
        if !mapping {
            return 0;
        }
    }
    0
}

#[cfg(test)]
pub(super) fn runs(source: &str) -> (String, Vec<Span>, Elements) {
    project(source, false, frontmatter_end(source))
}

// RichEdit keeps selectable TeX and diagram text under its clickable ranges.
// In AppKit, a single attachment unit owns the corresponding source range.
// Both projections use the same parser, heading map and scene coordinates.
#[cfg(test)]
pub(super) fn project(
    source: &str,
    attachments: bool,
    base: usize,
) -> (String, Vec<Span>, Elements) {
    with_headings(source, attachments, base, &[], false)
}

pub(super) fn with_headings(
    source: &str,
    attachments: bool,
    base: usize,
    headings: &[crate::Heading],
    obsidian: bool,
) -> (String, Vec<Span>, Elements) {
    render(source, attachments, base, headings, obsidian, None)
}

pub(super) fn with_page(
    source: &str,
    base: usize,
    page: &crate::windowed::Page,
    obsidian: bool,
) -> (String, Vec<Span>, Elements) {
    render(source, false, base, page.toc(), obsidian, Some(page))
}

fn render(
    source: &str,
    attachments: bool,
    base: usize,
    headings: &[crate::Heading],
    obsidian: bool,
    page: Option<&crate::windowed::Page>,
) -> (String, Vec<Span>, Elements) {
    let mut out = Output {
        source,
        display: String::new(),
        spans: Vec::new(),
        elements: Elements::default(),
    };
    let mut style = 0;
    let mut stack = Vec::new();
    let mut lists: Vec<Option<u64>> = Vec::new();
    let mut image_depth = 0;
    let mut alt_start = None;
    let mut row_end = 0;
    let mut literal_table = false;
    let mut remaining_cells = 65_536;
    // The schema numbers tables across the entire source. A continued
    // table carries its header and retains its original ordinal.
    let mut table_number = page.map_or(0, crate::windowed::Page::table_start);
    let mut cell_start = None;
    let mut code_start = (0, 0);
    let mut budget = crate::scene::Budget::default();
    // A single long reference definition can be used by many short labels.
    // Limit copies of its target/title independently of parser storage.
    let mut link_budget = 8 * 1024 * 1024;
    let mut options = markdown_options();
    if obsidian {
        options |= Options::ENABLE_WIKILINKS;
    }
    if page.is_some_and(|page| page.has_notes()) {
        options |= Options::ENABLE_OLD_FOOTNOTES;
    }
    let schemas = crate::table_schema::read(&source[..base]);
    let mut notes = std::collections::HashMap::<String, (usize, usize)>::new();
    let mut note_budget = 32_768usize;
    if page.is_none() && source[base..].contains("[^") {
        // Count in citation order, even if a definition precedes its use.
        let mut nested = 0;
        for event in Parser::new_ext(&source[base..], options) {
            match event {
                Event::Start(Tag::Image { .. } | Tag::Link { .. }) => nested += 1,
                Event::End(TagEnd::Image | TagEnd::Link) => nested -= 1,
                Event::FootnoteReference(label)
                    if nested == 0 && label.len() <= 512 && note_budget > 0 =>
                {
                    note_budget -= 1;
                    let id = notes.len() + 1;
                    let count = notes.entry(label.to_lowercase()).or_insert((id, 0));
                    count.1 += 1;
                }
                _ => {}
            }
        }
    }
    let mut seen = std::collections::HashMap::<usize, usize>::new();
    let mut citation_limit = 32_768 - note_budget;
    let mut generated_budget = if page.is_some() {
        crate::windowed::TOC_BYTES
    } else {
        2 * 1024 * 1024usize
    };
    let html = crate::inline::boundaries(source, base, options);
    let mut tags = Vec::new();
    let mut in_toc = false;
    let fallback = page.map(|page| {
        let mut remaining = 1024 * 1024usize;
        move |link: pulldown_cmark::BrokenLink<'_>| {
            let (url, title) = page.reference(&link.reference)?;
            remaining = remaining.checked_sub(url.len() + title.len() + 1)?;
            Some((url.as_str().into(), title.as_str().into()))
        }
    });
    let parser = Parser::new_with_broken_link_callback(&source[base..], options, fallback)
        .into_offset_iter();
    for (event, range) in crate::notes::ordered(parser, &notes) {
        let range = range.start + base..range.end + base;
        if in_toc {
            if matches!(event, Event::End(TagEnd::Paragraph)) {
                in_toc = false;
            }
            continue;
        }
        if matches!(event, Event::Start(Tag::Paragraph))
            && stack.is_empty()
            && !headings.is_empty()
            && generated_budget > 0
            && source[range.clone()].trim().eq_ignore_ascii_case("[TOC]")
        {
            let cost: usize = headings
                .iter()
                .map(|h| h.id.len() + h.title.len() + 24)
                .sum();
            if cost <= generated_budget {
                generated_budget -= cost;
                for heading in headings {
                    let first = out.spans.len();
                    let indent = "  ".repeat(heading.level.saturating_sub(1) as usize);
                    out.append(&indent, style, range.clone());
                    let start = out.position();
                    out.append(&heading.title, style | LINK, range.clone());
                    out.elements.links.push(Link {
                        range: start..out.position(),
                        target: format!("#{}", heading.id),
                        title: String::new(),
                    });
                    out.append("\n", style, range.clone());
                    for span in &mut out.spans[first..] {
                        span.aligned = false;
                    }
                }
                in_toc = true;
                continue;
            }
            generated_budget = 0;
        }
        if literal_table {
            if matches!(event, Event::End(TagEnd::Table)) {
                literal_table = false;
            }
            continue;
        }
        let pos = out.position();
        match event {
            Event::Start(mut tag) => {
                if let Some(page) = page {
                    page.prefer_first_reference(&mut tag);
                }
                let old_style = style;
                match tag {
                    Tag::Heading { level, .. } => style |= level as u32,
                    Tag::Strong => style |= STRONG,
                    Tag::Emphasis => style |= EMPHASIS,
                    Tag::Strikethrough => style |= STRIKE,
                    Tag::BlockQuote(kind) => {
                        style = quote_flags(style, kind);
                        if kind.is_some() {
                            let line = source[range.clone()].lines().next().unwrap_or_default();
                            let end = range.start + line.len();
                            out.append(
                                ALERT_NAMES[alert(style)],
                                style | ALERT_TITLE | STRONG,
                                range.start..end,
                            );
                            out.append("\n", style, end..end);
                        }
                    }
                    Tag::List(start) => {
                        lists.push(start);
                        style = (style & !(15 << LIST_DEPTH_SHIFT))
                            | ((lists.len().min(15) as u32) << LIST_DEPTH_SHIFT);
                    }
                    Tag::Item => out.item(range, style, lists.last_mut().and_then(Option::as_mut)),
                    Tag::FootnoteDefinition(label) => {
                        let start = range.start;
                        let marker = source[range].find("]:").map_or(0, |n| n + 2);
                        let definition = match page {
                            Some(page) => page.definition(&label, start),
                            None => notes.get(&label.to_lowercase()).copied(),
                        };
                        if let Some((id, count)) = definition
                            && !out.elements.notes.contains_key(&format!("#^note-{id}"))
                        {
                            out.elements
                                .notes
                                .entry(format!("#^note-{id}"))
                                .or_insert(pos);
                            let anchor = start..start + marker;
                            out.append(&format!("[{id}]"), style | LINK, anchor.clone());
                            out.elements.links.push(Link {
                                range: pos..out.position(),
                                target: format!("#^back-{id}-1"),
                                title: "返回引用".into(),
                            });
                            for n in 2..=count.min(256) {
                                let a = out.position();
                                out.append(&format!(" ↩{n}"), style | LINK, anchor.end..anchor.end);
                                out.elements.links.push(Link {
                                    range: a..out.position(),
                                    target: format!("#^back-{id}-{n}"),
                                    title: "返回引用".into(),
                                });
                            }
                            out.append(" ", style, anchor.end..anchor.end);
                        } else if page.is_some() && marker > 0 {
                            out.append(
                                &source[start..start + marker],
                                style,
                                start..start + marker,
                            );
                            out.append(" ", style, start + marker..start + marker);
                        } else {
                            out.append(&format!("[{label}] "), style, start..start + marker);
                        }
                    }
                    Tag::CodeBlock(kind) => {
                        out.finish_line(style, range.start);
                        code_start = (out.spans.len(), out.display.len());
                        let language = match kind {
                            CodeBlockKind::Fenced(info) => info
                                .split_whitespace()
                                .next()
                                .unwrap_or_default()
                                .to_owned(),
                            CodeBlockKind::Indented => String::new(),
                        };
                        let start = out.position();
                        out.elements.code_blocks.push(CodeBlock {
                            range: start..start,
                            language,
                            text: String::new(),
                        });
                        style |= CODE | BLOCK_CODE;
                    }
                    Tag::Table(columns) => {
                        table_number += 1;
                        out.finish_line(style, range.start);
                        let rows = source[range.clone()].lines().count().saturating_sub(1);
                        let cells = rows.saturating_mul(columns.len());
                        if columns.is_empty() || columns.len() > 128 || cells > remaining_cells {
                            out.literal(range.clone(), style);
                            out.finish_line(style, range.end);
                            literal_table = true;
                            continue;
                        }
                        remaining_cells -= cells;
                        let start = out.position();
                        out.elements.tables.push(Table {
                            range: start..start,
                            columns: columns.len(),
                            kinds: vec![crate::ColumnKind::Text; columns.len()],
                            widths: vec![0; columns.len()],
                            alignments: columns
                                .iter()
                                .map(|alignment| match alignment {
                                    Alignment::Center => 1,
                                    Alignment::Right => 2,
                                    _ => 0,
                                })
                                .collect(),
                            cells: Vec::with_capacity(cells),
                        });
                    }
                    Tag::TableHead | Tag::TableRow => row_end = range.end,
                    Tag::TableCell => cell_start = Some((out.display.len(), pos)),
                    Tag::Link {
                        dest_url,
                        title,
                        link_type,
                        ..
                    } if image_depth == 0 && dest_url.len() + title.len() <= link_budget => {
                        link_budget -= dest_url.len() + title.len();
                        let target = if link_type == LinkType::Email {
                            format!("mailto:{dest_url}")
                        } else if matches!(link_type, LinkType::WikiLink { .. }) {
                            crate::obsidian::destination(&dest_url)
                        } else {
                            dest_url.into_string()
                        };
                        out.elements.links.push(Link {
                            range: pos..pos,
                            target,
                            title: title.into_string(),
                        });
                        style |= LINK;
                    }
                    Tag::Image {
                        dest_url, title, ..
                    } => {
                        // Nested images and links inside alt text contribute
                        // only their visible labels, never extra attachments.
                        image_depth += 1;
                        if image_depth == 1 && dest_url.len() + title.len() <= link_budget {
                            link_budget -= dest_url.len() + title.len();
                            out.append("\u{fffc}", style, range.start..range.start + 2);
                            alt_start = Some(out.display.len());
                            out.elements.images.push(Image {
                                range: pos..pos,
                                target: dest_url.into_string(),
                                title: title.into_string(),
                                alt: String::new(),
                            });
                        }
                    }
                    _ => {}
                }
                stack.push(old_style);
            }
            Event::End(tag) => {
                match tag {
                    TagEnd::List(_) => {
                        lists.pop();
                    }
                    TagEnd::TableCell => {
                        let (byte, start) = cell_start.take().unwrap();
                        let table = out.elements.tables.last_mut().unwrap();
                        let column = table.cells.len() % table.columns;
                        let text = &out.display[byte..];
                        if table.cells.len() < table.columns {
                            if let Some(spec) = schemas
                                .get(&(table_number - 1))
                                .and_then(|s| s.get(text.trim()))
                            {
                                table.kinds[column] = spec.kind;
                                table.widths[column] = spec.width;
                            }
                        } else if table.kinds[column] == ColumnKind::Url
                            && text.len() <= link_budget.min(4096)
                            && (text.starts_with("https://") || text.starts_with("http://"))
                            && !text.chars().any(char::is_whitespace)
                            && out
                                .elements
                                .links
                                .last()
                                .is_none_or(|link| link.range.end <= start)
                        {
                            link_budget -= text.len();
                            out.elements.links.push(Link {
                                range: start..pos,
                                target: text.into(),
                                title: String::new(),
                            });
                        }
                        out.cell(style, range.end, row_end);
                    }
                    TagEnd::CodeBlock => {
                        if out.elements.code_blocks.last().unwrap().range.start == pos {
                            out.append("\n", style, range.end..range.end);
                        } else {
                            out.finish_line(style, range.end);
                        }
                        let end = out.position();
                        let block = out.elements.code_blocks.last_mut().unwrap();
                        block.range.end = end;
                        if block.language.eq_ignore_ascii_case("mermaid")
                            && let Some(scene) = budget.render(&block.text, FigureKind::Mermaid)
                        {
                            let start = block.range.start;
                            let content = block.text.clone();
                            let mut display = start..end;
                            if attachments {
                                out.elements.code_blocks.pop();
                                out.spans.truncate(code_start.0);
                                out.display.truncate(code_start.1);
                                let outer_style = stack.last().copied().unwrap_or_default();
                                out.append("\u{fffc}", outer_style, range.clone());
                                display.end = start + 1;
                                // The fence event excludes its line ending.
                                // Keep that break separate from the attachment.
                                let tail = &source[range.end..];
                                let n = if tail.starts_with("\r\n") {
                                    2
                                } else {
                                    usize::from(tail.starts_with('\n'))
                                };
                                out.finish_line(outer_style, range.end + n);
                            }
                            out.elements.figures.push(Figure {
                                range: display,
                                kind: FigureKind::Mermaid,
                                scene,
                                source: content,
                            });
                        }
                    }
                    TagEnd::Link if image_depth == 0 && style & LINK != 0 => {
                        out.elements.links.last_mut().unwrap().range.end = pos;
                    }
                    TagEnd::Image => {
                        image_depth -= 1;
                        if image_depth == 0
                            && let Some(start) = alt_start.take()
                        {
                            let image = out.elements.images.last_mut().unwrap();
                            image.range.end = pos;
                            image.alt = out.display[start..].to_owned();
                        }
                    }
                    TagEnd::Paragraph
                    | TagEnd::Heading(_)
                    | TagEnd::Item
                    | TagEnd::FootnoteDefinition
                    | TagEnd::HtmlBlock => out.finish_line(style, range.end),
                    _ => {}
                }
                style = stack.pop().unwrap_or_default();
            }
            Event::InlineHtml(_) if html.contains_key(&range.start) => {
                if let Some(bit) = html[&range.start] {
                    tags.push(style);
                    style |= bit;
                } else if let Some(prior) = tags.pop() {
                    style = prior;
                }
            }
            Event::InlineHtml(ref text)
                if ["<br>", "<br/>", "<br />"]
                    .iter()
                    .any(|br| text.eq_ignore_ascii_case(br)) =>
            {
                out.append("\u{2028}", style, range);
            }
            Event::InlineMath(ref tex) | Event::DisplayMath(ref tex) => {
                let kind = if matches!(event, Event::DisplayMath(_)) {
                    FigureKind::Display
                } else {
                    FigureKind::Inline
                };
                let raw = &source[range.clone()];
                if image_depth == 0
                    && let Some(scene) = budget.render(tex, kind)
                {
                    if attachments {
                        out.append("\u{fffc}", style, range);
                    } else {
                        out.literal(range, style);
                    }
                    out.elements.figures.push(Figure {
                        range: pos..out.position(),
                        kind,
                        scene,
                        source: raw.into(),
                    });
                } else {
                    out.literal(range, style);
                }
            }
            Event::Text(text)
                if obsidian
                    && image_depth == 0
                    && style & (BLOCK_CODE | CODE | LINK) == 0
                    && text.as_ref() == &source[range.clone()]
                    && text.contains("==") =>
            {
                let mut last = 0;
                let mut pairs = text
                    .match_indices("==")
                    .map(|(i, _)| i)
                    .filter(|i| !source[..range.start + *i].ends_with('\\'));
                while let (Some(from), Some(to)) = (pairs.next(), pairs.next()) {
                    if from + 2 == to {
                        continue;
                    }
                    out.text(
                        &text[last..from],
                        style,
                        range.start + last..range.start + from,
                    );
                    out.text(
                        &text[from + 2..to],
                        style | HIGHLIGHT,
                        range.start + from + 2..range.start + to,
                    );
                    last = to + 2;
                }
                out.text(&text[last..], style, range.start + last..range.end);
            }
            Event::Text(text) | Event::Html(text) | Event::InlineHtml(text) => {
                out.text(&text, style, range)
            }
            Event::Code(text) => out.inline_code(&text, style, range),
            Event::FootnoteReference(label) => {
                let citation = if let Some(page) = page {
                    page.citation(&label, range.start)
                } else if citation_limit > 0
                    && image_depth == 0
                    && style & LINK == 0
                    && let Some(&(id, _)) = notes.get(&label.to_lowercase())
                {
                    citation_limit -= 1;
                    let n = seen.entry(id).or_default();
                    *n += 1;
                    Some((id, *n))
                } else {
                    None
                };
                if image_depth == 0
                    && style & LINK == 0
                    && let Some((id, n)) = citation
                {
                    out.elements.notes.insert(format!("#^back-{id}-{n}"), pos);
                    out.append(&format!("[{id}]"), style | LINK | REFERENCE, range);
                    out.elements.links.push(Link {
                        range: pos..out.position(),
                        target: format!("#^note-{id}"),
                        title: "查看脚注".into(),
                    });
                } else if page.is_some() {
                    out.append(&source[range.clone()], style, range);
                } else {
                    out.append(&format!("[{label}]"), style, range);
                }
            }
            Event::TaskListMarker(checked) => out.task(checked, style, range),
            Event::SoftBreak | Event::HardBreak => out.append("\n", style, range),
            Event::Rule => out.append("────────\n", style, range),
        }
    }
    (out.display, out.spans, out.elements)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project(source: &str) -> (String, Vec<Span>, Elements) {
        let (display, spans, elements) = runs(source);
        let mut end = 0;
        let mut position = 0;
        for span in &spans {
            assert!(span.source.start >= end, "overlap at {:?}", span.source);
            let _ = &source[span.source.clone()];
            assert_eq!(position, span.start);
            position += span.len;
            end = span.source.end;
        }
        assert_eq!(position, display.encode_utf16().count());
        (display, spans, elements)
    }

    fn substring(display: &str, range: Range<usize>) -> String {
        String::from_utf16(&display.encode_utf16().collect::<Vec<_>>()[range]).unwrap()
    }

    #[test]
    fn native_example_has_identical_figures_and_typed_columns_in_both_hosts() {
        let source = include_str!("../examples/advanced.md");
        for attachments in [false, true] {
            let (display, spans, elements) =
                super::project(source, attachments, frontmatter_end(source));
            assert_eq!(elements.figures.len(), 13);
            assert_eq!(elements.tables.len(), 2);
            assert_eq!(
                elements.tables[0].kinds,
                [
                    ColumnKind::Text,
                    ColumnKind::Single,
                    ColumnKind::Multi,
                    ColumnKind::Date,
                    ColumnKind::Text
                ]
            );
            assert_eq!(elements.tables[0].widths, [176, 115, 157, 162, 110]);
            assert_eq!(elements.tables[1].kinds[1], ColumnKind::Url);
            assert!(display.contains("白石滩\u{2028}东侧样点"));
            assert!(
                spans
                    .windows(2)
                    .all(|w| w[0].source.end <= w[1].source.start)
            );
            let link = elements
                .links
                .iter()
                .find(|l| l.target.contains("github.com"))
                .unwrap();
            assert_eq!(substring(&display, link.range.clone()), link.target);
            assert!(elements.figures.iter().all(|f| !f.scene.items.is_empty()));
        }
    }

    #[test]
    fn unsupported_figures_retain_source_and_never_execute_diagram_commands() {
        let input = "文本 $\\unknown{x}$ 和 `$x$`\n\n~~~mermaid\nflowchart LR\nA-->B\nclick B \"https://example.org/\"\n~~~\n";
        let (display, _, elements) = super::project(input, true, frontmatter_end(input));
        assert!(elements.figures.is_empty());
        assert!(elements.links.is_empty());
        assert_eq!(elements.code_blocks.len(), 1);
        assert!(display.contains("$\\unknown{x}$ 和 $x$"));
        assert!(display.contains("click B"));
    }

    #[test]
    fn only_leading_closed_metadata_is_hidden_and_source_offsets_are_absolute() {
        let raw = "---\r\ntitle: 文档\r\ntags:\r\n  - 示例\r\n---\r\n\r\n# 章节\r\n";
        let (display, spans, _) = project(raw);
        assert_eq!(display, "章节\n");
        assert_eq!(spans[0].source.start, raw.find("章节").unwrap());
        for raw in [
            "---\n普通段落\n---\n",
            "---\ntitle: 尚未闭合\n",
            "---\nhttps://example.org\n---\n",
            "正文\n\n---\ntitle: 后续章节\n---\n",
        ] {
            assert_eq!(frontmatter_end(raw), 0);
        }
    }

    #[test]
    fn table_coordinates_include_alignment_escaped_pipes_and_missing_cells() {
        let raw = concat!(
            "前文🧭\r\n\r\n| 名称 | 数值 | 合计 |\r\n|:--|:--:|--:|\r\n",
            "| **🍃** | `a\\|b` | [详情](#details) |\r\n| 2 |\r\n\r\n# 后文",
        );
        let (display, spans, meta) = project(raw);
        let table = &meta.tables[0];
        assert_eq!(table.alignments, [0, 1, 2]);
        assert_eq!(table.columns, 3);
        assert_eq!(table.cells.len(), 9);
        assert_eq!(
            substring(&display, table.range.clone()),
            "名称\t数值\t合计\n🍃\ta|b\t详情\n2\t\t\n"
        );
        assert_eq!(substring(&display, table.cells[3].clone()), "🍃\t");
        assert_eq!(substring(&display, meta.links[0].range.clone()), "详情");
        assert!(
            spans
                .iter()
                .any(|span| span.start == table.cells[3].start && span.flags & STRONG != 0)
        );
        assert_eq!(
            substring(&display, table.range.end..table.range.end + 2),
            "后文"
        );
    }

    #[test]
    fn excessive_tables_preserve_literal_content_without_native_cell_layout() {
        let source = format!(
            "|{}\r\n|{}\r\n\r\n# 后文",
            "列|".repeat(129),
            "---|".repeat(129)
        );
        let (display, _, elements) = project(&source);
        assert!(elements.tables.is_empty());
        assert_eq!(
            display,
            source
                .replace("\r\n", "\n")
                .replace("\n\n# 后文", "\n后文\n")
        );
    }

    #[test]
    fn links_and_images_use_display_units_and_flatten_nested_alts() {
        let raw = concat!(
            "[![**🌏** 内 ![图](nested)](a.png \"照片\")](note.md) ![](b.png) ![[内](inner)](c.png)\n\n",
            "[说明][ref] 与 <https://example.org>[^n]\n\n",
            "[ref]: https://example.org/a \"示例\"\n\n[^n]: 注释\n"
        );
        let (display, _, meta) = project(raw);
        assert_eq!(meta.links.len(), 5);
        assert_eq!(meta.images.len(), 3);
        assert_eq!(meta.images[2].alt, "内");
        assert_eq!(meta.links[0].target, "note.md");
        assert_eq!(meta.links[0].range, meta.images[0].range);
        assert_eq!(meta.links[1].title, "示例");
        assert_eq!(meta.links[2].target, "https://example.org");
        assert_eq!(meta.images[0].alt, "🌏 内 图");
        assert_eq!(meta.images[0].title, "照片");
        assert_eq!(
            substring(&display, meta.images[0].range.clone()),
            "\u{fffc}🌏 内 图"
        );
        assert_eq!(
            substring(&display, meta.images[1].range.clone()),
            "\u{fffc}"
        );
        assert!(display.contains("[1] 注释"));
        assert_eq!(meta.notes[&meta.links[3].target], meta.links[4].range.start);
        assert_eq!(meta.notes[&meta.links[4].target], meta.links[3].range.start);
    }

    #[test]
    fn literal_code_uses_actual_crlf_and_ignores_markdown_markers() {
        let raw = concat!(
            "~~~js title\r\n  **你好**\r\n\r\n![图片](x)\r\n~~~\r\n",
            "\r\n    indented\n\n~~~\n~~~\n\n~~~rust\nlast"
        );
        let (display, _, meta) = project(raw);
        assert!(meta.images.is_empty());
        let blocks = meta.code_blocks;
        assert_eq!(blocks.len(), 4);
        assert_eq!(blocks[0].language, "js");
        assert_eq!(blocks[0].text, "  **你好**\r\n\r\n![图片](x)\r\n");
        assert_eq!(blocks[1].text, "indented\n");
        assert_eq!(blocks[2].text, "");
        assert_eq!(blocks[3].text, "last");
        assert_eq!(substring(&display, blocks[2].range.clone()), "\n");
        assert_eq!(substring(&display, blocks[3].range.clone()), "last\n");
    }

    #[test]
    fn task_checkboxes_replace_bullets_and_nested_strike_keeps_depth() {
        let (display, spans, _) = project("- [x] 完成\n  - [ ] ~~待办~~\n\n- 下一个");
        assert_eq!(display, "☑  完成\n☐  待办\n•  下一个\n");
        let strike = spans.iter().find(|s| s.flags & STRIKE != 0).unwrap();
        assert_eq!(strike.flags >> LIST_DEPTH_SHIFT, 2);
        assert_eq!(spans.last().unwrap().flags >> LIST_DEPTH_SHIFT, 1);
    }
}
