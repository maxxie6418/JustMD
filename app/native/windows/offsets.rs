//! RichEdit uses a single CR in its character positions. The preview already
//! has one UTF-16 unit per break, but the source may mix CRLF, CR and LF.
use justmd_native::{Heading, ReadingDocument};
use std::ops::Range;

pub struct Offsets {
    len: usize,
    // Positions immediately after each CRLF in (source, control) coordinates.
    // Some(empty) denotes a source view without CRLFs.
    breaks: Option<Vec<(u32, u32)>>,
}

impl Offsets {
    pub fn encode(doc: &ReadingDocument, source: bool) -> (Self, Vec<u16>) {
        let raw;
        let text = if source {
            raw = doc.source();
            &raw
        } else {
            &doc.display
        };
        let mut units = Vec::with_capacity(text.len() + 1);
        let mut breaks = source.then(Vec::new);
        let mut prev = 0;
        for (i, ch) in text.encode_utf16().enumerate() {
            if ch == 10 && prev == 13 {
                if let Some(indices) = &mut breaks {
                    indices.push((i as u32 + 1, units.len() as u32));
                }
            } else {
                units.push(match ch {
                    0 => 0xfffd,
                    10 => 13,
                    _ => ch,
                });
            }
            prev = ch;
        }
        if !source {
            // A literal object-replacement character is reserved for OLE by
            // RichEdit. Substitute just our markers, keeping every index.
            for image in &doc.elements.images {
                if let Some(marker) = units.get_mut(image.range.start) {
                    *marker = '▧' as u16;
                }
            }
            // RichEdit represents a soft line break with one vertical tab.
            // A <br> inside a cell must not add a paragraph to the grid.
            for table in &doc.elements.tables {
                for unit in &mut units[table.range.clone()] {
                    if *unit == 0x2028 {
                        *unit = 11;
                    }
                }
            }
        }
        let len = units.len();
        units.push(0);
        (Self { len, breaks }, units)
    }

    #[cfg(windows)]
    pub fn len(&self) -> usize {
        self.len
    }

    pub fn source(&self) -> bool {
        self.breaks.is_some()
    }

    pub fn display(&self, doc: &ReadingDocument, pos: usize) -> usize {
        self.boundary(doc, pos, false)
    }

    fn boundary(&self, doc: &ReadingDocument, pos: usize, end: bool) -> usize {
        let pos = pos.min(self.len);
        let Some(indices) = &self.breaks else {
            return pos;
        };
        let source = pos + indices.partition_point(|&(_, control)| control <= pos as u32);
        if end {
            doc.to_display_end(source)
        } else {
            doc.to_display(source)
        }
        .unwrap_or(0)
    }

    fn source_position(&self, source: usize) -> usize {
        source
            - self.breaks.as_ref().map_or(0, |indices| {
                indices.partition_point(|&(raw, _)| raw <= source as u32)
            })
    }

    fn control(&self, doc: &ReadingDocument, display: usize, end: bool) -> usize {
        if self.source() {
            self.source_position(doc.to_source(display, end).unwrap_or(0))
        } else {
            display
        }
    }

    pub fn viewport(&self, doc: &ReadingDocument, display: usize) -> usize {
        if display == 0 {
            0
        } else {
            self.control(doc, display, false)
        }
    }

    // Source whitespace before a heading may project to that very heading.
    // Seek in the current control's coordinates to avoid skipping it.
    pub fn heading(&self, headings: &[Heading], pos: usize, next: bool) -> Option<usize> {
        let location = |h: &Heading| {
            if self.source() {
                self.source_position(h.source_utf16)
            } else {
                h.offset
            }
        };
        if next {
            headings.get(headings.partition_point(|h| location(h) <= pos))
        } else {
            headings[..headings.partition_point(|h| location(h) < pos)].last()
        }
        .map(location)
    }

    pub fn selection(
        &self,
        doc: &ReadingDocument,
        old: &Self,
        range: Range<usize>,
    ) -> Range<usize> {
        let start = self.control(doc, old.display(doc, range.start), false);
        let end = if range.is_empty() {
            start
        } else {
            self.control(doc, old.boundary(doc, range.end, true), true)
                .max(start)
        };
        start..end
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_navigation_includes_hidden_lines_and_heading_delimiters() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.md");
        let raw = "[ref]: /foo\r\n\r\n# A🧭\r\n\r\n# B\r\n\r\n# C";
        std::fs::write(&path, raw).unwrap();
        let doc = ReadingDocument::open(&path).unwrap();
        let (source, _) = Offsets::encode(&doc, true);
        assert_eq!(source.viewport(&doc, 0), 0);
        let pos = |label| {
            raw[..raw.find(label).unwrap()]
                .replace("\r\n", "\r")
                .encode_utf16()
                .count()
        };
        let b = pos("# B");
        assert_eq!(source.heading(&doc.headings, b - 1, true), Some(b));
        assert_eq!(source.heading(&doc.headings, b, false), Some(pos("# A")));
        assert_eq!(source.heading(&doc.headings, b, true), Some(pos("# C")));
        let (read, _) = Offsets::encode(&doc, false);
        assert_eq!(read.heading(&doc.headings, 0, true), Some(4));
        std::fs::write(&path, "[ref]: /foo").unwrap();
        let hidden = ReadingDocument::open(&path).unwrap();
        assert_eq!(hidden.to_source(0, false), Some(0));
    }

    #[test]
    fn selection_excludes_markup_and_counts_one_unit_per_break() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("文档.md");
        std::fs::write(&path, "# 🧭\r\n\r\n**正文**\n\n末尾\r\n").unwrap();
        let doc = ReadingDocument::open(&path).unwrap();
        let (source, text) = Offsets::encode(&doc, true);
        let (read, _) = Offsets::encode(&doc, false);
        assert!(source.source() && !read.source());
        assert_eq!(
            String::from_utf16(&text).unwrap(),
            "# 🧭\r\r**正文**\r\r末尾\r\0"
        );
        assert_eq!(source.selection(&doc, &read, 3..5), 8..10);
        assert_eq!(source.selection(&doc, &read, 3..3), 8..8);
        assert_eq!(read.selection(&doc, &source, 8..10), 3..5);
        assert_eq!(read.selection(&doc, &source, 2..4), 0..2);
        assert_eq!(source.selection(&doc, &read, 6..8), 14..16);
        // Select-all in rich text may include a phantom terminal paragraph.
        assert_eq!(
            read.selection(&doc, &source, 0..text.len()),
            0..doc.display_len()
        );
    }
}
