//! The welcome page uses real BUTTON children so keyboard input and
//! accessibility keep working with the same palette as the reader.
use crate::{
    host::{COMMAND, NEW, OPEN},
    preferences::Preferences,
    recent::Recent,
    text::bgr,
};
use justmd_native::appearance::Palette;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::{
            Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute},
            Gdi::*,
        },
        UI::{
            Controls::{DRAWITEMSTRUCT, ODS_FOCUS, ODS_SELECTED, WM_MOUSELEAVE},
            HiDpi::GetDpiForWindow,
            Input::KeyboardAndMouse::*,
            Shell::{DefSubclassProc, SetWindowSubclass},
            WindowsAndMessaging::*,
        },
    },
    core::{HSTRING, Result, w},
};

pub const FIRST_RECENT: u16 = 70;
const DISCLOSE: u16 = FIRST_RECENT - 1;
const RECENT_TOGGLE: usize = 2;
const FIRST_ROW: usize = RECENT_TOGGLE + 1;

thread_local! {
    static PAGE: RefCell<Option<Rc<Home>>> = const { RefCell::new(None) };
}

struct Home {
    window: HWND,
    colors: Palette,
    icon: Option<HICON>,
    buttons: Vec<(HWND, String)>,
    hot: Cell<Option<usize>>,
    expanded: Cell<bool>,
    pinned: Cell<bool>,
}

pub fn hide() {
    if let Some(old) = PAGE.take() {
        old.destroy_buttons();
    }
}

pub fn show(window: HWND, prefs: Preferences, recent: &Recent) -> Result<()> {
    let page = install(window, prefs, recent)?;
    unsafe {
        if !cfg!(test) && !IsWindowVisible(window).as_bool() {
            crate::host::placement::show(window);
        }
        if GetActiveWindow() == window {
            let _ = SetFocus(Some(page.buttons[0].0));
        }
    }
    Ok(())
}

impl Drop for Home {
    fn drop(&mut self) {
        if let Some(icon) = self.icon {
            unsafe {
                let _ = DestroyIcon(icon);
            }
        }
    }
}

fn install(window: HWND, prefs: Preferences, recent: &Recent) -> Result<Rc<Home>> {
    let system_dark = prefs.system_dark();
    let mut page = Home {
        window,
        colors: prefs.theme.palette(system_dark),
        icon: unsafe {
            CreateIconFromResourceEx(
                include_bytes!("../../src-tauri/icons/icon.png"),
                true,
                0x30000,
                128,
                128,
                LR_DEFAULTCOLOR,
            )
            .ok()
        },
        buttons: Vec::new(),
        hot: Cell::new(None),
        expanded: Cell::new(false),
        pinned: Cell::new(false),
    };
    let mut items = vec![(OPEN, "打开文件".to_owned()), (NEW, "新建文档".to_owned())];
    if !recent.hidden {
        items.push((DISCLOSE, "最近打开".into()));
        for (index, path) in recent.paths.iter().enumerate() {
            items.push((FIRST_RECENT + index as u16, recent.label(path)));
        }
    }
    unsafe {
        for (id, label) in items {
            let button = CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("BUTTON"),
                &HSTRING::from(label.as_str()),
                WS_CHILD | WS_TABSTOP | WINDOW_STYLE(BS_OWNERDRAW as u32),
                0,
                0,
                0,
                0,
                Some(window),
                Some(HMENU(id as usize as _)),
                None,
                None,
            );
            let button = match button {
                Ok(h) => h,
                Err(e) => {
                    page.destroy_buttons();
                    return Err(e);
                }
            };
            let index = page.buttons.len();
            page.buttons.push((button, label));
            let _ = SetWindowSubclass(button, Some(hover), 1, index);
        }
        hide();
        let page = Rc::new(page);
        PAGE.set(Some(page.clone()));
        let dark = prefs.theme.is_dark(system_dark) as i32;
        let _ = DwmSetWindowAttribute(
            window,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&raw const dark).cast(),
            size_of_val(&dark) as u32,
        );
        let _ = SetWindowTextW(window, w!("JustMD"));
        page.layout();
        Ok(page)
    }
}

impl Home {
    fn destroy_buttons(&self) {
        for &(button, _) in &self.buttons {
            unsafe {
                let _ = DestroyWindow(button);
            }
        }
    }

    fn rect(&self) -> RECT {
        let mut rect = RECT::default();
        unsafe {
            let _ = GetClientRect(self.window, &mut rect);
        }
        rect
    }

    fn px(&self, n: i32) -> i32 {
        (n * unsafe { GetDpiForWindow(self.window) } as i32 + 48) / 96
    }

    // Leave room for all five recent rows when the screen is tall enough.
    fn origin(&self) -> (i32, bool) {
        let height = self.rect().bottom;
        let small = height < self.px(500);
        let top = (height - self.px(if small { 160 } else { 223 })) / 2;
        let needed = self.px(if small { 160 + 5 * 28 } else { 223 + 5 * 34 });
        (top.min(height - needed).max(self.px(6)), small)
    }

    fn layout(&self) {
        let rect = self.rect();
        let width = self.px(400).min(rect.right - self.px(36)).max(1);
        let x = (rect.right - width) / 2;
        let (top, small) = self.origin();
        let mut y = top + self.px(if small { 88 } else { 130 });
        for (index, (button, _)) in self.buttons.iter().enumerate() {
            let h = self.px(match (index, small) {
                (0 | 1, _) => 40,
                (_, true) => 28,
                _ => 34,
            });
            unsafe {
                let half = (width - self.px(10)).max(2) / 2;
                let left = if index == 1 { x + width - half } else { x };
                let w = if index < RECENT_TOGGLE { half } else { width };
                let _ = MoveWindow(*button, left, y, w, h, false);
                let _ = ShowWindow(
                    *button,
                    if index < FIRST_ROW || self.expanded.get() {
                        SW_SHOWNA
                    } else {
                        SW_HIDE
                    },
                );
                let _ = InvalidateRect(Some(*button), None, false);
            }
            if index == 0 {
                continue;
            }
            y += h + if index == 1 {
                self.px(if small { 8 } else { 22 })
            } else {
                0
            };
        }
        unsafe {
            let _ = InvalidateRect(Some(self.window), None, false);
        }
    }

    fn expand(&self, expand: bool) {
        if self.expanded.replace(expand) != expand {
            if !expand
                && self
                    .buttons
                    .iter()
                    .skip(FIRST_ROW)
                    .any(|b| b.0 == unsafe { GetFocus() })
            {
                unsafe {
                    let _ = SetFocus(Some(self.buttons[RECENT_TOGGLE].0));
                }
            }
            self.layout();
        }
    }

    fn set_hot(&self, index: Option<usize>) {
        if self.hot.get() == index {
            return;
        }
        let old = self.hot.replace(index);
        for i in old.into_iter().chain(index) {
            unsafe {
                let _ = InvalidateRect(Some(self.buttons[i].0), None, false);
            }
        }
        if index == Some(RECENT_TOGGLE) {
            self.expand(true);
        }
        if index.unwrap_or(0) < RECENT_TOGGLE && !self.pinned.get() {
            self.expand(false);
        }
    }

    fn key(&self, key: VIRTUAL_KEY) -> bool {
        let Some(index) = self
            .buttons
            .iter()
            .position(|b| b.0 == unsafe { GetFocus() })
        else {
            return false;
        };
        match key {
            VK_ESCAPE => {
                self.pinned.set(false);
                self.expand(false);
            }
            VK_RETURN => unsafe {
                SendMessageW(self.buttons[index].0, BM_CLICK, None, None);
            },
            VK_DOWN | VK_UP | VK_TAB => {
                let back = key == VK_UP
                    || (key == VK_TAB && unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0);
                if key == VK_DOWN && index == RECENT_TOGGLE {
                    self.pinned.set(true);
                    self.expand(true);
                }
                let count = if self.expanded.get() {
                    self.buttons.len()
                } else {
                    self.buttons.len().min(FIRST_ROW)
                };
                let next = (index + if back { count - 1 } else { 1 }) % count;
                unsafe {
                    let _ = SetFocus(Some(self.buttons[next].0));
                }
            }
            _ => return false,
        }
        true
    }
}

// Track transitions between adjacent buttons without a permanent timer.
unsafe extern "system" fn hover(
    button: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    _id: usize,
    index: usize,
) -> LRESULT {
    unsafe {
        if let Some(page) = PAGE.with_borrow(Clone::clone)
            && page.buttons.get(index).is_some_and(|b| b.0 == button)
        {
            if msg == WM_MOUSEMOVE && page.hot.get() != Some(index) {
                page.set_hot(Some(index));
                let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: button,
                    ..Default::default()
                });
            } else if msg == WM_MOUSELEAVE && page.hot.get() == Some(index) {
                let mut pt = POINT::default();
                let _ = GetCursorPos(&mut pt);
                let next = WindowFromPoint(pt);
                if !page.buttons.iter().any(|b| b.0 == next) {
                    page.set_hot(None);
                }
            }
        }
        DefSubclassProc(button, msg, w, l)
    }
}

pub fn keyboard(msg: &MSG) -> bool {
    if msg.message != WM_KEYDOWN || unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0 {
        return false;
    }
    PAGE.with_borrow(Clone::clone)
        .is_some_and(|page| page.key(VIRTUAL_KEY(msg.wParam.0 as u16)))
}

// Called only from the registered window procedure with Win32's message payload.
pub unsafe fn message(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
    let page = PAGE
        .with_borrow(Clone::clone)
        .filter(|p| p.window == hwnd)?;
    unsafe {
        match msg {
            WM_SIZE if w.0 != SIZE_MINIMIZED as usize => page.layout(),
            WM_PAINT => page.paint(),
            WM_ERASEBKGND => return Some(LRESULT(1)),
            WM_SETFOCUS => {
                let _ = SetFocus(Some(page.buttons[0].0));
            }
            WM_DRAWITEM if l.0 != 0 => {
                let item = &*(l.0 as *const DRAWITEMSTRUCT);
                let index = page.buttons.iter().position(|b| b.0 == item.hwndItem)?;
                page.draw_button(index, item);
                return Some(LRESULT(1));
            }
            WM_COMMAND if l.0 != 0 && w.0 >> 16 == BN_CLICKED as usize => {
                let button = HWND(l.0 as _);
                if !page.buttons.iter().any(|b| b.0 == button) {
                    return None;
                }
                let id = GetDlgCtrlID(button) as u16;
                if id == DISCLOSE {
                    page.pinned.set(!page.pinned.get());
                    page.expand(page.pinned.get());
                } else {
                    let _ = PostMessageW(Some(hwnd), COMMAND, WPARAM(id as usize), LPARAM(0));
                }
            }
            WM_NCDESTROY => {
                PAGE.set(None);
                return None;
            }
            _ => return None,
        }
    }
    Some(LRESULT(0))
}

impl Home {
    fn label(
        &self,
        dc: HDC,
        text: &str,
        mut rect: RECT,
        size: i32,
        color: u32,
        flags: DRAW_TEXT_FORMAT,
    ) {
        unsafe {
            let mut text = text.encode_utf16().collect::<Vec<_>>();
            let font = CreateFontW(
                -self.px(size),
                0,
                0,
                0,
                if size >= 13 { 600 } else { 400 },
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                CLEARTYPE_QUALITY,
                0,
                w!("Segoe UI"),
            );
            let saved = SaveDC(dc);
            if saved != 0 {
                SelectObject(dc, font.into());
                SetTextColor(dc, bgr(color));
                SetBkMode(dc, TRANSPARENT);
                DrawTextW(
                    dc,
                    &mut text,
                    &mut rect,
                    DT_NOPREFIX | DT_VCENTER | DT_SINGLELINE | flags,
                );
                let _ = RestoreDC(dc, saved);
            }
            let _ = DeleteObject(font.into());
        }
    }

    fn paint(&self) {
        let mut bounds = self.rect();
        let (top, small) = self.origin();
        let p = self.colors;
        unsafe {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(self.window, &mut ps);
            SetDCBrushColor(dc, bgr(p.background));
            FillRect(dc, &bounds, HBRUSH(GetStockObject(DC_BRUSH).0));
            let size = self.px(if small { 42 } else { 60 });
            let mid = bounds.right / 2;
            if let Some(icon) = self.icon {
                let _ = DrawIconEx(
                    dc,
                    mid - size / 2,
                    top,
                    icon,
                    size,
                    size,
                    0,
                    None,
                    DI_NORMAL,
                );
            }
            bounds.top = top + size + self.px(if small { 3 } else { 10 });
            bounds.bottom = bounds.top + self.px(if small { 30 } else { 36 });
            self.label(
                dc,
                "JustMD",
                bounds,
                if small { 24 } else { 28 },
                p.foreground,
                DT_CENTER,
            );
            bounds.left = mid + self.px(if small { 51 } else { 60 });
            bounds.top += self.px(9);
            self.label(
                dc,
                concat!("v", env!("CARGO_PKG_VERSION")),
                bounds,
                11,
                p.secondary,
                DT_LEFT,
            );
            if self.expanded.get() && self.buttons.len() == FIRST_ROW {
                bounds.left = 0;
                bounds.top = top + self.px(if small { 164 } else { 226 });
                bounds.bottom = bounds.top + self.px(30);
                self.label(dc, "暂无最近打开的文档", bounds, 12, p.secondary, DT_CENTER);
            }
            let _ = EndPaint(self.window, &ps);
        }
    }

    fn draw_button(&self, index: usize, item: &DRAWITEMSTRUCT) {
        let mut r = item.rcItem;
        let dc = item.hDC;
        let p = self.colors;
        let selected = self.hot.get() == Some(index)
            || item.itemState.0 & (ODS_FOCUS.0 | ODS_SELECTED.0) != 0
            || (index == RECENT_TOGGLE && self.expanded.get());
        let mix = if selected {
            7
        } else if index < RECENT_TOGGLE {
            3
        } else {
            0
        };
        let channel = |bit: u32| {
            ((p.foreground >> bit & 255) * mix + (p.background >> bit & 255) * (100 - mix)) / 100
        };
        let fill = (channel(16) << 16) | (channel(8) << 8) | channel(0);
        unsafe {
            let saved = SaveDC(dc);
            if saved == 0 {
                return;
            }
            let brush = GetStockObject(DC_BRUSH);
            SetDCBrushColor(dc, bgr(p.background));
            FillRect(dc, &r, HBRUSH(brush.0));
            SelectObject(dc, brush);
            SelectObject(dc, GetStockObject(DC_PEN));
            SetDCPenColor(dc, bgr(fill));
            SetDCBrushColor(dc, bgr(fill));
            let d = self.px(14);
            let _ = RoundRect(dc, r.left, r.top, r.right, r.bottom, d, d);
            r.left += self.px(10);
            r.right -= self.px(10);
            let color = if selected || index < FIRST_ROW {
                p.foreground
            } else {
                p.secondary
            };
            // Reserve a small glyph gutter for the open action and documents.
            if index != RECENT_TOGGLE {
                let x = if index < RECENT_TOGGLE {
                    r.right / 2 - self.px(34)
                } else {
                    r.left + self.px(2)
                };
                let y = r.bottom / 2 - self.px(6);
                let path: &[(i32, i32)] = if index == 0 {
                    &[
                        (0, 11),
                        (0, 1),
                        (5, 1),
                        (7, 3),
                        (13, 3),
                        (13, 5),
                        (2, 5),
                        (0, 11),
                        (12, 11),
                        (15, 5),
                        (13, 5),
                    ]
                } else if index == 1 {
                    &[(1, 6), (13, 6), (7, 6), (7, 0), (7, 12)]
                } else {
                    &[(1, 0), (8, 0), (11, 3), (11, 12), (1, 12), (1, 0)]
                };
                SetDCPenColor(dc, bgr(color));
                let _ = MoveToEx(dc, x + self.px(path[0].0), y + self.px(path[0].1), None);
                for &(dx, dy) in &path[1..] {
                    let _ = LineTo(dc, x + self.px(dx), y + self.px(dy));
                }
                r.left += self.px(22);
            }
            self.label(
                dc,
                &self.buttons[index].1,
                r,
                if index == RECENT_TOGGLE {
                    14
                } else if index < RECENT_TOGGLE {
                    13
                } else {
                    12
                },
                color,
                if index < RECENT_TOGGLE {
                    DT_CENTER
                } else {
                    DT_PATH_ELLIPSIS | DT_END_ELLIPSIS
                },
            );
            if index == RECENT_TOGGLE {
                let x = r.right - self.px(6);
                let y = r.bottom / 2;
                let h = if self.expanded.get() {
                    -self.px(2)
                } else {
                    self.px(2)
                };
                SetDCPenColor(dc, bgr(p.secondary));
                let _ = MoveToEx(dc, x - self.px(4), y - h, None);
                let _ = LineTo(dc, x, y + h);
                let _ = LineTo(dc, x + self.px(4), y - h);
            }
            let _ = RestoreDC(dc, saved);
        }
    }
}

#[cfg(test)]
pub fn check_hidden(window: HWND) -> Result<()> {
    let recent = Recent {
        paths: vec!["旧.md".into(), "新.md".into()],
        hidden: false,
    };
    let page = install(window, Preferences::default(), &recent)?;
    assert_eq!(page.buttons.len(), 5);
    assert_eq!(unsafe { GetDlgCtrlID(page.buttons[1].0) }, NEW as i32);
    assert!(!page.expanded.get());
    page.set_hot(Some(RECENT_TOGGLE));
    assert!(page.expanded.get());
    let toggle = || unsafe {
        SendMessageW(
            window,
            WM_COMMAND,
            Some(WPARAM(DISCLOSE.into())),
            Some(LPARAM(page.buttons[RECENT_TOGGLE].0.0 as isize)),
        );
    };
    toggle();
    page.set_hot(None);
    assert!(page.pinned.get() && page.expanded.get());
    toggle();
    assert!(!page.expanded.get());
    hide();
    assert!(!unsafe { IsWindow(Some(page.buttons[0].0)) }.as_bool());
    Ok(())
}
