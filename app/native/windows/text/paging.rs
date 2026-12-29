use super::*;

impl View {
    pub(crate) fn absolute_selection(&self, doc: &ReadingDocument) -> Range<usize> {
        let range = self.selection();
        if self.source() {
            let byte = |pos| {
                doc.editor_byte(self.offsets.raw_position(pos))
                    .unwrap_or_default()
            };
            let start = byte(range.start);
            return start..byte(range.end).max(start);
        }
        if let Some((visible, all)) = &*self.carried.borrow()
            && *visible == range
        {
            return all.clone();
        }
        let start = doc.full_byte(range.start, false).unwrap_or_default();
        let end = if range.is_empty() {
            start
        } else {
            doc.full_byte(range.end, true).unwrap_or(start).max(start)
        };
        start..end
    }
    pub(crate) fn extended_range(&self) -> Option<Range<usize>> {
        let current = self.selection();
        let borrowed = self.carried.borrow();
        let (visible, all) = borrowed.as_ref()?;
        (*visible == current).then(|| all.clone())
    }
    pub(crate) fn carried_text(&self) -> Option<String> {
        let page = self.page.as_ref()?;
        let all = self.extended_range().filter(|r| !r.is_empty())?;
        page.rendered_selection(all, self.obsidian).ok()
    }
    pub(crate) fn restore_source_bytes(
        &self,
        doc: &ReadingDocument,
        top: usize,
        range: Range<usize>,
    ) {
        let raw = doc.source();
        let convert = |n: usize| {
            self.offsets.source_position(
                raw[..raw.floor_char_boundary(n.min(raw.len()))]
                    .encode_utf16()
                    .count(),
            )
        };
        self.restore(convert(top), convert(range.start)..convert(range.end));
    }
    pub(crate) fn anchor_y(&self) -> i32 {
        self.y(self.first_char())
    }
    fn y(&self, index: usize) -> i32 {
        let mut pt = POINT::default();
        send(
            self.edit,
            WM_USER + 38,
            (&raw mut pt) as usize,
            index as isize,
        );
        pt.y
    }
    pub(crate) fn restore_anchor(
        &self,
        doc: &ReadingDocument,
        byte: usize,
        y: Option<i32>,
        range: Range<usize>,
    ) {
        let top = doc.local_display(byte).unwrap_or(0);
        let start = doc.local_display(range.start).unwrap_or(0);
        let end = doc.local_display(range.end).unwrap_or(start).max(start);
        self.restore(top, start..end);
        if let Some(page) = doc.page()
            && (range.start < page.range().start || range.end > page.range().end)
        {
            self.carried.replace(Some((self.selection(), range)));
        } else {
            self.carried.replace(None);
        }
        // RichEdit allows the final line to sit alone at the top. Limit
        // explicit seeks at EOF so the viewport still has useful context.
        let delta = if let Some(y) = y {
            self.y(top) - y
        } else if doc.page().is_some_and(|p| p.range().end == p.text().len()) {
            let mut rect = RECT::default();
            send(self.edit, EM_GETRECT, 0, (&raw mut rect) as isize);
            (self.y(self.offsets.len()) - rect.bottom + 32).min(0)
        } else {
            0
        };
        if delta != 0 {
            let mut scroll = POINT::default();
            send(self.edit, EM_GETSCROLLPOS, 0, (&raw mut scroll) as isize);
            scroll.y = (scroll.y + delta).max(0);
            send(self.edit, EM_SETSCROLLPOS, 0, (&raw mut scroll) as isize);
        }
    }
}
