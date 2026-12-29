//! One forward pass over UTF-8. Keep a sparse paragraph/height index rather
//! than an AST or an entry per character/line. Long physical lines are split
//! at code point boundaries. Fence and table context travels with the slice.
use super::*;
use pulldown_cmark::{Event, Parser, Tag};
use std::ops::Range;

#[derive(Default, Clone)]
pub(super) struct Block {
    pub byte: usize,
    pub weight: usize,
    pub characters: usize,
    pub lead: Range<usize>,
    pub(super) marked: bool,
    /// Global number of the first table in this projection, including a
    /// continued table reconstructed from `lead`.
    pub table_start: usize,
}

#[derive(Default)]
pub(super) struct Index {
    pub blocks: Vec<Block>,
    pub characters: usize,
    pub(super) anchors: super::anchors::Anchors,
    pub header: usize,
}

fn heading(line: &str) -> Option<(u8, &str)> {
    let n = line.bytes().take_while(|&c| c == b'#').count();
    if !(1..=6).contains(&n) || !line[n..].starts_with([' ', '\t']) {
        return None;
    }
    let title = line[n..].trim();
    let title = title.strip_suffix('#').map_or(title, |_| {
        let trimmed = title.trim_end_matches('#');
        if trimmed.ends_with([' ', '\t']) {
            trimmed.trim_end()
        } else {
            title
        }
    });
    (!title.is_empty()).then_some((n as u8, title))
}

const IDEAL: usize = 8 * 1024;
pub(super) const HARD: usize = IDEAL * 2;
pub(super) const ROWS: usize = 128;

// Only parse a plausible header and its delimiter, never the rest of the
// document. Use the same GFM rules as projection (escaped pipes, arity, etc.).
fn table_header(text: &str, start: usize, after_row: usize) -> Option<Range<usize>> {
    let rest = &text[after_row..];
    let bytes = rest.as_bytes();
    let len = bytes
        .iter()
        .take(HARD)
        .position(|b| matches!(b, b'\r' | b'\n'))
        .unwrap_or(bytes.len());
    if len > HARD
        || !bytes[..len].contains(&b'-')
        || !bytes[..len]
            .iter()
            .all(|b| matches!(b, b'|' | b'-' | b':' | b' ' | b'\t'))
    {
        return None;
    }
    let ending = match bytes.get(len) {
        Some(b'\r') if bytes.get(len + 1) == Some(&b'\n') => 2,
        Some(_) => 1,
        None => 0,
    };
    let end = after_row + len + ending;
    let mut parser = Parser::new_ext(&text[start..end], projection::markdown_options());
    matches!(parser.next(), Some(Event::Start(Tag::Table(_)))).then_some(start..end)
}

// GFM can fill missing columns in a short row even if it has no pipe.
// Check block interrupts only when the line can introduce a block.
fn ends_table(body: &str) -> bool {
    let body = body.trim_start_matches([' ', '\t']);
    if body.is_empty() {
        return true;
    }
    match body.as_bytes()[0] {
        b'#' | b'>' | b'<' => {}
        b'`' | b'~' if body.starts_with("```") || body.starts_with("~~~") => {}
        b'[' if body.starts_with("[^") && body.contains("]:") => {}
        b'-' | b'*' | b'+' | b'_' if !body.contains('|') || body[1..].starts_with([' ', '\t']) => {}
        b'0'..=b'9' => {
            let rest = body.trim_start_matches(|ch: char| ch.is_ascii_digit());
            if !rest.starts_with(['.', ')']) || !rest[1..].starts_with([' ', '\t']) {
                return false;
            }
        }
        _ => return false,
    }
    !matches!(
        Parser::new_ext(body, projection::markdown_options()).next(),
        Some(Event::Start(Tag::Paragraph))
    )
}

impl Index {
    pub(super) fn build(text: &str) -> (Self, Vec<Heading>) {
        let header = projection::frontmatter_end(
            &text[..text.floor_char_boundary((256 * 1024).min(text.len()))],
        );
        let mut index = Self {
            header,
            ..Self::default()
        };
        let mut headings = vec![];
        let mut byte = header;
        let mut block = header;
        let mut rows = 0;
        let mut weight = 0;
        let mut units = text[..header].encode_utf16().count();
        let mut fence: Option<(u8, usize, Range<usize>)> = None;
        let mut table: Option<Range<usize>> = None;
        let mut table_count = 0usize;
        let mut blank = true;
        let mut continuation = false;
        let mut toc = false;
        // Never rely on lines() for an unbroken 100 MiB paragraph.
        while byte < text.len() {
            let mut stop = text.floor_char_boundary((byte + HARD).min(text.len()));
            // Keep a CRLF pair intact without exceeding the block limit.
            if text.as_bytes()[stop - 1] == b'\r' && text.as_bytes().get(stop) == Some(&b'\n') {
                stop -= 1;
            }
            let sample = &text.as_bytes()[byte..stop];
            let newline = sample.iter().position(|b| matches!(b, b'\r' | b'\n'));
            let mut end = newline.map_or(stop, |i| byte + i + 1);
            if newline.is_some()
                && text.as_bytes()[end - 1] == b'\r'
                && text.as_bytes().get(end) == Some(&b'\n')
            {
                end += 1;
            }
            let raw = &text[byte..end];
            let line = raw.trim_end_matches(['\r', '\n']);
            let body = line.trim_start_matches(' ');
            if !continuation
                && table
                    .as_ref()
                    .is_some_and(|head| byte >= head.end && ends_table(body))
            {
                table = None;
            }
            let opening = if table.is_none()
                && fence.is_none()
                && !continuation
                && newline.is_some()
                && line.contains('|')
            {
                table_header(text, byte, end)
            } else {
                None
            };
            // Break before a header pair that would straddle the limit. A
            // delimiter-looking data row must never suppress a hard break.
            let pair_overflows = opening
                .as_ref()
                .is_some_and(|r| r.end - block > HARD || rows + 2 > 2 * ROWS);
            if byte == header
                || end - block > HARD
                || rows >= 2 * ROWS
                || pair_overflows
                // RichEdit formats table cells and syntax spans individually.
                // Keep their native work proportional to a few screenfuls.
                || (table.is_some() || fence.is_some()) && rows >= 32
                || (byte - block >= IDEAL || rows >= ROWS)
                    && (blank || fence.is_some() || table.is_some() || body.starts_with('#'))
            {
                let lead = if let Some((_, _, r)) = &fence {
                    r.clone()
                } else if let Some(r) = &table {
                    r.start..r.end.min(byte)
                } else {
                    0..0
                };
                let table_start = table_count - usize::from(table.is_some());
                index.blocks.push(Block {
                    byte,
                    weight,
                    characters: index.characters,
                    lead,
                    table_start,
                    marked: false,
                });
                block = byte;
                rows = 0;
            }
            if let Some(head) = opening {
                table_count += 1;
                table = Some(head);
            }
            if fence.is_none() && !continuation {
                toc |= body.starts_with('[') && body.trim_end().eq_ignore_ascii_case("[TOC]");
                // A reference label may end on a different physical line.
                if line.as_bytes().contains(&b'^') && line.contains("[^")
                    || line.as_bytes().contains(&b':') && line.contains("]:")
                {
                    index.blocks.last_mut().unwrap().marked = true;
                }
            }
            if !continuation && line.len() - body.len() <= 3 {
                if let Some((marker, count, _)) = fence.as_ref() {
                    let n = body.bytes().take_while(|b| b == marker).count();
                    if n >= *count && body[n..].trim().is_empty() {
                        fence = None;
                    }
                } else if body.starts_with(['`', '~']) && body.len() <= 2048 {
                    let marker = body.as_bytes()[0];
                    let n = body.bytes().take_while(|&b| b == marker).count();
                    if n >= 3 {
                        fence = Some((marker, n, byte..end));
                    }
                } else if headings.len() < 32768
                    && let Some((level, title)) = heading(body)
                {
                    headings.push(Heading {
                        title: title[..title.floor_char_boundary(title.len().min(512))].to_owned(),
                        id: String::new(),
                        level,
                        source_byte: byte,
                        source_utf16: units,
                        offset: byte,
                    });
                }
            }
            let mut width = 0usize;
            for c in raw.chars() {
                index.characters += usize::from(!c.is_whitespace());
                units += c.len_utf16();
                width += if c.is_ascii() { 1 } else { 2 };
            }
            // Units are estimated half-width glyphs. Blank lines consume a
            // paragraph gap. Only the resident viewport uses actual metrics.
            weight += if body.is_empty() {
                42
            } else {
                width.max(1usize).div_ceil(84) * 84
            };
            blank = body.is_empty();
            rows += 1;
            byte = end;
            continuation = newline.is_none();
        }
        if index.blocks.is_empty() {
            index.blocks.push(Block {
                byte: header,
                ..Default::default()
            });
        }
        index.blocks.push(Block {
            byte: text.len(),
            weight: weight.max(1),
            characters: index.characters,
            table_start: table_count,
            ..Default::default()
        });
        assign_visible_heading_ids(&mut headings);
        index.anchors.collect(text, &index.blocks, &headings, toc);
        (index, headings)
    }
    pub fn at(&self, byte: usize) -> usize {
        self.blocks
            .partition_point(|b| b.byte <= byte)
            .saturating_sub(1)
            .min(self.blocks.len() - 2)
    }
    pub fn weight(&self, byte: usize) -> usize {
        let i = self.at(byte);
        let (a, b) = (&self.blocks[i], &self.blocks[i + 1]);
        a.weight
            + (b.weight - a.weight) * (byte.clamp(a.byte, b.byte) - a.byte)
                / (b.byte - a.byte).max(1)
    }
    pub fn byte(&self, weight: usize) -> usize {
        let i = self
            .blocks
            .partition_point(|b| b.weight <= weight)
            .saturating_sub(1)
            .min(self.blocks.len() - 2);
        let (a, b) = (&self.blocks[i], &self.blocks[i + 1]);
        a.byte
            + (b.byte - a.byte) * (weight.clamp(a.weight, b.weight) - a.weight)
                / (b.weight - a.weight).max(1)
    }
}
