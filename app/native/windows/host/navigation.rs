//! Lightweight document controls. They never own a second copy of the
//! editor text. Folder enumeration starts only on an explicit open request.
mod about;
mod appearance;
#[cfg(test)]
pub(super) mod capture;
#[cfg(test)]
mod interaction;
pub(super) use appearance::{radius, topbar};
mod render;
mod style;
mod workspace;
use super::*;
use justmd_native::appearance::Palette;
use std::{cell::RefCell, collections::BTreeMap};
use windows::Win32::{
    Graphics::Gdi::*,
    UI::Controls::{
        DRAWITEMSTRUCT, EM_SETLIMITTEXT, MEASUREITEMSTRUCT, ODS_FOCUS, ODS_SELECTED, WM_MOUSELEAVE,
    },
};

pub(super) const TREE: u16 = 210;
pub(super) const FOLDER: u16 = 211;
const FILTER: u16 = 212;
const FILES: u16 = 213;
const GRIP: u16 = 214;
const CHANGE_FOLDER: u16 = 215;
const INFO_CARD: u16 = 216;
const TREE_EMPTY: u16 = 217;
pub(super) const SAVE_DETAILS: u16 = 218;
pub(super) const PAINT: u16 = 219;
const HIDE: u16 = 220;
const RULER: u16 = 221;
const OUTLINE: u16 = 222;
const SCALE: u16 = 223;
const HEADINGS: u16 = 224;
const PIN: u16 = 225;
const HINT: u16 = 226;
const STYLE: u16 = 227;
const SMALL: u16 = 228;
const RESET: u16 = 229;
const LARGE: u16 = 230;
const STYLE_CLOSE: u16 = 231;
pub(super) const MODE_HINT: u16 = 232;
const SIDE_CLOSE: u16 = 246;
const SIDE_NEW: u16 = 247;
const FILTER_LABEL: u16 = 248;
const TYPOGRAPHY: u16 = 249;
const LAST_OPTION: u16 = TYPOGRAPHY + BODY_OPTIONS.len() as u16 * 3 - 1;
const RESET_BODY: u16 = LAST_OPTION + 1;
pub(super) const BAR: u16 = 265;
pub(super) const FOCUS_CAPSULE: u16 = 266;
pub(crate) const SWITCH_MODE: u16 = 267;
const SET_STYLE: u16 = 268;
const LAST_STYLE: u16 = 275;
pub(super) const LIGHT_MODE: u16 = 276;
pub(super) const DARK_MODE: u16 = 277;
pub(super) const SYSTEM_MODE: u16 = 278;
pub(crate) const TOP_HEIGHT: i32 = 34;
pub(super) const LAST: u16 = SYSTEM_MODE;

pub(super) fn install(menu: HMENU) -> Result<()> {
    unsafe {
        AppendMenuW(
            GetSubMenu(menu, 0),
            MF_STRING,
            FOLDER.into(),
            w!("打开文件夹…\tCtrl+Shift+O"),
        )?;
        let view = GetSubMenu(menu, 2);
        AppendMenuW(view, MF_STRING, TREE.into(), w!("文档树"))?;
        AppendMenuW(view, MF_STRING, PAINT.into(), w!("主题风格…"))?;
        let outline = GetSubMenu(menu, 3);
        AppendMenuW(outline, MF_SEPARATOR, 0, None)?;
        for (id, label) in [(RULER, "刻度尺"), (OUTLINE, "常驻大纲"), (HIDE, "隐藏大纲")]
        {
            AppendMenuW(outline, MF_STRING, id.into(), &HSTRING::from(label))?;
        }
    }
    Ok(())
}

thread_local! {
    static COLORS:Cell<Option<Palette>>=const {Cell::new(None)};
    static MARKS:RefCell<Vec<u8>>=const {RefCell::new(Vec::new())};
    static HOVER:Cell<Option<usize>>=const {Cell::new(None)};
    static WORKSPACE: Cell<bool> = const {Cell::new(false)};
    static FOCUS_OPTIONS: Cell<Option<(bool,bool)>> = const {Cell::new(None)};
    static UI_STYLE: Cell<u32> = const {Cell::new(0)};
}

pub(crate) fn ui_style() -> u32 {
    UI_STYLE.get()
}

pub(crate) fn has_workspace() -> bool {
    WORKSPACE.get()
}
pub(crate) fn focus_options() -> Option<(bool, bool)> {
    FOCUS_OPTIONS.get()
}

fn visible(window: HWND, id: u16) -> Option<HWND> {
    unsafe {
        GetDlgItem(Some(window), id as i32)
            .ok()
            .filter(|h| GetWindowLongPtrW(*h, GWL_STYLE) & WS_VISIBLE.0 as isize != 0)
    }
}

pub(crate) fn bar_height(_window: HWND) -> i32 {
    if focus_options().is_none() {
        TOP_HEIGHT
    } else {
        0
    }
}

pub(crate) fn side_margin(window: HWND) -> i32 {
    if let Some(h) = visible(window, FILES) {
        unsafe {
            let mut rect = RECT::default();
            let _ = GetClientRect(h, &mut rect);
            return rect.right * 96 / GetDpiForWindow(window).max(96) as i32 + 6;
        }
    }
    0
}

fn row_height(id: u16) -> i32 {
    if id == HEADINGS { 21 } else { 26 }
}

impl Drop for Navigation {
    fn drop(&mut self) {
        WORKSPACE.set(false);
        about::reset();
        UI_STYLE.set(0);
        FOCUS_OPTIONS.set(None);
        HOVER.set(None);
        MARKS.with_borrow_mut(Vec::clear);
    }
}

pub(super) fn message(window: HWND, msg: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
    if l.0 == 0 {
        return None;
    }
    unsafe {
        match msg {
            WM_MEASUREITEM if matches!(w.0 as u16, STYLE | HEADINGS | FILES) => {
                let measure = &mut *(l.0 as *mut MEASUREITEMSTRUCT);
                measure.itemHeight =
                    row_height(w.0 as u16) as u32 * GetDpiForWindow(window).max(96) / 96;
                Some(LRESULT(1))
            }
            WM_DRAWITEM if (TREE..=LAST).contains(&(w.0 as u16)) => {
                render::paint(&*(l.0 as *const DRAWITEMSTRUCT), COLORS.get()?);
                Some(LRESULT(1))
            }
            WM_COMMAND if (TREE..=LAST).contains(&(w.0 as u16)) => {
                let id = w.0 as u16;
                let code = (w.0 >> 16) as u32;
                let issue = match id {
                    FILES | HEADINGS => code == LBN_SELCHANGE,
                    FILTER => code == EN_CHANGE,
                    SCALE | GRIP | HINT | FILTER_LABEL | BAR | FOCUS_CAPSULE | STYLE
                    | INFO_CARD | SAVE_DETAILS | MODE_HINT => false,
                    _ => code == BN_CLICKED,
                };
                if issue {
                    let _ = PostMessageW(Some(window), COMMAND, WPARAM(id as usize), LPARAM(0));
                }
                Some(LRESULT(0))
            }
            WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX
                if matches!(
                    GetDlgCtrlID(HWND(l.0 as _)) as u16,
                    FILES | FILTER | HEADINGS | STYLE
                ) =>
            {
                let p = COLORS.get()?;
                let dc = HDC(w.0 as _);
                SetTextColor(dc, text::bgr(p.foreground));
                let bg = if GetDlgCtrlID(HWND(l.0 as _)) as u16 == FILES {
                    p.chrome
                } else {
                    p.background
                };
                SetBkColor(dc, text::bgr(bg));
                SetDCBrushColor(dc, text::bgr(bg));
                Some(LRESULT(GetStockObject(DC_BRUSH).0 as isize))
            }
            _ => None,
        }
    }
}

#[derive(Default)]
struct Children {
    handles: BTreeMap<u16, HWND>,
    seen: u64,
    dpi: i32,
    font: HFONT,
}
impl Drop for Children {
    fn drop(&mut self) {
        unsafe {
            for &h in self.handles.values() {
                if IsWindow(Some(h)).as_bool() {
                    let _ = DestroyWindow(h);
                }
            }
            if !self.font.is_invalid() {
                let _ = DeleteObject(self.font.into());
            }
        }
    }
}

fn set_list(hwnd: HWND, labels: impl IntoIterator<Item = String>) {
    unsafe {
        SendMessageW(hwnd, LB_RESETCONTENT, None, None);
        for label in labels {
            SendMessageW(
                hwnd,
                LB_ADDSTRING,
                None,
                Some(LPARAM(HSTRING::from(label).as_ptr() as isize)),
            );
        }
    }
}

impl Children {
    fn begin(&mut self, dpi: i32) {
        self.seen = 0;
        if self.dpi != dpi {
            self.dpi = dpi;
            unsafe {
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
                for (&id, &h) in &self.handles {
                    SendMessageW(h, WM_SETFONT, Some(WPARAM(new.0 as usize)), None);
                    if matches!(id, FILES | HEADINGS) {
                        SendMessageW(
                            h,
                            LB_SETITEMHEIGHT,
                            None,
                            Some(LPARAM((row_height(id) * dpi / 96) as isize)),
                        );
                    }
                }
                if !self.font.is_invalid() {
                    let _ = DeleteObject(self.font.into());
                }
                self.font = new;
            }
        }
    }
    fn place(
        &mut self,
        parent: HWND,
        id: u16,
        name: &str,
        [x, y, w, h]: [i32; 4],
        checked: bool,
    ) -> Result<HWND> {
        self.seen |= 1 << (id - TREE);
        unsafe {
            let title = HSTRING::from(name);
            let hwnd = if let Some(&old) = self.handles.get(&id) {
                if !matches!(id, FILTER | FILES | HEADINGS | STYLE) {
                    SetWindowTextW(old, &title)?;
                }
                old
            } else {
                let (class, style) = match id {
                    FILTER => (w!("EDIT"), WINDOW_STYLE(ES_AUTOHSCROLL as u32)),
                    FILES | HEADINGS => (
                        w!("LISTBOX"),
                        WS_VSCROLL
                            | WINDOW_STYLE(
                                (LBS_NOTIFY
                                    | LBS_NOINTEGRALHEIGHT
                                    | LBS_OWNERDRAWFIXED
                                    | LBS_HASSTRINGS) as u32,
                            ),
                    ),
                    _ => (w!("BUTTON"), WINDOW_STYLE(BS_OWNERDRAW as u32)),
                };
                let child = CreateWindowExW(
                    WINDOW_EX_STYLE::default(),
                    class,
                    &title,
                    WS_CHILD | WS_CLIPSIBLINGS | style,
                    0,
                    0,
                    0,
                    0,
                    Some(parent),
                    Some(HMENU(id as usize as _)),
                    None,
                    None,
                )?;
                self.handles.insert(id, child);
                chrome::attach(child, parent);
                SendMessageW(child, WM_SETFONT, Some(WPARAM(self.font.0 as usize)), None);
                if id == FILTER {
                    SendMessageW(child, EM_SETLIMITTEXT, Some(WPARAM(255)), None);
                    render::placeholder(child);
                }
                child
            };
            if !matches!(id, FILTER | FILES | HEADINGS | STYLE) {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, checked.into());
            }
            let px = |v: i32| v * self.dpi / 96;
            SetWindowPos(
                hwnd,
                Some(HWND_TOP),
                px(x),
                px(y),
                px(x + w.max(1)) - px(x),
                px(y + h.max(1)) - px(y),
                SWP_SHOWWINDOW | SWP_NOACTIVATE,
            )?;
            let _ = InvalidateRect(Some(hwnd), None, false);
            Ok(hwnd)
        }
    }

    fn finish(&self) {
        for (&id, &h) in &self.handles {
            if self.seen & (1 << (id - TREE)) == 0 {
                unsafe {
                    let _ = ShowWindow(h, SW_HIDE);
                }
            }
        }
    }
    fn selected(&self, id: u16) -> Option<usize> {
        let h = *self.handles.get(&id)?;
        unsafe { SendMessageW(h, LB_GETCURSEL, None, None).0.try_into().ok() }
    }
}

// Mouse positions are physical client pixels. Keep the original grab point
// through relayout instead of snapping every press to the grip's midpoint.
#[derive(Clone, Copy)]
struct TreeDrag {
    x: i32,
    width: i32,
    dpi: i32,
}
impl TreeDrag {
    fn width_at(self, x: i32, cap: i32) -> i32 {
        let delta = (x - self.x) * 96;
        let change = (delta + delta.signum() * (self.dpi / 2)) / self.dpi;
        (self.width + change).clamp(180, cap)
    }
}

pub(super) struct Navigation {
    appearance: appearance::Appearance,
    children: Children,
    tree: workspace::Tree,
    outline: u16,
    expanded: bool,
    drag: Option<TreeDrag>,
    grip_hot: bool,
    ruler_drag: Option<(i32, usize)>,
    pub(super) style: bool,
    sample: Option<(Preferences, bool, text::View)>,
    titles: Vec<String>,
    max_width: i32,
    drawer: bool,
    other_tree: bool,
    pub(super) peek: bool,
    pub(super) components: [bool; 3],
}
impl Default for Navigation {
    fn default() -> Self {
        let mut tree = workspace::Tree::default();
        tree.width = registry::read(registry::KEY, w!("TreeWidth"))
            .unwrap_or(240)
            .clamp(180, 460) as i32;
        let outline = registry::read(registry::KEY, w!("HeadingRail"))
            .filter(|i| *i < 3)
            .map_or(RULER, |i| HIDE + i as u16);
        Self {
            appearance: appearance::Appearance::default(),
            children: Children::default(),
            tree,
            outline,
            expanded: false,
            drag: None,
            grip_hot: false,
            ruler_drag: None,
            style: false,
            sample: None,
            titles: Vec::new(),
            max_width: 460,
            drawer: false,
            other_tree: false,
            peek: false,
            components: [w!("FocusDock"), w!("FocusStatus"), w!("FocusOutline")]
                .map(|key| !cfg!(test) && registry::read(registry::KEY, key) == Some(1)),
        }
    }
}
impl Navigation {
    fn stop_drag(&mut self) {
        if self.drag.take().is_some()
            && let Some(&grip) = self.children.handles.get(&GRIP)
            && unsafe { GetCapture() } == grip
        {
            let _ = unsafe { ReleaseCapture() };
        }
        self.grip_hot = false;
    }
    pub(super) fn focus_changed(&mut self) {
        self.peek = false;
        self.expanded = false;
        self.style = false;
        HOVER.set(None);
    }
    pub fn front(&self) {
        // Floating panels sit above the editing controls on a narrow window.
        let controls = &self.children.handles;
        for (&id, &h) in controls
            .iter()
            .filter(|(id, _)| **id != FILTER)
            .chain(controls.get_key_value(&FILTER))
        {
            if !about::open()
                && (matches!(id, BAR | FOCUS_CAPSULE | SAVE_DETAILS | MODE_HINT)
                    && self.children.seen & (1 << (id - TREE)) != 0
                    || (self.tree.open
                        && self.drawer
                        && matches!(
                            id,
                            FILTER
                                | FILES
                                | FOLDER
                                | SIDE_NEW
                                | TREE_EMPTY
                                | CHANGE_FOLDER
                                | GRIP
                                | FILTER_LABEL
                        ))
                    || self.style && id == STYLE)
                || about::open() && id == INFO_CARD
            {
                unsafe {
                    let _ = SetWindowPos(
                        h,
                        Some(HWND_TOP),
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                    );
                }
            }
        }
    }
    pub fn hide(&mut self) {
        self.children.seen = 0;
        self.children.finish();
        self.expanded = false;
        self.style = false;
        self.sample = None;
        self.tree.open = false;
        self.other_tree = false;
        self.stop_drag();
        self.ruler_drag = None;
        HOVER.set(None);
    }
}

impl Host {
    pub(super) fn navigation_keyboard_active(&self) -> bool {
        self.title_keyboard_active() || self.navigation.style || about::open()
    }

    #[cfg(test)]
    pub(super) fn check_navigation(&mut self) -> Result<()> {
        use windows::Win32::UI::Controls::{EM_GETFIRSTVISIBLELINE, EM_GETRECT};
        let window = self.window;
        let view = self.view.as_ref().unwrap();
        let handle = view.handle();
        let raw = view.content()?;
        let before = view.selection();
        let dpi = unsafe { GetDpiForWindow(window).max(96) } as i32;
        let mut old = RECT::default();
        unsafe {
            GetWindowRect(window, &mut old)?;
        }
        let measure = || unsafe {
            let mut rect = RECT::default();
            SendMessageW(
                handle,
                EM_GETRECT,
                None,
                Some(LPARAM((&raw mut rect) as isize)),
            );
            let top = SendMessageW(handle, EM_GETFIRSTVISIBLELINE, None, None).0;
            (rect.left, rect.top, rect.right, rect.bottom, top)
        };
        let resize = |w, h| unsafe {
            SetWindowPos(
                window,
                None,
                0,
                0,
                w,
                h,
                SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
            )
        };
        self.navigation.outline = RULER;
        for width in [1360, 390, 320] {
            resize(width * dpi / 96, 720 * dpi / 96)?;
            self.layout()?;
            chrome::check(self, width)?;
            if width > 800 {
                self.check_title_focus()?;
            }
            let reading = measure();
            self.focus()?;
            assert!(visible(window, BAR).is_none());
            assert!(visible(window, FOCUS_CAPSULE).is_some());
            let focused = measure();
            self.check_capsule_focus()?;
            assert_eq!(focused, reading, "entering focus moved the document");
            self.navigation.peek = true;
            self.layout()?;
            assert!(visible(window, BAR).is_some());
            assert_eq!(
                measure(),
                focused,
                "revealing the title bar moved the document"
            );
            self.focus()?;
            let body = measure();
            assert_eq!(body, reading, "leaving focus moved the document");
            self.navigate(TREE)?;
            assert!(visible(window, FILES).is_some());
            assert_eq!(measure(), body, "opening the document tree moved text");
            self.navigation.tree.width = 460;
            self.layout()?;
            assert_eq!(measure(), body, "dragging the tree moved text");
            self.navigate(SIDE_CLOSE)?;
            assert_eq!(measure(), body);
            self.navigate(OUTLINE)?;
            assert_eq!(visible(window, HEADINGS).is_some(), width >= 768);
            assert_eq!(measure(), body);
            self.navigate(PIN)?;
            let rail = visible(window, SCALE);
            assert_eq!(rail.is_some(), width >= 768);
            if let Some(rail) = rail {
                unsafe {
                    let mut marks = RECT::default();
                    GetWindowRect(rail, &mut marks)?;
                    let mut start = POINT {
                        x: marks.left,
                        y: marks.top,
                    };
                    ScreenToClient(handle, &mut start).ok()?;
                    assert!(
                        start.x >= body.2,
                        "rail overlaps text at width {width}: {} vs {body:?}",
                        start.x
                    );
                }
            }
            self.navigate(PAINT)?;
            assert!(visible(window, STYLE).is_some());
            self.navigate(STYLE_CLOSE)?;
            assert_eq!(measure(), body);
        }
        resize(old.right - old.left, old.bottom - old.top)?;
        self.layout()?;
        assert_eq!(self.view.as_ref().unwrap().selection(), before);
        assert_eq!(self.view.as_ref().unwrap().content()?, raw);
        Ok(())
    }

    pub(super) fn navigation_layout(&mut self) -> Result<()> {
        self.sample_layout()?;
        let window = self.window;
        let mut r = RECT::default();
        let dpi = unsafe {
            GetClientRect(window, &mut r)?;
            GetDpiForWindow(window).max(96) as i32
        };
        let w = r.right * 96 / dpi;
        let h = r.bottom * 96 / dpi;
        let p = self.prefs;
        let palette = p.theme.palette(p.system_dark());
        COLORS.set(Some(palette));
        WORKSPACE.set(self.navigation.tree.loaded());
        FOCUS_OPTIONS.set(
            self.focused
                .then_some((self.navigation.components[0], self.navigation.components[1])),
        );
        if self.navigation.drawer != (w < 768) {
            std::mem::swap(
                &mut self.navigation.tree.open,
                &mut self.navigation.other_tree,
            );
            self.navigation.drawer = w < 768;
        }
        if self.navigation.drawer
            || !self.navigation.tree.open
            || self.focused
            || self.navigation.drag.is_some_and(|drag| drag.dpi != dpi)
        {
            self.navigation.stop_drag();
        }
        chrome::update(
            self,
            w,
            dpi,
            self.navigation.tree.open && !self.focused,
            palette,
        );
        let details = self.save_details();
        let nav = &mut self.navigation;
        let c = &mut nav.children;
        c.begin(dpi);
        let top = bar_height(window);
        if !self.focused || nav.peek {
            c.place(window, BAR, "标题栏", [0, 0, w, TOP_HEIGHT], false)?;
            if let Some((x, title)) = details {
                let height = 18 + render::status_rows(&title).len() as i32 * 22;
                c.place(window, SAVE_DETAILS, &title, [x, 36, 240, height], false)?;
            } else if let Some((x, title)) = chrome::mode_hint() {
                c.place(window, MODE_HINT, title, [x - 21, 36, 42, 27], false)?;
            }
        }
        if self.focused {
            c.place(
                window,
                FOCUS_CAPSULE,
                "退出专注与显示选项",
                [w - 128, 12 + if nav.peek { TOP_HEIGHT } else { 0 }, 112, 26],
                false,
            )?;
        }
        let (start, end) = text::bounds(r.right, p.width, dpi);
        nav.max_width = if nav.drawer {
            (w * 4 / 5).clamp(180, 460)
        } else if self.view.is_none() {
            460
        } else {
            (start * 96 / dpi - 16).clamp(180, 460)
        };
        let side = nav.tree.width.min(nav.max_width);
        if let (Some(_view), Some(doc)) = (&self.view, self.reader.current()) {
            let show = if self.focused {
                nav.components[2]
            } else {
                nav.outline != HIDE
            };
            if w >= 768 && !self.dock.comparing && show && !doc.headings.is_empty() {
                let expanded = nav.outline == OUTLINE || nav.expanded;
                let y = top + ((h - top) * 22 / 100).max(62) + 4;
                let height = (h * 57 / 100).min(h - 170).max(21);
                let actual = height.min(doc.headings.len().min(500) as i32 * 21);
                MARKS.with_borrow_mut(|marks| {
                    marks.clear();
                    marks.extend(doc.headings.iter().map(|hd| hd.level));
                });
                if expanded {
                    let width = if nav.expanded {
                        190
                    } else {
                        (w - end * 96 / dpi - 32).clamp(72, 190)
                    };
                    let x = w - width - 24;
                    c.place(
                        window,
                        PIN,
                        &format!("大纲  {}", doc.headings.len()),
                        [x, y, width, 24],
                        nav.outline == OUTLINE,
                    )?;
                    let list =
                        c.place(window, HEADINGS, "大纲", [x, y + 24, width, actual], false)?;
                    let titles = doc
                        .headings
                        .iter()
                        .map(|hd| {
                            format!(
                                "{}{}",
                                "  ".repeat(hd.level.saturating_sub(1) as usize),
                                hd.title
                            )
                        })
                        .collect::<Vec<_>>();
                    if nav.titles != titles {
                        set_list(list, titles.iter().cloned());
                        nav.titles = titles;
                    }
                } else {
                    c.place(window, SCALE, "大纲刻度尺", [w - 51, y, 27, actual], false)?;
                    if let Some(i) = HOVER.get().filter(|i| *i < doc.headings.len()) {
                        let center =
                            y + ((2 * i + 1) * actual as usize / (2 * doc.headings.len())) as i32;
                        let title = &doc.headings[i].title;
                        let width = (title.chars().count() as i32 * 15 + 15).clamp(54, 240);
                        c.place(
                            window,
                            HINT,
                            title,
                            [w - 57 - width, center - 13, width, 26],
                            false,
                        )?;
                    }
                }
            }
        }
        if nav.tree.open && !self.focused && !self.dock.comparing {
            c.place(
                window,
                FOLDER,
                &nav.tree.title(),
                [0, top, side - 64, 38],
                false,
            )?;
            c.place(
                window,
                SIDE_NEW,
                "新建文档",
                [side - 64, top, 26, 38],
                false,
            )?;
            c.place(
                window,
                CHANGE_FOLDER,
                "切换文件夹",
                [side - 38, top, 32, 38],
                false,
            )?;
            let filter = if nav.tree.empty() {
                c.place(window, FILTER_LABEL, "", [0, top + 38, side - 6, 10], false)?;
                if !nav.tree.loaded() {
                    c.place(
                        window,
                        TREE_EMPTY,
                        "打开文件夹",
                        [0, top + 48, side - 6, 58],
                        false,
                    )?;
                }
                None
            } else {
                c.place(
                    window,
                    FILTER_LABEL,
                    "筛选",
                    [0, top + 38, side - 6, 47],
                    false,
                )?;
                Some(c.place(window, FILTER, "", [22, top + 47, side - 44, 16], false)?)
            };
            let start = top
                + if !nav.tree.loaded() {
                    106
                } else if nav.tree.empty() {
                    48
                } else {
                    85
                };
            let list = c.place(
                window,
                FILES,
                "文档树",
                [0, start, side - 6, h - start],
                false,
            )?;
            let grip = c.place(
                window,
                GRIP,
                "",
                [side - 6, top, 6, h - top],
                nav.drag.is_some(),
            )?;
            if nav.grip_hot && nav.drag.is_none() {
                unsafe {
                    SetWindowLongPtrW(grip, GWLP_USERDATA, 2);
                }
            }
            if nav.tree.changed {
                let mut query = [0; 256];
                let n =
                    filter.map_or(0, |edit| unsafe { GetWindowTextW(edit, &mut query) }) as usize;
                let filter = String::from_utf16_lossy(&query[..n]);
                set_list(list, nav.tree.filter(&filter));
                for (index, flags) in nav.tree.rows(!filter.trim().is_empty()).enumerate() {
                    unsafe {
                        SendMessageW(
                            list,
                            LB_SETITEMDATA,
                            Some(WPARAM(index)),
                            Some(LPARAM(flags)),
                        );
                    }
                }
            }
            if let Some(doc) = self.reader.current()
                && let Some(index) = nav.tree.index(doc.path())
            {
                unsafe {
                    SendMessageW(list, LB_SETCURSEL, Some(WPARAM(index)), None);
                }
            }
            if nav.drag.is_some() {
                c.place(
                    window,
                    FOLDER,
                    &format!("{side} px"),
                    [0, top, side - 64, 38],
                    true,
                )?;
            }
        }
        if nav.style {
            c.style_panel(window, p, [w, h, top], nav.appearance, nav.sample.is_some())?;
            if let Some((_, _, sample)) = &nav.sample {
                c.fit_sample(sample.handle(), w)?;
            }
        }
        if about::open() {
            about::layout(c, window, w, h)?;
        }
        c.finish();
        unsafe {
            let _ = CheckMenuRadioItem(
                GetSubMenu(self.menu, 3),
                HIDE.into(),
                OUTLINE.into(),
                nav.outline.into(),
                MF_BYCOMMAND.0,
            );
            CheckMenuItem(
                GetSubMenu(self.menu, 2),
                TREE.into(),
                if nav.tree.open {
                    MF_CHECKED
                } else {
                    MF_UNCHECKED
                }
                .0,
            );
        }
        Ok(())
    }

    pub(super) fn receive_tree(&mut self) {
        match self.navigation.tree.receive() {
            Ok(false) => {}
            Ok(true) => {
                if self.navigation.tree.empty() {
                    dock::notice(
                        self.window,
                        dock::Level::Warning,
                        "此目录没有 Markdown 文件",
                        "",
                    );
                }
                if let Err(e) = self.layout() {
                    alert(Some(self.window), &e.to_string());
                }
            }
            Err(e) => {
                let _ = self.layout();
                alert(Some(self.window), &e.to_string());
            }
        }
    }

    fn jump_heading(&mut self, index: usize) -> Result<()> {
        self.sync()?;
        self.seek_heading(index)
    }

    pub(super) fn navigate(&mut self, id: u16) -> Result<()> {
        let nav = &mut self.navigation;
        match id {
            SET_STYLE..=LAST_STYLE => return self.select_style(id),
            SWITCH_MODE | LIGHT_MODE..=SYSTEM_MODE => return self.adjust_colors(id),
            FOLDER | CHANGE_FOLDER | TREE_EMPTY => {
                if let Some(path) = workspace::choose(self.window)? {
                    nav.tree.start(self.window, path)?;
                    nav.style = false;
                    if let Some(&h) = nav.children.handles.get(&FILTER) {
                        unsafe {
                            SetWindowTextW(h, w!(""))?;
                        }
                    }
                }
            }
            TREE => {
                nav.tree.open = self.focused || !nav.tree.open;
                nav.style = false;
                if nav.tree.open && !nav.children.handles.contains_key(&FILTER) {
                    nav.tree.changed = true;
                }
                if self.focused {
                    return self.focus();
                }
            }
            SIDE_CLOSE => nav.tree.open = false,
            FILTER => nav.tree.changed = true,
            FILES => {
                if let Some(index) = nav.children.selected(FILES)
                    && let Some(path) = nav.tree.click(index)
                {
                    if nav.drawer {
                        nav.tree.open = false;
                    }
                    self.open(path)?;
                }
            }
            SIDE_NEW => return self.new_draft(),
            PAINT | STYLE_CLOSE => {
                nav.style = !nav.style && id == PAINT;
                if nav.style {
                    nav.tree.open = false;
                    style::panel::reset(false);
                }
            }
            TYPOGRAPHY..=LAST_OPTION => {
                let row = usize::from((id - TYPOGRAPHY) / 3);
                let count = BODY_OPTIONS[row].len();
                let i = self.prefs.body.index(row);
                let step = match (id - TYPOGRAPHY) % 3 {
                    0 => count - 1,
                    2 => 1,
                    _ => return self.choose_type(row, style::panel::anchor(self.window, id)?),
                };
                let next = (1..=count)
                    .map(|n| (i + n * step) % count)
                    .find(|&index| available(row, index))
                    .unwrap_or(0);
                return self.command(settings::choice(row, next), 0);
            }
            RESET_BODY => return self.command(settings::RESET, 0),
            LARGE => return self.command(LARGER, 0),
            SMALL => return self.command(SMALLER, 0),
            RESET => return self.command(NORMAL, 0),
            HIDE..=OUTLINE | PIN => {
                nav.outline = if id != PIN {
                    id
                } else if nav.outline == OUTLINE {
                    RULER
                } else {
                    OUTLINE
                };
                nav.expanded = false;
                HOVER.set(None);
                if !cfg!(test) {
                    registry::write(w!("HeadingRail"), (nav.outline - HIDE).into());
                }
            }
            HEADINGS => {
                if let Some(index) = nav.children.selected(HEADINGS) {
                    self.jump_heading(index)?;
                }
            }
            _ => {}
        }
        self.layout()?;
        if self.navigation.style
            && let Some(panel) = visible(self.window, STYLE)
        {
            unsafe {
                let _ = SetFocus(Some(panel));
            }
        } else if id != FILTER
            && let Some(view) = &self.view
        {
            unsafe {
                let _ = SetFocus(Some(view.handle()));
            }
        }
        Ok(())
    }

    pub(super) fn navigation_message(&mut self, msg: &MSG) -> Result<bool> {
        let grip = self.navigation.children.handles.get(&GRIP).copied();
        if self.navigation.drag.is_some()
            && (matches!(msg.message, WM_CANCELMODE | WM_CAPTURECHANGED)
                || Some(unsafe { GetCapture() }) != grip)
        {
            self.navigation.stop_drag();
            self.layout()?;
        }
        if matches!(msg.message, WM_MOUSEMOVE | WM_NCMOUSEMOVE)
            || msg.message == WM_MOUSELEAVE && grip == Some(msg.hwnd)
        {
            let hot =
                msg.message == WM_MOUSEMOVE && grip == Some(msg.hwnd) && !self.navigation.drawer;
            if hot != self.navigation.grip_hot {
                self.navigation.grip_hot = hot;
                if let Some(grip) = visible(self.window, GRIP)
                    && self.navigation.drag.is_none()
                {
                    unsafe {
                        if hot && !cfg!(test) {
                            let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT {
                                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                                dwFlags: TME_LEAVE,
                                hwndTrack: grip,
                                ..Default::default()
                            });
                        }
                        SetWindowLongPtrW(grip, GWLP_USERDATA, if hot { 2 } else { 0 });
                        let _ = InvalidateRect(Some(grip), None, false);
                    }
                }
            }
        }
        if about::update::tick(self.window, msg) {
            return Ok(true);
        }
        if about::open() {
            return self.about_message(msg);
        }
        if self.chrome_message(msg)? {
            return Ok(true);
        }
        let window = self.window;
        let composing = self.composing();
        if !composing && self.navigation.style && self.panel_message(msg)? {
            return Ok(true);
        }
        let nav = &mut self.navigation;
        let id = unsafe { GetDlgCtrlID(msg.hwnd) } as u16;
        if msg.message == WM_KEYDOWN && !composing {
            let key = VIRTUAL_KEY(msg.wParam.0 as u16);
            if key == VK_ESCAPE && (nav.style || nav.expanded || nav.tree.open && !self.focused) {
                nav.style = false;
                nav.expanded = false;
                nav.tree.open = false;
                self.layout()?;
                if let Some(view) = &self.view {
                    unsafe {
                        let _ = SetFocus(Some(view.handle()));
                    }
                }
                return Ok(true);
            }
            if id == FILTER {
                if key == VK_E && unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0 {
                    return Ok(false);
                }
                if key == VK_TAB {
                    return Ok(unsafe { GetKeyState(VK_CONTROL.0 as i32) } >= 0);
                }
                if key == VK_RETURN || key == VK_DOWN {
                    if let Some(&list) = nav.children.handles.get(&FILES) {
                        unsafe {
                            let _ = SetFocus(Some(list));
                            SendMessageW(list, LB_SETCURSEL, Some(WPARAM(0)), None);
                        }
                        if key == VK_RETURN {
                            self.navigate(FILES)?;
                        }
                    }
                } else {
                    unsafe {
                        let _ = TranslateMessage(msg);
                        DispatchMessageW(msg);
                    }
                }
                return Ok(true);
            }
            if matches!(id, FILES | HEADINGS) && key == VK_RETURN {
                self.navigate(id)?;
                return Ok(true);
            }
        }
        if msg.message == WM_LBUTTONDOWN {
            if grip == Some(msg.hwnd) && nav.tree.open && !nav.drawer {
                let mut point = msg.pt;
                unsafe {
                    ScreenToClient(window, &mut point).ok()?;
                    nav.drag = Some(TreeDrag {
                        x: point.x,
                        width: nav.tree.width.min(nav.max_width),
                        dpi: nav.children.dpi,
                    });
                    SetWindowLongPtrW(msg.hwnd, GWLP_USERDATA, 1);
                    let _ = InvalidateRect(Some(msg.hwnd), None, false);
                    SetCapture(msg.hwnd);
                }
                return Ok(true);
            }
            if self.view.as_ref().is_some_and(|v| v.handle() == msg.hwnd)
                && (nav.style || nav.expanded || nav.tree.open && nav.drawer)
            {
                nav.style = false;
                nav.expanded = false;
                if nav.drawer {
                    nav.tree.open = false;
                }
                self.layout()?;
                return Ok(false);
            }
        }
        if !matches!(msg.message, WM_MOUSEMOVE | WM_LBUTTONUP | WM_LBUTTONDOWN) {
            return Ok(false);
        }
        if grip == Some(msg.hwnd) && !nav.drawer {
            if !cfg!(test) {
                unsafe {
                    let _ = SetCursor(Some(LoadCursorW(None, IDC_SIZEWE)?));
                }
            }
            if let Some(drag) = nav.drag {
                let mut local = msg.pt;
                unsafe {
                    ScreenToClient(window, &mut local).ok()?;
                }
                let width = drag.width_at(local.x, nav.max_width);
                if width != drag.width || nav.tree.width <= nav.max_width {
                    nav.tree.width = width;
                }
                if msg.message == WM_LBUTTONUP {
                    nav.stop_drag();
                    if !cfg!(test) {
                        registry::write(w!("TreeWidth"), nav.tree.width as u32);
                    }
                }
                self.layout()?;
            }
            return Ok(true);
        }
        if id == SCALE {
            let Some(doc) = self.reader.current() else {
                return Ok(false);
            };
            let n = doc.headings.len();
            if n == 0 {
                return Ok(false);
            }
            let mut bounds = RECT::default();
            unsafe {
                GetWindowRect(msg.hwnd, &mut bounds)?;
            }
            let y = msg.pt.y;
            let i = (((y - bounds.top).max(0) as usize * n)
                / (bounds.bottom - bounds.top).max(1) as usize)
                .min(n - 1);
            let prior = HOVER.replace(Some(i));
            if msg.message == WM_LBUTTONDOWN {
                nav.ruler_drag = Some((y, i));
                unsafe {
                    SetCapture(msg.hwnd);
                }
            } else if let Some((start, initial)) = nav.ruler_drag {
                let moved = (start - y).abs() > 3 || initial != i;
                if msg.message == WM_LBUTTONUP {
                    let _ = unsafe { ReleaseCapture() };
                    nav.ruler_drag = None;
                    nav.expanded = !moved;
                    HOVER.set(None);
                    self.jump_heading(i)?;
                } else if moved && prior != Some(i) {
                    self.jump_heading(i)?;
                }
            }
            if prior != Some(i) || msg.message == WM_LBUTTONUP {
                self.layout()?;
            }
            return Ok(true);
        } else if msg.message == WM_MOUSEMOVE {
            let mut refresh = HOVER.take().is_some();
            if nav.expanded && !matches!(id, HEADINGS | PIN) {
                nav.expanded = false;
                refresh = true;
            }
            if refresh {
                self.layout()?;
            }
        }
        Ok(false)
    }
}
