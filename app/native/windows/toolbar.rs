//! Native, accessible BUTTON children. Reuse the menu labels as tooltips and
//! leave RichEdit's selection, IME and undo stack owned by the live control.
use crate::{
    host::COMMAND,
    preferences::registry,
    text::{View, bgr},
};
use justmd_native::{
    appearance::Palette,
    commands::{self, Command},
};
use std::cell::Cell;
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        UI::{
            Controls::{
                DRAWITEMSTRUCT, ODS_FOCUS, ODS_SELECTED, TOOLTIPS_CLASSW, TTF_IDISHWND,
                TTF_SUBCLASS, TTM_ADDTOOLW, TTS_ALWAYSTIP, TTS_NOPREFIX, TTTOOLINFOW,
            },
            WindowsAndMessaging::*,
        },
    },
    core::{HSTRING, PWSTR, Result, w},
};

pub const FORMAT_INDEX: i32 = 5;
pub const BOLD: u16 = 100;
pub const ITALIC: u16 = 101;
pub const STRIKE: u16 = 102;
pub const CODE: u16 = 104;
pub const LINK: u16 = 105;
pub const IMAGE: u16 = 106;
pub const EMOJI: u16 = 107;
pub const BULLET: u16 = 115;
pub const ORDERED: u16 = 116;
pub const PALETTE: u16 = 122;
pub const SIZE: u16 = 123;
pub const MORE: u16 = 124;
pub const HIDDEN: u16 = 125;
pub const TOP: u16 = 126;
pub const FLOATING: u16 = 127;
pub const LANGUAGE: u16 = 128;
pub const LAST_LANGUAGE: u16 = LANGUAGE + crate::text::syntax::LANGUAGES.len() as u16 - 1;
const BUTTONS: &[u16] = &[
    108, 109, 110, 119, CODE, IMAGE, EMOJI, BOLD, ITALIC, STRIKE, 114, BULLET, 117, 120, 121,
];
// Command ID = BOLD + index. The same table supplies menu, toolbar and keyboard.
const ACTIONS: [(&str, &str, Option<Command>); (FLOATING - BOLD + 1) as usize] = {
    use Command::*;
    [
        ("加粗\tCtrl+B", "B", Some(Bold)),
        ("斜体\tCtrl+I", "I", Some(Italic)),
        ("删除线\tCtrl+Shift+X", "S", Some(Strike)),
        ("高亮", "H", Some(Highlight)),
        ("行内代码\tCtrl+反引号", "</>", Some(Code)),
        ("插入或编辑链接\tCtrl+K", "↗", Some(Link)),
        ("插入图片…", "▧", None),
        ("插入 Emoji", "☺", None),
        ("一级标题", "H1", Some(Heading(1))),
        ("二级标题", "H2", Some(Heading(2))),
        ("三级标题", "H3", Some(Heading(3))),
        ("四级标题", "H4", Some(Heading(4))),
        ("五级标题", "H5", Some(Heading(5))),
        ("六级标题", "H6", Some(Heading(6))),
        ("引用块", "❞", Some(Quote)),
        ("无序列表\tCtrl+Shift+8", "☰", Some(Bullet)),
        ("有序列表\tCtrl+Shift+7", "1.", Some(Ordered)),
        ("任务列表", "☑", Some(Task)),
        ("分割线", "―", Some(Rule)),
        ("代码块", "<>", Some(Fence)),
        ("插入 Mermaid 图表", "⑂", Some(Mermaid)),
        ("插入 Markdown 表格", "▦", Some(Table)),
        ("主题配色", "◐", None),
        ("正文字号", "Aa", None),
        ("全部格式与插入命令", "…", None),
        ("隐藏", "", None),
        ("固定顶部", "↑", None),
        ("底部浮动", "↓", None),
    ]
};

fn action(id: u16) -> (&'static str, &'static str, Option<Command>) {
    ACTIONS[(id - BOLD) as usize]
}
pub fn operation(id: u16) -> Option<Command> {
    action(id).2
}

pub fn install(menu: HMENU) -> Result<()> {
    unsafe {
        let format = CreatePopupMenu()?;
        AppendMenuW(menu, MF_POPUP, format.0 as usize, w!("格式"))?;
        for id in BOLD..PALETTE {
            if matches!(id, LINK | 108 | 114 | 118) {
                AppendMenuW(format, MF_SEPARATOR, 0, None)?;
            }
            AppendMenuW(format, MF_STRING, id.into(), &HSTRING::from(action(id).0))?;
        }
        let positions = CreatePopupMenu()?;
        let languages = CreatePopupMenu()?;
        AppendMenuW(format, MF_POPUP, languages.0 as usize, w!("代码块语言"))?;
        for (index, label) in crate::text::syntax::LANGUAGES.iter().enumerate() {
            AppendMenuW(
                languages,
                MF_STRING,
                LANGUAGE as usize + index,
                &HSTRING::from(*label),
            )?;
        }
        AppendMenuW(
            GetSubMenu(menu, 2),
            MF_POPUP,
            positions.0 as usize,
            w!("编辑工具栏"),
        )?;
        for id in HIDDEN..=FLOATING {
            AppendMenuW(
                positions,
                MF_STRING,
                id.into(),
                &HSTRING::from(action(id).0),
            )?;
        }
    }
    Ok(())
}

thread_local! {
    static ACTIVE:Cell<u32> = const {Cell::new(0)};
    static FIRST:Cell<u16> = const {Cell::new(0)};
    static HOT:Cell<HWND> = Cell::new(HWND::default());
}

// Align the prototype's 24-unit line icons to device pixels. Keep the real
// button captions for screen readers even if a symbol font is unavailable.
fn icon(dc: HDC, id: u16, h: i32, color: COLORREF) -> bool {
    if !matches!(
        id,
        IMAGE | EMOJI | 114 | BULLET | 117 | 120 | 121 | TOP | FLOATING
    ) {
        return false;
    }
    let px = |u: i32| (h * (u + 12) + 24) / 48;
    let line = |points: &[(i32, i32)]| {
        let points = points
            .iter()
            .map(|&(x, y)| POINT { x: px(x), y: px(y) })
            .collect::<Vec<_>>();
        unsafe {
            let _ = Polyline(dc, &points);
        }
    };
    unsafe {
        let pen = CreatePen(PS_SOLID, (h / 30).max(1), color);
        let prior = SelectObject(dc, pen.into());
        let brush = SelectObject(dc, GetStockObject(NULL_BRUSH));
        let frame = |x, y, w, d| {
            let _ = Rectangle(dc, px(x), px(y), px(x + w) + 1, px(y + d) + 1);
        };
        match id {
            IMAGE => {
                frame(2, 3, 20, 18);
                let _ = Ellipse(dc, px(6), px(6), px(10), px(10));
                line(&[(2, 18), (8, 12), (12, 16), (17, 10), (22, 15)]);
            }
            EMOJI => {
                let _ = Ellipse(dc, px(1), px(1), px(23), px(23));
                line(&[(7, 9), (9, 9)]);
                line(&[(15, 9), (17, 9)]);
                line(&[(7, 14), (10, 17), (14, 17), (17, 14)]);
            }
            114 => {
                for x in [3, 13] {
                    line(&[
                        (x + 6, 5),
                        (x + 3, 5),
                        (x, 9),
                        (x, 18),
                        (x + 7, 18),
                        (x + 7, 11),
                        (x + 2, 11),
                        (x + 2, 9),
                        (x + 6, 5),
                    ]);
                }
            }
            BULLET | 117 => {
                for y in [4, 12, 20] {
                    if id == 117 {
                        line(&[(1, y), (3, y + 2), (7, y - 2)]);
                    } else {
                        line(&[(2, y), (5, y)]);
                    }
                    line(&[(9, y), (23, y)]);
                }
            }
            120 => {
                frame(8, 2, 8, 6);
                frame(1, 16, 8, 6);
                frame(15, 16, 8, 6);
                line(&[(12, 8), (12, 12)]);
                line(&[(5, 16), (5, 12), (19, 12), (19, 16)]);
            }
            121 => {
                frame(2, 3, 20, 18);
                line(&[(2, 9), (22, 9)]);
                line(&[(2, 15), (22, 15)]);
                line(&[(12, 3), (12, 21)]);
            }
            TOP | FLOATING => {
                let y = if id == TOP { 3 } else { 21 };
                let d = if id == TOP { 1 } else { -1 };
                line(&[(3, y), (21, y)]);
                line(&[(5, y + 10 * d), (12, y + 4 * d), (19, y + 10 * d)]);
                line(&[(12, y + 4 * d), (12, y + 17 * d)]);
            }
            _ => {}
        }
        SelectObject(dc, brush);
        SelectObject(dc, prior);
        let _ = DeleteObject(pen.into());
    }
    true
}

fn paint(item: &DRAWITEMSTRUCT, p: Palette) {
    let id = item.CtlID as u16;
    let active = ACTIVE.get() & (1 << (id - BOLD)) != 0;
    let hot = item.itemState.0 & (ODS_SELECTED.0 | ODS_FOCUS.0) != 0 || HOT.get() == item.hwndItem;
    let dc = item.hDC;
    let mut r = item.rcItem;
    let h = r.bottom;
    let w = r.right;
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
        SetDCPenColor(dc, bgr(p.separator));
        SetDCBrushColor(dc, bgr(p.chrome));
        let left = if FIRST.get() == id { 0 } else { -h };
        let right = if matches!(id, TOP | FLOATING) {
            w
        } else {
            w + h
        };
        let _ = RoundRect(dc, left, 0, right, h, h, h);
        if active || hot {
            let d = (h / 9).max(2);
            SetDCBrushColor(dc, bgr(p.separator));
            let _ = RoundRect(dc, d, d, w - d, h - d, h / 3, h / 3);
        }
        let color = bgr(if active {
            p.accent
        } else if matches!(id, TOP | FLOATING) {
            p.secondary
        } else {
            p.foreground
        });
        if icon(dc, id, h, color) {
            let _ = RestoreDC(dc, saved);
            return;
        }
        let font = CreateFontW(
            -h * 5 / 12,
            0,
            0,
            0,
            if id == BOLD { 750 } else { 500 },
            (id == ITALIC).into(),
            0,
            (id == STRIKE).into(),
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            0,
            w!("Segoe UI"),
        );
        SelectObject(dc, font.into());
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, color);
        let mut label = action(id).1.encode_utf16().collect::<Vec<_>>();
        DrawTextW(
            dc,
            &mut label,
            &mut r,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );
        if id == 119 {
            SelectObject(dc, GetStockObject(NULL_BRUSH));
            SetDCPenColor(dc, bgr(p.foreground));
            let d = h / 5;
            let _ = RoundRect(dc, d, d, w - d, h - d, d / 2, d / 2);
        }
        let _ = RestoreDC(dc, saved);
        let _ = DeleteObject(font.into());
    }
}

pub fn message(
    window: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    p: Option<Palette>,
) -> Option<LRESULT> {
    let id = w.0 as u16;
    if l.0 == 0 || !(BOLD..=FLOATING).contains(&id) {
        return None;
    }
    unsafe {
        match msg {
            WM_DRAWITEM => {
                paint(&*(l.0 as *const DRAWITEMSTRUCT), p?);
                Some(LRESULT(1))
            }
            WM_COMMAND if (w.0 >> 16) as u32 == BN_CLICKED => {
                let tag = GetWindowLongPtrW(HWND(l.0 as _), GWLP_USERDATA);
                let _ = PostMessageW(Some(window), COMMAND, WPARAM(id as usize), LPARAM(tag));
                Some(LRESULT(0))
            }
            _ => None,
        }
    }
}

pub struct Toolbar {
    mode: u16,
    buttons: Vec<(u16, HWND, HSTRING)>,
    tooltip: HWND,
    visible: Vec<u16>,
    pub focused: bool,
}

impl Default for Toolbar {
    fn default() -> Self {
        Self {
            mode: registry::read(registry::KEY, w!("EditingToolbar"))
                .filter(|&i| i < 3)
                .map_or(FLOATING, |i| HIDDEN + i as u16),
            buttons: Vec::new(),
            tooltip: HWND::default(),
            visible: Vec::new(),
            focused: false,
        }
    }
}

impl Toolbar {
    pub fn checks(&self, menu: HMENU, editing: bool) {
        unsafe {
            let _ = EnableMenuItem(
                menu,
                FORMAT_INDEX as u32,
                MF_BYPOSITION | if editing { MF_ENABLED } else { MF_GRAYED },
            );
            let view = GetSubMenu(menu, 2);
            let positions = GetSubMenu(view, 17);
            let _ = CheckMenuRadioItem(
                positions,
                HIDDEN.into(),
                FLOATING.into(),
                self.mode.into(),
                MF_BYCOMMAND.0,
            );
        }
    }

    pub fn position(&mut self, id: u16) {
        self.mode = id;
        if !cfg!(test) {
            registry::write(w!("EditingToolbar"), (id - HIDDEN).into());
        }
    }

    pub fn hide(&mut self) {
        self.visible.clear();
        for &(_, button, _) in &self.buttons {
            unsafe {
                let _ = ShowWindow(button, SW_HIDE);
            }
        }
    }

    pub fn anchor(&self, id: u16) -> Option<POINT> {
        let mut rect = RECT::default();
        if !self.visible.contains(&id) {
            return None;
        }
        let button = self.buttons.iter().find(|b| b.0 == id)?.1;
        unsafe {
            GetWindowRect(button, &mut rect).ok()?;
        }
        Some(POINT {
            x: rect.left,
            y: rect.bottom,
        })
    }

    fn ensure(&mut self, parent: HWND, id: u16) -> Result<HWND> {
        if let Some(found) = self.buttons.iter().find(|b| b.0 == id) {
            return Ok(found.1);
        }
        unsafe {
            if self.tooltip.is_invalid() {
                self.tooltip = CreateWindowExW(
                    WS_EX_TOPMOST | WS_EX_NOACTIVATE,
                    TOOLTIPS_CLASSW,
                    None,
                    WS_POPUP | WINDOW_STYLE(TTS_ALWAYSTIP | TTS_NOPREFIX),
                    0,
                    0,
                    0,
                    0,
                    Some(parent),
                    None,
                    None,
                    None,
                )?;
            }
            let label = HSTRING::from(action(id).0.replace('\t', "  "));
            let button = CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("BUTTON"),
                &label,
                WS_CHILD | WS_CLIPSIBLINGS | WINDOW_STYLE(BS_OWNERDRAW as u32),
                0,
                0,
                0,
                0,
                Some(parent),
                Some(HMENU(id as usize as _)),
                None,
                None,
            )?;
            let tool = TTTOOLINFOW {
                cbSize: size_of::<TTTOOLINFOW>() as u32,
                uFlags: TTF_SUBCLASS | TTF_IDISHWND,
                hwnd: parent,
                uId: button.0 as usize,
                lpszText: PWSTR(label.as_ptr() as *mut _),
                ..Default::default()
            };
            SendMessageW(
                self.tooltip,
                TTM_ADDTOOLW,
                None,
                Some(LPARAM((&raw const tool) as isize)),
            );
            self.buttons.push((id, button, label));
            Ok(button)
        }
    }

    pub fn feedback(&self, view: &View) {
        if self.visible.is_empty() {
            return;
        }
        let mut mask = 0;
        if let Some((s, range)) = view.selection_context() {
            for &id in &self.visible {
                if let Some(cmd) = operation(id)
                    && commands::active(&s, range.clone(), cmd)
                {
                    mask |= 1 << (id - BOLD);
                }
            }
        }
        let changed = ACTIVE.replace(mask) ^ mask;
        for &(id, button, _) in &self.buttons {
            if changed & (1 << (id - BOLD)) != 0 {
                unsafe {
                    let _ = InvalidateRect(Some(button), None, false);
                }
            }
        }
    }

    pub fn pointer(&self, msg: &MSG) {
        if msg.message != WM_MOUSEMOVE || self.visible.is_empty() {
            return;
        }
        let next = if self.buttons.iter().any(|b| b.1 == msg.hwnd) {
            msg.hwnd
        } else {
            HWND::default()
        };
        let old = HOT.replace(next);
        if old != next {
            for hwnd in [old, next] {
                if !hwnd.is_invalid() {
                    unsafe {
                        let _ = InvalidateRect(Some(hwnd), None, false);
                    }
                }
            }
        }
    }

    pub fn layout(
        &mut self,
        window: HWND,
        view: &View,
        dpi: i32,
        tag: isize,
        blocked: bool,
        pending: bool,
    ) -> Result<i32> {
        if !view.editable || self.focused || blocked || self.mode == HIDDEN {
            self.hide();
            return Ok(0);
        }
        let mut rect = RECT::default();
        unsafe {
            GetClientRect(window, &mut rect)?;
        }
        let width = rect.right * 96 / dpi - 18;
        let margin = crate::host::navigation::side_margin(window).min((width - 292).max(0));
        let w = width - margin;
        let h = rect.bottom * 96 / dpi;
        let top = self.mode == TOP;
        let pitch = 32;
        let mut row = Vec::new();
        if top {
            row.extend([PALETTE, SIZE]);
        }
        row.extend(BUTTONS);
        let max = ((w - 12) / pitch - 2).max(1) as usize;
        if row.len() > max {
            // Keep the most common commands visible. Every item is accessible
            // from the overflow on a narrow window and from the Format menu.
            row = vec![
                BOLD, ITALIC, CODE, 108, BULLET, 117, IMAGE, 119, 109, 110, EMOJI, STRIKE, 114,
                120, 121,
            ];
            if top {
                row.splice(0..0, [PALETTE, SIZE]);
            }
            row.truncate(max);
        }
        row.extend([MORE, if top { FLOATING } else { TOP }]);
        let x = (w - pitch * row.len() as i32) / 2;
        let y = if top {
            5 + crate::host::navigation::bar_height(window)
        } else {
            h - if x < 134 || pending { 84 } else { 44 }
        };
        FIRST.set(row[0]);
        for (i, &id) in row.iter().enumerate() {
            let button = self.ensure(window, id)?;
            let px = |v: i32| v * dpi / 96;
            let left = margin + x + pitch * i as i32;
            unsafe {
                SetWindowLongPtrW(button, GWLP_USERDATA, tag);
                SetWindowPos(
                    button,
                    Some(HWND_TOP),
                    px(left),
                    px(y),
                    px(left + pitch) - px(left),
                    px(pitch),
                    SWP_SHOWWINDOW | SWP_NOACTIVATE,
                )?;
                let _ = InvalidateRect(Some(button), None, false);
            }
        }
        for &(id, button, _) in &self.buttons {
            if !row.contains(&id) {
                unsafe {
                    let _ = ShowWindow(button, SW_HIDE);
                }
            }
        }
        self.visible = row;
        self.feedback(view);
        Ok(if top { 36 } else { 0 })
    }
}

impl Drop for Toolbar {
    fn drop(&mut self) {
        unsafe {
            for handle in self.buttons.iter().map(|b| b.1).chain([self.tooltip]) {
                if IsWindow(Some(handle)).as_bool() {
                    let _ = DestroyWindow(handle);
                }
            }
        }
        HOT.set(HWND::default());
    }
}
