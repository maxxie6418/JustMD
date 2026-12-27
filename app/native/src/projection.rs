use std::ops::Range;

use pulldown_cmark::{Alignment, CodeBlockKind, Event, LinkType, Options, Parser, Tag, TagEnd};

use crate::{CodeBlock, Elements, Image, Link, Table};

pub const STRONG: u32 = 8;
pub const EMPHASIS: u32 = 16;
pub const CODE: u32 = 32;
pub const QUOTE: u32 = 64;
pub const LINK: u32 = 128;
pub const STRIKE: u32 = 256;
pub const BLOCK_CODE: u32 = 512;
pub const LIST_DEPTH_SHIFT: u32 = 12;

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

    fn literal_table(&mut self, range: Range<usize>, style: u32) {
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
        self.finish_line(style, range.end);
    }
}

// The document index accepts YAML blocks. Here be conservative about
// hiding text: only skip a closed, leading mapping, never later thematic
// breaks. Ambiguous content still goes through normal Markdown parsing.
fn frontmatter_end(source: &str) -> usize {
    let mut lines = source.split_inclusive('\n');
    let Some(open @ ("---\n" | "---\r\n")) = lines.next() else {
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
            let mut parser =
                Parser::new_ext(&source[..end], Options::ENABLE_YAML_STYLE_METADATA_BLOCKS);
            return if matches!(parser.next(), Some(Event::Start(Tag::MetadataBlock(_)))) {
                end
            } else {
                0
            };
        }
        if line.is_empty() || line.starts_with('#') || (mapping && line.starts_with(' ')) {
            continue;
        }
        let Some((key, value)) = line.split_once(':') else {
            return 0;
        };
        if key.is_empty()
            || !key
                .chars()
                .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.'))
            || !(value.is_empty() || value.starts_with(char::is_whitespace))
        {
            return 0;
        }
        mapping = true;
    }
    0
}

pub(super) fn runs(source: &str) -> (String, Vec<Span>, Elements) {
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
    // A single long reference definition can be used by many short labels.
    // Limit copies of its target/title independently of parser storage.
    let mut link_budget = 8 * 1024 * 1024;
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_FOOTNOTES;
    let base = frontmatter_end(source);
    for (event, range) in Parser::new_ext(&source[base..], options).into_offset_iter() {
        let range = range.start + base..range.end + base;
        if literal_table {
            if matches!(event, Event::End(TagEnd::Table)) {
                literal_table = false;
            }
            continue;
        }
        let pos = out.position();
        match event {
            Event::Start(tag) => {
                let old_style = style;
                match tag {
                    Tag::Heading { level, .. } => style |= level as u32,
                    Tag::Strong => style |= STRONG,
                    Tag::Emphasis => style |= EMPHASIS,
                    Tag::Strikethrough => style |= STRIKE,
                    Tag::BlockQuote(_) => style |= QUOTE,
                    Tag::List(start) => {
                        lists.push(start);
                        style = (style & !(15 << LIST_DEPTH_SHIFT))
                            | ((lists.len().min(15) as u32) << LIST_DEPTH_SHIFT);
                    }
                    Tag::Item => out.item(range, style, lists.last_mut().and_then(Option::as_mut)),
                    Tag::FootnoteDefinition(label) => {
                        // Preserve the footnote text instead of resolving the
                        // definition as a URL for a shortcut link.
                        let start = range.start;
                        let marker = source[range].find("]:").map_or(0, |n| n + 2);
                        out.append(&format!("[{label}] "), style, start..start + marker);
                    }
                    Tag::CodeBlock(kind) => {
                        out.finish_line(style, range.start);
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
                        out.finish_line(style, range.start);
                        let rows = source[range.clone()].lines().count().saturating_sub(1);
                        let cells = rows.saturating_mul(columns.len());
                        if columns.is_empty() || columns.len() > 128 || cells > remaining_cells {
                            out.literal_table(range, style);
                            literal_table = true;
                            continue;
                        }
                        remaining_cells -= cells;
                        let start = out.position();
                        out.elements.tables.push(Table {
                            range: start..start,
                            columns: columns.len(),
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
                    Tag::Link {
                        dest_url,
                        title,
                        link_type,
                        ..
                    } if image_depth == 0 && dest_url.len() + title.len() <= link_budget => {
                        link_budget -= dest_url.len() + title.len();
                        let target = if link_type == LinkType::Email {
                            format!("mailto:{dest_url}")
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
                    TagEnd::TableCell => out.cell(style, range.end, row_end),
                    TagEnd::CodeBlock => {
                        if out.elements.code_blocks.last().unwrap().range.start == pos {
                            out.append("\n", style, range.end..range.end);
                        } else {
                            out.finish_line(style, range.end);
                        }
                        let end = out.position();
                        out.elements.code_blocks.last_mut().unwrap().range.end = end;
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
            Event::Text(text) | Event::Html(text) | Event::InlineHtml(text) => {
                out.text(&text, style, range)
            }
            Event::Code(text) => out.inline_code(&text, style, range),
            Event::FootnoteReference(label) => out.append(&format!("[{label}]"), style, range),
            Event::TaskListMarker(checked) => out.task(checked, style, range),
            Event::SoftBreak | Event::HardBreak => out.append("\n", style, range),
            Event::Rule => out.append("────────\n", style, range),
            _ => {}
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
        assert_eq!(meta.links.len(), 3);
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
        assert!(display.contains("[n] 注释"));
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
