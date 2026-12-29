//! A click below the document moves the system caret only. Resolve the
//! virtual rows and the next text insertion in one native undo transaction.
use super::*;
use justmd_native::commands::Edit;
use windows::Win32::UI::Controls::{EM_GETRECT, RichEdit::EM_GETZOOM};

#[derive(Clone, Copy)]
pub(super) struct Continuation {
    editor: HWND,
    end: usize,
    lines: usize,
    high: Option<u16>,
}

fn blank(view: &text::View, point: POINT) -> Option<Continuation> {
    if !view.editable || view.composing() {
        return None;
    }
    let selection = view.selection();
    if !selection.is_empty() {
        return None;
    }
    let editor = view.handle();
    unsafe {
        let mut column = RECT::default();
        SendMessageW(
            editor,
            EM_GETRECT,
            None,
            Some(LPARAM((&raw mut column) as isize)),
        );
        if !(column.left..column.right).contains(&point.x)
            || !(column.top..column.bottom).contains(&point.y)
        {
            return None;
        }
        let mut last = POINT::default();
        SendMessageW(
            editor,
            WM_USER + 38,
            Some(WPARAM((&raw mut last) as usize)),
            Some(LPARAM(selection.end as isize)),
        );
        let mut numerator = 0i32;
        let mut denominator = 0i32;
        SendMessageW(
            editor,
            EM_GETZOOM,
            Some(WPARAM((&raw mut numerator) as usize)),
            Some(LPARAM((&raw mut denominator) as isize)),
        );
        let mut height = 21 * GetDpiForWindow(editor).max(96) as i32 / 96;
        if denominator > 0 && numerator > 0 {
            height = (height * numerator / denominator).max(1);
        }
        let lines = (point.y - last.y).max(0) / height;
        if lines == 0 || view.len() != Some(selection.end) {
            return None;
        }
        let _ = SetCaretPos(column.left, last.y + lines * height);
        Some(Continuation {
            editor,
            end: selection.end,
            lines: lines as usize,
            high: None,
        })
    }
}

impl Host {
    pub(super) fn editor_message(&mut self, msg: &MSG) -> Result<bool> {
        if super::format::emoji::message(self, msg)? || super::format::slash::message(self, msg)? {
            return Ok(true);
        }
        if msg.message == WM_KEYDOWN
            && self.table_editor.is_none()
            && self
                .view
                .as_ref()
                .is_some_and(|v| v.editable && v.handle() == msg.hwnd && !v.composing())
        {
            let down = |k: VIRTUAL_KEY| unsafe { GetKeyState(k.0 as i32) < 0 };
            let key = VIRTUAL_KEY(msg.wParam.0 as u16);
            if !down(VK_MENU)
                && (down(VK_CONTROL) && key == VK_V || down(VK_SHIFT) && key == VK_INSERT)
                && self.paste_image(false)?
            {
                self.gap = None;
                return Ok(true);
            }
        }
        Ok(self.table_message(msg)?
            || self.navigation_message(msg)?
            || self.continue_writing(msg)?
            || self.format_message(msg)?)
    }
    pub(super) fn blank_click(&mut self, msg: &MSG) {
        self.gap = self
            .view
            .as_ref()
            .filter(|v| v.handle() == msg.hwnd)
            .and_then(|view| {
                blank(
                    view,
                    POINT {
                        x: msg.lParam.0 as i16 as i32,
                        y: (msg.lParam.0 >> 16) as i16 as i32,
                    },
                )
            });
    }
    pub(super) fn continue_writing(&mut self, msg: &MSG) -> Result<bool> {
        let Some(mut gap) = self.gap else {
            return Ok(false);
        };
        let Some(view) = &self.view else {
            self.gap = None;
            return Ok(false);
        };
        let key = VIRTUAL_KEY(msg.wParam.0 as u16);
        let down = |k: VIRTUAL_KEY| unsafe { GetKeyState(k.0 as i32) < 0 };
        let ctrl = down(VK_CONTROL);
        let shift = down(VK_SHIFT);
        let paste = msg.message == WM_KEYDOWN
            && !down(VK_MENU)
            && (ctrl && key == VK_V || !ctrl && shift && key == VK_INSERT);
        if gap.editor != view.handle()
            || view.composing()
            || matches!(
                msg.message,
                WM_LBUTTONDOWN
                    | WM_RBUTTONDOWN
                    | WM_MOUSEWHEEL
                    | WM_KILLFOCUS
                    | WM_IME_STARTCOMPOSITION
            )
            || msg.message == COMMAND
                && !matches!(msg.wParam.0 as u16, CARET | REFLOW | STATS | dock::CHECK)
            || msg.message == WM_KEYDOWN
                && !paste
                && matches!(
                    key,
                    VK_HOME
                        | VK_END
                        | VK_UP
                        | VK_DOWN
                        | VK_LEFT
                        | VK_RIGHT
                        | VK_PRIOR
                        | VK_NEXT
                        | VK_ESCAPE
                        | VK_BACK
                        | VK_DELETE
                )
        {
            self.gap = None;
            return Ok(false);
        }
        if msg.hwnd != gap.editor {
            return Ok(false);
        }
        if !paste
            && msg.message != WM_CHAR
            && !(msg.message == WM_KEYDOWN && !ctrl && key == VK_RETURN)
        {
            return Ok(false);
        }
        self.gap = None;
        if view.selection() != (gap.end..gap.end) || view.len() != Some(gap.end) {
            return Ok(false);
        }
        let text = if paste {
            tables::clipboard(gap.editor)?
                .replace("\r\n", "\r")
                .replace('\n', "\r")
        } else if msg.message == WM_KEYDOWN {
            "\r".into()
        } else {
            let unit = msg.wParam.0 as u16;
            if unit < 32 {
                return Ok(false);
            }
            if (0xd800..=0xdbff).contains(&unit) {
                gap.high = Some(unit);
                self.gap = Some(gap);
                return Ok(true);
            }
            if let Some(high) = gap.high {
                String::from_utf16(&[high, unit])
                    .map_err(|_| Error::new(E_FAIL, "输入字符不完整。"))?
            } else {
                String::from_utf16(&[unit]).map_err(|_| Error::new(E_FAIL, "输入字符不完整。"))?
            }
        };
        if !text.is_empty() {
            let text = format!("{}{text}", "\r".repeat(gap.lines));
            let end = gap.end + text.encode_utf16().count();
            view.apply_edit(Edit {
                range: gap.end..gap.end,
                text,
                selection: end..end,
            })?;
        }
        Ok(true)
    }
}

#[cfg(test)]
pub(super) fn check(host: &mut Host) -> Result<()> {
    let view = host.view.as_ref().unwrap();
    let source = view.content()?;
    let editor = view.handle();
    let end = source.encode_utf16().count();
    view.set_selection(end..end);
    let mut bounds = RECT::default();
    unsafe {
        SendMessageW(
            editor,
            EM_GETRECT,
            None,
            Some(LPARAM((&raw mut bounds) as isize)),
        );
    }
    let gap = blank(
        view,
        POINT {
            x: bounds.left + 6,
            y: bounds.bottom - 2,
        },
    )
    .unwrap();
    assert_eq!(view.content()?, source);
    host.gap = Some(gap);
    for unit in "🧭".encode_utf16() {
        assert!(host.continue_writing(&MSG {
            hwnd: editor,
            message: WM_CHAR,
            wParam: WPARAM(unit as usize),
            ..Default::default()
        })?);
    }
    let view = host.view.as_ref().unwrap();
    assert_eq!(
        view.content()?,
        format!("{source}{}🧭", "\r".repeat(gap.lines))
    );
    view.undo(false);
    assert_eq!(view.content()?, source);
    Ok(())
}
