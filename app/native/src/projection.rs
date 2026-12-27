use std::ops::Range;

use pulldown_cmark::{Event, Parser, Tag, TagEnd};

pub const STRONG: u32 = 8;
pub const EMPHASIS: u32 = 16;
pub const CODE: u32 = 32;
pub const QUOTE: u32 = 64;
pub const LINK: u32 = 128;

/// A contiguous UTF-16 style run. Low three bits hold the heading level,
/// followed by strong (8), emphasis (16), code (32), quote (64) and link (128).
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
}

impl Output<'_> {
    fn append(&mut self, text: &str, flags: u32, source: Range<usize>) {
        if text.is_empty() {
            return;
        }
        let start = self.spans.last().map_or(0, |s| s.start + s.len);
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
        let tail = &self.source[last..end];
        let anchor = match tail.find(['\r', '\n']) {
            Some(i) => last + i..last + i + if tail[i..].starts_with("\r\n") { 2 } else { 1 },
            None => end..end,
        };
        self.append("\n", flags, anchor);
    }
}

pub(super) fn runs(source: &str) -> (String, Vec<Span>) {
    let mut out = Output {
        source,
        display: String::new(),
        spans: Vec::new(),
    };
    let mut style = 0;
    let mut stack = Vec::new();
    let mut lists = Vec::new();

    // Keep pipe tables as plain text, preserving line breaks. The parser
    // supplies label and image alt text with their own source byte ranges.
    for (event, range) in Parser::new(source).into_offset_iter() {
        let raw = &source[range.clone()];
        match event {
            Event::Start(tag) => {
                stack.push(style);
                match tag {
                    Tag::Heading { level, .. } => style |= level as u32,
                    Tag::Strong => style |= STRONG,
                    Tag::Emphasis => style |= EMPHASIS,
                    Tag::CodeBlock(_) => style |= CODE,
                    Tag::BlockQuote(_) => style |= QUOTE,
                    Tag::Link { .. } => style |= LINK,
                    Tag::List(start) => lists.push(start),
                    Tag::Item => {
                        // A tab-indented child can include the preceding LF
                        // in the item event. Anchor to the marker itself.
                        let marker = raw.trim_start();
                        let width = marker.bytes().take_while(u8::is_ascii_digit).count() + 1;
                        let start = range.end - marker.len();
                        out.finish_line(style, start);
                        let bytes = start..start + width;
                        if let Some(Some(n)) = lists.last_mut() {
                            out.append(&format!("{n}.  "), style, bytes);
                            *n = n.saturating_add(1);
                        } else {
                            out.append("•  ", style, bytes);
                        }
                    }
                    _ => {}
                }
            }
            Event::End(tag) => {
                if matches!(tag, TagEnd::List(_)) {
                    lists.pop();
                }
                if matches!(
                    tag,
                    TagEnd::Paragraph
                        | TagEnd::Heading(_)
                        | TagEnd::Item
                        | TagEnd::CodeBlock
                        | TagEnd::HtmlBlock
                ) {
                    out.finish_line(style, range.end);
                }
                style = stack.pop().unwrap_or_default();
            }
            Event::Text(text) | Event::Html(text) | Event::InlineHtml(text) => {
                // Fenced code may put the LF half of a CRLF at the start
                // of the next text run. Keep the following text literal.
                if text.starts_with('\n')
                    && raw.starts_with('\n')
                    && source[..range.start].ends_with('\r')
                {
                    out.append("\n", style, range.start - 1..range.start + 1);
                    out.append(&text[1..], style, range.start + 1..range.end);
                } else {
                    out.append(&text, style, range);
                }
            }
            Event::Code(text) => {
                let width = raw.len() - raw.trim_start_matches('`').len();
                let mut bytes = range.start + width..range.end - width;
                let content = &source[bytes.clone()];
                if content.starts_with([' ', '\r', '\n'])
                    && content.ends_with([' ', '\r', '\n'])
                    && content.len() >= text.len() + 2
                {
                    bytes.start += 1;
                    bytes.end -= 1;
                }
                out.append(&text, style | CODE, bytes);
            }
            Event::SoftBreak | Event::HardBreak => out.append("\n", style, range),
            Event::Rule => out.append("────────\n", style, range),
            _ => {}
        }
    }
    (out.display, out.spans)
}
