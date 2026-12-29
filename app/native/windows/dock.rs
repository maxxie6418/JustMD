//! Sibling controls stay native (selection, IME and copy). The window
//! procedure can paint them without borrowing the host or its document.
use crate::{
    external::Revision,
    find::Find,
    host::{COMMAND, FIND, FIND_NEXT, FIND_PREVIOUS},
    preferences::{Preferences, registry},
    text::{self, View, bgr},
    toolbar::{self, Toolbar},
};
use justmd_native::{ReadingDocument, appearance::Palette};
use std::cell::Cell;
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        UI::{
            Controls::{
                DRAWITEMSTRUCT,
                Dialogs::{FR_MATCHCASE, FR_WHOLEWORD},
                EM_SETCUEBANNER, EM_SETLIMITTEXT, EM_SETSEL, ODS_DISABLED, ODS_FOCUS, ODS_SELECTED,
            },
            HiDpi::GetDpiForWindow,
            Input::KeyboardAndMouse::*,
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
const TIMER: usize = 0x5271;

thread_local! {
    static COLORS: Cell<Option<Palette>> = const { Cell::new(None) };
}

pub fn insets(parent: HWND) -> (i32, i32) {
    let visible = |id: u16| unsafe {
        GetDlgItem(Some(parent), id as i32)
            .is_ok_and(|hwnd| GetWindowLongPtrW(hwnd, GWL_STYLE) & WS_VISIBLE.0 as isize != 0)
    };
    let mut top = if visible(INPUT) || visible(HEADER) {
        46
    } else {
        26
    };
    let mut bottom = if visible(NOTICE) || visible(STATUS) {
        48
    } else {
        26
    };
    if visible(toolbar::FLOATING) {
        top += 36;
    } else if visible(toolbar::TOP) {
        // Reserve the same space before and after the drawer moves, or a
        // new source-file notice would scroll the current paragraph.
        bottom = 96;
    }
    (top + crate::host::navigation::bar_height(parent), bottom)
}

fn paint(item: &DRAWITEMSTRUCT, p: Palette) {
    let id = item.CtlID as u16;
    let active = item.itemState.0 & (ODS_SELECTED.0 | ODS_FOCUS.0) != 0;
    let label = matches!(id, NOTICE | CHANGED | COUNT);
    let mut r = item.rcItem;
    let dc = item.hDC;
    unsafe {
        let saved = SaveDC(dc);
        if saved == 0 {
            return;
        }
        let mut buf = [0; 128];
        let n = GetWindowTextW(item.hwndItem, &mut buf) as usize;
        let brush = GetStockObject(DC_BRUSH);
        SetDCBrushColor(dc, bgr(p.background));
        FillRect(dc, &r, HBRUSH(brush.0));
        if !label {
            SelectObject(dc, brush);
            SelectObject(dc, GetStockObject(DC_PEN));
            SetDCPenColor(dc, bgr(if active { p.accent } else { p.separator }));
            SetDCBrushColor(dc, bgr(if active { p.separator } else { p.chrome }));
            let d = if id == STATUS { r.bottom } else { r.bottom / 2 };
            let _ = RoundRect(dc, r.left, r.top, r.right, r.bottom, d, d);
        }
        let font = SendMessageW(item.hwndItem, WM_GETFONT, None, None);
        if font.0 != 0 {
            SelectObject(dc, HGDIOBJ(font.0 as _));
        }
        let color = if !label && item.itemState.0 & ODS_DISABLED.0 != 0 {
            p.secondary
        } else if id == OVERWRITE || id == NOTICE && buf.starts_with(&['!' as u16]) {
            if p.background < p.foreground {
                0xff9690
            } else {
                0xbd3330
            }
        } else if matches!(id, UPDATE | NOTICE | CHANGED | REFRESH) {
            p.accent
        } else if id == COUNT {
            p.secondary
        } else {
            p.foreground
        };
        SetTextColor(dc, bgr(color));
        SetBkMode(dc, TRANSPARENT);
        DrawTextW(
            dc,
            &mut buf[..n],
            &mut r,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
        );
        let _ = RestoreDC(dc, saved);
    }
}

pub unsafe fn message(window: HWND, msg: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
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
                if id == INPUT && notification == EN_CHANGE {
                    post(INPUT, LPARAM(0));
                } else if (STATUS..=LAST).contains(&id) && notification == BN_CLICKED {
                    post(id, LPARAM(GetWindowLongPtrW(HWND(l.0 as _), GWLP_USERDATA)));
                } else {
                    return None;
                }
            }
            WM_DRAWITEM if l.0 != 0 && (STATUS..=LAST).contains(&(w.0 as u16)) => {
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
                SetTextColor(dc, bgr(colors.foreground));
                SetBkColor(dc, bgr(colors.chrome));
                SetDCBrushColor(dc, bgr(colors.chrome));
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

impl Controls {
    fn install(&mut self, window: HWND, dpi: i32) -> Result<()> {
        unsafe {
            for id in STATUS + self.handles.len() as u16..=LAST {
                let (class, style) = match id {
                    INFO | LEFT | RIGHT => (
                        w!("EDIT"),
                        WS_BORDER
                            | WS_VSCROLL
                            | WINDOW_STYLE((ES_MULTILINE | ES_READONLY | ES_AUTOVSCROLL) as u32),
                    ),
                    INPUT => (w!("EDIT"), WS_BORDER | WINDOW_STYLE(ES_AUTOHSCROLL as u32)),
                    _ => (w!("BUTTON"), WINDOW_STYLE(BS_OWNERDRAW as u32)),
                };
                let label = match id {
                    PREVIOUS => "↑",
                    NEXT => "↓",
                    CLOSE => "×",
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
                    SendMessageW(
                        hwnd,
                        EM_SETCUEBANNER,
                        Some(WPARAM(1)),
                        Some(LPARAM(w!("查找当前文档").as_ptr() as isize)),
                    );
                } else if matches!(id, COUNT | NOTICE | CHANGED) {
                    let _ = EnableWindow(hwnd, false);
                }
            }
            if self.dpi != dpi {
                self.dpi = dpi;
                let new = CreateFontW(
                    -13 * dpi / 96,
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
                    w!("Segoe UI"),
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
        self.handles[(id - STATUS) as usize]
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
    show_header: bool,
    show_status: bool,
    pub comparing: bool,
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
            show_header: registry::read(registry::KEY, w!("PropertiesAtTop")) == Some(1),
            show_status: registry::read(registry::KEY, w!("HideStatus")) != Some(1),
            comparing: false,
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
        self.conflict = false;
        self.changed();
        if self.controls.handles.len() == (LAST - STATUS + 1) as usize {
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
        self.controls.hide();
        self.toolbar.hide();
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
        for (id, title, s) in [(LEFT, "当前文档", current), (RIGHT, "磁盘文件", disk)] {
            self.controls.label(
                id,
                &format!(
                    "{title}\r\n\r\n{}",
                    s.replace("\r\n", "\n")
                        .replace('\r', "\n")
                        .replace('\n', "\r\n")
                ),
            );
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
        let mut rect = RECT::default();
        let dpi = unsafe {
            GetClientRect(self.window, &mut rect)?;
            GetDpiForWindow(self.window).max(96) as i32
        };
        let c = &mut self.controls;
        COLORS.set(Some(prefs.theme.palette(prefs.system_dark())));
        c.install(self.window, dpi)?;
        let px = |x: i32| x * dpi / 96;
        let top = crate::host::navigation::bar_height(self.window);
        let width = rect.right * 96 / dpi - 18;
        let left = crate::host::navigation::side_margin(self.window).min((width - 292).max(0));
        let w = width - left;
        let h = rect.bottom * 96 / dpi - top;
        let mut visible = [false; (LAST - STATUS + 1) as usize];
        let mut place = |id: u16, x: i32, y: i32, width: i32, height: i32| unsafe {
            visible[(id - STATUS) as usize] = true;
            let hwnd = c.get(id);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, self.tag);
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_TOP),
                px(x + left),
                px(y + top),
                px(width.max(1)),
                px(height.max(1)),
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
            let _ = InvalidateRect(Some(hwnd), None, true);
        };
        let bottom = h - 39;
        let pending = notice.is_some() || self.stale || self.conflict;
        let bar = self
            .toolbar
            .layout(self.window, view, dpi, self.tag, self.comparing, pending)?;
        if self.find.visible {
            let x = (w - 450).max(8);
            let count = (w / 4).clamp(66, 108);
            place(INPUT, x, 9 + bar, w - x - 105 - count, 26);
            place(COUNT, w - 102 - count, 9 + bar, count, 26);
            for (i, id) in [PREVIOUS, NEXT, CLOSE].into_iter().enumerate() {
                place(id, w - 99 + i as i32 * 32, 9 + bar, 28, 26);
            }
        } else if self.show_header && !doc.properties.is_empty() {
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
        let small = pending && w < 440;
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
        if self.show_status && !small {
            let marker = if view.dirty { "● " } else { "" };
            c.label(STATUS, &format!("{marker}{} 字", view.characters));
            place(STATUS, 12, bottom, 108, 27);
        }
        if pending {
            let x = if small {
                5
            } else if self.show_status {
                128
            } else {
                12
            };

            c.label(
                NOTICE,
                if self.busy {
                    "正在读取…"
                } else {
                    match notice {
                        Some(Revision::File(_)) if view.dirty => "! 源文件已更新",
                        Some(Revision::File(_)) => "● 源文件已更新",
                        Some(Revision::Missing) => "源文件已移除",
                        Some(Revision::Unreadable) => "文件暂不可读",
                        None => "源文件已还原",
                    }
                },
            );
            place(NOTICE, x, bottom, 108, 27);
            if !self.busy && self.conflict {
                c.label(UPDATE, "抛弃当前");
                c.label(DETAILS, "取消");
                place(UPDATE, x + 110, bottom, 82, 27);
                place(DETAILS, x + 200, bottom, 64, 27);
            } else if !self.busy {
                c.label(UPDATE, "更新");
                place(
                    IGNORE,
                    x + if is_file || self.comparing { 157 } else { 110 },
                    bottom,
                    44,
                    27,
                );
                if is_file || self.comparing {
                    place(UPDATE, x + 110, bottom, 44, 27);
                    c.label(
                        DETAILS,
                        if self.comparing {
                            "关闭详情"
                        } else {
                            "查看详情"
                        },
                    );
                    place(DETAILS, x + 204, bottom, 70, 27);
                }
            }
        }
        if self.comparing {
            let mut y = if self.find.visible || self.show_header {
                42
            } else {
                10
            };
            if self.conflict {
                place(OVERWRITE, 10, y, 89, 27);
                place(SAVE_AS, 107, y, 84, 27);
                y += 34;
            }
            if self.stale {
                c.label(CHANGED, "源文件再次变化");
                place(CHANGED, 10, y, 126, 27);
                place(REFRESH, 140, y, 80, 27);
                y += 34;
            }
            place(LEFT, 10, y, w / 2 - 12, h - y - 50);
            place(RIGHT, w / 2 + 2, y, w / 2 - 10, h - y - 50);
        } else if self.info != Info::Closed {
            let header = self.info == Info::Header;
            let height = (h - 100 - bar).min(if header { 260 } else { 360 });
            let y = if header {
                42 + bar
            } else {
                bottom - height - 5
            };
            place(
                INFO,
                12,
                y,
                (w - 23).min(if header { 600 } else { 348 }),
                height,
            );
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
        if self.info != Info::Closed && !self.comparing {
            self.controls.label(INFO, &self.details(view, doc, prefs));
        }
        if prior_insets != insets(self.window)
            && let Ok(child) = text::reader(self.window)
        {
            text::resize(self.window, child);
        }
        Ok(())
    }

    pub fn pointer(&mut self, msg: &MSG) -> bool {
        self.toolbar.pointer(msg);
        if self.controls.handles.len() != (LAST - STATUS + 1) as usize || self.comparing {
            return false;
        }
        let hit = |id| self.controls.get(id) == msg.hwnd;
        let old = &self.info;
        if msg.message == WM_MOUSEMOVE {
            if hit(STATUS) && *old == Info::Closed {
                self.info = Info::Hover;
            } else if *old == Info::Hover && !hit(STATUS) && !hit(INFO) {
                let mut rect = RECT::default();
                if unsafe { GetWindowRect(self.controls.get(INFO), &mut rect) }.is_ok()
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
        // Do not restore the selection captured before a real text edit.
        if self.find.visible {
            let flags = self.find.flags;
            self.find = Find::default();
            self.find.flags = flags;
            return true;
        }
        false
    }

    pub fn keyboard(&self, msg: &MSG) -> bool {
        if msg.message != WM_KEYDOWN || self.controls.handles.len() != (LAST - STATUS + 1) as usize
        {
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
                let mut buttons = vec![];
                for id in [
                    INPUT,
                    PREVIOUS,
                    NEXT,
                    CLOSE,
                    HEADER,
                    EDIT_PROPERTY,
                    INFO,
                    LEFT,
                    RIGHT,
                    STATUS,
                    UPDATE,
                    IGNORE,
                    DETAILS,
                    REFRESH,
                    OVERWRITE,
                    SAVE_AS,
                ] {
                    let handle = self.controls.get(id);
                    if IsWindowVisible(handle).as_bool() && IsWindowEnabled(handle).as_bool() {
                        buttons.push(handle);
                    }
                }
                if let Ok(edit) = text::reader(self.window) {
                    buttons.push(edit);
                    if let Some(i) = buttons.iter().position(|h| *h == focused) {
                        let n = buttons.len();
                        let _ = SetFocus(Some(buttons[(i + if shift { n - 1 } else { 1 }) % n]));
                        return true;
                    }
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
        if self.controls.handles.len() != (LAST - STATUS + 1) as usize {
            return;
        }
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
            self.controls.label(COUNT, &self.find.label());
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
    assert_eq!(insets(window), (26, 48));
    dock.run(STATUS, view);
    let details = dock.details(view, doc, prefs);
    assert!(details.contains("UTF-8") && details.contains("YAML 属性"));
    dock.layout(view, doc, prefs, None)?;
    view.set_selection(3..5);
    dock.run(FIND, view);
    dock.layout(view, doc, prefs, None)?;
    assert_eq!(insets(window), (46, 48));
    let query = |text: &str| text.encode_utf16().chain([0]).collect::<Vec<_>>();
    assert_eq!(dock.query(), query("正文"));
    dock.run(INPUT, view);
    while dock.find.scan(view) {}
    assert_eq!(dock.find.label(), "1 / 1");
    for direction in [FIND_PREVIOUS, FIND_NEXT] {
        dock.run(direction, view);
        assert_eq!(dock.find.label(), "1 / 1");
    }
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
    assert_eq!(insets(window), (26, 26));
    Ok(())
}
