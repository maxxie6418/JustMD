//! Resolve global source anchors outside the Win32 subclass callback.
//! Always prepare the replacement before dropping the active RichEdit.
use super::*;
use std::ops::Range;

impl Host {
    pub(super) fn seek_heading(&mut self, index: usize) -> Result<()> {
        if let (Some(view), Some(doc)) = (&self.view, self.reader.current())
            && let Some(h) = doc.headings.get(index)
        {
            if doc.page().is_some() {
                let at = h.source_byte;
                return self.seek_page(at..at, None);
            }
            view.jump(doc, h.offset);
        }
        Ok(())
    }
    pub(super) fn shift_page(&mut self, edit: usize, request: isize) -> Result<()> {
        let (Some(view), Some(doc)) = (&self.view, self.reader.current()) else {
            return Ok(());
        };
        let Some(page) = doc.page() else {
            return Ok(());
        };
        if !view.owns(edit) || self.dock.comparing {
            return Ok(());
        }
        if request >= 0 {
            let byte = page.at_fraction(request as f64 / 1_000_000.);
            return self.seek_page(byte..byte, None);
        }
        let top = view.top(doc);
        let Some(at) = doc.full_byte(top, false) else {
            return Ok(());
        };
        if !page.needs_shift(at) {
            return Ok(());
        }
        let range = view.absolute_selection(doc);
        self.seek_page(range, Some((at, view.anchor_y())))
    }
    pub(super) fn extend_page_selection(&mut self, edit: usize, pos: usize) -> Result<()> {
        let (Some(view), Some(doc)) = (&self.view, self.reader.current()) else {
            return Ok(());
        };
        if !view.owns(edit) || doc.page().is_none() {
            return Ok(());
        }
        let anchor = view.absolute_selection(doc).start;
        let Some(end) = doc.full_byte(pos, false) else {
            return Ok(());
        };
        let Some(top) = doc.full_byte(view.top(doc), false) else {
            return Ok(());
        };
        view.restore_anchor(
            doc,
            top,
            Some(view.anchor_y()),
            anchor.min(end)..anchor.max(end),
        );
        self.layout()
    }

    pub(super) fn seek_page(
        &mut self,
        range: Range<usize>,
        scroll: Option<(usize, i32)>,
    ) -> Result<()> {
        let (Some(old), Some(doc)) = (&self.view, self.reader.current()) else {
            return Ok(());
        };
        let Some(page) = doc.page() else {
            return Ok(());
        };
        let byte = scroll.map_or(range.start, |v| v.0);
        let y = scroll.map(|v| v.1);
        if !page.needs_shift(byte) && page.contains(range.start) && page.contains(range.end) {
            old.restore_anchor(doc, byte, y, range);
            return Ok(());
        }
        let next = page
            .project(byte, doc.obsidian())
            .map_err(|e| Error::new(E_FAIL, e))?;
        let mut view = text::View::prepare(self.window, &next, false, self.prefs)?;
        view.protection_status = old.protection_status;
        view.dirty = old.dirty;
        view.restore_anchor(&next, byte, y, range);
        let focus = unsafe { GetFocus() };
        let owned = focus == old.handle();
        if !self.reader.move_window(next) {
            return Ok(());
        }
        unsafe {
            let _ = ShowWindow(view.handle(), SW_SHOWNA);
            if owned {
                let _ = SetFocus(Some(view.handle()));
            }
        }
        self.view = Some(view);
        self.layout()
    }

    pub(super) fn preview_windowed(&mut self) -> Result<()> {
        let (Some(old), Some(doc)) = (&self.view, self.reader.current()) else {
            return Ok(());
        };
        let byte = doc.full_byte(old.top(doc), false).unwrap_or_default();
        let selected = old.absolute_selection(doc);
        let tab = &mut self.tabs[self.current];
        let next = doc
            .windowed_preview(byte, tab.draft.baseline(doc))
            .map_err(|e| Error::new(E_FAIL, e))?;
        let mut preview = text::View::prepare(self.window, &next, false, self.prefs)?;
        preview.protection_status = tab.protection.status();
        preview.restore_anchor(&next, byte, None, selected);
        old.hide_source();
        tab.editor = self.view.take();
        let ticket = self.reader.begin_open();
        self.reader.accept(ticket, next);
        preview.show(self.window, self.reader.current().unwrap());
        self.view = Some(preview);
        self.dock.reset();
        self.menus();
        self.layout()
    }

    pub(super) fn edit_windowed(&mut self, instant: bool) -> Result<()> {
        let (Some(old), Some(doc)) = (&self.view, self.reader.current()) else {
            return Ok(());
        };
        let Some(page) = doc.page() else {
            return Ok(());
        };
        if !page.can_edit() {
            dock::notice(
                self.window,
                dock::Level::Normal,
                "大文档只读",
                "超过 16 MiB，可查找、复制或另存完整副本",
            );
            return Ok(());
        }
        let byte = doc.full_byte(old.top(doc), false).unwrap_or_default();
        let selected = old.absolute_selection(doc);
        let full = page
            .materialize(doc.obsidian())
            .map_err(|e| Error::new(E_FAIL, e))?;
        let tab = &mut self.tabs[self.current];
        if tab.editor.is_none() {
            tab.editor = Some(text::View::prepare(self.window, &full, true, self.prefs)?);
        }
        let editor = tab.editor.as_mut().unwrap();
        editor.restyle_source(self.window, self.prefs)?;
        editor.set_instant(instant)?;
        editor.restore_source_bytes(&full, byte, selected);
        editor.protection_status = tab.protection.status();
        let editor = tab.editor.take().unwrap();
        let ticket = self.reader.begin_open();
        self.reader.accept(ticket, full);
        editor.show(self.window, self.reader.current().unwrap());
        self.view = Some(editor);
        self.dock.reset();
        self.menus();
        self.layout()
    }
}

#[cfg(test)]
mod tests;
