//! UI-thread state for one native document window. File reads run elsewhere.
//! The previous document remains available until a newer read succeeds.
use crate::ReadingDocument;
use std::{
    collections::VecDeque,
    hash::{DefaultHasher, Hash, Hasher},
    path::PathBuf,
};

#[derive(Default)]
pub struct Reader {
    serial: u64,
    pending: Option<u64>,
    active: Option<ReadingDocument>,
    positions: VecDeque<Position>,
}

struct Position {
    path: PathBuf,
    fingerprint: u64,
    offset: usize,
}

// Only used for in-memory position reuse. A changed rendering starts at the top.
fn fingerprint(display: &str) -> u64 {
    let mut hash = DefaultHasher::new();
    display.hash(&mut hash);
    hash.finish()
}

impl Reader {
    pub fn begin_open(&mut self) -> u64 {
        self.serial = self.serial.wrapping_add(1);
        self.pending = Some(self.serial);
        self.serial
    }

    pub fn is_pending(&self, ticket: u64) -> bool {
        self.pending == Some(ticket)
    }

    /// A stale error must not dismiss another load or overwrite its content.
    pub fn fail(&mut self, ticket: u64) -> bool {
        if !self.is_pending(ticket) {
            return false;
        }
        self.pending = None;
        true
    }

    pub fn accept(&mut self, ticket: u64, doc: ReadingDocument) -> bool {
        if !self.is_pending(ticket) {
            return false;
        }
        self.pending = None;
        self.active = Some(doc);
        true
    }

    pub fn current(&self) -> Option<&ReadingDocument> {
        self.active.as_ref()
    }

    /// Swap only the bounded projection. Navigation indices, the open ticket
    /// and the active file identity must survive a window change.
    pub fn move_window(&mut self, mut next: ReadingDocument) -> bool {
        let Some(old) = &mut self.active else {
            return false;
        };
        if !old
            .page()
            .zip(next.page())
            .is_some_and(|(a, b)| a.same_book(b))
        {
            return false;
        }
        next.headings = std::mem::take(&mut old.headings);
        self.active = Some(next);
        true
    }
    pub fn set_obsidian(&mut self, enabled: bool) {
        if let Some(doc) = self.active.as_mut() {
            doc.set_obsidian(enabled);
        }
    }

    /// Remember a UTF-16 viewport anchor without retaining inactive sessions.
    pub fn remember(&mut self, offset: usize) {
        let Some(doc) = &self.active else { return };
        if doc.source_offset(offset).is_none() {
            return;
        }
        self.positions.retain(|p| p.path != doc.path());
        self.positions.push_front(Position {
            path: doc.path().to_owned(),
            fingerprint: fingerprint(&doc.display),
            offset,
        });
        self.positions.truncate(32);
    }

    pub fn resume(&self) -> usize {
        let Some(doc) = self.current() else { return 0 };
        self.positions
            .iter()
            .find(|p| p.path == doc.path() && p.fingerprint == fingerprint(&doc.display))
            .map_or(0, |p| p.offset)
    }

    pub fn close(&mut self) {
        self.pending = None;
        self.active = None;
        self.positions.clear();
    }
}

impl ReadingDocument {
    /// Both sides of a text-view selection are in UTF-16. The end is biased
    /// toward the preceding span to avoid selecting hidden closing markup.
    pub fn to_source(&self, display: usize, end: bool) -> Option<usize> {
        // A document containing only hidden reference definitions has no
        // visual caret to follow. Open its source at the beginning.
        if self.display.is_empty() && display == 0 {
            return Some(0);
        }
        let byte = if end {
            self.source_end_offset(display)?
        } else {
            self.source_offset(display)?
        };
        self.session.byte_to_utf16(byte)
    }

    pub fn to_display(&self, source: usize) -> Option<usize> {
        self.display_offset(self.session.utf16_to_byte(source)?)
    }

    /// A selected source range ending at (or within) a replaced element
    /// includes that element, but never a synthesized paragraph break.
    pub fn to_display_end(&self, source: usize) -> Option<usize> {
        let byte = self.session.utf16_to_byte(source)?;
        if let Some(span) = self.source_span(byte, true)
            && byte > span.source.start
            && (span.source.end == byte || !span.aligned)
        {
            return Some(span.start + span.len);
        }
        self.display_offset(byte)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn out_of_order_failure_and_close_never_replace_a_live_view() {
        let tmp = tempfile::tempdir().unwrap();
        let a = tmp.path().join("a.md");
        let b = tmp.path().join("b.md");
        fs::write(&a, "alpha").unwrap();
        fs::write(&b, "beta").unwrap();
        let mut reader = Reader::default();
        let stale = reader.begin_open();
        let current = reader.begin_open();
        assert!(!reader.fail(stale));
        assert!(reader.accept(current, ReadingDocument::open(&a).unwrap()));
        assert!(!reader.accept(stale, ReadingDocument::open(&b).unwrap()));
        assert!(!reader.accept(current, ReadingDocument::open(&b).unwrap()));
        let bad = reader.begin_open();
        assert!(reader.fail(bad));
        assert_eq!(reader.current().unwrap().path(), a);
        let cancelled = reader.begin_open();
        reader.close();
        assert!(!reader.accept(cancelled, ReadingDocument::open(&b).unwrap()));
        assert!(reader.current().is_none());
    }

    #[test]
    fn positions_are_local_to_a_window_and_a_rendering() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("one.md");
        let other = tmp.path().join("two.md");
        fs::write(&path, "# 🧭\r\n\r\n**正文**\r\n").unwrap();
        fs::write(&other, "other").unwrap();
        let mut reader = Reader::default();
        let open = |reader: &mut Reader, path: &std::path::Path| {
            let ticket = reader.begin_open();
            assert!(reader.accept(ticket, ReadingDocument::open(path).unwrap()));
        };
        open(&mut reader, &path);
        let doc = reader.current().unwrap();
        assert_eq!(doc.to_source(3, false), Some(10));
        assert_eq!(doc.to_source(5, true), Some(12));
        assert_eq!(doc.to_display(10), Some(3));
        assert_eq!(doc.to_display(3), None);
        reader.remember(3);
        reader.remember(1); // middle of the compass emoji
        open(&mut reader, &other);
        assert_eq!(reader.resume(), 0);
        open(&mut reader, &path);
        assert_eq!(reader.resume(), 3);
        let mut second = Reader::default();
        open(&mut second, &path);
        assert_eq!(second.resume(), 0);
        fs::write(&path, "changed").unwrap();
        open(&mut reader, &path);
        assert_eq!(reader.resume(), 0);
        assert_eq!(second.current().unwrap().display, "🧭\n正文\n");
    }
}
