//! A RichEdit range has its own formatting coordinates. Changing one does
//! not move the live selection, terminate a drag, or round-trip the text.
use super::*;
use crate::instant::Overlay;
use justmd_native::{BULLET_MARKER, MARKER, TASK_MARKER};
use windows::core::{BSTR, IUnknown, Interface};

// RichEdit coordinates are POINTL messages, not the legacy EDIT protocol.
const RICH_CHAR_FROM_POS: u32 = WM_USER + 39;
const RICH_POS_FROM_CHAR: u32 = WM_USER + 38;

fn document(edit: HWND) -> Result<ITextDocument> {
    let mut ole: Option<IUnknown> = None;
    send(edit, EM_GETOLEINTERFACE, 0, (&raw mut ole) as isize);
    ole.ok_or_else(|| Error::new(E_FAIL, "无法连接系统编辑控件。"))?
        .cast()
}

// Suspend recording only for presentation. Never disable or empty the
// user's undo queue. Suppress synthetic EN_CHANGE during these calls.
pub(super) fn present(edit: HWND, body: impl FnOnce(&ITextDocument) -> Result<()>) -> Result<()> {
    let doc = document(edit)?;
    unsafe {
        doc.Undo(tomSuspend.0)?;
        let mask = send(edit, EM_GETEVENTMASK, 0, 0);
        send(edit, EM_SETEVENTMASK, 0, 0);
        let frozen = doc.Freeze().is_ok();
        let result = body(&doc);
        if frozen {
            let _ = doc.Unfreeze();
        }
        let resumed = doc.Undo(tomResume.0);
        send(edit, EM_SETEVENTMASK, 0, mask);
        resumed?;
        result
    }
}

// Assemble detached font values before applying them. The same style is
// shared across disjoint runs without using EM_SETSEL and losing direction.
fn font(
    template: &ITextFont,
    flags: u32,
    palette: Palette,
    typography: Typography,
    hidden: bool,
) -> Result<ITextFont> {
    let style = style(flags, palette, typography);
    let effects = style.Base.dwEffects;
    let code = flags & CODE != 0;
    let color = if flags & MARKER != 0 {
        bgr(palette.secondary)
    } else if flags & (BULLET_MARKER | TASK_MARKER) != 0 {
        bgr(palette.accent)
    } else {
        style.Base.crTextColor
    };
    unsafe {
        let value = template.GetDuplicate()?;
        value.SetName(&BSTR::from(if code {
            typography.code
        } else {
            typography.latin
        }))?;
        value.SetSize(style.Base.yHeight as f32 / 20.)?;
        value.SetBold(-i32::from(effects.contains(CFE_BOLD)))?;
        value.SetItalic(-i32::from(effects.contains(CFE_ITALIC)))?;
        value.SetStrikeThrough(-i32::from(effects.contains(CFE_STRIKEOUT)))?;
        value.SetForeColor(color.0 as i32)?;
        value.SetBackColor(if style.Base.dwMask.contains(CFM_BACKCOLOR) {
            style.crBackColor.0 as i32
        } else {
            tomAutoColor.0
        })?;
        value.SetHidden(-i32::from(hidden))?;
        Ok(value)
    }
}

fn layout_paragraphs(range: &ITextRange, typography: Typography) -> Result<()> {
    // Preserve the source editor's single-spaced layout until a reader
    // explicitly changes line or paragraph spacing.
    unsafe {
        let para = range.GetPara()?;
        if typography.spacing == 24 {
            para.SetLineSpacing(tomLineSpaceSingle.0, 0.)?;
        } else {
            para.SetLineSpacing(tomLineSpaceMultiple.0, typography.spacing as f32 / 20.)?;
        }
        para.SetSpaceAfter(if typography.gap == 80 {
            0.
        } else {
            typography.gap as f32 / 20.
        })
    }
}

fn paint(
    edit: HWND,
    palette: Palette,
    typography: Typography,
    model: &Overlay,
    mut region: Range<usize>,
) -> Result<()> {
    let tokens = syntax::instant(model, &mut region, palette);
    present(edit, |doc| unsafe {
        let range = doc.Range(region.start as i32, region.end as i32)?;
        let template = range.GetFont()?.GetDuplicate()?;
        let cjk = if typography.custom_fonts {
            Some(range.GetText()?)
        } else {
            None
        };
        range.SetFont(&font(&template, 0, palette, typography, false)?)?;
        if typography.spacing != 24 || typography.gap != 80 || region == (0..model.len) {
            layout_paragraphs(&range, typography)?;
        }
        let mut fonts = std::collections::HashMap::new();
        for span in model.spans(region.clone()) {
            let hidden = span.flags & MARKER != 0 && !model.active.contains(&span.start);
            let key = (span.flags, hidden);
            if let std::collections::hash_map::Entry::Vacant(entry) = fonts.entry(key) {
                entry.insert(font(&template, span.flags, palette, typography, hidden)?);
            }
            range.SetRange(span.start as i32, (span.start + span.length) as i32)?;
            range.SetFont(&fonts[&key])?;
        }
        if let Some(units) = cjk
            && units.len() == region.len()
        {
            let name = BSTR::from(typography.cjk);
            for part in cjk_ranges(&units, region.start) {
                range.SetRange(part.start as i32, part.end as i32)?;
                range.GetFont()?.SetName(&name)?;
            }
        }
        for (token, color) in tokens {
            range.SetRange(token.start as i32, token.end as i32)?;
            range.GetFont()?.SetForeColor(bgr(color).0 as i32)?;
        }
        Ok(())
    })
}

fn plain(edit: HWND, palette: Palette, typography: Typography) -> Result<()> {
    present(edit, |doc| {
        let mut base = style(CODE, palette, typography);
        base.Base.crTextColor = bgr(palette.foreground);
        let range = unsafe { doc.Range(0, text_length(edit) as i32)? };
        layout_paragraphs(&range, Preferences::default().typography())?;
        base.Base.dwMask |= CFM_HIDDEN | CFM_UNDERLINE;
        base.Base.dwEffects |= CFE_AUTOBACKCOLOR;
        format(edit, SCF_ALL, &base)
    })
}

impl View {
    pub fn instant(&self) -> bool {
        self.overlay.is_some()
    }

    pub fn set_instant(&mut self, on: bool) -> Result<()> {
        if self.composing() || on && !self.editable {
            return Err(Error::new(
                E_FAIL,
                "当前文本无法进入即时编辑，请先完成输入或检查特殊字符。",
            ));
        }
        let edit = self.edit;
        let top = self.first_char();
        let mask = send(edit, EM_GETEVENTMASK, 0, 0) as u32;
        if on {
            let model = Overlay::parse(self.content()?, self.selection());
            if let Err(error) = paint(edit, self.palette, self.typography, &model, 0..model.len) {
                // A host without TOM must not leave a partially hidden source.
                let _ = plain(edit, self.palette, self.typography);
                self.overlay = None;
                return Err(error);
            }
            self.overlay = Some(model);
            self.styled_once = true;
            send(edit, EM_SETEVENTMASK, 0, (mask | ENM_SELCHANGE) as isize);
        } else if self.instant() {
            plain(edit, self.palette, self.typography)?;
            self.overlay = None;
            send(edit, EM_SETEVENTMASK, 0, (mask | ENM_SELCHANGE) as isize);
        }
        self.overlay_stale = false;
        let line = send(edit, EM_EXLINEFROMCHAR, 0, top as isize);
        let first = send(edit, EM_GETFIRSTVISIBLELINE, 0, 0);
        send(edit, EM_LINESCROLL, 0, line - first);
        Ok(())
    }

    pub fn refresh_overlay(&mut self, text: String) -> Result<()> {
        if let Some(previous) = &self.overlay {
            let next = Overlay::rebuild(text, self.selection(), Some(previous));
            let region = next.changed(previous);
            paint(self.edit, self.palette, self.typography, &next, region)?;
            self.overlay = Some(next);
        } else if self.overlay_stale {
            // Undo can reinsert a formerly styled range in raw source mode.
            plain(self.edit, self.palette, self.typography)?;
        }
        self.overlay_stale = false;
        Ok(())
    }

    pub fn reveal(&mut self) -> Result<()> {
        if self.composing() || self.overlay_stale {
            return Ok(());
        }
        let selection = self.selection();
        let Some(model) = &mut self.overlay else {
            return Ok(());
        };
        let next = model.paragraphs(selection);
        if next == model.active {
            return Ok(());
        }
        present(self.edit, |doc| unsafe {
            for (region, other, hidden) in [
                (&model.active, &next, tomTrue),
                (&next, &model.active, tomFalse),
            ] {
                for span in model.markers(region.clone()) {
                    if !other.contains(&span.start) {
                        doc.Range(span.start as i32, (span.start + span.length) as i32)?
                            .GetFont()?
                            .SetHidden(hidden.0)?;
                    }
                }
            }
            Ok(())
        })?;
        model.active = next;
        Ok(())
    }

    pub fn task_hit(&self, msg: &MSG) -> Option<usize> {
        let model = self.overlay.as_ref()?;
        if self.overlay_stale || self.composing() || msg.hwnd != self.edit {
            return None;
        }
        let point = POINT {
            x: msg.lParam.0 as i16 as i32,
            y: (msg.lParam.0 >> 16) as i16 as i32,
        };
        let pos = send(
            self.edit,
            RICH_CHAR_FROM_POS,
            0,
            (&raw const point) as isize,
        );
        let offset = pos.try_into().ok()?;
        let (center, _) = model.task(offset)?;
        if !(center - 1..=center + 2).contains(&offset) {
            return None;
        }
        // EM_CHARFROMPOS rounds to the nearest caret, including in the
        // margin. Require a real hit inside the painted task marker.
        let at = |cp: usize| {
            let mut p = POINT::default();
            send(
                self.edit,
                RICH_POS_FROM_CHAR,
                (&raw mut p) as usize,
                cp as isize,
            );
            p
        };
        let left = at(center - 1);
        let right = at(center + 2);
        (left.y == right.y && (left.x..right.x).contains(&point.x) && point.y >= left.y)
            .then_some(center)
    }

    pub fn toggle_task(&self, click: Option<usize>) -> Result<bool> {
        let Some(model) = self.overlay.as_ref() else {
            return Ok(false);
        };
        let selection = self.selection();
        if self.composing() || !selection.is_empty() {
            return Ok(false);
        }
        let text = self.content()?;
        let pos = click.unwrap_or(selection.start);
        let target = if model.matches(&text) {
            model.task(pos)
        } else {
            Overlay::parse(text, selection.clone()).task(pos)
        };
        let Some((center, checked)) = target else {
            return Ok(false);
        };
        if click.is_some_and(|at| at != center) {
            return Ok(false);
        }
        self.boundary();
        self.set_selection(center..center + 1);
        let replacement = if checked {
            windows::core::w!(" ")
        } else {
            windows::core::w!("x")
        };
        send(self.edit, EM_REPLACESEL, 1, replacement.as_ptr() as isize);
        self.set_selection(selection);
        self.boundary();
        Ok(true)
    }

    pub(super) fn theme(&mut self, palette: Palette, typography: Typography) -> Result<()> {
        if let Some(model) = &self.overlay {
            paint(self.edit, palette, typography, model, 0..model.len)?;
        } else if self.editable {
            plain(self.edit, palette, typography)?;
        }
        self.palette = palette;
        self.typography = typography;
        Ok(())
    }
}

#[cfg(test)]
pub(super) fn check(parent: HWND, doc: &ReadingDocument, path: &std::path::Path) -> Result<()> {
    use windows::Win32::UI::Controls::EM_CANUNDO;
    let mut editor = View::prepare(parent, doc, true, Preferences::default())?;
    let raw = editor.content()?;
    let edit = editor.edit;
    let font = |pos| unsafe { document(edit)?.Range(pos, pos + 1)?.GetFont() };
    let hidden = |pos| unsafe { font(pos).unwrap().GetHidden().unwrap() == tomTrue.0 };
    editor.set_selection(8..10);
    editor.set_instant(true)?;
    assert_eq!(editor.selection(), 8..10);
    assert!(hidden(0) && !hidden(6));
    assert_eq!(unsafe { font(8)?.GetBold()? }, tomTrue.0);
    assert_eq!(send(edit, EM_CANUNDO, 0, 0), 0, "styling is not an edit");
    assert_eq!(editor.content()?, raw);
    editor.set_selection(2..2);
    editor.reveal()?;
    assert!(!hidden(0) && hidden(6));
    editor.select_all();
    assert_eq!(
        selected_text(edit)?,
        raw,
        "clipboard contains folded syntax"
    );
    editor.reveal()?;
    assert!(!hidden(0) && !hidden(6));
    editor.set_selection(8..10);
    editor.reveal()?;
    send(
        edit,
        EM_REPLACESEL,
        1,
        windows::core::w!("中文🦊").as_ptr() as isize,
    );
    let changed = editor.content()?;
    assert_eq!(changed, raw.replace("正文", "中文🦊"));
    editor.refresh_overlay(changed.clone())?;
    editor.set_instant(false)?;
    assert!(!hidden(0) && !hidden(6));
    editor.undo(false);
    assert_eq!(editor.content()?, raw);
    editor.set_instant(true)?;
    editor.undo(true);
    assert_eq!(editor.content()?, changed);
    send(edit, WM_IME_STARTCOMPOSITION, 0, 0);
    assert!(editor.set_instant(false).is_err());
    send(edit, WM_IME_ENDCOMPOSITION, 0, 0);
    assert!(editor.instant());

    let link = path.with_file_name("链接.md");
    std::fs::write(&link, "[label](target.md)").unwrap();
    let linked = ReadingDocument::open(&link).unwrap();
    let mut editable = View::prepare(parent, &linked, true, Preferences::default())?;
    editable.set_instant(true)?;
    editable.set_selection(8..17);
    let mut preview = View::prepare(parent, &linked, false, Preferences::default())?;
    preview.inherit(&editable, &linked);
    let caret = preview.selection();
    assert!(caret.is_empty());
    editable.inherit(&preview, &linked);
    assert_eq!(editable.selection(), 8..17);
    preview.set_selection(1..1);
    preview.set_selection(caret);
    editable.inherit(&preview, &linked);
    assert!(editable.selection().is_empty());
    send(
        editable.edit,
        EM_REPLACESEL,
        1,
        windows::core::w!("!").as_ptr() as isize,
    );
    assert!(editable.content()?.contains("target.md"));

    let path = path.with_file_name("待办.md");
    std::fs::write(&path, "- [ ] 待办\r\n\r\n普通 [x]").unwrap();
    let tab = ReadingDocument::open(&path).unwrap();
    let mut view = View::prepare(parent, &tab, true, Preferences::default())?;
    view.set_instant(true)?;
    view.set_selection(7..7);
    assert!(view.toggle_task(None)?);
    assert_eq!(view.content()?, "- [x] 待办\r\r普通 [x]");
    assert_eq!(view.selection(), 7..7);
    view.undo(false);
    assert_eq!(view.content()?, "- [ ] 待办\r\r普通 [x]");
    view.set_selection(13..13);
    assert!(!view.toggle_task(None)?);
    let code = path.with_file_name("语法高亮.md");
    std::fs::write(&code, "~~~rust\nlet x = 12;\n~~~").unwrap();
    let doc = ReadingDocument::open(&code).unwrap();
    let mut view = View::prepare(parent, &doc, true, Preferences::default())?;
    view.set_instant(true)?;
    let range = unsafe { document(view.handle())?.Range(8, 11)? };
    let kw = if view.dark { 0xcba8f5 } else { 0x804599 };
    assert_eq!(
        unsafe { range.GetFont()?.GetForeColor()? },
        bgr(kw).0 as i32
    );
    assert_eq!(
        send(view.handle(), EM_CANUNDO, 0, 0),
        0,
        "code colours cannot add an edit"
    );
    Ok(())
}
