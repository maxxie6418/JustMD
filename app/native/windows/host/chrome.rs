//! One client title bar. The window retains its Win32 sizing frame, system
//! menu, snapping, keyboard accelerators and native drag/resize loops.
use super::*;
use justmd_native::appearance::Palette;
use navigation::{BAR, FOCUS_CAPSULE};
use std::cell::RefCell;
use windows::Win32::{
    Graphics::Gdi::*,
    UI::{
        Controls::DRAWITEMSTRUCT,
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
    },
};
pub(super) mod drafts;
pub(super) mod draw;
pub(super) mod dropfiles;
mod keyboard;
mod menu;
pub(super) use keyboard::mode_hint;
pub(super) use menu::context_menu;
pub(super) fn type_menu(host: &Host, row: usize, anchor: POINT) -> Result<u16> {
    menu::show(host, 10 + row as i32, anchor)
}
pub(super) use draw::paint;

// Optional native integration checks run only in verify_secondary.py's
// non-input desktop. A copied screen rectangle alone cannot authorize them.
#[cfg(test)]
pub(in crate::host) fn isolated_area(switch: &str) -> Option<RECT> {
    if std::env::var(switch).as_deref() != Ok("1") {
        eprintln!("Skipped. To opt in set {switch}=1 and use verify_secondary.py.");
        return None;
    }
    Some(verification_area())
}

#[cfg(test)]
pub(in crate::host) fn verification_area() -> RECT {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetThreadDesktop(thread: u32) -> HANDLE;
        fn GetUserObjectInformationW(
            handle: HANDLE,
            index: i32,
            output: *mut std::ffi::c_void,
            size: u32,
            needed: *mut u32,
        ) -> i32;
    }
    let area =
        crate::host::test_area().expect("Run this isolated check through verify_secondary.py");
    let mut name = [0u16; 128];
    const UOI_NAME: i32 = 2;
    unsafe {
        let thread = windows::Win32::System::Threading::GetCurrentThreadId();
        let desktop = GetThreadDesktop(thread);
        assert!(!desktop.is_invalid());
        let mut needed = 0;
        assert_ne!(
            GetUserObjectInformationW(
                desktop,
                UOI_NAME,
                name.as_mut_ptr().cast(),
                size_of_val(&name) as u32,
                &mut needed
            ),
            0
        );
    }
    let len = name.iter().position(|&c| c == 0).unwrap_or(name.len());
    let label = String::from_utf16_lossy(&name[..len]);
    assert!(
        label
            .strip_prefix("JustMDValidation_")
            .is_some_and(|s| s.len() == 32 && s.bytes().all(|c| c.is_ascii_hexdigit())),
        "A private validation desktop is required"
    );
    area
}

pub(super) fn application_icon() -> HICON {
    static ICON: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    HICON(*ICON.get_or_init(|| unsafe {
        CreateIconFromResourceEx(
            include_bytes!("../../../src-tauri/icons/icon.png"),
            true,
            0x30000,
            32,
            32,
            LR_DEFAULTCOLOR,
        )
        .unwrap_or_default()
        .0 as usize
    }) as _)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Action {
    Command(u16),
    Menu(i32),
    Minimize,
    Maximize,
    Close,
    Select(usize),
    CloseTab(usize),
    Status,
}

#[derive(Clone, Copy, Default)]
struct Geometry {
    width: i32,
    break_at: i32,
}
#[derive(Default)]
struct Row {
    parts: Vec<Part>,
    hot: Option<Action>,
    keyboard: Option<Action>,
    hint: Option<Action>,
    over_capsule: bool,
    capsule_menu: bool,
    pressed: Option<Action>,
    geometry: Geometry,
    colors: Option<Palette>,
    paper: u32,
    dpi: i32,
    sync: String,
}

struct Part {
    x: i32,
    width: i32,
    action: Option<Action>,
    label: String,
    icon: &'static str,
    size: i32,
    active: bool,
    dirty: bool,
}

impl Row {
    fn part(
        &mut self,
        x: i32,
        width: i32,
        action: Option<Action>,
        label: &str,
        icon: &'static str,
        size: i32,
    ) -> &mut Part {
        self.parts.push(Part {
            x,
            width,
            action,
            label: label.to_owned(),
            icon,
            size,
            active: false,
            dirty: false,
        });
        self.parts.last_mut().unwrap()
    }
    fn hit(&self, x: i32) -> Option<Action> {
        self.parts
            .iter()
            .rev()
            .find(|p| x >= p.x && x < p.x + p.width)
            .and_then(|p| p.action)
    }
    fn arrange(&mut self, host: &Host, width: i32, tree_open: bool) {
        use Action::*;
        self.parts.clear();
        self.sync.clear();
        let tiny = width < 350;
        let compact = width < 480;
        let small = width <= 600;
        let medium = width < 760;
        let gap = if compact {
            1
        } else if small {
            2
        } else {
            4
        };
        let mut x = if tiny {
            4
        } else if small {
            5
        } else {
            10
        };
        if !small {
            self.part(x, 17, None, "", "logo", 17);
            x += 25;
        }
        let tree_width = if tiny {
            20
        } else if compact {
            24
        } else {
            28
        };
        self.part(
            x,
            tree_width,
            Some(Command(navigation::TREE)),
            "",
            "sidebar-shortcut",
            16,
        )
        .active = tree_open;
        x += tree_width + gap;
        let menu_width = if tiny {
            26
        } else if compact {
            28
        } else if small {
            36
        } else {
            40
        };
        for (index, name) in [(0, "文件"), (2, "视图"), (6, "设置"), (7, "关于")] {
            self.part(
                x,
                menu_width,
                Some(if index == 7 {
                    Command(settings::ABOUT)
                } else {
                    Menu(index)
                }),
                name,
                "",
                0,
            );
            x += menu_width + gap;
        }
        let (win, close) = if tiny {
            (22, 22)
        } else if compact {
            (24, 24)
        } else if small {
            (33, 36)
        } else {
            (40, 44)
        };
        let mut right = width - close;
        self.part(right, close, Some(Close), "", "win-close", 14);
        right -= win;
        self.part(
            right,
            win,
            Some(Maximize),
            "",
            if unsafe { IsZoomed(host.window) }.as_bool() {
                "win-restore"
            } else {
                "win-max"
            },
            12,
        );
        right -= win;
        self.part(right, win, Some(Minimize), "", "win-min", 14);
        right -= 1;
        self.geometry = Geometry {
            width,
            break_at: right,
        };
        let Some(view) = host.view.as_ref() else {
            if host.first_page.is_some() {
                self.part(x + 6, (right - x - 12).max(1), None, "正在读取全文…", "", 0);
            }
            return;
        };
        let find = if tiny {
            20
        } else if medium {
            22
        } else {
            26
        };
        let more = if tiny { 20 } else { 24 };
        let segment = if tiny {
            23
        } else if medium {
            25
        } else {
            28
        };
        let focus = if tiny { 20 } else { 24 };
        let skip = if compact { 1 } else { 4 };
        right -= if compact {
            0
        } else if medium {
            2
        } else {
            8
        };
        right -= find;
        self.part(
            right,
            find,
            Some(Command(FIND)),
            "",
            "title-document-find",
            16,
        );
        right -= skip + more;
        self.part(right, more, Some(Menu(8)), "", "editor-modes", 15);
        right -= skip + 2 + segment;
        self.part(right, segment, Some(Command(TOGGLE)), "", "edit-mode", 15)
            .active = view.source();
        right -= segment + if compact { 1 } else { 2 };
        self.part(
            right,
            segment,
            Some(Command(PREVIEW)),
            "",
            "preview-mode",
            15,
        )
        .active = !view.source();
        right -= 2 + skip + focus;
        self.part(right, focus, Some(Command(FOCUS)), "", "enter-focus", 16)
            .active = host.focused;
        let note = view.protection_status;
        let status = if note == "大文档 · 只读" {
            "只读"
        } else if note.contains("失败") {
            "保存失败"
        } else if note.contains("暂停") {
            "自动保存已暂停"
        } else if note == "未命名" {
            if view.dirty {
                "未命名草稿"
            } else {
                "草稿已缓存"
            }
        } else if view.dirty {
            "有未保存的修改"
        } else {
            "已保存"
        };
        self.sync = match note {
            "" => status,
            "未命名" => "未选择正式保存位置",
            _ => note,
        }
        .to_owned();
        let save_width = if small {
            if tiny { 6 } else { 14 }
        } else {
            (status.chars().count() as i32 * 12 + 24).max(64)
        };
        if right - x >= save_width + if host.multiple { 20 } else { 0 } {
            right -= save_width;
            self.part(
                right,
                save_width,
                Some(Status),
                if small { "" } else { status },
                "status",
                6,
            )
            .dirty = view.dirty || !note.is_empty() && note != "大文档 · 只读";
        }
        if host.multiple {
            let list = (right - x).clamp(12, 24);
            right -= list;
            self.part(right, list, Some(Menu(4)), "", "document-tab-summary", 14);
            if !compact {
                x += 7;
                let count = (((right - x) / 90).max(0) as usize)
                    .min(if width < 800 { 1 } else { 12 })
                    .min(host.tabs.len());
                if count > 0 {
                    let first = host.current.saturating_sub(count - 1);
                    let tab_width = ((right - x) / count as i32 - 5).min(148);
                    for i in first..first + count {
                        let current = i == host.current;
                        let tab = &host.tabs[i];
                        let name = tab.path.file_name().unwrap_or_default().to_string_lossy();
                        let p = self.part(x, tab_width, Some(Select(i)), &name, "", 0);
                        p.active = current;
                        p.dirty = if current {
                            view.dirty
                        } else {
                            tab.draft.dirty()
                        };
                        self.part(
                            x + tab_width - 22,
                            22,
                            Some(CloseTab(i)),
                            "",
                            "tab-close",
                            12,
                        )
                        .active = current;
                        x += tab_width + 5;
                    }
                }
            }
        } else if !compact && right > x + 20 {
            x += if small { 3 } else { 6 };
            let name = host.tabs[host.current]
                .path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy();
            self.part(x, right - x - 8, None, &name, "", 0);
        }
    }
}
thread_local! {static ROW:RefCell<Row>=RefCell::new(Row::default());}
pub(super) fn update(host: &Host, w: i32, dpi: i32, tree_open: bool, p: Palette) {
    ROW.with_borrow_mut(|row| {
        row.dpi = dpi;
        row.colors = Some(p);
        row.paper = navigation::topbar(p, navigation::ui_style());
        row.arrange(host, w, tree_open);
    })
}

fn edge(window: HWND, pt: POINT) -> Option<u32> {
    unsafe {
        if IsZoomed(window).as_bool() || IsIconic(window).as_bool() {
            return None;
        }
        let mut r = RECT::default();
        GetWindowRect(window, &mut r).ok()?;
        let scale = GetDpiForWindow(window).max(96) as i32;
        let x = (pt.x - r.left).min(r.right - 1 - pt.x);
        let y = (pt.y - r.top).min(r.bottom - 1 - pt.y);
        let side = pt.x < (r.left + r.right) / 2;
        let top = pt.y < (r.top + r.bottom) / 2;
        if x < 8 * scale / 96 && y < 8 * scale / 96 {
            return Some(match (side, top) {
                (true, true) => HTTOPLEFT,
                (true, false) => HTBOTTOMLEFT,
                (false, true) => HTTOPRIGHT,
                _ => HTBOTTOMRIGHT,
            });
        }
        if x < 4 * scale / 96 {
            Some(if side { HTLEFT } else { HTRIGHT })
        } else if y < 4 * scale / 96 {
            Some(if top { HTTOP } else { HTBOTTOM })
        } else {
            None
        }
    }
}
fn point(l: LPARAM) -> POINT {
    POINT {
        x: l.0 as i16 as i32,
        y: (l.0 >> 16) as i16 as i32,
    }
}

fn drag(window: HWND, mut pt: POINT) -> bool {
    unsafe {
        if !GetDlgItem(Some(window), BAR.into())
            .is_ok_and(|bar| GetWindowLongPtrW(bar, GWL_STYLE) & WS_VISIBLE.0 as isize != 0)
        {
            return false;
        }
        if !ScreenToClient(window, &mut pt).as_bool() {
            return false;
        }
        let dpi = GetDpiForWindow(window).max(96) as i32;
        (0..34 * dpi / 96).contains(&pt.y)
            && ROW.with_borrow(|r| {
                let x = pt.x * 96 / dpi;
                r.hit(x).is_none()
                    || x < r.geometry.break_at && (pt.y < 5 * dpi / 96 || pt.y >= 30 * dpi / 96)
            })
    }
}

unsafe extern "system" fn surface(
    hwnd: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    id: usize,
    data: usize,
) -> LRESULT {
    unsafe {
        if msg == WM_NCHITTEST {
            let window = HWND(data as _);
            if GetDlgCtrlID(hwnd) == i32::from(navigation::MODE_HINT)
                || edge(window, point(l)).is_some()
                || (GetDlgCtrlID(hwnd) == i32::from(BAR) && drag(window, point(l)))
            {
                return LRESULT(HTTRANSPARENT as isize);
            }
        } else if msg == WM_NCDESTROY {
            let _ = RemoveWindowSubclass(hwnd, Some(surface), id);
        }
        DefSubclassProc(hwnd, msg, w, l)
    }
}
pub(super) fn attach(child: HWND, parent: HWND) {
    unsafe {
        let _ = SetWindowSubclass(child, Some(surface), 0x527f, parent.0 as usize);
    }
}

pub(super) fn message(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
    unsafe {
        match msg {
            WM_NCCALCSIZE | WM_NCPAINT => return Some(LRESULT(0)),
            WM_NCACTIVATE => return Some(DefWindowProcW(hwnd, msg, w, LPARAM(-1))),
            WM_NCHITTEST => {
                let p = point(l);
                let hit = edge(hwnd, p)
                    .unwrap_or_else(|| if drag(hwnd, p) { HTCAPTION } else { HTCLIENT });
                return Some(LRESULT(hit as isize));
            }
            WM_GETMINMAXINFO if l.0 != 0 => {
                let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
                let mut info = MONITORINFO {
                    cbSize: size_of::<MONITORINFO>() as u32,
                    ..Default::default()
                };
                if GetMonitorInfoW(monitor, &mut info).as_bool() {
                    let data = &mut *(l.0 as *mut MINMAXINFO);
                    data.ptMaxPosition = POINT {
                        x: info.rcWork.left - info.rcMonitor.left,
                        y: info.rcWork.top - info.rcMonitor.top,
                    };
                    data.ptMaxSize = POINT {
                        x: info.rcWork.right - info.rcWork.left,
                        y: info.rcWork.bottom - info.rcWork.top,
                    };
                }
            }
            WM_DESTROY => {
                dropfiles::revoke(hwnd);
                drafts::publish(hwnd, &[]);
            }
            WM_NCDESTROY => {
                let value = SetWindowLongPtrW(hwnd, WINDOW_LONG_PTR_INDEX(0), 0);
                if value != 0 {
                    let _ = DestroyMenu(HMENU(value as _));
                }
                ROW.set(Row::default());
            }
            _ => {}
        }
        menu::message(hwnd, msg, w, l)
    }
}

impl Host {
    pub(super) fn save_details(&self) -> Option<(i32, String)> {
        let view = self.view.as_ref()?;
        let doc = self.reader.current()?;
        let mode = if view.instant() {
            "编辑 · 即时"
        } else if view.editable {
            "编辑 · 源码"
        } else if view.source() {
            "只读源码"
        } else {
            "预览模式"
        };
        ROW.with_borrow(|row| {
            if row.highlight() != Some(Action::Status) || row.geometry.width <= 600 {
                return None;
            }
            let part = row
                .parts
                .iter()
                .find(|p| p.action == Some(Action::Status))?;
            Some((
                part.x + part.width - 240,
                format!("{}\n{}\n{}", row.sync, doc.format_label(), mode),
            ))
        })
    }
    fn title_action(&mut self, action: Action, mut anchor: POINT) -> Result<()> {
        let window = self.window;
        match action {
            Action::Close => unsafe {
                PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0))?;
            },
            Action::Maximize | Action::Minimize => {
                let sys = if action == Action::Minimize {
                    SC_MINIMIZE
                } else if unsafe { IsZoomed(window) }.as_bool() {
                    SC_RESTORE
                } else {
                    SC_MAXIMIZE
                };
                unsafe {
                    PostMessageW(Some(window), WM_SYSCOMMAND, WPARAM(sys as usize), LPARAM(0))?;
                }
            }
            _ if self.composing() => {}
            Action::Status => {}
            Action::Command(TOGGLE) if self.view.as_ref().is_some_and(|v| v.source()) => {}
            Action::Command(id) => self.command(id, 0)?,
            Action::Select(i) => self.switch(i)?,
            Action::CloseTab(i) => {
                if i < self.tabs.len() && self.multiple {
                    let previous = self.current;
                    if previous != i {
                        self.switch(i)?;
                    }
                    let n = self.tabs.len();
                    self.close_tab()?;
                    if previous != i && self.tabs.len() < n {
                        self.switch(previous - usize::from(i < previous))?;
                    }
                }
            }
            Action::Menu(index) => {
                if index != 9 {
                    ROW.with_borrow(|r| {
                        let pos = r
                            .parts
                            .iter()
                            .find(|p| p.action == Some(action))
                            .map_or(0, |p| p.x);
                        anchor = POINT {
                            x: pos * r.dpi / 96,
                            y: 38 * r.dpi / 96,
                        };
                    });
                    unsafe {
                        ClientToScreen(window, &mut anchor).ok()?;
                    }
                }
                ROW.with_borrow_mut(|r| r.capsule_menu = index == 9);
                let selected = menu::show(self, index, anchor);
                ROW.with_borrow_mut(|r| r.capsule_menu = false);
                self.title_highlight(None, false, false)?;
                let id = selected?;
                if (400..=402).contains(&id) {
                    let entry = &mut self.navigation.components[(id - 400) as usize];
                    *entry = !*entry;
                    registry::write(
                        [w!("FocusDock"), w!("FocusStatus"), w!("FocusOutline")]
                            [(id - 400) as usize],
                        u32::from(*entry),
                    );
                    self.layout()?;
                } else if id != 0 {
                    self.command(id, 0)?;
                }
            }
        }
        Ok(())
    }
    pub(super) fn chrome_message(&mut self, msg: &MSG) -> Result<bool> {
        if self.hint_timer(msg)? {
            return Ok(true);
        }
        if !matches!(
            msg.message,
            WM_SYSKEYDOWN
                | WM_KEYDOWN
                | WM_MOUSEMOVE
                | WM_NCMOUSEMOVE
                | WM_LBUTTONDOWN
                | WM_LBUTTONUP
                | WM_MBUTTONUP
                | WM_CANCELMODE
                | WM_CAPTURECHANGED
        ) {
            return Ok(false);
        }
        if matches!(msg.message, WM_SYSKEYDOWN | WM_KEYDOWN) && !self.composing() {
            let key = VIRTUAL_KEY(msg.wParam.0 as u16);
            let control = unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
            let alt = unsafe { GetKeyState(VK_MENU.0 as i32) } < 0;
            if !control && !alt && self.title_key(key)? {
                return Ok(true);
            }
            let menu = match (key, alt, control) {
                (VK_F, true, false) => Some(0),
                (VK_V, true, false) => Some(2),
                (VK_S, true, false) => Some(6),
                (VK_H, true, false) => {
                    self.command(settings::ABOUT, 0)?;
                    return Ok(true);
                }
                _ => None,
            };
            if let Some(index) = menu {
                self.title_action(Action::Menu(index), POINT::default())?;
                return Ok(true);
            }
            return Ok(false);
        }
        let id = unsafe { GetDlgCtrlID(msg.hwnd) } as u16;
        let cap = id == FOCUS_CAPSULE;
        let moving = matches!(msg.message, WM_MOUSEMOVE | WM_NCMOUSEMOVE);
        if self.focused && moving {
            let mut pt = msg.pt;
            unsafe {
                ScreenToClient(self.window, &mut pt).ok()?;
            }
            let y = pt.y * 96 / unsafe { GetDpiForWindow(self.window).max(96) } as i32;
            let peek = if self.navigation.peek {
                y < 36 || cap
            } else {
                y < 12
            };
            if peek != self.navigation.peek {
                self.navigation.peek = peek;
                self.layout()?;
            }
        }
        if id != BAR && !cap {
            if (moving || msg.message == WM_LBUTTONDOWN) && id != navigation::SAVE_DETAILS {
                self.title_highlight(None, false, false)?;
            }
            return Ok(false);
        }
        let mut bounds = RECT::default();
        unsafe {
            GetWindowRect(msg.hwnd, &mut bounds)?;
        }
        let x =
            (msg.pt.x - bounds.left) * 96 / unsafe { GetDpiForWindow(self.window).max(96) } as i32;
        let hit = if msg.pt.y < bounds.top
            || msg.pt.y >= bounds.bottom
            || msg.pt.x < bounds.left
            || msg.pt.x >= bounds.right
        {
            None
        } else if cap {
            Some(if x < 84 {
                Action::Command(FOCUS)
            } else {
                Action::Menu(9)
            })
        } else {
            ROW.with_borrow(|r| r.hit(x))
        };
        self.title_highlight(hit, false, cap)?;
        match msg.message {
            WM_LBUTTONDOWN => {
                ROW.with_borrow_mut(|r| r.pressed = hit);
                if hit.is_some() {
                    unsafe {
                        SetCapture(msg.hwnd);
                    }
                }
            }
            WM_LBUTTONUP | WM_MBUTTONUP => {
                let pressed = ROW.with_borrow_mut(|r| r.pressed.take());
                if unsafe { GetCapture() } == msg.hwnd {
                    unsafe {
                        let _ = ReleaseCapture();
                    }
                }
                let action = if msg.message == WM_MBUTTONUP {
                    match hit {
                        Some(Action::Select(i) | Action::CloseTab(i)) => Some(Action::CloseTab(i)),
                        _ => None,
                    }
                } else {
                    hit.filter(|a| Some(*a) == pressed)
                };
                if let Some(action) = action {
                    self.title_action(
                        action,
                        POINT {
                            x: bounds.left,
                            y: bounds.bottom,
                        },
                    )?;
                }
            }
            WM_CAPTURECHANGED | WM_CANCELMODE => ROW.with_borrow_mut(|r| r.pressed = None),
            _ => {}
        }
        Ok(true)
    }
}

#[cfg(test)]
pub(super) fn check(host: &Host, width: i32) -> Result<()> {
    let window = host.window;
    let mut area = RECT::default();
    let mut frame = RECT::default();
    let dpi = unsafe {
        GetClientRect(window, &mut area)?;
        GetWindowRect(window, &mut frame)?;
        assert!(GetMenu(window).is_invalid());
        GetDpiForWindow(window).max(96) as i32
    };
    assert_eq!(
        (area.right, area.bottom),
        (frame.right - frame.left, frame.bottom - frame.top)
    );
    let hit = |x, y| unsafe {
        let x = (frame.left + x * dpi / 96) as u16 as usize;
        let y = (frame.top + y * dpi / 96) as u16 as usize;
        SendMessageW(
            window,
            WM_NCHITTEST,
            None,
            Some(LPARAM(((y << 16) | x) as isize)),
        )
        .0 as u32
    };
    assert_eq!(hit(1, 1), HTTOPLEFT);
    assert_eq!(hit(width - 2, 1), HTTOPRIGHT);
    assert_eq!(hit(width / 2, 719), HTBOTTOM);
    assert_eq!(hit(width - 12, 16), HTCLIENT);
    if width > 800 {
        assert_eq!(hit(88, 16), HTCLIENT);
        assert_eq!(hit(16, 16), HTCAPTION);
        let mut info = MINMAXINFO::default();
        unsafe {
            SendMessageW(
                window,
                WM_GETMINMAXINFO,
                None,
                Some(LPARAM((&raw mut info) as isize)),
            );
        }
        assert_eq!(info.ptMinTrackSize.x, 320 * dpi / 96);
        assert!(info.ptMaxSize.x >= info.ptMinTrackSize.x);
        menu::check(host)?;
    }
    ROW.with_borrow(|row| {
        for a in [
            Action::Menu(0),
            Action::Menu(2),
            Action::Menu(6),
            Action::Command(settings::ABOUT),
            Action::Command(FIND),
            Action::Maximize,
            Action::Close,
        ] {
            assert!(
                row.parts
                    .iter()
                    .any(|part| part.action == Some(a)
                        && row.hit(part.x + part.width / 2) == Some(a)),
                "missing {a:?} at {width}"
            );
        }
    });
    Ok(())
}
