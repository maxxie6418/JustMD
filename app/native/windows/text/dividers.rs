//! The paint hook always follows native text layout. A window can be destroyed
//! synchronously while Rust has an outstanding paint or layout request.
use super::{Grid, Palette, ReadingDocument, Typography, grid, send};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
};
use windows::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    UI::{
        Controls::{RichEdit::*, WM_MOUSELEAVE},
        Input::KeyboardAndMouse::*,
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::*,
    },
};

thread_local! {
    static RULES: RefCell<HashMap<usize,Rc<Rules>>> = RefCell::new(HashMap::new());
}
pub(super) fn get(edit: HWND) -> Option<Rc<Rules>> {
    RULES.with_borrow(|items| items.get(&(edit.0 as usize)).cloned())
}
pub(super) fn refresh_all() {
    let all = RULES.with_borrow(|map| map.values().cloned().collect::<Vec<_>>());
    for rules in all {
        if let Ok(mut layout) = rules.layout.try_borrow_mut()
            && !layout.empty()
        {
            layout.reflow(rules.edit);
            unsafe {
                let _ = InvalidateRect(Some(rules.edit), None, false);
            }
        }
    }
}
pub(super) struct Rules {
    pub grids: Vec<Grid>,
    pub width: Cell<u32>,
    edit: HWND,
    pub layout: RefCell<grid::Layout>,
    last_paint: Cell<Option<(i32, i32)>>,
    pub drag: RefCell<Option<grid::Hit>>,
    scroll_drag: Cell<Option<i32>>,
}

impl Rules {
    pub fn attach(
        edit: HWND,
        grids: Vec<Grid>,
        doc: &ReadingDocument,
        source: bool,
        screen: bool,
        palette: Palette,
        typography: Typography,
    ) -> Rc<Self> {
        let rules = Rc::new(Self {
            grids,
            edit,
            width: Cell::new(0),
            layout: RefCell::new(grid::Layout::new(
                doc,
                source || !screen,
                palette,
                typography,
            )),
            last_paint: Cell::new(None),
            drag: RefCell::new(None),
            scroll_drag: Cell::new(None),
        });
        if screen
            && (source || !rules.grids.is_empty())
            && unsafe { SetWindowSubclass(edit, Some(procedure), 1, 0) }.as_bool()
        {
            RULES.with_borrow_mut(|items| items.insert(edit.0 as usize, rules.clone()));
        }
        rules
    }
    pub fn update(&self, body: Option<&str>, palette: Palette, typography: Typography) {
        if let Ok(mut layout) = self.layout.try_borrow_mut() {
            if layout.empty() && body.is_none_or(|s| !s.contains('|')) {
                return;
            }
            layout.update(body, palette, typography);
            layout.reflow(self.edit);
            unsafe {
                let _ = InvalidateRect(Some(self.edit), None, false);
            }
        }
    }
    pub fn reflow(&self) {
        if let Ok(mut layout) = self.layout.try_borrow_mut() {
            layout.reflow(self.edit);
        }
    }
    fn paint(&self, dc: HDC, origin: (i32, i32)) {
        if dc.is_invalid() {
            return;
        }
        let Ok(layout) = self.layout.try_borrow() else {
            return;
        };
        let mut selection = CHARRANGE::default();
        send(self.edit, EM_EXGETSEL, 0, (&raw mut selection) as isize);
        self.last_paint.set(Some(origin));
        layout.render(
            self.edit,
            dc,
            selection.cpMin.max(0) as usize..selection.cpMax.max(0) as usize,
        );
    }
    fn pointer(&self, msg: u32, w: WPARAM, l: LPARAM) -> bool {
        let Ok(layout) = self.layout.try_borrow() else {
            return false;
        };
        if layout.empty() || layout.stale.get() {
            return false;
        }
        let mut p = POINT {
            x: l.0 as i16 as i32,
            y: (l.0 >> 16) as i16 as i32,
        };
        let edit = self.edit;
        unsafe {
            if msg == WM_LBUTTONDOWN {
                grid::unmark(edit);
            }
            if matches!(msg, WM_MOUSEHWHEEL | WM_MOUSEWHEEL) {
                if msg == WM_MOUSEWHEEL && w.0 & 4 == 0 {
                    return false;
                }
                if !ScreenToClient(edit, &mut p).as_bool() {
                    return false;
                }
                let delta = (w.0 >> 16) as i16 as i32;
                return layout.scroll(
                    edit,
                    p,
                    if msg == WM_MOUSEWHEEL {
                        -delta / 2
                    } else {
                        delta / 2
                    },
                    false,
                );
            }
            if msg == WM_CAPTURECHANGED {
                self.drag.take();
                self.scroll_drag.set(None);
                return false;
            }
            if msg == WM_LBUTTONDOWN && layout.scroll(edit, p, 0, true) {
                self.scroll_drag.set(Some(p.y));
                SetCapture(edit);
                return true;
            }
            if let Some(y) = self.scroll_drag.get() {
                if msg == WM_LBUTTONUP {
                    self.scroll_drag.set(None);
                    let _ = ReleaseCapture();
                } else if msg == WM_MOUSEMOVE {
                    p.y = y;
                    layout.scroll(edit, p, 0, true);
                }
                return true;
            }
            if msg == WM_MOUSELEAVE {
                if layout.hover.take().is_some() {
                    let _ = InvalidateRect(Some(edit), None, false);
                }
                return false;
            }
            let hit = grid::hit(edit, p);
            if msg == WM_MOUSEMOVE {
                let old = layout.hover.replace(hit.as_ref().map(|h| (h.table, h.row)));
                if old != layout.hover.get() {
                    if old.is_none() {
                        let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT {
                            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                            dwFlags: TME_LEAVE,
                            hwndTrack: edit,
                            ..Default::default()
                        });
                    }
                    let _ = InvalidateRect(Some(edit), None, false);
                }
            }
            if msg == WM_LBUTTONDOWN
                && let Some(hit) = hit
            {
                let _ = SetFocus(Some(edit));
                let r = hit.field.clone();
                layout.mark(edit, &hit, &hit);
                self.drag.replace(Some(hit));
                SetCapture(edit);
                if layout.source {
                    super::instant::select_source(edit, r.start, r.end);
                } else {
                    send(
                        edit,
                        windows::Win32::UI::Controls::EM_SETSEL,
                        r.start,
                        r.end as isize,
                    );
                }
                let _ = InvalidateRect(Some(edit), None, false);
                return true;
            }
            let start = self.drag.borrow().clone();
            if let Some(start) = start {
                if msg == WM_LBUTTONUP {
                    self.drag.take();
                    let _ = ReleaseCapture();
                    return true;
                }
                if msg == WM_MOUSEMOVE
                    && let Some(hit) = hit
                {
                    let (a, b) = if start.field == hit.field {
                        if start.caret == hit.caret {
                            if !layout.mark(edit, &start, &hit) {
                                return true;
                            }
                            (start.field.start, start.field.end)
                        } else {
                            grid::unmark(edit);
                            (start.caret, hit.caret)
                        }
                    } else if start.row > 0 && hit.row > 0 {
                        if !layout.mark(edit, &start, &hit) {
                            return true;
                        }
                        (start.field.start, start.field.end)
                    } else {
                        return true;
                    };
                    if layout.source {
                        super::instant::select_source(edit, a, b);
                    } else {
                        send(edit, windows::Win32::UI::Controls::EM_SETSEL, a, b as isize);
                    }
                    let _ = InvalidateRect(Some(edit), None, false);
                    return true;
                }
            }
        }
        false
    }
}

unsafe extern "system" fn procedure(
    edit: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    unsafe {
        if message == WM_NCDESTROY {
            RULES.with_borrow_mut(|items| items.remove(&(edit.0 as usize)));
            let _ = RemoveWindowSubclass(edit, Some(procedure), id);
        }
        if !matches!(
            message,
            WM_PAINT
                | WM_KEYDOWN
                | WM_PRINT
                | WM_PRINTCLIENT
                | WM_MOUSEWHEEL
                | WM_MOUSEHWHEEL
                | WM_LBUTTONDOWN
                | WM_LBUTTONUP
                | WM_MOUSEMOVE
                | WM_MOUSELEAVE
                | WM_CAPTURECHANGED
        ) {
            return DefSubclassProc(edit, message, w, l);
        }
        let Some(rules) = get(edit) else {
            return DefSubclassProc(edit, message, w, l);
        };
        if rules.layout.try_borrow().is_ok_and(|layout| layout.empty()) {
            return DefSubclassProc(edit, message, w, l);
        }
        if message == WM_KEYDOWN
            && !matches!(VIRTUAL_KEY(w.0 as u16), VK_SHIFT | VK_CONTROL | VK_MENU)
        {
            grid::unmark(edit);
        }
        if matches!(
            message,
            WM_MOUSEWHEEL
                | WM_MOUSEHWHEEL
                | WM_LBUTTONDOWN
                | WM_LBUTTONUP
                | WM_MOUSEMOVE
                | WM_MOUSELEAVE
                | WM_CAPTURECHANGED
        ) && rules.pointer(message, w, l)
        {
            return LRESULT(0);
        }
        if !matches!(message, WM_PAINT | WM_PRINT | WM_PRINTCLIENT) {
            return DefSubclassProc(edit, message, w, l);
        }
        let mut point = POINT::default();
        send(edit, EM_GETSCROLLPOS, 0, (&raw mut point) as isize);
        let origin = (point.x, point.y);
        if message == WM_PAINT && rules.last_paint.take().is_some_and(|last| last != origin) {
            let _ = InvalidateRect(Some(edit), None, false);
        }
        let result = DefSubclassProc(edit, message, w, l);
        if get(edit).is_some_and(|r| Rc::ptr_eq(&r, &rules)) {
            if message == WM_PAINT {
                let dc = GetDC(Some(edit));
                rules.paint(dc, origin);
                ReleaseDC(Some(edit), dc);
            } else {
                rules.paint(HDC(w.0 as _), origin);
            }
        }
        result
    }
}
