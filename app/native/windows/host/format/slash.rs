//! Listen to committed RichEdit changes rather than intercepting WM_CHAR.
//! This covers pasted and IME input and leaves the query intact on dismissal.
mod items;
mod popup;
use super::*;
use items::{Item, Query};
use popup::Popup;
use std::{cell::RefCell, rc::Rc};

thread_local! {
    static ACTIVE: RefCell<Option<Rc<Popup>>> = const { RefCell::new(None) };
    static COMPOSING: Cell<HWND> = Cell::default();
}

fn close() {
    if let Some(popup) = ACTIVE.take() {
        unsafe {
            let _ = DestroyWindow(popup.window);
        }
    }
}

fn refresh(host: &Host, view: &text::View, old: Option<&Popup>) -> Result<()> {
    let Some(query) = Query::read(view) else {
        close();
        return Ok(());
    };
    if old.is_some_and(|p| p.query == query) {
        return Ok(());
    }
    if unsafe {
        GetDlgItem(Some(host.window), dock::INPUT as i32)
            .is_ok_and(|w| IsWindowVisible(w).as_bool())
    } || view.instant()
        && old.is_none_or(|p| p.query.range.start != query.range.start)
        && !query.paragraph(&view.content()?)
    {
        close();
        return Ok(());
    }
    Popup::show(host, view, query, old)
}

fn choose(view: &text::View, popup: &Popup, index: usize) -> Result<()> {
    close();
    if let Some(item) = popup.items.get(index)
        && Query::read(view).as_ref() == Some(&popup.query)
        && let Some(edit) = popup.query.replacement(item, &view.content()?)
    {
        view.apply_edit(edit)?;
    }
    Ok(())
}

pub(in crate::host) fn message(host: &Host, msg: &MSG) -> Result<bool> {
    dispatch(host, msg, || unsafe { GetFocus() })
}

fn dispatch(host: &Host, msg: &MSG, focused: impl FnOnce() -> HWND) -> Result<bool> {
    let changed =
        msg.hwnd == host.window && msg.message == COMMAND && msg.wParam.0 as u16 == MODIFIED;
    let pending = msg.hwnd == host.window
        && msg.message == COMMAND
        && matches!(msg.wParam.0 as u16, STATS | CARET)
        && COMPOSING.get() != HWND::default();
    if !changed && !pending && ACTIVE.with_borrow(Option::is_none) {
        return Ok(false);
    }
    let focus = focused();
    let Some(view) = host.view.as_ref().filter(|v| {
        v.editable && v.handle() == focus && !host.dock.comparing && host.table_editor.is_none()
    }) else {
        close();
        COMPOSING.take();
        return Ok(false);
    };
    if changed && !view.owns(msg.lParam.0 as usize) {
        return Ok(false);
    }
    if view.composing() {
        if changed || ACTIVE.with_borrow(Option::is_some) {
            COMPOSING.set(focus);
        }
        close();
        return Ok(false);
    }
    let active = ACTIVE.with_borrow(Clone::clone);
    let active = active.filter(|p| {
        if p.edit == focus {
            true
        } else {
            close();
            false
        }
    });
    let committed = (changed || pending) && COMPOSING.take() == focus;
    if changed || committed {
        // Never consume MODIFIED. Draft protection and dirty-state updates
        // must still run even when popup creation or positioning fails.
        if let Err(error) = refresh(host, view, active.as_deref()) {
            close();
            dock::notice(
                host.window,
                dock::Level::Normal,
                "无法显示元素菜单",
                &error.to_string(),
            );
        }
        return Ok(false);
    }
    let Some(popup) = active else {
        return Ok(false);
    };
    if msg.message == WM_MOUSEWHEEL && popup.wheel(msg) {
        return Ok(true);
    }
    if msg.hwnd == popup.window {
        match msg.message {
            WM_MOUSEMOVE => {
                if let Some(i) = popup.hit(msg)
                    && popup.selected.get() != i
                {
                    popup.select(i);
                }
            }
            WM_LBUTTONDOWN => popup.pressed.set(popup.hit(msg)),
            WM_LBUTTONUP => {
                if let Some(i) = popup.pressed.take()
                    && popup.hit(msg) == Some(i)
                {
                    choose(view, &popup, i)?;
                }
            }
            _ => return Ok(false),
        }
        return Ok(true);
    }
    if matches!(
        msg.message,
        WM_LBUTTONDOWN
            | WM_RBUTTONDOWN
            | WM_MBUTTONDOWN
            | WM_NCLBUTTONDOWN
            | WM_MOUSEWHEEL
            | WM_SYSKEYDOWN
    ) || msg.message == COMMAND && !matches!(msg.wParam.0 as u16, CARET | STATS | dock::CHECK)
    {
        close();
        return Ok(false);
    }
    if msg.hwnd == focus && msg.message == WM_KEYDOWN {
        if unsafe { GetKeyState(VK_CONTROL.0 as i32) < 0 || GetKeyState(VK_MENU.0 as i32) < 0 } {
            close();
            return Ok(false);
        }
        return key(view, &popup, VIRTUAL_KEY(msg.wParam.0 as u16));
    }
    Ok(false)
}

fn key(view: &text::View, popup: &Popup, key: VIRTUAL_KEY) -> Result<bool> {
    let count = popup.items.len();
    match key {
        VK_ESCAPE => close(),
        VK_UP | VK_DOWN => {
            if count > 0 {
                let delta = if key == VK_DOWN { 1 } else { count - 1 };
                popup.select((popup.selected.get() + delta) % count);
            }
        }
        VK_RETURN if count > 0 => choose(view, popup, popup.selected.get())?,
        VK_RETURN | VK_LEFT | VK_RIGHT | VK_HOME | VK_END | VK_TAB | VK_PRIOR | VK_NEXT => {
            close();
            return Ok(false);
        }
        _ => return Ok(false),
    }
    Ok(true)
}

#[cfg(test)]
mod tests;
#[cfg(test)]
pub(super) use tests::check;
#[cfg(test)]
pub(in crate::host) use tests::sample;
