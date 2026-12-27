//! Draw only in measured, visible tab gaps after RichEdit paints. The
//! control owns its text, hit testing, scrolling and clipboard unchanged.
use super::{Grid, send};
use crate::markdown::fits_gap;
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
};
use windows::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    UI::{
        Controls::{
            EM_GETFIRSTVISIBLELINE, EM_GETRECT, EM_LINEINDEX,
            RichEdit::{CHARRANGE, EM_EXGETSEL, EM_GETSCROLLPOS},
        },
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::*,
    },
};

// A window can be destroyed synchronously inside DefSubclassProc. Use the
// UI thread's HWND registry instead of retaining a pointer to a movable View.
thread_local! {
    static RULES: RefCell<HashMap<usize,Rc<Rules>>> = RefCell::new(HashMap::new());
}

pub(super) struct Rules {
    pub grids: Vec<Grid>,
    pub width: Cell<u32>,
    ink: COLORREF,
    last_paint: Cell<Option<(i32, i32)>>,
}

impl Rules {
    pub fn attach(edit: HWND, grids: Vec<Grid>, ink: COLORREF) -> Rc<Self> {
        let rules = Rc::new(Self {
            grids,
            width: Cell::new(0),
            ink,
            last_paint: Cell::new(None),
        });
        if !rules.grids.is_empty()
            && unsafe { SetWindowSubclass(edit, Some(procedure), 1, 0) }.as_bool()
        {
            RULES.with_borrow_mut(|items| items.insert(edit.0 as usize, rules.clone()));
        }
        rules
    }

    fn paint(&self, edit: HWND, origin: (i32, i32)) {
        let twips = self.width.get();
        if twips == 0 {
            return;
        }
        let mut rect = RECT::default();
        send(edit, EM_GETRECT, 0, (&raw mut rect) as isize);
        let width = rect.right - rect.left;
        if width <= 0 || rect.top >= rect.bottom {
            return;
        }
        let line = send(edit, EM_GETFIRSTVISIBLELINE, 0, 0);
        let first = send(edit, EM_LINEINDEX, line as usize, 0).max(0) as usize;
        let start = self.grids.partition_point(|g| g.range.end <= first);
        if start == self.grids.len() {
            return;
        }
        // RichEdit's POINTL messages (richedit.h), not the packed 16-bit
        // coordinates of the legacy plain EDIT control.
        let corner = POINTL {
            x: rect.right - 1,
            y: rect.bottom - 1,
        };
        let last = send(edit, WM_USER + 39, 0, (&raw const corner) as isize);
        // Some engines return -1 below the last paragraph of a short file.
        let visible = first..if last < first as isize {
            usize::MAX
        } else {
            last as usize + 1
        };
        let mut selection = CHARRANGE::default();
        send(edit, EM_EXGETSEL, 0, (&raw mut selection) as isize);
        let position = |index: usize| {
            let mut p = POINTL { x: -1, y: -1 };
            send(edit, WM_USER + 38, (&raw mut p) as usize, index as isize);
            (p.x, p.y)
        };
        let pixel = |n: u32| (i64::from(n) * i64::from(width) / i64::from(twips)) as i32;
        let mut segments = Vec::new();
        let candidates = self.grids[start..]
            .iter()
            .take_while(|g| g.range.start < visible.end)
            .flat_map(|g| g.dividers(visible.clone(), twips));
        for (offset, edge) in candidates.take(1024) {
            if (selection.cpMin..selection.cpMax).contains(&(offset as i32)) || edge >= twips {
                continue;
            }
            let x = rect.left + pixel(edge);
            let before = position(offset);
            if before.1 >= rect.bottom {
                break;
            }
            if before.0 < 0 || before.1 < 0 || !fits_gap(before, position(offset + 1), x) {
                continue;
            }
            let top = before.1.max(rect.top);
            let bottom = (before.1 + pixel(240)).min(rect.bottom);
            if top < bottom && x > rect.left {
                segments.push(RECT {
                    top,
                    bottom,
                    left: x,
                    right: x + 1,
                });
            }
        }
        if segments.is_empty() {
            return;
        }
        unsafe {
            let dc = GetDC(Some(edit));
            if dc.is_invalid() {
                return;
            }
            let brush = CreateSolidBrush(self.ink);
            if !brush.is_invalid() {
                self.last_paint.set(Some(origin));
                for segment in segments {
                    FillRect(dc, &segment, brush);
                }
                let _ = DeleteObject(brush.into());
            }
            ReleaseDC(Some(edit), dc);
        }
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
        if message != WM_PAINT {
            return DefSubclassProc(edit, message, w, l);
        }
        let Some(rules) = RULES.with_borrow(|items| items.get(&(edit.0 as usize)).cloned()) else {
            return DefSubclassProc(edit, message, w, l);
        };
        // Scrolling may move cached pixels, including clipped line segments.
        // Repaint the viewport when moving away from a decorated position,
        // including navigation by keyboard and programmatic jumps.
        let mut point = POINT::default();
        send(edit, EM_GETSCROLLPOS, 0, (&raw mut point) as isize);
        let origin = (point.x, point.y);
        if rules
            .last_paint
            .take()
            .is_some_and(|previous| previous != origin)
        {
            let _ = InvalidateRect(Some(edit), None, false);
        }
        let result = DefSubclassProc(edit, message, w, l);
        if RULES.with_borrow(|items| {
            items
                .get(&(edit.0 as usize))
                .is_some_and(|r| Rc::ptr_eq(r, &rules))
        }) {
            rules.paint(edit, origin);
        }
        result
    }
}
