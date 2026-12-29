//! The welcome page uses real BUTTON children so keyboard input and
//! accessibility keep working with the same palette as the reader.
use crate::{
    host::{COMMAND, NEW, OPEN},
    preferences::Preferences,
    recent::Recent,
    text::bgr,
    toolbar::icons::{icon, mix, panel, rect},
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
    buttons: Vec<(HWND, String)>,
    hot: Cell<Option<usize>>,
    expanded: Cell<bool>,
    pinned: Cell<bool>,
    keyboard: Cell<bool>,
    previous: Cell<(i32, i32, i32)>,
    folders: Vec<String>,
}

pub fn hide() {
    if let Some(old) = PAGE.take() {
        old.destroy_buttons();
    }
}

pub fn reflow(window: HWND) {
    if let Some(page) = PAGE
        .with_borrow(Clone::clone)
        .filter(|p| p.window == window)
    {
        let bounds = page.rect();
        let state = (bounds.right, bounds.bottom, page.side());
        if page.previous.get() != state {
            page.layout();
        }
        crate::dock::home_notices(
            window,
            page.colors,
            page.side() * 96 / unsafe { GetDpiForWindow(window) }.max(96) as i32,
        );
    }
}

pub fn show(window: HWND, prefs: Preferences, recent: &Recent) -> Result<()> {
    install(window, prefs, recent)?;
    unsafe {
        if !cfg!(test) && !IsWindowVisible(window).as_bool() {
            crate::host::placement::show(window);
        }
        if GetActiveWindow() == window {
            let _ = SetFocus(Some(window));
        }
    }
    Ok(())
}

fn install(window: HWND, prefs: Preferences, recent: &Recent) -> Result<Rc<Home>> {
    let system_dark = prefs.system_dark();
    let mut page = Home {
        window,
        colors: prefs.theme.palette(system_dark),
        buttons: Vec::new(),
        hot: Cell::new(None),
        expanded: Cell::new(false),
        pinned: Cell::new(false),
        keyboard: Cell::new(false),
        previous: Cell::new((0, 0, 0)),
        folders: Vec::new(),
    };
    let mut items = vec![(OPEN, "打开文件".to_owned()), (NEW, "新建文档".to_owned())];
    if !recent.hidden {
        items.push((DISCLOSE, "最近打开".into()));
        for (index, path) in recent.paths.iter().enumerate() {
            items.push((
                FIRST_RECENT + index as u16,
                path.file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
            ));
            page.folders.push(
                path.parent()
                    .unwrap_or_else(|| std::path::Path::new(""))
                    .to_string_lossy()
                    .into_owned(),
            );
        }
    }
    unsafe {
        for (id, label) in items {
            let button = CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("BUTTON"),
                &HSTRING::from(label.as_str()),
                WS_CHILD | WS_CLIPSIBLINGS | WS_TABSTOP | WINDOW_STYLE(BS_OWNERDRAW as u32),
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

    fn side(&self) -> i32 {
        if self.rect().right < self.px(768) {
            0
        } else {
            self.px(crate::host::navigation::side_margin(self.window))
        }
    }

    // Recents form an overlay and never move the welcome content.
    fn origin(&self) -> (i32, bool) {
        let height = self.rect().bottom;
        let bar = self.px(crate::host::navigation::bar_height(self.window));
        let small = height <= self.px(430);
        let brand = if small { 93 } else { 133 };
        let recents = if self.buttons.len() <= RECENT_TOGGLE {
            0
        } else if small {
            43
        } else {
            56
        };
        let top = (height - bar - self.px(brand + 40 + recents)) / 2;
        (bar + top.max(self.px(8)), small)
    }

    fn layout(&self) {
        let rect = self.rect();
        let side = self.side();
        self.previous.set((rect.right, rect.bottom, side));
        let width = self.px(400).min(rect.right - side - self.px(48)).max(1);
        let x = side + (rect.right - side - width) / 2;
        let (top, small) = self.origin();
        let mut y = top + self.px(if small { 93 } else { 133 });
        let rows = self.folders.len() as i32;
        for (index, (button, _)) in self.buttons.iter().enumerate() {
            let h = self.px(match (index, small) {
                (0 | 1, _) => 40,
                (RECENT_TOGGLE, _) => 29,
                _ => 34,
            });
            if index == FIRST_ROW && y + rows * h > rect.bottom - self.px(4) {
                y -= rows * h + self.px(29);
            }
            unsafe {
                let half = (width - self.px(10)).max(2) / 2;
                let left = if index == 1 { x + width - half } else { x };
                let w = if index < RECENT_TOGGLE { half } else { width };
                let _ = MoveWindow(*button, left, y, w, h, false);
                if index >= FIRST_ROW && self.expanded.get() {
                    let _ = SetWindowPos(
                        *button,
                        Some(HWND_TOP),
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                    );
                }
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
                self.px(if small { 14 } else { 27 })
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
        self.keyboard.set(false);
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
        let focused = unsafe { GetFocus() };
        if key == VK_TAB {
            // The welcome surface is not a dialog. Only an open disclosure
            // or a focused feedback item participates in Tab navigation.
            let mut targets = vec![];
            crate::dock::home_feedback_buttons(self.window, &mut targets);
            if self.expanded.get() && !targets.contains(&focused) {
                targets = self
                    .buttons
                    .iter()
                    .skip(RECENT_TOGGLE)
                    .map(|b| b.0)
                    .collect();
            }
            if let Some(index) = targets.iter().position(|h| *h == focused) {
                self.keyboard.set(true);
                let n = targets.len();
                let back = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
                unsafe {
                    let _ = SetFocus(Some(targets[(index + if back { n - 1 } else { 1 }) % n]));
                }
                return true;
            }
            return focused == self.window || self.buttons.iter().any(|b| b.0 == focused);
        }
        if focused == self.window && matches!(key, VK_DOWN | VK_UP | VK_LEFT | VK_RIGHT) {
            self.keyboard.set(true);
            unsafe {
                let _ = SetFocus(Some(self.buttons[0].0));
            }
            return true;
        }
        let Some(index) = self.buttons.iter().position(|b| b.0 == focused) else {
            return false;
        };
        self.keyboard.set(true);
        match key {
            VK_ESCAPE => {
                self.pinned.set(false);
                self.expand(false);
            }
            VK_RETURN => unsafe {
                SendMessageW(self.buttons[index].0, BM_CLICK, None, None);
            },
            VK_DOWN | VK_UP | VK_LEFT | VK_RIGHT => {
                let back = matches!(key, VK_UP | VK_LEFT);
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
    if crate::dock::home_feedback_wheel(msg) {
        return true;
    }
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
            WM_SIZE if w.0 != SIZE_MINIMIZED as usize => {
                page.layout();
                return None;
            }
            WM_PAINT => page.paint(),
            WM_ERASEBKGND => return Some(LRESULT(1)),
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
            if text.is_empty() {
                return;
            }
            let mut text = text.encode_utf16().collect::<Vec<_>>();
            let font = CreateFontW(
                -self.px(size),
                0,
                0,
                0,
                match size {
                    14 | 24 | 28 => 700,
                    13 => 550,
                    _ => 400,
                },
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                CLEARTYPE_QUALITY,
                0,
                if size == 11 {
                    w!("Consolas")
                } else if size >= 24 {
                    w!("Segoe UI")
                } else {
                    w!("Microsoft YaHei UI")
                },
            );
            let saved = SaveDC(dc);
            if saved != 0 {
                SelectObject(dc, font.into());
                if size >= 24 {
                    SetTextCharacterExtra(dc, -self.px(1));
                }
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
            let mid = (bounds.right + self.side()) / 2;
            crate::toolbar::icons::logo(dc, rect(mid - size / 2, top, size, size), p.background);
            bounds.left = self.side();
            bounds.top = top + size + self.px(if small { 5 } else { 12 });
            bounds.bottom = bounds.top + self.px(if small { 30 } else { 36 });
            self.label(
                dc,
                "JustMD",
                bounds,
                if small { 24 } else { 28 },
                p.foreground,
                DT_CENTER,
            );
            bounds.left = mid + self.px(if small { 46 } else { 53 });
            bounds.top += self.px(12);
            self.label(
                dc,
                env!("CARGO_PKG_VERSION"),
                bounds,
                11,
                p.secondary,
                DT_LEFT,
            );
            if self.expanded.get() && self.buttons.len() == FIRST_ROW {
                bounds.left = self.side();
                bounds.top = top + self.px(if small { 176 } else { 229 });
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
            || item.itemState.0 & ODS_SELECTED.0 != 0
            || self.keyboard.get() && item.itemState.0 & ODS_FOCUS.0 != 0
            || (index == RECENT_TOGGLE && self.expanded.get());
        let amount = if selected {
            18
        } else if index < RECENT_TOGGLE {
            8
        } else {
            0
        };
        let fill = mix(p.background, p.foreground, amount);
        let radius = [10, 8, 6, 3, 14, 8, 6, 14]
            .get(crate::host::navigation::ui_style() as usize)
            .copied()
            .unwrap_or(10);
        panel(dc, r, self.px(radius), 0, p.background, fill, fill);
        let size = self.px(if index < RECENT_TOGGLE {
            16
        } else if index == RECENT_TOGGLE {
            12
        } else {
            14
        });
        let cy = (r.bottom - size) / 2;
        let text = &self.buttons[index].1;
        if index < RECENT_TOGGLE {
            let x = (r.right - self.px(76)) / 2;
            let symbol = if index == 0 {
                "welcome-open"
            } else {
                "welcome-new"
            };
            icon(dc, symbol, rect(x, cy, size, size), fill, p.foreground);
            r.left += self.px(24);
            self.label(dc, text, r, 13, p.foreground, DT_CENTER);
            return;
        }
        r.left += self.px(8);
        r.right -= self.px(8);
        if index == RECENT_TOGGLE {
            self.label(dc, text, r, 14, p.foreground, DT_LEFT);
            let symbol = if self.expanded.get() {
                "chevron-up"
            } else {
                "chevron-down"
            };
            icon(
                dc,
                symbol,
                rect(r.right - size, cy, size, size),
                fill,
                p.secondary,
            );
            if selected && self.keyboard.get() && item.itemState.0 & ODS_FOCUS.0 != 0 {
                unsafe {
                    SetDCBrushColor(dc, bgr(p.secondary));
                    FillRect(
                        dc,
                        &rect(r.left, r.bottom - self.px(4), self.px(56), self.px(1)),
                        HBRUSH(GetStockObject(DC_BRUSH).0),
                    );
                }
            }
            return;
        }
        icon(dc, "file", rect(r.left, cy, size, size), fill, p.secondary);
        let mut folder = r;
        folder.left = folder.right - (r.right - r.left) * 42 / 100;
        r.right = folder.left - self.px(12);
        r.left += self.px(20);
        self.label(
            dc,
            text,
            r,
            12,
            if selected { p.foreground } else { p.secondary },
            DT_LEFT | DT_END_ELLIPSIS,
        );
        self.label(
            dc,
            &self.folders[index - FIRST_ROW],
            folder,
            12,
            p.secondary,
            DT_RIGHT | DT_PATH_ELLIPSIS,
        );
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
