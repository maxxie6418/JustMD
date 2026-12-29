//! Editing always uses unmodified RichEdit text (one CR per paragraph).
//! Syntax runs and selections are expressed in those same UTF-16 positions.
use justmd_native::{InstantSpan, MARKER, TASK_MARKER, instant_spans};
use std::ops::Range;

pub struct Overlay {
    text: String,
    starts: Vec<u32>,
    spans: Vec<InstantSpan>,
    pub len: usize,
    pub active: Range<usize>,
    #[cfg(windows)]
    pub figures: Vec<justmd_native::Figure>,
    #[cfg(windows)]
    pub images: Vec<justmd_native::InstantImage>,
}

impl Overlay {
    #[cfg(windows)]
    pub fn raw(&self) -> &str {
        &self.text
    }
    pub fn parse(text: String, selection: Range<usize>) -> Self {
        Self::rebuild(text, selection, None)
    }

    pub fn rebuild(text: String, selection: Range<usize>, previous: Option<&Self>) -> Self {
        let mut starts = vec![0];
        let mut len = 0;
        for unit in text.encode_utf16() {
            len += 1;
            if unit == 13 {
                starts.push(len as u32);
            }
        }
        let spans = match previous {
            Some(old) => justmd_native::update_instant_spans(&old.text, &old.spans, &text),
            None => instant_spans(&text),
        };
        let mut this = Self {
            #[cfg(windows)]
            figures: justmd_native::instant_figures(&text),
            #[cfg(windows)]
            images: justmd_native::instant_images(&text),
            text,
            starts,
            spans,
            len,
            active: 0..0,
        };
        this.active = this.paragraphs(selection);
        this
    }

    pub fn paragraphs(&self, selection: Range<usize>) -> Range<usize> {
        let index = |pos: usize| self.starts.partition_point(|&p| p as usize <= pos);
        let first = index(selection.start) - 1;
        // Selecting a whole line through its CR does not activate the next.
        let last = index(selection.end.saturating_sub(1).max(selection.start));
        self.starts[first] as usize..self.starts.get(last).map_or(self.len, |&p| p as usize)
    }

    pub fn spans(&self, region: Range<usize>) -> &[InstantSpan] {
        let first = self
            .spans
            .partition_point(|span| span.start + span.length <= region.start);
        let count = self.spans[first..].partition_point(|span| span.start < region.end);
        &self.spans[first..first + count]
    }

    pub fn markers(&self, region: Range<usize>) -> impl Iterator<Item = &InstantSpan> {
        self.spans(region).iter().filter(|s| s.flags & MARKER != 0)
    }

    pub fn matches(&self, text: &str) -> bool {
        self.text == text
    }

    // Only a Markdown parser event can authorize replacing the checkbox.
    // A literal [x] in prose, YAML or code is ordinary text.
    pub fn task(&self, pos: usize) -> Option<(usize, bool)> {
        let marker = self
            .spans(self.paragraphs(pos..pos))
            .iter()
            .find(|s| s.flags & TASK_MARKER != 0 && s.length == 3)?;
        let status = marker.start + 1;
        match self.text.encode_utf16().nth(status)? {
            32 => Some((status, false)),
            88 | 120 => Some((status, true)),
            _ => None,
        }
    }

    // RichEdit shifts the existing formatting with an edit. Reapply the
    // edited paragraph and any affected syntax (e.g. an unclosed fence).
    // Compare both text and styles, since identical content may change role.
    pub fn changed(&self, old: &Self) -> Range<usize> {
        let mut start = self.active.start.min(old.active.start);
        let mut tail = (self.len - self.active.end).min(old.len - old.active.end);
        let prefix: usize = self
            .text
            .chars()
            .zip(old.text.chars())
            .take_while(|(a, b)| a == b)
            .map(|(c, _)| c.len_utf16())
            .sum();
        let suffix: usize = self
            .text
            .chars()
            .rev()
            .zip(old.text.chars().rev())
            .take_while(|(a, b)| a == b)
            .map(|(c, _)| c.len_utf16())
            .sum();
        start = start.min(prefix);
        tail = tail.min(suffix);
        let common = self
            .spans
            .iter()
            .zip(&old.spans)
            .take_while(|(a, b)| a.start == b.start && a.length == b.length && a.flags == b.flags)
            .count();
        let trailing = self
            .spans
            .iter()
            .rev()
            .zip(old.spans.iter().rev())
            .take_while(|(a, b)| {
                self.len - a.start == old.len - b.start
                    && a.length == b.length
                    && a.flags == b.flags
            })
            .count();
        for doc in [self, old] {
            if let Some(s) = doc.spans.get(common) {
                start = start.min(s.start);
            }
            if let Some(s) = doc.spans.iter().rev().nth(trailing) {
                tail = tail.min(doc.len - (s.start + s.length));
            }
        }
        self.paragraphs(start..self.len - tail)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selected_paragraphs_are_utf16_and_include_wrapped_lines() {
        let text = "# 🧭\r**正文**\r结尾\r";
        let model = Overlay::parse(text.into(), 3..3);
        assert_eq!(model.len, 15);
        assert_eq!(model.active, 0..5);
        assert_eq!(model.paragraphs(5..12), 5..12);
        assert_eq!(model.paragraphs(4..6), 0..12);
        assert_eq!(model.paragraphs(12..12), 12..15);
        assert_eq!(model.paragraphs(15..15), 15..15);
        assert_eq!(model.markers(5..12).count(), 2);
        assert_eq!(model.markers(12..15).count(), 0);
        let empty = Overlay::parse(String::new(), 0..0);
        assert_eq!(empty.active, 0..0);
    }

    #[test]
    fn toggles_only_recognized_tasks_at_exact_control_positions() {
        let raw = "🧭\r\r- [ ] first\r- [X] second\r\r[x] text\r\r~~~\r- [ ] literal\r~~~";
        let model = Overlay::parse(raw.into(), 0..0);
        assert!(model.matches(raw));
        assert!(!model.matches("edited"));
        assert_eq!(model.task(7), Some((7, false)));
        assert_eq!(model.task(23), Some((19, true)));
        assert_eq!(model.task(34), None);
        assert_eq!(model.task(49), None);
    }

    #[test]
    fn local_repaint_respects_unchanged_runs_and_reparsed_blocks() {
        let before = Overlay::parse("# 标题\r正文\r**下一段**".into(), 6..6);
        let after = Overlay::parse("# 标题\r正文🧭\r**下一段**".into(), 9..9);
        assert_eq!(after.changed(&before), 5..10);
        let fence = Overlay::parse("# 标题\r~~~\r**下一段**".into(), 8..8);
        assert_eq!(fence.changed(&after).end, fence.len);
        assert_eq!(after.changed(&fence).end, after.len);
        assert_eq!(before.text, "# 标题\r正文\r**下一段**");
    }
}
