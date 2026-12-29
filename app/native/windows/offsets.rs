//! RichEdit uses a single CR in its character positions. The preview already
//! has one UTF-16 unit per break, but the source may mix CRLF, CR and LF.
use justmd_native::{Heading, ReadingDocument};
use std::{cell::RefCell, collections::HashMap, ops::Range};

// EN_SELCHANGE arrives synchronously inside RichEdit. Keep exact source
// ranges outside the borrowed Host, indexed by the preview control's HWND.
// Moving away and back to the same caret must not revive a hidden selection.
pub struct PreviewSelection {
    shown: Range<usize>,
    original: Range<usize>,
}

thread_local! {
    static RETURNS: RefCell<HashMap<usize,PreviewSelection>> = RefCell::new(HashMap::new());
}

impl PreviewSelection {
    pub fn remember(id: usize, shown: Range<usize>, original: Range<usize>) {
        RETURNS.with_borrow_mut(|map| map.insert(id, Self { shown, original }));
    }
    pub fn forget(id: usize) {
        RETURNS.with_borrow_mut(|map| map.remove(&id));
    }
    pub fn observe(id: usize, current: &Range<usize>) -> Option<Range<usize>> {
        RETURNS.with_borrow_mut(|map| {
            let saved = map.get(&id)?;
            if saved.shown == *current {
                Some(saved.original.clone())
            } else {
                map.remove(&id);
                None
            }
        })
    }
}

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

    #[cfg(windows)]
    pub(crate) fn raw_position(&self, pos: usize) -> usize {
        pos + self.breaks.as_ref().map_or(0, |indices| {
            indices.partition_point(|&(_, control)| control <= pos as u32)
        })
    }

    pub(crate) fn source_position(&self, source: usize) -> usize {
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

/// Store one UTF-16 position per 64 matches. A document with 16 million
/// single-character hits needs about 1 MiB instead of 256 MiB of ranges.
/// RichEdit returns signed 32-bit character offsets.
#[derive(Default)]
pub struct Matches {
    starts: Vec<u32>,
    pub count: usize,
    pub resume: usize,
}

impl Matches {
    const STRIDE: usize = 64;

    pub fn push(&mut self, hit: &Range<usize>) {
        if self.count.is_multiple_of(Self::STRIDE) {
            self.starts.push(hit.start as u32);
        }
        self.resume = hit.end;
        self.count += 1;
    }

    pub fn locate(
        &self,
        index: usize,
        mut search: impl FnMut(usize) -> Option<Range<usize>>,
    ) -> Option<Range<usize>> {
        if index >= self.count {
            return None;
        }
        let start = self.starts[index / Self::STRIDE] as usize;
        let mut hit = search(start)?;
        for _ in 0..index % Self::STRIDE {
            hit = search(hit.end)?;
        }
        Some(hit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sparse_search_replays_only_one_batch_across_mixed_utf16_positions() {
        let mut matches = Matches::default();
        let hits = (0..145)
            .map(|i| 3 * i..3 * i + 1 + i % 2)
            .collect::<Vec<_>>();
        for hit in &hits {
            matches.push(hit);
        }
        assert_eq!(matches.count, 145);
        assert_eq!(matches.resume, hits.last().unwrap().end);
        assert_eq!(matches.starts.len(), 3);
        for i in [0, 1, 62, 63, 64, 65, 127, 128, 144, 145] {
            let mut calls = 0;
            let found = matches.locate(i, |from| {
                calls += 1;
                hits.iter().find(|h| h.start >= from).cloned()
            });
            assert_eq!(found.as_ref(), hits.get(i));
            assert!(calls <= Matches::STRIDE);
        }
    }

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
    fn returning_to_same_preview_caret_does_not_reselect_a_hidden_link_target() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("link.md");
        std::fs::write(&path, "[label](target.md)").unwrap();
        let doc = ReadingDocument::open(&path).unwrap();
        let (source, _) = Offsets::encode(&doc, true);
        let (read, _) = Offsets::encode(&doc, false);
        let target = 8..17;
        let shown = read.selection(&doc, &source, target.clone());
        assert!(shown.is_empty());
        PreviewSelection::remember(1, shown.clone(), target.clone());
        assert_eq!(PreviewSelection::observe(1, &shown), Some(target));
        assert_eq!(PreviewSelection::observe(1, &(1..1)), None);
        assert_eq!(PreviewSelection::observe(1, &shown), None);
        assert!(source.selection(&doc, &read, shown).is_empty());
        PreviewSelection::forget(1);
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
