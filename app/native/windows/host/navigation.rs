//! Lightweight document controls. They never own a second copy of the
//! editor text. Folder enumeration starts only on an explicit open request.
#[cfg(test)]
mod capture;
mod style;
mod workspace;
use super::*;
use justmd_native::appearance::Palette;
use std::{cell::RefCell, collections::BTreeMap};
use windows::Win32::{
    Graphics::Gdi::*,
    UI::Controls::{
        DRAWITEMSTRUCT, EM_SETCUEBANNER, EM_SETLIMITTEXT, MEASUREITEMSTRUCT, ODS_FOCUS,
        ODS_SELECTED,
    },
};

pub(super) const TREE: u16 = 210;
pub(super) const FOLDER: u16 = 211;
const FILTER: u16 = 212;
const FILES: u16 = 213;
const GRIP: u16 = 214;
const NEW_DOC: u16 = 215;
const DOCS: u16 = 216;
const SWITCH: u16 = 217;
const SEARCH: u16 = 218;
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
const LARGE: u16 = 229;
const RESET: u16 = 230;
const STYLE_CLOSE: u16 = 231;
const FIRST_TAB: u16 = 232;
const LAST_TAB: u16 = 243;
const QUICK_SAVE: u16 = 244;
const ZEN: u16 = 245;
const SIDE_CLOSE: u16 = 246;
const SIDE_NEW: u16 = 247;
const FILTER_LABEL: u16 = 248;
const TYPOGRAPHY: u16 = 249;
const LAST_OPTION: u16 = TYPOGRAPHY + BODY_OPTIONS.len() as u16 * 3 - 1;
const RESET_BODY: u16 = LAST_OPTION + 1;
const TOP_HEIGHT: i32 = 34;
pub(super) const LAST: u16 = RESET_BODY;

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
}

fn visible(window: HWND, id: u16) -> Option<HWND> {
    unsafe {
        GetDlgItem(Some(window), id as i32)
            .ok()
            .filter(|h| GetWindowLongPtrW(*h, GWL_STYLE) & WS_VISIBLE.0 as isize != 0)
    }
}

pub(crate) fn bar_height(window: HWND) -> i32 {
    if visible(window, TREE).is_some() {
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

fn render(item: &DRAWITEMSTRUCT, p: Palette) {
    let id = item.CtlID as u16;
    let dc = item.hDC;
    let mut r = item.rcItem;
    let list = matches!(id, STYLE | HEADINGS | FILES);
    let flags = if list {
        0
    } else {
        unsafe { GetWindowLongPtrW(item.hwndItem, GWLP_USERDATA) }
    };
    let active = flags != 0 || item.itemState.0 & (ODS_SELECTED.0 | ODS_FOCUS.0) != 0;
    unsafe {
        let save = SaveDC(dc);
        if save == 0 {
            return;
        }
        let brush = GetStockObject(DC_BRUSH);
        SetDCBrushColor(
            dc,
            text::bgr(if id == SCALE {
                p.background
            } else if active {
                p.separator
            } else {
                p.chrome
            }),
        );
        FillRect(dc, &r, HBRUSH(brush.0));
        if id == SCALE {
            MARKS.with_borrow(|levels| {
                for (i, &level) in levels.iter().enumerate() {
                    let near = HOVER.get().map_or(3, |n| i.abs_diff(n));
                    let len = (r.right
                        * match level {
                            1 => 60,
                            2 => 42,
                            _ => 26,
                        }
                        / 100)
                        + (3 - near.min(3)) as i32 * r.right / 10;
                    let y = ((2 * i + 1) as i32 * r.bottom) / (2 * levels.len()) as i32;
                    SetDCBrushColor(
                        dc,
                        text::bgr(if near == 0 { p.accent } else { p.secondary }),
                    );
                    FillRect(
                        dc,
                        &RECT {
                            left: r.right - len - 1,
                            right: r.right - 1,
                            top: y,
                            bottom: y + if near == 0 { 3 } else { 1 },
                        },
                        HBRUSH(brush.0),
                    );
                }
            });
        } else if list && item.itemID != u32::MAX {
            let index = item.itemID as usize;
            let len = SendMessageW(item.hwndItem, LB_GETTEXTLEN, Some(WPARAM(index)), None).0;
            if (0..=65_536).contains(&len) {
                let mut label = vec![0; len as usize + 1];
                SendMessageW(
                    item.hwndItem,
                    LB_GETTEXT,
                    Some(WPARAM(index)),
                    Some(LPARAM(label.as_mut_ptr() as isize)),
                );
                let font = SendMessageW(item.hwndItem, WM_GETFONT, None, None);
                if font.0 != 0 {
                    SelectObject(dc, HGDIOBJ(font.0 as _));
                }
                SetBkMode(dc, TRANSPARENT);
                SetTextColor(dc, text::bgr(if active { p.accent } else { p.foreground }));
                let pitch = (r.bottom - r.top) / 2;
                r.left += pitch;
                r.right -= pitch;
                if id == STYLE
                    && let Some(theme) = Theme::ALL.get(index)
                {
                    let sample = theme.palette(p.foreground > p.background);
                    SelectObject(dc, brush);
                    SelectObject(dc, GetStockObject(DC_PEN));
                    SetDCBrushColor(dc, text::bgr(sample.background));
                    SetDCPenColor(dc, text::bgr(sample.accent));
                    let y = r.top + pitch / 2;
                    let _ = RoundRect(dc, r.left, y, r.left + pitch + 2, y + pitch, 6, 6);
                    r.left += pitch + 3;
                }
                DrawTextW(
                    dc,
                    &mut label[..len as usize],
                    &mut r,
                    DT_SINGLELINE | DT_VCENTER | DT_LEFT | DT_END_ELLIPSIS | DT_NOPREFIX,
                );
            }
        } else if !list {
            let font = SendMessageW(item.hwndItem, WM_GETFONT, None, None);
            if font.0 != 0 {
                SelectObject(dc, HGDIOBJ(font.0 as _));
            }
            SetBkMode(dc, TRANSPARENT);
            SetTextColor(
                dc,
                text::bgr(if active || id == HINT {
                    p.accent
                } else if id == FILTER_LABEL {
                    p.secondary
                } else {
                    p.foreground
                }),
            );
            let mut buf = [0; 256];
            let len = GetWindowTextW(item.hwndItem, &mut buf) as usize;
            r.left += 2;
            r.right -= 2;
            DrawTextW(
                dc,
                &mut buf[..len],
                &mut r,
                DT_SINGLELINE | DT_VCENTER | DT_CENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
            );
            if (FIRST_TAB..=LAST_TAB).contains(&id) {
                SetDCBrushColor(dc, text::bgr(if active { p.accent } else { p.separator }));
                let line = if active {
                    RECT {
                        top: r.bottom - 2,
                        ..r
                    }
                } else {
                    RECT {
                        left: r.right - 1,
                        top: r.bottom / 4,
                        bottom: r.bottom * 3 / 4,
                        ..r
                    }
                };
                FillRect(dc, &line, HBRUSH(brush.0));
            }
        }
        let _ = RestoreDC(dc, save);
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
                measure.itemHeight = 26 * GetDpiForWindow(window).max(96) / 96;
                Some(LRESULT(1))
            }
            WM_DRAWITEM if (TREE..=LAST).contains(&(w.0 as u16)) => {
                render(&*(l.0 as *const DRAWITEMSTRUCT), COLORS.get()?);
                Some(LRESULT(1))
            }
            WM_COMMAND if (TREE..=LAST).contains(&(w.0 as u16)) => {
                let id = w.0 as u16;
                let code = (w.0 >> 16) as u32;
                let issue = match id {
                    FILES | HEADINGS | STYLE => code == LBN_SELCHANGE,
                    FILTER => code == EN_CHANGE,
                    SCALE | GRIP | HINT | FILTER_LABEL => false,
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
                SetBkColor(dc, text::bgr(p.chrome));
                SetDCBrushColor(dc, text::bgr(p.chrome));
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
                    w!("Microsoft YaHei UI"),
                );
                for (&id, &h) in &self.handles {
                    SendMessageW(h, WM_SETFONT, Some(WPARAM(new.0 as usize)), None);
                    if matches!(id, FILES | HEADINGS | STYLE) {
                        SendMessageW(
                            h,
                            LB_SETITEMHEIGHT,
                            None,
                            Some(LPARAM((26 * dpi / 96) as isize)),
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
                    FILES | HEADINGS | STYLE => (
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
                SendMessageW(child, WM_SETFONT, Some(WPARAM(self.font.0 as usize)), None);
                if id == FILTER {
                    SendMessageW(child, EM_SETLIMITTEXT, Some(WPARAM(255)), None);
                    SendMessageW(
                        child,
                        EM_SETCUEBANNER,
                        Some(WPARAM(1)),
                        Some(LPARAM(w!("筛选文档").as_ptr() as isize)),
                    );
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

pub(super) struct Navigation {
    children: Children,
    tree: workspace::Tree,
    outline: u16,
    expanded: bool,
    drag: bool,
    ruler_drag: Option<(i32, usize)>,
    pub(super) style: bool,
    sample: Option<(Preferences, bool, text::View)>,
    first_tab: usize,
    titles: Vec<String>,
    max_width: i32,
    drawer: bool,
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
            children: Children::default(),
            tree,
            outline,
            expanded: false,
            drag: false,
            ruler_drag: None,
            style: false,
            sample: None,
            first_tab: 0,
            titles: Vec::new(),
            max_width: 460,
            drawer: false,
        }
    }
}
impl Navigation {
    pub fn front(&self) {
        // Floating panels sit above the editing controls on a narrow window.
        for (&id, &h) in &self.children.handles {
            if (self.tree.open
                && self.drawer
                && matches!(
                    id,
                    FILTER | FILES | FOLDER | SIDE_NEW | SIDE_CLOSE | GRIP | FILTER_LABEL
                ))
                || self.style
                    && matches!(
                        id,
                        STYLE | STYLE_CLOSE | SMALL | LARGE | RESET | TYPOGRAPHY..=RESET_BODY
                    )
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
        self.drag = false;
        self.ruler_drag = None;
        HOVER.set(None);
    }
}

impl Host {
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
            let body = measure();
            self.navigate(TREE)?;
            assert!(visible(window, FILES).is_some());
            assert_eq!(measure(), body, "opening the document tree moved text");
            self.navigation.tree.width = 460;
            self.layout()?;
            assert_eq!(measure(), body, "dragging the tree moved text");
            self.navigate(SIDE_CLOSE)?;
            assert_eq!(measure(), body);
            self.navigate(OUTLINE)?;
            assert!(visible(window, HEADINGS).is_some());
            assert_eq!(measure(), body);
            self.navigate(PIN)?;
            let rail = visible(window, SCALE).unwrap();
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
        let nav = &mut self.navigation;
        let c = &mut nav.children;
        if self.focused || self.dock.comparing {
            c.seen = 0;
            c.finish();
            return Ok(());
        }
        let mut r = RECT::default();
        let dpi = unsafe {
            GetClientRect(window, &mut r)?;
            GetDpiForWindow(window).max(96) as i32
        };
        let w = r.right * 96 / dpi;
        let h = r.bottom * 96 / dpi;
        let p = self.prefs;
        COLORS.set(Some(p.theme.palette(p.system_dark())));
        c.begin(dpi);
        let top = if self.view.is_some() { TOP_HEIGHT } else { 0 };
        let left = crate::preferences::inset((r.right - 18 * dpi / 96).max(1), p.width, dpi) * 96
            / dpi
            - 16;
        nav.drawer = left < 180;
        nav.max_width = if nav.drawer {
            (w - 45).clamp(180, 460)
        } else {
            left.min(460)
        };
        let side = nav.tree.width.min(nav.max_width);
        if let (Some(view), Some(doc)) = (&self.view, self.reader.current()) {
            c.place(window, TREE, "目录", [0, 0, 49, top], nav.tree.open)?;
            let mut right = w;
            for (id, title, width, selected) in [
                (
                    SWITCH,
                    if view.instant() {
                        "即时编辑"
                    } else if view.source() {
                        "源码"
                    } else {
                        "预览"
                    },
                    75,
                    false,
                ),
                (SEARCH, "查找", 47, false),
                (PAINT, "样式", 47, nav.style),
                (ZEN, "专注", 47, false),
                (QUICK_SAVE, "保存", 47, view.dirty),
                (NEW_DOC, "＋", 32, false),
            ] {
                if right - width < 170 {
                    break;
                }
                right -= width;
                c.place(window, id, title, [right, 0, width, top], selected)?;
            }
            let available = right - 49;
            let count = if self.multiple {
                (available / 112).clamp(1, 12) as usize
            } else {
                1
            };
            if !self.multiple || count == 1 || self.tabs.len() > count {
                let name = self.tabs[self.current]
                    .path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy();
                let short = !self.multiple || count == 1;
                let label = if short {
                    format!("{}{name}  ▾", if view.dirty { "● " } else { "" })
                } else {
                    "⋯".into()
                };
                let size = if short { available } else { 32 };
                right -= size;
                c.place(window, DOCS, &label, [right, 0, size, top], false)?;
            }
            if self.multiple && count > 1 {
                let n = count.min(self.tabs.len());
                nav.first_tab = self.current.saturating_sub(n - 1);
                for (i, tab) in self.tabs.iter().skip(nav.first_tab).take(n).enumerate() {
                    let active = nav.first_tab + i == self.current;
                    let dirty = if active {
                        view.dirty
                    } else {
                        tab.draft.dirty()
                    };
                    let name = tab.path.file_name().unwrap_or_default().to_string_lossy();
                    let label = format!("{}{name}", if dirty { "● " } else { "" });
                    let x = |i: usize| 49 + (right - 49) * i as i32 / n as i32;
                    c.place(
                        window,
                        FIRST_TAB + i as u16,
                        &label,
                        [x(i), 0, x(i + 1) - x(i), top],
                        active,
                    )?;
                }
            }
            if nav.outline != HIDE && !doc.headings.is_empty() {
                let expanded = nav.outline == OUTLINE || nav.expanded;
                let y = top + 80;
                let height = (h - y - 94).max(36);
                if expanded {
                    let width = 240.min(w - 46);
                    let x = w - width - 18;
                    c.place(
                        window,
                        PIN,
                        if nav.outline == OUTLINE {
                            "大纲 · 取消固定"
                        } else {
                            "大纲 · 固定"
                        },
                        [x, y, width, 28],
                        nav.outline == OUTLINE,
                    )?;
                    let list = c.place(
                        window,
                        HEADINGS,
                        "大纲",
                        [x, y + 28, width, height - 28],
                        false,
                    )?;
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
                    let actual = height.min(doc.headings.len().min(500) as i32 * 24).max(14);
                    let y = y + (height - actual) / 2;
                    MARKS.with_borrow_mut(|marks| {
                        marks.clear();
                        marks.extend(doc.headings.iter().map(|hd| hd.level));
                    });
                    // Even in full-width mode retain a gap on both sides of
                    // the rail, including on a narrow high-DPI window.
                    let rail = (left + 8).clamp(8, 21);
                    c.place(window, SCALE, "", [w - 22 - rail, y, rail, actual], false)?;
                    if let Some(i) = HOVER.get().filter(|i| *i < doc.headings.len()) {
                        let center =
                            y + ((2 * i + 1) * actual as usize / (2 * doc.headings.len())) as i32;
                        let title = &doc.headings[i].title;
                        let width = (title.chars().count() as i32 * 15 + 15).clamp(54, 240);
                        c.place(
                            window,
                            HINT,
                            title,
                            [w - 45 - width, center - 13, width, 26],
                            false,
                        )?;
                    }
                }
            }
        }
        if nav.tree.open {
            c.place(
                window,
                FOLDER,
                &nav.tree.title(),
                [0, top, side - 62, 32],
                false,
            )?;
            c.place(window, SIDE_NEW, "＋", [side - 62, top, 30, 32], false)?;
            c.place(window, SIDE_CLOSE, "×", [side - 32, top, 32, 32], false)?;
            c.place(window, FILTER_LABEL, "筛选", [0, top + 32, 48, 24], false)?;
            let filter = c.place(window, FILTER, "", [48, top + 32, side - 54, 24], false)?;
            let list = c.place(
                window,
                FILES,
                "文档树",
                [0, top + 56, side - 6, h - top - 56],
                false,
            )?;
            c.place(
                window,
                GRIP,
                "",
                [side - 6, top + 32, 6, h - top - 32],
                nav.drag,
            )?;
            if nav.tree.changed {
                let mut query = [0; 256];
                let n = unsafe { GetWindowTextW(filter, &mut query) } as usize;
                set_list(
                    list,
                    nav.tree.filter(&String::from_utf16_lossy(&query[..n])),
                );
            }
            if let Some(doc) = self.reader.current()
                && let Some(index) = nav.tree.index(doc.path())
            {
                unsafe {
                    SendMessageW(list, LB_SETCURSEL, Some(WPARAM(index)), None);
                }
            }
            if nav.drag {
                c.place(
                    window,
                    FOLDER,
                    &format!("{side} px"),
                    [0, top, side - 62, 32],
                    true,
                )?;
            }
        }
        if nav.style {
            c.style_panel(window, p, w, h, top)?;
            if let Some((_, _, sample)) = &nav.sample {
                c.fit_sample(sample.handle(), w)?;
            }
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
        if let (Some(view), Some(doc)) = (&self.view, self.reader.current())
            && let Some(heading) = doc.headings.get(index)
        {
            view.jump(doc, heading.offset);
        }
        Ok(())
    }

    pub(super) fn navigate(&mut self, id: u16) -> Result<()> {
        let nav = &mut self.navigation;
        match id {
            FOLDER => {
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
                nav.tree.open = !nav.tree.open;
                nav.style = false;
                if nav.tree.open && !nav.children.handles.contains_key(&FILTER) {
                    nav.tree.changed = true;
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
            FIRST_TAB..=LAST_TAB => {
                let index = nav.first_tab + (id - FIRST_TAB) as usize;
                self.switch(index)?;
            }
            NEW_DOC | SIDE_NEW => return self.new_draft(),
            DOCS | SWITCH => {
                if let Some(&button) = nav.children.handles.get(&id) {
                    let mut bounds = RECT::default();
                    let cmd = unsafe {
                        GetWindowRect(button, &mut bounds)?;
                        let menu = GetSubMenu(self.menu, if id == DOCS { 4 } else { 2 });
                        TrackPopupMenu(
                            menu,
                            TPM_RETURNCMD | TPM_NONOTIFY,
                            bounds.left,
                            bounds.bottom,
                            None,
                            self.window,
                            None,
                        )
                        .0 as u16
                    };
                    if cmd != 0 {
                        return self.command(cmd, 0);
                    }
                }
            }
            SEARCH => return self.command(FIND, 0),
            ZEN => return self.focus(),
            QUICK_SAVE => return self.command(SAVE, 0),
            PAINT | STYLE_CLOSE => {
                nav.style = !nav.style && id == PAINT;
                if nav.style {
                    nav.tree.open = false;
                }
            }
            TYPOGRAPHY..=LAST_OPTION => {
                let row = usize::from((id - TYPOGRAPHY) / 3);
                let count = BODY_OPTIONS[row].len();
                let i = self.prefs.body.index(row);
                let next = match (id - TYPOGRAPHY) % 3 {
                    0 => (i + count - 1) % count,
                    2 => (i + 1) % count,
                    _ => {
                        let Some(anchor) = visible(self.window, id) else {
                            return Ok(());
                        };
                        return self.choose_type(row, anchor);
                    }
                };
                return self.command(settings::choice(row, next), 0);
            }
            RESET_BODY => return self.command(settings::RESET, 0),
            LARGE | SMALL | RESET | STYLE => {
                let cmd = match id {
                    SMALL => SMALLER,
                    LARGE => LARGER,
                    RESET => NORMAL,
                    _ => {
                        if let Some(index) = nav.children.selected(STYLE) {
                            THEME + index as u16
                        } else {
                            return Ok(());
                        }
                    }
                };
                return self.command(cmd, 0);
            }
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
        if id != FILTER
            && let Some(view) = &self.view
        {
            unsafe {
                let _ = SetFocus(Some(view.handle()));
            }
        }
        Ok(())
    }

    pub(super) fn navigation_message(&mut self, msg: &MSG) -> Result<bool> {
        let window = self.window;
        let composing = self.composing();
        let nav = &mut self.navigation;
        let id = unsafe { GetDlgCtrlID(msg.hwnd) } as u16;
        if msg.message == WM_KEYDOWN && !composing {
            let key = VIRTUAL_KEY(msg.wParam.0 as u16);
            if key == VK_ESCAPE && (nav.style || nav.expanded || nav.tree.open) {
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
            if nav.style && nav.children.style_key(id, key) {
                return Ok(true);
            }
            if id == FILTER {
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
            if matches!(id, FILES | HEADINGS | STYLE) && key == VK_RETURN {
                self.navigate(id)?;
                return Ok(true);
            }
        }
        if msg.message == WM_LBUTTONDOWN {
            if id == GRIP {
                nav.drag = true;
                unsafe {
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
        if matches!(id, GRIP) || nav.drag {
            unsafe {
                let _ = SetCursor(Some(LoadCursorW(None, IDC_SIZEWE)?));
            }
            if nav.drag {
                let mut local = msg.pt;
                unsafe {
                    ScreenToClient(window, &mut local).ok()?;
                }
                nav.tree.width = (local.x * 96 / nav.children.dpi + 3).clamp(180, nav.max_width);
                if msg.message == WM_LBUTTONUP || unsafe { GetCapture() } != msg.hwnd {
                    nav.drag = false;
                    let _ = unsafe { ReleaseCapture() };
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
