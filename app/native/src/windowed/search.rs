//! Scan exactly two blocks at a time, with the same surrounding context
//! as the reader. Each visible match belongs to just one source interval.
//! Keep the projection only for the duration of this scan step.
use super::*;

pub struct SearchFrame<'a> {
    raw: &'a str,
    projected: Option<Box<ReadingDocument>>,
    base: usize,
    owner: Range<usize>,
}

impl Page {
    pub fn search_frame(&self, at: usize, obsidian: bool) -> Result<SearchFrame<'_>, String> {
        let index = &self.book.index;
        let blocks = &index.blocks;
        let i = index.at(at);
        let end = (i + 2).min(blocks.len() - 1);
        let first = i.saturating_sub(1);
        let last = (end + 1).min(blocks.len() - 1);
        let base = blocks[first].byte;
        let raw = &self.text()[base..blocks[last].byte];
        // A plain paragraph has a byte-for-byte display mapping inside
        // each line. The find bar never accepts embedded line breaks.
        let markup = !blocks[first].lead.is_empty()
            || raw.as_bytes().iter().any(|b| {
                matches!(
                    b,
                    b'#' | b'['
                        | b']'
                        | b'<'
                        | b'>'
                        | b'`'
                        | b'~'
                        | b'*'
                        | b'_'
                        | b'&'
                        | b'\\'
                        | b'$'
                        | b'|'
                        | b'='
                        | b'-'
                        | b'+'
                )
            });
        let projected = if markup {
            Some(Box::new(self.project(at, obsidian)?))
        } else {
            None
        };
        Ok(SearchFrame {
            raw,
            projected,
            base,
            owner: blocks[i].byte..blocks[end].byte,
        })
    }
}

impl SearchFrame<'_> {
    pub fn next_byte(&self) -> usize {
        self.owner.end
    }
    pub fn display(&self) -> &str {
        self.projected.as_ref().map_or(self.raw, |doc| &doc.display)
    }
    /// The regex engine reports UTF-8 offsets. Aligned spans can use
    /// these directly even for supplementary-plane characters.
    pub fn location(&self, range: Range<usize>) -> Option<Range<usize>> {
        if range.start >= range.end || self.display().get(range.clone()).is_none() {
            return None;
        }
        let Some(doc) = self.projected.as_ref() else {
            let start = self.base + range.start;
            return self
                .owner
                .contains(&start)
                .then_some(start..self.base + range.end);
        };
        let page = doc.page()?;
        let map = |at: usize, end: bool| {
            let i = doc.spans.partition_point(|s| {
                s.display_bytes.end < at || (!end && s.display_bytes.end == at)
            });
            let span = doc.spans.get(i)?;
            let local = if span.aligned {
                span.source.start + (at - span.display_bytes.start)
            } else if end {
                span.source.end
            } else {
                span.source.start
            };
            (local >= page.prefix && local <= page.prefix + page.span.len())
                .then(|| page.absolute(local))
        };
        let start = map(range.start, false)?;
        let end = map(range.end, true)?;
        (self.owner.contains(&start) && end > start).then_some(start..end)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn search_owns_each_visible_hit_once_and_ignores_hidden_targets() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("可读.md");
        let raw = "---\ntitle: 外部路径\n---\n\n".to_owned()
            + &"望向**星空**与[海岸](外部路径.md)，🧭北方。\r\n\r\n".repeat(12345);
        std::fs::write(&path, &raw).unwrap();
        let doc = ReadingDocument::open_windowed(&path, false, |_| {}).unwrap();
        let page = doc.page().unwrap();
        let mut cursor = 0;
        let mut hits = vec![];
        while cursor < raw.len() {
            let f = page.search_frame(cursor, false).unwrap();
            assert!(!f.display().contains("外部路径"));
            let word = "星空与海岸，🧭北方";
            for (at, _) in f.display().match_indices(word) {
                if let Some(source) = f.location(at..at + word.len()) {
                    assert_eq!(&raw[source.clone()], "星空**与[海岸](外部路径.md)，🧭北方");
                    hits.push(source.start);
                }
            }
            assert!(f.next_byte() > cursor);
            cursor = f.next_byte();
        }
        assert_eq!(
            hits,
            raw.match_indices("星空")
                .map(|(i, _)| i)
                .collect::<Vec<_>>()
        );
    }
}
