//! Sibling controls stay native (selection, IME and copy). The window
//! procedure can paint them without borrowing the host or its document.
mod comparison;
mod notices;
mod selection;
use crate::{
    external::Revision,
    find::Find,
    host::{COMMAND, FIND, FIND_NEXT, FIND_PREVIOUS},
    preferences::{Preferences, registry},
    text::{self, View, bgr},
    toolbar::{self, Toolbar},
};
use justmd_native::{ReadingDocument, appearance::Palette};
pub(crate) use notices::{Level, notice, preserve_notices, toggle_notices};
pub(crate) use notices::{
    buttons as home_feedback_buttons, home as home_notices, wheel as home_feedback_wheel,
};
use std::cell::Cell;
use toolbar::icons::{capsule, card, icon, mix, panel, rect, surface};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        UI::{
            Controls::{
                DRAWITEMSTRUCT,
                Dialogs::{FR_MATCHCASE, FR_WHOLEWORD},
                EM_SETLIMITTEXT, EM_SETSEL, ODS_DISABLED, ODS_FOCUS, ODS_SELECTED,
            },
            HiDpi::GetDpiForWindow,
            Input::KeyboardAndMouse::*,
            Shell::{DefSubclassProc, SetWindowSubclass},
            WindowsAndMessaging::*,
        },
    },
    core::{HSTRING, Result, w},
};

pub const PIN_HEADER: u16 = 75;
pub const HIDE_STATUS: u16 = 76;
pub const CASE: u16 = 77;
pub const WORD: u16 = 78;
pub const RESCAN: u16 = 79;
pub const CHECK: u16 = 80;
// Child controls occupy the contiguous STATUS..=LAST range.
pub const STATUS: u16 = 81;
pub const UPDATE: u16 = 82;
pub const IGNORE: u16 = 83;
pub const DETAILS: u16 = 84;
const HEADER: u16 = 85;
const INFO: u16 = 86;
pub const INPUT: u16 = 87;
const COUNT: u16 = 88;
const PREVIOUS: u16 = 89;
const NEXT: u16 = 90;
const CLOSE: u16 = 91;
const NOTICE: u16 = 92;
const CHANGED: u16 = 93;
pub const REFRESH: u16 = 94;
const LEFT: u16 = 95;
pub const RIGHT: u16 = 96;
pub const OVERWRITE: u16 = 97;
pub const SAVE_AS: u16 = 98;
pub const EDIT_PROPERTY: u16 = 99;
pub const LAST: u16 = EDIT_PROPERTY;
const BACK_SEARCH: u16 = 7410;
const BACK_NOTICE: u16 = 7411;
const BACK_INFO: u16 = 7412;
const PLACE: u16 = 7413;
const BACK_COMPARE: u16 = 7414;
const IDS: usize = (LAST - STATUS + 1) as usize;
const TOTAL: usize = IDS + (BACK_COMPARE - BACK_SEARCH + 1) as usize;
fn index(id: u16) -> usize {
    if id >= BACK_SEARCH {
        IDS + (id - BACK_SEARCH) as usize
    } else {
        (id - STATUS) as usize
    }
}
const TIMER: usize = 0x5271;

thread_local! {
    static COLORS: Cell<Option<Palette>> = const { Cell::new(None) };
    static HOT:Cell<HWND> = Cell::new(HWND::default());
    static IMPORTANT:Cell<bool> = const {Cell::new(false)};
    static COMPOSING:Cell<bool> = const {Cell::new(false)};
    static RESERVED:Cell<Option<(HWND,bool,bool)>> = const { Cell::new(None) };
}

pub fn insets(parent: HWND) -> (i32, i32) {
    // Match the desktop workbench's reserved title row and data-reserve-top.
    // Entering focus or peeking at its title bar must not move the document.
    let (pinned, floating) = RESERVED
        .get()
        .filter(|s| s.0 == parent)
        .map_or((false, false), |(_, p, f)| (p, f));
    let fixed = if pinned { 36 } else { 0 };
    let narrow = unsafe {
        let mut r = RECT::default();
        let _ = GetClientRect(parent, &mut r);
        r.right * 96 < 768 * GetDpiForWindow(parent).max(96) as i32
    };
    let bottom = if floating {
        60
    } else if narrow {
        48
    } else {
        20
    };
    (44 + fixed + crate::host::navigation::TOP_HEIGHT, bottom)
}

// The native EDIT still owns text input and its IME. Draw a cue on legacy
// comctl32 as well, including when PrintWindow requests a synchronous paint.
unsafe extern "system" fn find_input(
    input: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    _id: usize,
    parent: usize,
) -> LRESULT {
    unsafe {
        let window = HWND(parent as _);
        if msg == WM_IME_STARTCOMPOSITION {
            COMPOSING.set(true);
        }
        let result = DefSubclassProc(input, msg, w, l);
        match msg {
            WM_IME_ENDCOMPOSITION | WM_KILLFOCUS | WM_SETFOCUS => {
                if COMPOSING.replace(false) {
                    let _ = PostMessageW(Some(window), COMMAND, WPARAM(INPUT as usize), LPARAM(0));
                }
                if let Ok(panel) = GetDlgItem(Some(window), BACK_SEARCH as i32) {
                    let _ = InvalidateRect(Some(panel), None, false);
                }
                let _ = InvalidateRect(Some(input), None, false);
            }
            WM_PAINT | WM_PRINTCLIENT if !COMPOSING.get() && GetWindowTextLengthW(input) == 0 => {
                let Some(p) = COLORS.get() else {
                    return result;
                };
                let use_window = msg == WM_PAINT && w.0 == 0;
                let dc = if use_window {
                    GetDC(Some(input))
                } else {
                    HDC(w.0 as _)
                };
                let saved = SaveDC(dc);
                if saved != 0 {
                    let font = SendMessageW(input, WM_GETFONT, None, None);
                    SelectObject(dc, HGDIOBJ(font.0 as _));
                    SetTextColor(dc, bgr(p.secondary));
                    SetBkMode(dc, TRANSPARENT);
                    let mut bounds = RECT::default();
                    let _ = GetClientRect(input, &mut bounds);
                    bounds.left += 2;
                    DrawTextW(
                        dc,
                        &mut "查找当前文档".encode_utf16().collect::<Vec<_>>(),
                        &mut bounds,
                        DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS,
                    );
                    let _ = RestoreDC(dc, saved);
                }
                if use_window {
                    ReleaseDC(Some(input), dc);
                }
            }
            WM_NCDESTROY => COMPOSING.set(false),
            _ => {}
        }
        result
    }
}

fn paint(item: &DRAWITEMSTRUCT, p: Palette) {
    let id = item.CtlID as u16;
    let active =
        item.itemState.0 & (ODS_SELECTED.0 | ODS_FOCUS.0) != 0 || HOT.get() == item.hwndItem;
    let enabled = item.itemState.0 & ODS_DISABLED.0 == 0;
    let dc = item.hDC;
    let area = item.rcItem;
    let (w, h) = (area.right, area.bottom);
    let dpi = unsafe { GetDpiForWindow(item.hwndItem) }.max(96) as i32;
    let px = |n: i32| (n * dpi + 48) / 96;
    let bg = card(p);
    let pill = surface(p, false);
    let hovered = if active && enabled {
        mix(bg, p.foreground, 20)
    } else {
        bg
    };
    unsafe {
        let saved = SaveDC(dc);
        if saved == 0 {
            return;
        }
        let font = SendMessageW(item.hwndItem, WM_GETFONT, None, None);
        if font.0 != 0 {
            SelectObject(dc, HGDIOBJ(font.0 as _));
        }
        SetBkMode(dc, TRANSPARENT);
        let mut buf = [0; 256];
        let count = GetWindowTextW(item.hwndItem, &mut buf) as usize;
        let label = String::from_utf16_lossy(&buf[..count]);
        let text = |value: &str, mut bounds: RECT, color: u32, align: DRAW_TEXT_FORMAT| {
            if value.is_empty() {
                return;
            }
            SetTextColor(dc, bgr(color));
            DrawTextW(
                dc,
                &mut value.encode_utf16().collect::<Vec<_>>(),
                &mut bounds,
                align | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS,
            );
        };
        match id {
            BACK_COMPARE => comparison::paint(item, p, &label, dpi),
            STATUS => {
                capsule(item.hwndItem, dc, area, px(4), p, false, active);
                let mono = CreateFontW(
                    -px(12),
                    0,
                    0,
                    0,
                    400,
                    0,
                    0,
                    0,
                    DEFAULT_CHARSET,
                    OUT_DEFAULT_PRECIS,
                    CLIP_DEFAULT_PRECIS,
                    CLEARTYPE_QUALITY,
                    0,
                    w!("Consolas"),
                );
                let prior = SelectObject(dc, mono.into());
                text(&label, area, p.foreground, DT_CENTER);
                SelectObject(dc, prior);
                let _ = DeleteObject(mono.into());
            }
            BACK_SEARCH => {
                panel(dc, area, px(10), px(6), p.background, bg, p.separator);
                // The search field and count share a single focus border.
                let field = rect(px(12), px(12), w - px(119), h - px(24));
                let focused = GetDlgCtrlID(GetFocus()) == INPUT as i32;
                let line = if focused {
                    mix(p.separator, p.accent, 107)
                } else {
                    p.separator
                };
                panel(dc, field, px(6), 0, bg, p.background, line);
            }
            BACK_NOTICE => capsule(item.hwndItem, dc, area, px(4), p, false, false),
            BACK_INFO => {
                panel(dc, area, px(12), px(6), p.background, bg, p.separator);
                let x = px(17);
                let mut top = px(16);
                for line in label.lines().filter(|line| !line.is_empty()) {
                    let bounds = rect(x, top, w - 2 * x, px(17));
                    if let Some((key, value)) = line.split_once('　') {
                        text(key, bounds, p.secondary, DT_LEFT);
                        text(value, bounds, p.foreground, DT_RIGHT);
                    } else {
                        if top > px(16) {
                            SetDCBrushColor(dc, bgr(p.separator));
                            FillRect(
                                dc,
                                &rect(x, top, w - 2 * x, 1),
                                HBRUSH(GetStockObject(DC_BRUSH).0),
                            );
                            top += px(8);
                        }
                        text(line, rect(x, top, w - 2 * x, px(17)), p.foreground, DT_LEFT);
                    }
                    top += px(23);
                }
            }
            PREVIOUS | NEXT | CLOSE => {
                panel(dc, area, px(5), 0, bg, hovered, hovered);
                let ink = if !enabled {
                    mix(bg, p.secondary, 92)
                } else if active {
                    p.foreground
                } else {
                    p.secondary
                };
                let name = match id {
                    PREVIOUS => "document-find-prev",
                    NEXT => "document-find-next",
                    _ => "document-find-close",
                };
                let s = px(15);
                icon(dc, name, rect((w - s) / 2, (h - s) / 2, s, s), hovered, ink);
            }
            COUNT => {
                panel(dc, area, 0, 0, p.background, p.background, p.background);
                text(&label, area, p.secondary, DT_RIGHT);
            }
            NOTICE => {
                panel(dc, area, 0, 0, pill, pill, pill);
                let ink = if IMPORTANT.get() {
                    Level::Important
                } else {
                    Level::Warning
                }
                .color();
                let d = px(6);
                panel(dc, rect(0, (h - d) / 2, d, d), d / 2, 0, pill, ink, ink);
                text(
                    &label,
                    rect(px(12), 0, w - px(12), h),
                    p.foreground,
                    DT_LEFT,
                );
            }
            UPDATE | IGNORE | DETAILS => {
                let level = if id == UPDATE {
                    if active { 42 } else { 23 }
                } else if active {
                    18
                } else {
                    0
                };
                let fill = mix(pill, p.accent, level);
                panel(dc, area, px(5), 0, pill, fill, fill);
                let ink = if !enabled {
                    mix(fill, p.secondary, 120)
                } else if id == UPDATE {
                    p.accent
                } else {
                    p.secondary
                };
                text(&label, area, ink, DT_CENTER);
            }
            PLACE => {
                panel(dc, area, px(5), 0, bg, hovered, hovered);
                text("显示位置", area, p.secondary, DT_LEFT);
                text(&label, rect(0, 0, w - px(15), h), p.foreground, DT_RIGHT);
                let s = px(12);
                icon(
                    dc,
                    "chevron-down",
                    rect(w - s, (h - s) / 2, s, s),
                    hovered,
                    p.secondary,
                );
            }
            _ => {
                panel(dc, area, px(6), 0, p.background, hovered, p.separator);
                let ink = match id {
                    OVERWRITE if enabled => 0xdc2626,
                    CHANGED | REFRESH => p.accent,
                    _ if enabled => p.foreground,
                    _ => p.secondary,
                };
                text(&label, area, ink, DT_CENTER);
            }
        }
        let _ = RestoreDC(dc, saved);
    }
}

pub unsafe fn message(window: HWND, msg: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
    if let Some(result) = unsafe { notices::message(window, msg, w, l) } {
        return Some(result);
    }
    if let Some(result) = toolbar::message(window, msg, w, l, COLORS.get()) {
        return Some(result);
    }
    let post = |cmd: u16, tag: LPARAM| unsafe {
        let _ = PostMessageW(Some(window), COMMAND, WPARAM(cmd as usize), tag);
    };
    unsafe {
        match msg {
            WM_TIMER if w.0 == TIMER => {
                let _ = KillTimer(Some(window), TIMER);
                post(RESCAN, LPARAM(0));
            }
            WM_ACTIVATEAPP if w.0 != 0 => {
                post(CHECK, LPARAM(0));
                return None;
            }
            WM_COMMAND if l.0 != 0 => {
                let id = w.0 as u16;
                let notification = (w.0 >> 16) as u32;
                if id == INPUT && notification == EN_CHANGE && !COMPOSING.get() {
                    post(INPUT, LPARAM(0));
                } else if id == PLACE && notification == BN_CLICKED {
                    post(
                        PIN_HEADER,
                        LPARAM(GetWindowLongPtrW(HWND(l.0 as _), GWLP_USERDATA)),
                    );
                } else if (STATUS..=LAST).contains(&id) && notification == BN_CLICKED {
                    post(id, LPARAM(GetWindowLongPtrW(HWND(l.0 as _), GWLP_USERDATA)));
                } else {
                    return None;
                }
            }
            WM_DRAWITEM
                if l.0 != 0 && matches!(w.0 as u16,STATUS..=LAST | BACK_SEARCH..=BACK_COMPARE) =>
            {
                paint(&*(l.0 as *const DRAWITEMSTRUCT), COLORS.get()?);
                return Some(LRESULT(1));
            }
            WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT
                if l.0 != 0
                    && matches!(
                        GetDlgCtrlID(HWND(l.0 as _)) as u16,
                        INFO | INPUT | LEFT | RIGHT
                    ) =>
            {
                let colors = COLORS.get()?;
                let dc = HDC(w.0 as _);
                let background = match GetDlgCtrlID(HWND(l.0 as _)) as u16 {
                    INPUT | LEFT | RIGHT => colors.background,
                    INFO => card(colors),
                    _ => colors.chrome,
                };
                SetTextColor(dc, bgr(colors.foreground));
                SetBkColor(dc, bgr(background));
                SetDCBrushColor(dc, bgr(background));
                return Some(LRESULT(GetStockObject(DC_BRUSH).0 as isize));
            }
            _ => return None,
        }
    }
    Some(LRESULT(0))
}

#[derive(Default)]
struct Controls {
    handles: Vec<HWND>,
    font: HFONT,
    dpi: i32,
}

// Find is an overlay. Growing its result count should never reformat the
// document, move the selection, or invalidate an in-progress IME session.
#[derive(Clone, Copy)]
struct SearchArea {
    left: i32,
    right: i32,
    top: i32,
    tag: isize,
}

impl Controls {
    fn position(&self, id: u16, x: i32, y: i32, w: i32, h: i32, tag: isize) {
        let px = |n: i32| n * self.dpi / 96;
        let hwnd = self.get(id);
        unsafe {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, tag);
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_TOP),
                px(x),
                px(y),
                px(x + w.max(1)) - px(x),
                px(y + h.max(1)) - px(y),
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
            let _ = InvalidateRect(Some(hwnd), None, true);
        }
    }

    fn search(&self, area: SearchArea, digits: usize) {
        let SearchArea {
            left,
            right,
            top: y,
            tag,
        } = area;
        let field = (right * 34 / 100).clamp(96, 172);
        let count = if digits == 0 {
            0
        } else {
            (digits as i32 * 7 + 6).min((right - left - 192).clamp(40, 156))
        };
        let width = (field + count + 109).min(right - left - 24);
        let x = right - 12 - width;
        self.position(BACK_SEARCH, x - 6, y - 6, width + 12, 51, tag);
        self.position(
            INPUT,
            x + 14,
            y + 11,
            (width - 120 - count).max(40),
            18,
            tag,
        );
        if count > 0 {
            self.position(COUNT, right - 119 - count, y + 10, count, 20, tag);
        } else {
            unsafe {
                let _ = ShowWindow(self.get(COUNT), SW_HIDE);
            }
        }
        for (i, id) in [PREVIOUS, NEXT, CLOSE].into_iter().enumerate() {
            self.position(
                id,
                right - 109 + i as i32 * 31 + if id == CLOSE { 2 } else { 0 },
                y + 6,
                27,
                27,
                tag,
            );
        }
    }

    fn install(&mut self, window: HWND, dpi: i32) -> Result<()> {
        unsafe {
            for id in (STATUS..=LAST)
                .chain(BACK_SEARCH..=BACK_COMPARE)
                .skip(self.handles.len())
            {
                let (class, style) = match id {
                    LEFT | RIGHT => (
                        windows::Win32::UI::Controls::RichEdit::MSFTEDIT_CLASS,
                        WINDOW_STYLE((ES_MULTILINE | ES_READONLY | ES_AUTOVSCROLL) as u32),
                    ),
                    INFO => (
                        w!("EDIT"),
                        WINDOW_STYLE((ES_MULTILINE | ES_READONLY | ES_AUTOVSCROLL) as u32),
                    ),
                    INPUT => (w!("EDIT"), WINDOW_STYLE(ES_AUTOHSCROLL as u32)),
                    BACK_SEARCH..=BACK_INFO => (
                        w!("BUTTON"),
                        WS_DISABLED | WINDOW_STYLE(BS_OWNERDRAW as u32),
                    ),
                    _ => (w!("BUTTON"), WINDOW_STYLE(BS_OWNERDRAW as u32)),
                };
                let label = match id {
                    PREVIOUS => "上一处匹配（Shift+Enter）",
                    NEXT => "下一处匹配（Enter）",
                    CLOSE => "关闭查找（Esc）",
                    OVERWRITE => "覆盖更新",
                    SAVE_AS => "另存为…",
                    EDIT_PROPERTY => "编辑属性",
                    IGNORE => "忽略",
                    REFRESH => "刷新对比",
                    CHANGED => "源文件再次变化",
                    _ => "",
                };
                let hwnd = CreateWindowExW(
                    WINDOW_EX_STYLE::default(),
                    class,
                    &HSTRING::from(label),
                    WS_CHILD | WS_CLIPSIBLINGS | style,
                    0,
                    0,
                    0,
                    0,
                    Some(window),
                    Some(HMENU(id as usize as _)),
                    None,
                    None,
                )?;
                self.handles.push(hwnd);
                if id == INPUT {
                    SendMessageW(hwnd, EM_SETLIMITTEXT, Some(WPARAM(1023)), None);
                    let _ = SetWindowSubclass(hwnd, Some(find_input), 1, window.0 as usize);
                } else if matches!(id, COUNT | NOTICE | CHANGED) {
                    let _ = EnableWindow(hwnd, false);
                }
            }
            if self.dpi != dpi {
                self.dpi = dpi;
                let new = CreateFontW(
                    -12 * dpi / 96,
                    0,
                    0,
                    0,
                    400,
                    0,
                    0,
                    0,
                    DEFAULT_CHARSET,
                    OUT_DEFAULT_PRECIS,
                    CLIP_DEFAULT_PRECIS,
                    CLEARTYPE_QUALITY,
                    0,
                    w!("Microsoft YaHei UI"),
                );
                for h in &self.handles {
                    SendMessageW(*h, WM_SETFONT, Some(WPARAM(new.0 as usize)), None);
                }
                if !self.font.is_invalid() {
                    let _ = DeleteObject(self.font.into());
                }
                self.font = new;
            }
        }
        Ok(())
    }

    fn get(&self, id: u16) -> HWND {
        self.handles[index(id)]
    }

    fn label(&self, id: u16, label: &str) {
        unsafe {
            let _ = SetWindowTextW(self.get(id), &HSTRING::from(label));
        }
    }

    fn hide(&self) {
        for hwnd in &self.handles {
            unsafe {
                let _ = ShowWindow(*hwnd, SW_HIDE);
            }
        }
    }
}

impl Drop for Controls {
    fn drop(&mut self) {
        unsafe {
            for child in &self.handles {
                if IsWindow(Some(*child)).as_bool() {
                    let _ = DestroyWindow(*child);
                }
            }
            if !self.font.is_invalid() {
                let _ = DeleteObject(self.font.into());
            }
        }
    }
}

#[derive(PartialEq, Eq, Default)]
enum Info {
    #[default]
    Closed,
    Hover,
    Status,
    Header,
}

pub struct Dock {
    window: HWND,
    pub toolbar: Toolbar,
    controls: Controls,
    info: Info,
    find: Find,
    search_area: Option<SearchArea>,
    selection: selection::Counter,
    show_header: bool,
    show_status: bool,
    pub comparing: bool,
    comparison_palette: Option<Palette>,
    pub conflict: bool,
    pub stale: bool,
    pub busy: bool,
    pub tag: isize,
}

impl Dock {
    pub fn new(window: HWND) -> Self {
        Self {
            window,
            toolbar: Toolbar::default(),
            controls: Controls::default(),
            info: Info::Closed,
            find: Find::default(),
            search_area: None,
            selection: selection::Counter::default(),
            show_header: registry::read(registry::KEY, w!("PropertiesAtTop")) == Some(1),
            show_status: registry::read(registry::KEY, w!("HideStatus")) != Some(1),
            comparing: false,
            comparison_palette: None,
            conflict: false,
            stale: false,
            busy: false,
            tag: 1,
        }
    }

    pub fn checks(&self, menu: HMENU, reading: bool) {
        unsafe {
            for (index, id, on) in [
                (1, CASE, self.find.flags.contains(FR_MATCHCASE)),
                (1, WORD, self.find.flags.contains(FR_WHOLEWORD)),
                (2, PIN_HEADER, self.show_header),
                (2, HIDE_STATUS, self.show_status),
            ] {
                CheckMenuItem(
                    GetSubMenu(menu, index),
                    id.into(),
                    if on { MF_CHECKED } else { MF_UNCHECKED }.0,
                );
            }
            let _ = EnableMenuItem(
                GetSubMenu(menu, 2),
                STATUS.into(),
                if reading { MF_ENABLED } else { MF_GRAYED },
            );
        }
    }

    pub fn changed(&mut self) {
        self.tag = self.tag.wrapping_add(1);
        self.busy = false;
        // A second save invalidates the choice, not the text being reviewed.
        self.stale = self.comparing;
    }

    pub fn close_comparison(&mut self) {
        self.comparing = false;
        self.comparison_palette = None;
        self.conflict = false;
        self.changed();
        if self.controls.handles.len() == TOTAL {
            for id in [LEFT, RIGHT] {
                self.controls.label(id, "");
            }
        }
    }

    pub fn reset(&mut self) {
        self.close_comparison();
        self.info = Info::Closed;
        let flags = self.find.flags;
        self.find = Find::default();
        self.find.flags = flags;
        self.search_area = None;
        self.selection = selection::Counter::default();
        self.controls.hide();
        self.toolbar.hide();
        RESERVED.set(None);
        if let Ok(reader) = text::reader(self.window) {
            text::resize(self.window, reader);
        }
    }

    fn focus(&self) {
        unsafe {
            if let Ok(child) = text::reader(self.window) {
                let _ = SetFocus(Some(child));
            }
        }
    }

    pub fn compare(&mut self, current: &str, disk: &str) {
        self.busy = false;
        self.comparing = true;
        self.stale = false;
        self.info = Info::Closed;
        if let Some(p) = COLORS.get() {
            self.comparison_palette = Some(p);
            for (id, body) in [(LEFT, current), (RIGHT, disk)] {
                comparison::populate(self.controls.get(id), body, p, id == RIGHT);
            }
        }
    }

    fn details(&self, view: &View, doc: &ReadingDocument, prefs: Preferences) -> String {
        let mut lines = Vec::new();
        if self.info != Info::Header {
            let width = if prefs.width == 0 {
                "全宽".into()
            } else {
                format!("{} px", prefs.width)
            };
            let mode = if view.instant() {
                "即时编辑"
            } else if view.editable {
                "源码编辑"
            } else if view.source() {
                "只读源码"
            } else {
                "阅读"
            };
            lines.push(format!("文档状态\r\n\r\n预计阅读　约 {} 分钟\r\n当前模式　{}\r\n文档宽度　{}\r\n编码格式　{}",
                view.characters.div_ceil(350).max(1),mode,width,doc.format_label()));
        }
        if self.info == Info::Header || !self.show_header {
            lines.push("YAML 属性".into());
            if doc.properties.is_empty() {
                lines.push("暂无文档属性".into());
            }
            for p in &doc.properties {
                let value = if p.kind == 1 {
                    p.value
                        .lines()
                        .map(|tag| format!("#{tag}"))
                        .collect::<Vec<_>>()
                        .join("   ")
                } else {
                    p.value.replace('\n', "\r\n")
                };
                lines.push(format!("{}　　{}", p.key, value));
            }
        }
        lines.join("\r\n\r\n")
    }

    pub fn layout(
        &mut self,
        view: &View,
        doc: &ReadingDocument,
        prefs: Preferences,
        notice: Option<Revision>,
    ) -> Result<()> {
        let prior_insets = insets(self.window);
        let (pinned, floating) = self.toolbar.reserved(view);
        RESERVED.set(Some((self.window, pinned, floating)));
        let mut rect = RECT::default();
        let dpi = unsafe {
            GetClientRect(self.window, &mut rect)?;
            GetDpiForWindow(self.window).max(96) as i32
        };
        let details =
            (self.info != Info::Closed && !self.comparing).then(|| self.details(view, doc, prefs));
        let c = &mut self.controls;
        let palette = prefs.theme.palette(prefs.system_dark());
        COLORS.set(Some(palette));
        c.install(self.window, dpi)?;
        if self.comparing && self.comparison_palette != Some(palette) {
            for id in [LEFT, RIGHT] {
                comparison::recolor(c.get(id), palette, id == RIGHT);
            }
            self.comparison_palette = Some(palette);
        }
        let top = crate::host::navigation::bar_height(self.window);
        let width = rect.right * 96 / dpi;
        let left = crate::host::navigation::side_margin(self.window).min((width - 292).max(0));
        let w = width - left;
        let h = rect.bottom * 96 / dpi - top;
        let mut visible = [false; TOTAL];
        let mut place = |id: u16, x: i32, y: i32, width: i32, height: i32| {
            visible[index(id)] = true;
            c.position(id, left + x, top + y, width, height, self.tag);
        };
        let bottom = h - 40;
        let focus = crate::host::navigation::focus_options();
        let show_status = focus.map_or(self.show_status, |opt| opt.1);
        let pending = (notice.is_some() || self.stale || self.conflict)
            && (focus.is_none() || show_status || self.comparing);
        if show_status {
            self.selection.update(view);
        }
        let (status_label, status_width) = self.selection.label(view.characters);
        let start = left + 14 + if show_status { status_width + 8 } else { 0 };
        let bar = self.toolbar.layout(
            self.window,
            view,
            dpi,
            self.tag,
            prefs,
            (!self.comparing).then_some(start),
        )?;
        self.search_area = self.find.visible.then_some(SearchArea {
            left,
            right: width,
            top: top + 8 + bar,
            tag: self.tag,
        });
        if !self.find.visible && self.show_header && !doc.properties.is_empty() {
            let caret = if self.info == Info::Header {
                "▾"
            } else {
                "▸"
            };
            c.label(
                HEADER,
                &format!("{caret}  文档属性  ·  {}", doc.properties.len()),
            );
            place(HEADER, 12, 9 + bar, 144, 27);
            if view.instant() && view.editable && !self.comparing && w >= 250 {
                place(EDIT_PROPERTY, 160, 9 + bar, 82, 27);
            }
        }
        let notice_start = start - left;
        let horizontal_end = self
            .toolbar
            .floating_left()
            .map_or(w - 14, |x| x - left - 8);
        let stacked = horizontal_end - notice_start < 260;
        let lift = if stacked {
            if self.toolbar.floating_left().is_some() {
                42
            } else {
                34
            }
        } else {
            0
        };
        let is_file = matches!(notice, Some(Revision::File(_)));
        for (id, enabled) in [
            (UPDATE, !self.stale && !self.busy && is_file),
            (OVERWRITE, !self.stale && !self.busy && is_file),
            (IGNORE, !self.stale && !self.busy),
            (
                REFRESH,
                self.stale && !self.busy && (is_file || notice.is_none()),
            ),
        ] {
            unsafe {
                let _ = EnableWindow(c.get(id), enabled);
            }
        }
        if show_status {
            c.label(STATUS, &status_label);
            place(STATUS, 10, bottom - 4, status_width + 8, 34);
        }
        if pending && !self.comparing {
            let x = if stacked { 14 } else { notice_start };
            let y = bottom - lift;
            let size = if self.busy {
                107
            } else if self.conflict {
                230
            } else if is_file || self.comparing {
                260
            } else {
                156
            };
            IMPORTANT.set(view.dirty || self.conflict);
            place(BACK_NOTICE, x - 4, y - 6, size + 8, 36);
            let x = x + 10;

            c.label(
                NOTICE,
                if self.busy {
                    "正在读取…"
                } else {
                    match notice {
                        Some(Revision::File(_)) => "源文件已更新",
                        Some(Revision::Missing) => "源文件已移除",
                        Some(Revision::Unreadable) => "文件暂不可读",
                        None => "源文件已还原",
                    }
                },
            );
            place(NOTICE, x, y + 2, 88, 20);
            if !self.busy && self.conflict {
                c.label(UPDATE, "抛弃当前");
                c.label(DETAILS, "取消");
                place(UPDATE, x + 94, y + 2, 66, 20);
                place(DETAILS, x + 166, y + 2, 44, 20);
            } else if !self.busy {
                c.label(UPDATE, "更新");
                place(
                    IGNORE,
                    x + if is_file || self.comparing { 137 } else { 94 },
                    y + 2,
                    37,
                    20,
                );
                if is_file || self.comparing {
                    place(UPDATE, x + 94, y + 2, 37, 20);
                    c.label(
                        DETAILS,
                        if self.comparing {
                            "关闭详情"
                        } else {
                            "查看详情"
                        },
                    );
                    place(DETAILS, x + 180, y + 2, 60, 20);
                }
            }
        }
        if self.comparing {
            let name = doc.path().file_name().unwrap_or_default().to_string_lossy();
            comparison::layout(c, &name, (w, h), self.stale, self.conflict, &mut place);
        } else if let Some(details) = details {
            let header = self.info == Info::Header;
            let (summary, properties) = details
                .split_once("YAML 属性")
                .map_or((details.as_str(), ""), |(state, yaml)| (state, yaml.trim()));
            let properties_visible = !properties.is_empty();
            let state_height = if header { 0 } else { 115 };
            let property_offset = 10 + state_height + if header { 23 } else { 31 };
            let property_height = if properties_visible {
                (properties.lines().count() as i32 * 18 + 4).clamp(22, 260)
            } else {
                0
            };
            let height = if properties_visible {
                property_offset + property_height + 41
            } else {
                state_height + 53
            };
            let height = height.min(h - 70 - bar).max(64);
            let width = (w - 28).min(if header { 600 } else { 226 });
            let y = if header {
                42 + bar
            } else {
                bottom - height - 6
            };
            c.label(
                BACK_INFO,
                &format!(
                    "{summary}{}",
                    if properties_visible {
                        "YAML 属性"
                    } else {
                        ""
                    }
                ),
            );
            place(BACK_INFO, 8, y - 6, width + 12, height + 12);
            if properties_visible {
                c.label(INFO, properties);
                place(
                    INFO,
                    25,
                    y + property_offset,
                    width - 22,
                    height - property_offset - 41,
                );
            }
            c.label(
                PLACE,
                if self.show_header {
                    "文档顶部"
                } else {
                    "状态胶囊"
                },
            );
            place(PLACE, 25, y + height - 33, width - 22, 23);
        }
        if !self.comparing
            && let Some(area) = self.search_area
        {
            c.search(area, self.find.label().len());
            for id in [BACK_SEARCH, INPUT, COUNT, PREVIOUS, NEXT, CLOSE] {
                visible[index(id)] = true;
            }
        }
        for (h, show) in c.handles.iter().zip(visible) {
            if !show {
                unsafe {
                    if GetFocus() == *h
                        && let Ok(reader) = text::reader(self.window)
                    {
                        let _ = SetFocus(Some(reader));
                    }
                    let _ = ShowWindow(*h, SW_HIDE);
                }
            }
        }
        if prior_insets != insets(self.window)
            && let Ok(child) = text::reader(self.window)
        {
            text::resize(self.window, child);
        }
        let (x, right) = if stacked {
            (left + 14, width - 14)
        } else {
            (start, left + horizontal_end)
        };
        if self.comparing {
            notices::obscure(self.window);
            return Ok(());
        }
        notices::layout(
            self.window,
            prefs.theme.palette(prefs.system_dark()),
            dpi,
            x,
            top + h - 20 - lift - if pending { 28 } else { 0 },
            right - x,
        );
        Ok(())
    }

    pub fn pointer(&mut self, msg: &MSG) -> bool {
        self.toolbar.pointer(msg);
        if self.controls.handles.len() != TOTAL {
            return false;
        }
        if msg.message == WM_MOUSEMOVE {
            let hovered = if self.controls.handles.contains(&msg.hwnd) {
                msg.hwnd
            } else {
                HWND::default()
            };
            let previous = HOT.replace(hovered);
            if previous != hovered {
                for hwnd in [hovered, previous].into_iter().filter(|h| !h.is_invalid()) {
                    unsafe {
                        let _ = InvalidateRect(Some(hwnd), None, false);
                    }
                }
            }
        }
        if self.comparing {
            return false;
        }
        let hit = |id| self.controls.get(id) == msg.hwnd;
        if hit(PLACE) || hit(BACK_INFO) {
            return false;
        }
        let old = &self.info;
        if msg.message == WM_MOUSEMOVE {
            if hit(STATUS) && *old == Info::Closed {
                self.info = Info::Hover;
            } else if *old == Info::Hover && !hit(STATUS) && !hit(INFO) {
                let mut rect = RECT::default();
                if unsafe { GetWindowRect(self.controls.get(BACK_INFO), &mut rect) }.is_ok()
                    && msg.pt.x >= rect.left
                    && msg.pt.x < rect.right
                    && msg.pt.y >= rect.top
                    && msg.pt.y < rect.bottom + 16
                {
                    return false;
                }
                self.info = Info::Closed;
            } else {
                return false;
            }
        } else if msg.message == WM_LBUTTONDOWN
            && *old != Info::Closed
            && !hit(INFO)
            && !hit(STATUS)
            && !hit(HEADER)
        {
            self.info = Info::Closed;
        } else {
            return false;
        }
        true
    }

    pub fn invalidate_search(&mut self) -> bool {
        self.selection = selection::Counter::default();
        // Do not restore the selection captured before a real text edit.
        if self.find.visible {
            let flags = self.find.flags;
            self.find = Find::default();
            self.find.flags = flags;
            return true;
        }
        false
    }

    pub fn selection_changed(&mut self, view: &View) -> bool {
        crate::host::navigation::focus_options().map_or(self.show_status, |options| options.1)
            && !view.composing()
            && self.selection.update(view)
    }

    pub fn keyboard(&self, msg: &MSG) -> bool {
        if notices::wheel(msg) {
            return true;
        }
        if msg.message != WM_KEYDOWN || self.controls.handles.len() != TOTAL {
            return false;
        }
        unsafe {
            let key = VIRTUAL_KEY(msg.wParam.0 as u16);
            let post = |cmd: u16| {
                let _ = PostMessageW(
                    Some(self.window),
                    COMMAND,
                    WPARAM(cmd as usize),
                    LPARAM(self.tag),
                );
                true
            };
            let focused = GetFocus();
            let input = focused == self.controls.get(INPUT);
            if input && COMPOSING.get() {
                return false;
            }
            let ctrl = GetKeyState(VK_CONTROL.0 as i32) < 0;
            let shift = GetKeyState(VK_SHIFT.0 as i32) < 0;
            if key == VK_ESCAPE
                && (self.find.visible || self.info != Info::Closed || self.comparing)
            {
                return post(CLOSE);
            }
            if input && key == VK_RETURN && !ctrl {
                return post(if shift { FIND_PREVIOUS } else { FIND_NEXT });
            }
            if matches!(key, VK_A | VK_C)
                && ctrl
                && [INPUT, LEFT, RIGHT, INFO]
                    .iter()
                    .any(|id| self.controls.get(*id) == focused)
            {
                if key == VK_A {
                    SendMessageW(focused, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
                } else {
                    SendMessageW(focused, WM_COPY, None, None);
                }
                return true;
            }
            if key == VK_TAB && !ctrl {
                if focused == self.window || text::reader(self.window).ok() == Some(focused) {
                    return true;
                }
                let mut buttons = vec![];
                let id = GetDlgCtrlID(focused) as u16;
                let scope: &[u16] = match id {
                    INPUT | PREVIOUS | NEXT | CLOSE => &[INPUT, PREVIOUS, NEXT, CLOSE],
                    HEADER | EDIT_PROPERTY | INFO | PLACE | STATUS if self.info != Info::Closed => {
                        &[HEADER, EDIT_PROPERTY, INFO, PLACE, STATUS]
                    }
                    LEFT | RIGHT | UPDATE | IGNORE | DETAILS | REFRESH | OVERWRITE | SAVE_AS => &[
                        LEFT, RIGHT, UPDATE, IGNORE, DETAILS, REFRESH, OVERWRITE, SAVE_AS,
                    ],
                    _ => &[],
                };
                for &id in scope {
                    let handle = self.controls.get(id);
                    if IsWindowVisible(handle).as_bool() && IsWindowEnabled(handle).as_bool() {
                        buttons.push(handle);
                    }
                }
                if buttons.is_empty() {
                    notices::buttons(self.window, &mut buttons);
                }
                if let Some(i) = buttons.iter().position(|h| *h == focused) {
                    let n = buttons.len();
                    let _ = SetFocus(Some(buttons[(i + if shift { n - 1 } else { 1 }) % n]));
                    return true;
                }
            }
            if key == VK_RETURN
                && !ctrl
                && [
                    PREVIOUS,
                    NEXT,
                    CLOSE,
                    HEADER,
                    EDIT_PROPERTY,
                    STATUS,
                    PLACE,
                    UPDATE,
                    IGNORE,
                    DETAILS,
                    REFRESH,
                    OVERWRITE,
                    SAVE_AS,
                ]
                .iter()
                .any(|id| self.controls.get(*id) == focused)
            {
                SendMessageW(focused, BM_CLICK, None, None);
                return true;
            }
        }
        false
    }

    fn query(&self) -> Vec<u16> {
        let mut text = vec![0; 1024];
        let n = unsafe { GetWindowTextW(self.controls.get(INPUT), &mut text) };
        text.truncate(n as usize + 1);
        text
    }

    pub fn toggle_preference(&mut self, cmd: u16) {
        match cmd {
            PIN_HEADER => {
                self.show_header = !self.show_header;
                registry::write(w!("PropertiesAtTop"), self.show_header.into());
                self.info = Info::Closed;
            }
            HIDE_STATUS => {
                self.show_status = !self.show_status;
                registry::write(w!("HideStatus"), (!self.show_status).into());
                self.info = Info::Closed;
            }
            _ => unreachable!(),
        }
    }

    pub fn run(&mut self, cmd: u16, view: &View) {
        if self.controls.handles.len() != TOTAL {
            return;
        }
        let old_digits = self.find.label().len();
        match cmd {
            STATUS | HEADER => {
                if self.comparing {
                    self.close_comparison();
                }
                self.info = match (cmd, &self.info) {
                    (HEADER, Info::Header) | (STATUS, Info::Status) => Info::Closed,
                    (HEADER, _) => Info::Header,
                    _ => Info::Status,
                };
            }
            CLOSE => {
                if self.comparing {
                    self.close_comparison();
                } else if self.info != Info::Closed {
                    self.info = Info::Closed;
                } else {
                    self.find.close(view);
                }
                self.focus();
            }
            CASE | WORD => {
                self.find.flags.0 ^= if cmd == CASE {
                    FR_MATCHCASE.0
                } else {
                    FR_WHOLEWORD.0
                };
                if self.find.visible {
                    self.find.reset(view, self.query());
                }
            }
            FIND | FIND_NEXT | FIND_PREVIOUS | PREVIOUS | NEXT => {
                self.info = Info::Closed;
                if self.comparing {
                    self.close_comparison();
                }
                if !self.find.visible {
                    if cmd == FIND
                        && let Some(text) = view.selected_query()
                    {
                        self.controls.label(INPUT, &text);
                    }
                    self.find.open(view, self.query());
                } else if cmd != FIND {
                    self.find.advance(view, matches!(cmd, NEXT | FIND_NEXT));
                }
            }
            INPUT if self.find.visible => {
                // WM_SETTEXT emits EN_CHANGE too. Only a new value should
                // restart counting or move a match back to the first hit.
                let query = self.query();
                if self.find.has_term(&query) {
                    return;
                }
                self.find.reset(view, query);
            }
            _ => {}
        }
        if self.find.visible {
            if self.find.scan(view) {
                unsafe {
                    SetTimer(Some(self.window), TIMER, 16, None);
                }
            }
            let count = self.find.label();
            self.controls.label(COUNT, &count);
            if let Some(area) = self.search_area
                && count.len() != old_digits
                && matches!(cmd, INPUT | RESCAN | CHECK)
            {
                self.controls.search(area, count.len());
            }
            for id in [PREVIOUS, NEXT] {
                unsafe {
                    let _ = EnableWindow(self.controls.get(id), self.find.navigable());
                }
            }
        }
    }

    pub fn after_layout(&self, cmd: u16) {
        if self.find.visible && matches!(cmd, FIND | FIND_NEXT | FIND_PREVIOUS | PREVIOUS | NEXT) {
            unsafe {
                let input = self.controls.get(INPUT);
                let _ = SetFocus(Some(input));
                if cmd == FIND {
                    SendMessageW(input, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
                }
            }
        }
    }
}

#[cfg(test)]
pub fn check_hidden(window: HWND, view: &View, doc: &ReadingDocument) -> Result<()> {
    let mut dock = Dock::new(window);
    dock.show_header = false;
    dock.show_status = true;
    let prefs = Preferences::default();
    dock.layout(view, doc, prefs, None)?;
    let original_insets = insets(window);
    assert_eq!(
        original_insets.0,
        44 + crate::host::navigation::TOP_HEIGHT
            + if dock.toolbar.reserved(view).0 { 36 } else { 0 }
    );
    assert!(matches!(original_insets.1, 20 | 48));
    dock.run(STATUS, view);
    let details = dock.details(view, doc, prefs);
    assert!(details.contains("UTF-8") && details.contains("YAML 属性"));
    dock.layout(view, doc, prefs, None)?;
    view.set_selection(3..5);
    assert!(dock.selection_changed(view));
    assert_eq!(dock.selection.label(view.characters).0, "选中 2 字");
    view.set_selection(0..2);
    assert!(dock.selection_changed(view));
    assert_eq!(dock.selection.label(view.characters).0, "选中 1 字");
    view.set_selection(3..5);
    dock.run(FIND, view);
    dock.layout(view, doc, prefs, None)?;
    assert_eq!(insets(window), original_insets);
    let query = |text: &str| text.encode_utf16().chain([0]).collect::<Vec<_>>();
    assert_eq!(dock.query(), query("正文"));
    dock.run(INPUT, view);
    while dock.find.scan(view) {}
    assert_eq!(dock.find.label(), "1 / 1");
    for direction in [FIND_PREVIOUS, FIND_NEXT] {
        dock.run(direction, view);
        assert_eq!(dock.find.label(), "1 / 1");
    }
    let mut populated = RECT::default();
    unsafe {
        GetWindowRect(dock.controls.get(BACK_SEARCH), &mut populated)?;
    }
    dock.controls.label(INPUT, "");
    dock.run(INPUT, view);
    let mut empty = RECT::default();
    unsafe {
        GetWindowRect(dock.controls.get(BACK_SEARCH), &mut empty)?;
        assert!(!IsWindowEnabled(dock.controls.get(NEXT)).as_bool());
    }
    assert_eq!(populated.right, empty.right);
    assert!(populated.left < empty.left);
    assert_eq!(insets(window), original_insets);
    dock.controls.label(INPUT, "🧭");
    dock.run(INPUT, view);
    while dock.find.scan(view) {}
    assert_eq!(view.selection(), 0..2);
    view.set_selection(3..5);
    dock.run(INPUT, view);
    assert_eq!(view.selection(), 3..5);
    dock.run(FIND, view);
    assert_eq!(dock.query(), query("🧭"));
    dock.controls.label(INPUT, "unmatched");
    dock.run(INPUT, view);
    while dock.find.scan(view) {}
    assert_eq!(dock.find.label(), "0 / 0");
    assert_eq!(view.selection(), 3..5);
    dock.controls.label(INPUT, "🧭");
    dock.run(INPUT, view);
    while dock.find.scan(view) {}
    dock.run(CLOSE, view);
    assert_eq!(view.selection(), 3..5);
    for selection in [3..3, 0..5] {
        view.set_selection(selection.clone());
        dock.run(FIND, view);
        assert_eq!(dock.query(), query("🧭"));
        dock.run(CLOSE, view);
        assert_eq!(view.selection(), selection);
    }
    dock.compare("旧文档", "新文档");
    dock.layout(view, doc, prefs, Some(Revision::File(1)))?;
    assert!(dock.comparing && !dock.stale);
    let contents = |dock: &Dock, id| {
        let mut text = [0; 64];
        let n = unsafe { GetWindowTextW(dock.controls.get(id), &mut text) } as usize;
        String::from_utf16_lossy(&text[..n])
    };
    // Only comparison panes are visible in this hidden fixture.
    assert!(text::reader(window).is_err());
    let before = contents(&dock, RIGHT);
    dock.changed();
    dock.layout(view, doc, prefs, Some(Revision::File(2)))?;
    assert!(dock.comparing && dock.stale);
    assert_eq!(contents(&dock, RIGHT), before);
    let enabled = |dock: &Dock, id| unsafe { IsWindowEnabled(dock.controls.get(id)).as_bool() };
    assert!(!enabled(&dock, UPDATE) && !enabled(&dock, IGNORE) && enabled(&dock, REFRESH));
    dock.compare("旧文档", "再次修改");
    dock.layout(view, doc, prefs, Some(Revision::File(2)))?;
    assert!(dock.comparing && !dock.stale);
    assert!(enabled(&dock, UPDATE) && enabled(&dock, IGNORE));
    assert!(contents(&dock, RIGHT).contains("再次修改"));
    dock.conflict = true;
    dock.layout(view, doc, prefs, Some(Revision::File(3)))?;
    assert!(enabled(&dock, OVERWRITE));
    dock.changed();
    dock.layout(view, doc, prefs, Some(Revision::File(4)))?;
    assert!(!enabled(&dock, OVERWRITE) && !enabled(&dock, UPDATE));
    assert!(enabled(&dock, SAVE_AS));
    dock.reset();
    assert!(!dock.comparing && !dock.find.visible);
    assert_eq!(insets(window), original_insets);
    Ok(())
}
