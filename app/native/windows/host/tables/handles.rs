//! Table affordances are painted over the active native source. No controls,
//! layout insets or work on idle timers. Only a completed drag edits Markdown.
use super::*;
use justmd_core::disk::content_revision;
use std::cell::RefCell;
use windows::Win32::{
    Graphics::Gdi::*,
    UI::Controls::{WM_MOUSEHOVER, WM_MOUSELEAVE},
};

const SUBCLASS: usize = 0x5462;
#[derive(Clone, Copy, PartialEq, Debug)]
enum Handle {
    Row,
    Column,
    Width,
    AddRow,
    AddColumn,
}

#[derive(Clone, Copy)]
struct Drag {
    handle: Handle,
    origin: POINT,
    point: POINT,
}

struct Overlay {
    control: HWND,
    target: grid::Cell,
    revision: u64,
    rectangles: Vec<(Handle, RECT)>,
    area: RECT,
    width: i32,
    dpi: i32,
    ink: COLORREF,
    accent: COLORREF,
    drag: Option<Drag>,
}

thread_local! {
    // One foreground editor per UI thread. This state holds no pointer into
    // the editor or Host, and is removed synchronously on WM_NCDESTROY.
    static CURRENT: RefCell<Option<Overlay>>=const {RefCell::new(None)};
    static ENABLED: Cell<Option<bool>>=const {Cell::new(None)};
}

pub(super) fn configure(on: bool) {
    ENABLED.set(Some(on));
    reset();
}

fn reset() {
    if let Some(old) = CURRENT.take() {
        unsafe {
            if old.drag.is_some() && GetCapture() == old.control {
                let _ = ReleaseCapture();
            }
            let _ = RemoveWindowSubclass(old.control, Some(paint), SUBCLASS);
            let _ = InvalidateRect(Some(old.control), None, false);
        }
    }
}

fn position(control: HWND, index: usize) -> POINTL {
    let mut out = POINTL { x: -1, y: -1 };
    unsafe {
        SendMessageW(
            control,
            POS_FROM_CHAR,
            Some(WPARAM((&raw mut out) as usize)),
            Some(LPARAM(index as isize)),
        );
    }
    out
}

fn hit(control: HWND, p: POINT) -> Option<usize> {
    if let Some(cell) = text::grid::hit(control, p) {
        return Some(cell.field.start);
    }
    let pt = POINTL { x: p.x, y: p.y };
    let i = unsafe {
        SendMessageW(
            control,
            CHAR_FROM_POS,
            None,
            Some(LPARAM((&raw const pt) as isize)),
        )
        .0
    };
    usize::try_from(i).ok()
}

fn contains(r: &RECT, p: POINT) -> bool {
    p.x >= r.left && p.x < r.right && p.y >= r.top && p.y < r.bottom
}

impl Overlay {
    fn show(host: &Host, control: HWND, p: POINT, source: &str) -> Result<()> {
        let Some(at) = hit(control, p) else {
            return Ok(());
        };
        let Some(target) = grid::locate(source, at) else {
            return Ok(());
        };
        let dpi = unsafe { GetDpiForWindow(control) }.max(96) as i32;
        let px = |n: i32| n * dpi / 96;
        let painted = text::grid::hit(control, p);
        let (left, right, row) = if let Some(hit) = &painted {
            if hit.column != target.column || hit.row != target.row {
                return Ok(());
            }
            let mut content = RECT::default();
            unsafe {
                SendMessageW(
                    control,
                    windows::Win32::UI::Controls::EM_GETRECT,
                    None,
                    Some(LPARAM((&raw mut content) as isize)),
                );
            }
            let r = hit.rect;
            let y = (r.top + r.bottom) / 2 - px(10);
            (
                POINTL { x: r.left, y },
                POINTL { x: r.right, y },
                POINTL { x: content.left, y },
            )
        } else {
            (
                position(control, target.field_range.start),
                position(control, target.field_range.end),
                position(control, target.row_range.start),
            )
        };
        if left.y < 0 || right.y < 0 || p.y < left.y || p.y > right.y + px(30) {
            return Ok(());
        }
        let mut client = RECT::default();
        unsafe {
            GetClientRect(control, &mut client)?;
        }
        let area = RECT {
            left: row.x - px(22),
            top: row.y - px(19),
            right: if target.row == 0 {
                right.x + px(32)
            } else {
                client.right
            },
            bottom: right.y + px(36),
        };
        if !contains(&area, p) {
            return Ok(());
        }
        let mut rectangles = Vec::new();
        let mut button = |id: Handle, x: i32, y: i32, w: i32, h: i32| {
            let r = RECT {
                left: x - px(w) / 2,
                top: y - px(h) / 2,
                right: x + (px(w) + 1) / 2,
                bottom: y + (px(h) + 1) / 2,
            };
            if r.left >= 0 && r.top >= 0 && r.right <= client.right && r.bottom <= client.bottom {
                rectangles.push((id, r));
            }
        };
        if target.row == 0 {
            if left.y == right.y {
                button(
                    Handle::Column,
                    (left.x + right.x) / 2,
                    left.y - px(7),
                    18,
                    12,
                );
            }
            button(Handle::Width, right.x + px(2), right.y + px(10), 8, 20);
            if target.column + 1 == target.columns {
                button(
                    Handle::AddColumn,
                    right.x + px(19),
                    right.y + px(10),
                    16,
                    18,
                );
            }
        } else {
            button(Handle::Row, row.x - px(10), row.y + px(10), 14, 18);
            if target.row + 1 == target.rows {
                button(Handle::AddRow, row.x + px(10), right.y + px(27), 18, 14);
            }
        }
        if rectangles.is_empty() {
            return Ok(());
        }
        let actual = (right.x - left.x).max(px(72)) * 96 / dpi;
        let width = if target.row == 0 {
            grid::column(source, at)
                .and_then(|c| c.width)
                .map_or(actual, i32::from)
        } else {
            actual
        };
        let palette = host.prefs.theme.palette(host.prefs.system_dark());
        let next = Self {
            control,
            target,
            revision: content_revision(source.as_bytes()),
            rectangles,
            area,
            width,
            dpi,
            ink: text::bgr(palette.secondary),
            accent: text::bgr(palette.accent),
            drag: None,
        };
        let previous = CURRENT.replace(Some(next));
        unsafe {
            if previous.is_none() && !SetWindowSubclass(control, Some(paint), SUBCLASS, 0).as_bool()
            {
                CURRENT.take();
                return Ok(());
            }
            if let Some(old) = previous {
                let _ = InvalidateRect(Some(control), Some(&old.area), false);
            }
            CURRENT.with_borrow(|state| {
                if let Some(overlay) = state {
                    let _ = InvalidateRect(Some(control), Some(&overlay.area), false);
                }
            });
        }
        Ok(())
    }

    fn draw(&self) {
        unsafe {
            let dc = GetDC(Some(self.control));
            if dc.is_invalid() {
                return;
            }
            let brush = GetStockObject(DC_BRUSH);
            let size = (self.dpi / 48).max(2);
            let fill = |x: i32, y: i32, w: i32, h: i32, color: COLORREF| {
                SetDCBrushColor(dc, color);
                FillRect(
                    dc,
                    &RECT {
                        left: x,
                        top: y,
                        right: x + w,
                        bottom: y + h,
                    },
                    HBRUSH(brush.0),
                );
            };
            for (kind, r) in &self.rectangles {
                let x = (r.left + r.right) / 2;
                let y = (r.top + r.bottom) / 2;
                match kind {
                    Handle::Row | Handle::Column => {
                        let (cols, rows) = if *kind == Handle::Column {
                            (3, 2)
                        } else {
                            (2, 3)
                        };
                        for col in 0..cols {
                            for row in 0..rows {
                                fill(
                                    x + size * (col * 2 - cols + 1) - size / 2,
                                    y + size * (row * 2 - rows + 1) - size / 2,
                                    size,
                                    size,
                                    self.ink,
                                );
                            }
                        }
                    }
                    Handle::Width => fill(x - size / 2, r.top, size, r.bottom - r.top, self.accent),
                    Handle::AddRow | Handle::AddColumn => {
                        fill(x - size * 2, y - size / 2, 4 * size, size, self.accent);
                        fill(x - size / 2, y - size * 2, size, 4 * size, self.accent);
                    }
                }
            }
            if let Some(drag) = self.drag {
                let x = drag.point.x;
                let y = drag.point.y;
                match drag.handle {
                    Handle::Row => fill(self.area.left, y, size * 8, size, self.accent),
                    Handle::Column | Handle::Width => fill(
                        x,
                        self.area.top,
                        size,
                        self.area.bottom - self.area.top,
                        self.accent,
                    ),
                    _ => {}
                }
            }
            let _ = ReleaseDC(Some(self.control), dc);
        }
    }
    fn handle(&self, p: POINT) -> Option<Handle> {
        self.rectangles
            .iter()
            .find_map(|(kind, r)| contains(r, p).then_some(*kind))
    }
}

unsafe extern "system" fn paint(
    hwnd: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    unsafe {
        if msg == WM_NCDESTROY {
            let _ = RemoveWindowSubclass(hwnd, Some(paint), id);
            if CURRENT.with_borrow(|state| state.as_ref().is_some_and(|s| s.control == hwnd)) {
                CURRENT.take();
            }
        }
        let result = DefSubclassProc(hwnd, msg, w, l);
        if msg == WM_PAINT {
            CURRENT.with_borrow(|state| {
                if let Some(overlay) = state
                    && overlay.control == hwnd
                {
                    overlay.draw();
                }
            });
        }
        result
    }
}

fn complete(view: &text::View, drag: Drag, end: POINT) -> Result<()> {
    let Some((target, revision, width, dpi)) = CURRENT.with_borrow(|state| {
        state
            .as_ref()
            .map(|s| (s.target.clone(), s.revision, s.width, s.dpi))
    }) else {
        return Ok(());
    };
    let source = view.content()?;
    if content_revision(source.as_bytes()) != revision {
        reset();
        return Ok(());
    }
    let operation = match drag.handle {
        Handle::Width => {
            if (end.x - drag.origin.x).abs() < 3 {
                return Ok(());
            }
            Action::Width(Some(
                (width + (end.x - drag.origin.x) * 96 / dpi).clamp(72, 560) as u16,
            ))
        }
        Handle::AddRow => Action::InsertRow,
        Handle::AddColumn => Action::InsertColumn,
        Handle::Column | Handle::Row => {
            let Some(cell) = hit(view.handle(), end).and_then(|at| grid::locate(&source, at))
            else {
                return Ok(());
            };
            if cell.table != target.table {
                return Ok(());
            }
            if drag.handle == Handle::Row {
                if cell.row == 0 || cell.row == target.row {
                    return Ok(());
                }
                Action::MoveRow(cell.row)
            } else {
                if cell.column == target.column {
                    return Ok(());
                }
                Action::MoveColumn(cell.column)
            }
        }
    };
    reset();
    view.apply_edit(grid::edit(&source, target.range.start, operation).ok_or_else(invalid)?)
}

pub(super) fn message(host: &Host, msg: &MSG) -> Result<bool> {
    let active = CURRENT.with_borrow(|state| state.as_ref().map(|s| (s.control, s.drag)));
    let Some(view) = host.view.as_ref().filter(|v| {
        v.editable
            && v.instant()
            && !v.composing()
            && host.table_editor.is_none()
            && !host.dock.comparing
    }) else {
        if active.is_some() {
            reset();
        }
        return Ok(false);
    };
    let control = view.handle();
    if active.is_some_and(|(old, _)| old != control) {
        reset();
        return Ok(false);
    }
    if active.is_some()
        && (msg.message == COMMAND && !matches!(msg.wParam.0 as u16, CARET | STATS)
            || matches!(
                msg.message,
                WM_MOUSEWHEEL | WM_MOUSEHWHEEL | WM_VSCROLL | WM_HSCROLL | WM_KEYDOWN
            ))
    {
        let cancel = active.is_some_and(|(_, drag)| drag.is_some())
            && msg.message == WM_KEYDOWN
            && msg.wParam.0 == VK_ESCAPE.0 as usize;
        reset();
        return Ok(cancel);
    }
    if msg.hwnd != control
        || !matches!(
            msg.message,
            WM_MOUSEMOVE
                | WM_LBUTTONDOWN
                | WM_LBUTTONUP
                | WM_LBUTTONDBLCLK
                | WM_MOUSEHOVER
                | WM_MOUSELEAVE
        )
    {
        return Ok(false);
    }
    if !ENABLED.get().unwrap_or_else(|| {
        let on = interactive();
        ENABLED.set(Some(on));
        on
    }) {
        return Ok(false);
    }
    let p = POINT {
        x: msg.lParam.0 as i16 as i32,
        y: (msg.lParam.0 >> 16) as i16 as i32,
    };
    if let Some((_, Some(mut drag))) = active {
        if unsafe { GetCapture() } != control {
            reset();
            return Ok(false);
        }
        if msg.message == WM_MOUSEMOVE {
            drag.point = p;
            CURRENT.with_borrow_mut(|state| {
                if let Some(overlay) = state {
                    overlay.drag = Some(drag);
                }
            });
            unsafe {
                let _ = InvalidateRect(Some(control), None, false);
            }
        }
        if msg.message == WM_LBUTTONUP {
            unsafe {
                let _ = ReleaseCapture();
            }
            CURRENT.with_borrow_mut(|state| {
                if let Some(overlay) = state {
                    overlay.drag = None;
                }
            });
            complete(view, drag, p)?;
        }
        return Ok(true);
    }
    if msg.message == WM_MOUSELEAVE {
        reset();
        return Ok(false);
    }
    let on = CURRENT.with_borrow(|state| state.as_ref().and_then(|s| s.handle(p)));
    if let Some(kind) = on {
        match msg.message {
            WM_MOUSEMOVE => {
                let cursor = match kind {
                    Handle::Width => IDC_SIZEWE,
                    Handle::Row | Handle::Column => IDC_SIZEALL,
                    _ => IDC_HAND,
                };
                unsafe {
                    let _ = SetCursor(Some(LoadCursorW(None, cursor)?));
                }
                return Ok(true);
            }
            WM_LBUTTONDOWN => {
                unsafe {
                    SetCapture(control);
                }
                CURRENT.with_borrow_mut(|state| {
                    if let Some(s) = state {
                        s.drag = Some(Drag {
                            handle: kind,
                            origin: p,
                            point: p,
                        });
                    }
                });
                return Ok(true);
            }
            WM_LBUTTONDBLCLK if kind == Handle::Width => {
                let Some((at, revision)) =
                    CURRENT.with_borrow(|s| s.as_ref().map(|s| (s.target.range.start, s.revision)))
                else {
                    return Ok(false);
                };
                let source = view.content()?;
                reset();
                if revision == content_revision(source.as_bytes()) {
                    view.apply_edit(
                        grid::edit(&source, at, Action::Width(None)).ok_or_else(invalid)?,
                    )?;
                }
                return Ok(true);
            }
            _ => {}
        }
    }
    if msg.message == WM_MOUSEMOVE && msg.wParam.0 & 1 == 0 {
        if active.is_some()
            && CURRENT.with_borrow(|state| state.as_ref().is_some_and(|s| !contains(&s.area, p)))
        {
            reset();
        }
        let mut tracking = TRACKMOUSEEVENT {
            cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
            dwFlags: TME_HOVER | TME_LEAVE,
            hwndTrack: control,
            dwHoverTime: 110,
        };
        unsafe {
            let _ = TrackMouseEvent(&mut tracking);
        }
    } else if msg.message == WM_MOUSEHOVER && on.is_none() {
        Overlay::show(host, control, p, &view.content()?)?;
    } else if msg.message == WM_LBUTTONDOWN {
        reset();
    }
    Ok(false)
}

#[cfg(test)]
pub(super) fn check(host: &Host, source: &str) -> Result<()> {
    let view = host.view.as_ref().unwrap();
    let control = view.handle();
    let cell = grid::cell(source, 0, 0, 0).unwrap();
    view.select_match(cell.range.clone());
    let at = position(control, cell.range.start);
    let hover = POINT {
        x: at.x + 1,
        y: at.y + 1,
    };
    assert_eq!(hit(control, hover), Some(cell.range.start));
    configure(true);
    let pointer = |kind: u32, p: POINT| {
        message(
            host,
            &MSG {
                hwnd: control,
                message: kind,
                lParam: LPARAM(((p.y << 16) | (p.x & 65535)) as isize),
                ..Default::default()
            },
        )
    };
    let handle = |kind: Handle| {
        CURRENT.with_borrow(|s| {
            let overlay = s.as_ref().expect("hover affordances");
            let (_, rect) = overlay
                .rectangles
                .iter()
                .find(|(h, _)| *h == kind)
                .expect("hover handle");
            POINT {
                x: (rect.left + rect.right) / 2,
                y: (rect.top + rect.bottom) / 2,
            }
        })
    };
    pointer(WM_MOUSEHOVER, hover)?;
    let origin = handle(Handle::Width);
    let end = POINT {
        x: origin.x + 32,
        y: origin.y,
    };
    assert!(pointer(WM_LBUTTONDOWN, origin)?);
    assert!(pointer(WM_MOUSEMOVE, end)?);
    assert_eq!(view.content()?, source);
    assert!(pointer(WM_LBUTTONUP, end)?);
    let next = view.content()?;
    let current = grid::cell(&next, 0, 0, 0).unwrap();
    assert!(
        grid::column(&next, current.range.start)
            .unwrap()
            .width
            .unwrap()
            > 176
    );
    view.undo(false);
    assert_eq!(view.content()?, source);
    view.select_match(cell.range.clone());
    let at = position(control, cell.range.start);
    let hover = POINT {
        x: at.x + 1,
        y: at.y + 1,
    };
    pointer(WM_MOUSEHOVER, hover)?;
    assert!(pointer(WM_LBUTTONDBLCLK, handle(Handle::Width))?);
    assert_eq!(view.content()?, source.replace(", width: 176", ""));
    view.undo(false);
    assert_eq!(view.content()?, source);
    view.select_match(cell.range.clone());
    // Leave space above the heading for the drag handle after the preceding
    // undo has scrolled the changed metadata into view.
    if position(control, cell.range.start).y < 40 {
        unsafe {
            SendMessageW(
                control,
                windows::Win32::UI::Controls::EM_LINESCROLL,
                None,
                Some(LPARAM(-2)),
            );
        }
    }
    let start = position(control, cell.range.start);
    let second = grid::cell(source, 0, 0, 1).unwrap();
    let destination = position(control, second.range.start);
    let end = POINT {
        x: destination.x + 1,
        y: destination.y + 1,
    };
    assert_eq!(hit(control, end), Some(second.range.start));
    pointer(
        WM_MOUSEHOVER,
        POINT {
            x: start.x + 1,
            y: start.y + 1,
        },
    )?;
    assert!(pointer(WM_LBUTTONDOWN, handle(Handle::Column))?);
    assert!(pointer(WM_MOUSEMOVE, end)?);
    assert_eq!(view.content()?, source);
    assert!(pointer(WM_LBUTTONUP, end)?);
    let moved = view.content()?;
    assert!(moved.contains("| 进度 | 观测站 |"));
    assert!(moved.contains("| 已归档 | **北岸灯塔** |"));
    assert!(moved.find("      进度:").unwrap() < moved.find("      观测站:").unwrap());
    view.undo(false);
    assert_eq!(view.content()?, source);
    view.undo(true);
    assert_eq!(view.content()?, moved);
    view.undo(false);
    assert_eq!(view.content()?, source);
    reset();
    ENABLED.set(None);
    Ok(())
}
