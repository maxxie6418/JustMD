//! Native, accessible BUTTON children. Reuse the menu labels as tooltips and
//! leave RichEdit's selection, IME and undo stack owned by the live control.
pub(crate) mod icons;
use crate::{
    host::COMMAND,
    preferences::{Preferences, registry},
    text::{View, bgr},
};
use icons::{icon, mix, panel, rect};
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
const SURFACE: u16 = 7400;
const COLOR_MODE: u16 = 7401;
const BUTTONS: &[u16] = &[
    108, 109, 110, 119, CODE, IMAGE, EMOJI, BOLD, ITALIC, STRIKE, 114, BULLET, 117, 120, 121,
];
// Command ID = BOLD + index. The same table supplies menu, toolbar and keyboard.
const ACTIONS: [(&str, &str, Option<Command>); (FLOATING - BOLD + 1) as usize] = {
    use Command::*;
    [
        ("加粗\tCtrl+B", "bold", Some(Bold)),
        ("斜体\tCtrl+I", "italic", Some(Italic)),
        ("删除线\tCtrl+Shift+X", "strike", Some(Strike)),
        ("高亮", "H", Some(Highlight)),
        ("行内代码\tCtrl+反引号", "inlineCode", Some(Code)),
        ("插入或编辑链接\tCtrl+K", "↗", Some(Link)),
        ("插入图片", "image", None),
        ("插入 Emoji", "emoji", None),
        ("一级标题", "heading1", Some(Heading(1))),
        ("二级标题", "heading2", Some(Heading(2))),
        ("三级标题", "heading3", Some(Heading(3))),
        ("四级标题", "H4", Some(Heading(4))),
        ("五级标题", "H5", Some(Heading(5))),
        ("六级标题", "H6", Some(Heading(6))),
        ("引用块", "quote", Some(Quote)),
        ("无序列表\tCtrl+Shift+8", "bullet", Some(Bullet)),
        ("有序列表\tCtrl+Shift+7", "1.", Some(Ordered)),
        ("任务列表", "task", Some(Task)),
        ("分割线", "―", Some(Rule)),
        ("插入代码块", "code", Some(Fence)),
        ("插入 Mermaid 图表", "mermaid", Some(Mermaid)),
        ("插入 Markdown 表格", "table", Some(Table)),
        ("打开主题风格", "icon-sun", None),
        ("调整正文与段落", "chevron-down", None),
        ("全部格式与插入命令", "editor-modes", None),
        ("隐藏", "", None),
        ("固定顶部", "dock-to-top", None),
        ("底部浮动", "dock-to-bottom", None),
    ]
};

fn action(id: u16) -> (&'static str, &'static str, Option<Command>) {
    if id == COLOR_MODE {
        return ("快速切换深色 / 浅色", "icon-moon", None);
    }
    ACTIONS[(id - BOLD) as usize]
}
pub fn operation(id: u16) -> Option<Command> {
    action(id).2
}
pub(crate) fn label(id: u16) -> &'static str {
    action(id).0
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
    static BAR:Cell<Bar> = Cell::new(Bar::default());
    static HOT:Cell<HWND> = Cell::new(HWND::default());
}

#[derive(Clone, Copy, Default)]
struct Bar {
    dpi: i32,
    prefs: Preferences,
    dividers: [i32; 4],
    fixed: bool,
    labels: bool,
    left: i32,
}

impl Bar {
    fn px(self, n: i32) -> i32 {
        (n * self.dpi + 48) / 96
    }
    fn surface(self, child: HWND, dc: HDC, area: RECT, p: Palette) {
        let bg = icons::surface(p, true);
        let (w, h) = (area.right, area.bottom);
        if self.fixed {
            unsafe {
                let brush = HBRUSH(GetStockObject(DC_BRUSH).0);
                SetDCBrushColor(dc, bgr(bg));
                FillRect(dc, &area, brush);
                SetDCBrushColor(dc, bgr(p.separator));
                FillRect(dc, &rect(0, h - 1, w, 1), brush);
            }
        } else {
            icons::capsule(child, dc, area, self.px(6), p, true, false);
        }
        for (index, x) in self.dividers.into_iter().enumerate() {
            if x == 0 {
                continue;
            }
            let height = self.px(if index == 3 { 22 } else { 14 });
            unsafe {
                SetDCBrushColor(dc, bgr(p.separator));
                FillRect(
                    dc,
                    &rect(self.px(x), (h - height) / 2, self.px(1), height),
                    HBRUSH(GetStockObject(DC_BRUSH).0),
                );
            }
        }
    }
    fn appearance(self, dc: HDC, id: u16, area: RECT, p: Palette, fill: u32) {
        let px = |n| self.px(n);
        let h = area.bottom;
        let w = area.right;
        let s = px(11);
        let mut left = px(5);
        unsafe {
            let font = CreateFontW(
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
                w!("Microsoft YaHei UI"),
            );
            let prior = SelectObject(dc, font.into());
            SetBkMode(dc, TRANSPARENT);
            let text = |x: i32, value: &str, color: u32| {
                SetTextColor(dc, bgr(color));
                DrawTextW(
                    dc,
                    &mut value.encode_utf16().collect::<Vec<_>>(),
                    &mut rect(x, 0, (w - x - s - px(4)).max(0), h),
                    DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS,
                );
            };
            if self.labels {
                text(left, if id == SIZE { "字号" } else { "主题" }, p.secondary);
                left += px(28);
            }
            if id == SIZE {
                text(left, &format!("{} px", self.prefs.size), p.foreground);
            } else {
                panel(
                    dc,
                    rect(left, (h - px(9)) / 2, px(9), px(9)),
                    px(5),
                    0,
                    fill,
                    p.accent,
                    p.accent,
                );
                text(left + px(13), self.prefs.theme.name(), p.foreground);
            }
            icon(
                dc,
                "chevron-down",
                rect(w - s - px(4), (h - s) / 2, s, s),
                fill,
                p.secondary,
            );
            SelectObject(dc, prior);
            let _ = DeleteObject(font.into());
        }
    }
}

fn paint(item: &DRAWITEMSTRUCT, p: Palette) {
    let id = item.CtlID as u16;
    let bar = BAR.get();
    let dc = item.hDC;
    let area = item.rcItem;
    unsafe {
        let saved = SaveDC(dc);
        if saved == 0 {
            return;
        }
        if id == SURFACE {
            bar.surface(item.hwndItem, dc, area, p);
        } else {
            let active = id <= FLOATING && ACTIVE.get() & (1 << (id - BOLD)) != 0;
            let hot = item.itemState.0 & (ODS_SELECTED.0 | ODS_FOCUS.0) != 0
                || HOT.get() == item.hwndItem;
            let bg = icons::surface(p, true);
            let fill = if active {
                mix(bg, p.accent, 28)
            } else if hot {
                mix(bg, p.foreground, 19)
            } else {
                bg
            };
            panel(dc, area, bar.px(4), 0, bg, fill, fill);
            if matches!(id, SIZE | PALETTE) {
                bar.appearance(dc, id, area, p, fill);
            } else {
                let toggle = matches!(id, TOP | FLOATING);
                let size = bar.px(match id {
                    TOP => 12,
                    FLOATING | COLOR_MODE => 14,
                    _ => 16,
                });
                let fg = if active {
                    p.accent
                } else if toggle && !hot {
                    mix(bg, p.secondary, 85)
                } else if toggle || id == COLOR_MODE {
                    p.secondary
                } else {
                    p.foreground
                };
                let name = if id == COLOR_MODE && p.background < p.foreground {
                    "icon-sun"
                } else {
                    action(id).1
                };
                icon(
                    dc,
                    name,
                    rect(
                        (area.right - size) / 2,
                        (area.bottom - size) / 2,
                        size,
                        size,
                    ),
                    fill,
                    fg,
                );
            }
        }
        let _ = RestoreDC(dc, saved);
    }
}

fn row_width(row: &[u16]) -> i32 {
    let gaps = row
        .iter()
        .filter(|&&id| matches!(id, 119 | 114 | 120))
        .count() as i32;
    (row.len() as i32 * 26 - 2).max(0) + gaps * 11
}

fn commands_for_width(limit: i32) -> Vec<u16> {
    if row_width(BUTTONS) <= limit {
        return BUTTONS.to_vec();
    }
    // Keep the source order and move lower-priority tools to the menu.
    let mut items = BUTTONS.to_vec();
    for id in [
        110, 109, 120, EMOJI, 114, STRIKE, IMAGE, 121, 117, 108, BULLET, ITALIC, 119, CODE,
    ] {
        items.retain(|&v| v != id);
        if row_width(&items) + 26 <= limit {
            break;
        }
    }
    items.push(MORE);
    items
}

pub fn message(
    window: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    p: Option<Palette>,
) -> Option<LRESULT> {
    let id = w.0 as u16;
    if l.0 == 0 || (!(BOLD..=FLOATING).contains(&id) && !matches!(id, SURFACE | COLOR_MODE)) {
        return None;
    }
    unsafe {
        match msg {
            WM_DRAWITEM => {
                paint(&*(l.0 as *const DRAWITEMSTRUCT), p?);
                Some(LRESULT(1))
            }
            WM_COMMAND if id != SURFACE && (w.0 >> 16) as u32 == BN_CLICKED => {
                let tag = GetWindowLongPtrW(HWND(l.0 as _), GWLP_USERDATA);
                let id = if id == COLOR_MODE {
                    crate::host::navigation::SWITCH_MODE
                } else {
                    id
                };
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
            let label = if id == SURFACE {
                HSTRING::new()
            } else {
                HSTRING::from(action(id).0.replace('\t', "  "))
            };
            let button = CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("BUTTON"),
                &label,
                WS_CHILD
                    | WS_CLIPSIBLINGS
                    | WINDOW_STYLE(BS_OWNERDRAW as u32)
                    | if id == SURFACE {
                        WS_DISABLED
                    } else {
                        WINDOW_STYLE::default()
                    },
                0,
                0,
                0,
                0,
                Some(parent),
                Some(HMENU(id as usize as _)),
                None,
                None,
            )?;
            if id == SURFACE {
                self.buttons.push((id, button, label));
                return Ok(button);
            }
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
            if id <= FLOATING && changed & (1 << (id - BOLD)) != 0 {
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

    pub fn floating_left(&self) -> Option<i32> {
        (!self.visible.is_empty() && !BAR.get().fixed).then(|| BAR.get().left)
    }

    pub fn reserved(&self, view: &View) -> (bool, bool) {
        (self.mode == TOP, view.editable && self.mode == FLOATING)
    }

    pub fn layout(
        &mut self,
        window: HWND,
        view: &View,
        dpi: i32,
        tag: isize,
        prefs: Preferences,
        available: Option<i32>,
    ) -> Result<i32> {
        let focus = crate::host::navigation::focus_options();
        let Some(start) = available.filter(|_| {
            view.editable && focus.map_or(!self.focused && self.mode != HIDDEN, |v| v.0)
        }) else {
            self.hide();
            return Ok(0);
        };
        let mut client = RECT::default();
        unsafe {
            GetClientRect(window, &mut client)?;
        }
        let width = client.right * 96 / dpi;
        let height = client.bottom * 96 / dpi;
        let fixed = focus.is_none() && self.mode == TOP;
        let margin = crate::host::navigation::side_margin(window).min((width - 292).max(0));
        let labels = fixed && width - margin >= 660;
        let appearance = (width - margin) >= 405;
        let size = if labels { 88 } else { 60 };
        let theme = if labels { 116 } else { 88 };
        let trailing = if !appearance { 32 } else { size + theme + 78 };
        let padding = if focus.is_some() { 22 } else { 48 };
        let max = if fixed {
            width - margin - trailing - 26
        } else {
            width - start - 14 - padding
        };
        let commands = commands_for_width(max);
        let row_width = row_width(&commands);
        let w = if fixed {
            width - margin
        } else {
            row_width + padding
        };
        let x = if fixed {
            margin
        } else {
            let shift = if width >= 768 && crate::host::navigation::has_workspace() {
                100
            } else if (640..768).contains(&width) {
                -20
            } else {
                0
            };
            ((width - w) / 2 + shift).max(start).min(width - 14 - w)
        };
        let y = if fixed {
            crate::host::navigation::bar_height(window)
        } else {
            height - 48
        };
        let pad = if fixed { 0 } else { 6 };
        let h = if fixed { 36 } else { 34 };
        let mut bar = Bar {
            dpi,
            prefs,
            dividers: [0; 4],
            fixed,
            labels,
            left: x,
        };
        let mut row = vec![(SURFACE, x - pad, y - pad, w + 2 * pad, h + 2 * pad)];
        let mut cursor = if fixed { 12 } else { 11 };
        for id in commands {
            if let Some(index) = [119, 114, 120].iter().position(|&cmd| cmd == id) {
                bar.dividers[index] = pad + cursor + 4;
                cursor += 11;
            }
            row.push((id, x + cursor, y + (h - 24) / 2, 24, 24));
            cursor += 26;
        }
        if fixed {
            let right = x + w - 12;
            if appearance {
                let start = right - trailing;
                bar.dividers[3] = start - x;
                row.push((SIZE, start + 9, y + 6, size, 24));
                row.push((PALETTE, start + 14 + size, y + 6, theme, 24));
                row.push((COLOR_MODE, right - 52, y + 6, 24, 24));
            }
            row.push((FLOATING, right - 24, y + 6, 24, 24));
        } else if focus.is_none() {
            row.push((TOP, x + w - 31, y + 7, 20, 20));
        }
        BAR.set(bar);
        for &(id, x, y, w, h) in &row {
            let button = self.ensure(window, id)?;
            let px = |n| bar.px(n);
            unsafe {
                SetWindowLongPtrW(button, GWLP_USERDATA, tag);
                SetWindowPos(
                    button,
                    Some(HWND_TOP),
                    px(x),
                    px(y),
                    px(x + w) - px(x),
                    px(y + h) - px(y),
                    SWP_SHOWWINDOW | SWP_NOACTIVATE,
                )?;
                let _ = InvalidateRect(Some(button), None, false);
            }
        }
        self.visible = row.iter().skip(1).map(|v| v.0).collect();
        for &(id, button, _) in &self.buttons {
            if id != SURFACE && !self.visible.contains(&id) {
                unsafe {
                    let _ = ShowWindow(button, SW_HIDE);
                }
            }
        }
        self.feedback(view);
        Ok(if fixed { 36 } else { 0 })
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

#[test]
fn overlay_toolbar_retains_order_and_fits_small_windows() {
    assert_eq!(row_width(BUTTONS) + 48, 469);
    assert_eq!(commands_for_width(421), BUTTONS);
    for limit in 50..421 {
        let mut row = commands_for_width(limit);
        assert!(row_width(&row) <= limit);
        assert!(row.contains(&BOLD));
        if limit >= row_width(&[119, CODE, BOLD, MORE]) {
            assert!(row.windows(2).any(|pair| pair == [119, CODE]));
        }
        assert_eq!(row.pop(), Some(MORE));
        let selected: Vec<_> = BUTTONS
            .iter()
            .copied()
            .filter(|id| row.contains(id))
            .collect();
        assert_eq!(selected, row);
    }
}
