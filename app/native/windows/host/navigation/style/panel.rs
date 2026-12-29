//! The popover has one fixed header and one scrollable body. Paint, mouse,
//! keyboard and menu placement all use the same DPI-independent rectangles.
use super::*;
use crate::toolbar::icons::{card, icon, mix, panel, rect};
use appearance::{Appearance, STYLES};
use chrome::draw::{label, panel as fill};

const HEADER: i32 = 43;
const CONTENT: i32 = 780;
const WIDTH: i32 = 360;
const HEADING: u16 = 0;
const SECONDARY: u16 = 1;
const RULE: u16 = 2;
const SIDE_TITLE: u16 = 3;

thread_local! {
    static PANEL:RefCell<Panel>=RefCell::new(Panel::default());
}

struct Item {
    box_: RECT,
    id: u16,
    title: String,
}
#[derive(Default)]
struct Panel {
    width: i32,
    height: i32,
    dpi: i32,
    items: Vec<Item>,
    appearance: Appearance,
    hover: Option<u16>,
    pressed: Option<u16>,
    focus: Option<u16>,
    scroll: i32,
    dragging: Option<(i32, i32)>,
}
impl Panel {
    fn px(&self, n: i32) -> i32 {
        (n * self.dpi + 48) / 96
    }
    fn scale(&self, r: RECT) -> RECT {
        RECT {
            left: self.px(r.left),
            right: self.px(r.right),
            top: self.px(r.top),
            bottom: self.px(r.bottom),
        }
    }
    fn add(&mut self, id: u16, r: RECT, title: &str) {
        self.items.push(Item {
            id,
            box_: r,
            title: title.into(),
        });
    }
    fn group(&mut self, top: i32, name: &str, note: &str) {
        self.add(HEADING, rect(13, top, self.width - 26, 17), name);
        if !note.is_empty() {
            self.add(SIDE_TITLE, rect(85, top, self.width - 98, 17), note);
        }
        if top > 60 {
            self.add(RULE, rect(13, top - 10, self.width - 26, 1), "");
        }
    }
    fn row(&mut self, top: i32, key: &str, value: &str, id: u16) {
        let w = self.width;
        self.add(SECONDARY, rect(13, top, 67, 26), key);
        self.add(id, rect(81, top, 26, 26), "");
        self.add(id + 1, rect(111, top, w - 154, 26), value);
        self.add(id + 2, rect(w - 39, top, 26, 26), "");
    }
    fn arrange(
        &mut self,
        prefs: Preferences,
        appearance: Appearance,
        width: i32,
        height: i32,
        dpi: i32,
    ) {
        self.width = width;
        self.height = height;
        self.dpi = dpi;
        self.appearance = appearance;
        self.items.clear();
        self.scroll = self.scroll.clamp(0, self.limit());
        self.add(STYLE_CLOSE, rect(width - 39, 9, 26, 26), "");
        self.group(53, "界面风格", STYLES[ui_style() as usize]);
        for (i, name) in STYLES.iter().enumerate() {
            let col = (i % 4) as i32;
            let size = width - 26 + 7;
            let left = 13 + size * col / 4;
            self.add(
                SET_STYLE + i as u16,
                rect(
                    left,
                    76 + 73 * (i / 4) as i32,
                    13 + size * (col + 1) / 4 - 7 - left,
                    66,
                ),
                name,
            );
        }
        self.group(235, "主题色", "浅色与深色各选一种");
        for (name, y, first, last) in [
            ("浅色", 258, 1, 3),
            ("暖色护眼", 316, 4, 7),
            ("深色（低反差）", 407, 8, 10),
        ] {
            self.add(SECONDARY, rect(13, y, 200, 16), name);
            for n in first..=last {
                let col = (n - first) % 3;
                let size = width - 26 + 5;
                let left = 13 + size * col / 3;
                self.add(
                    THEME + n as u16,
                    rect(
                        left,
                        y + 20 + (n - first) / 3 * 33,
                        13 + size * (col + 1) / 3 - 5 - left,
                        28,
                    ),
                    Theme::ALL[n as usize].name(),
                );
            }
        }
        self.group(475, "字体", "");
        self.group(581, "正文与段落", "");
        self.add(RESET_BODY, rect(width - 72, 578, 62, 23), "恢复默认");
        self.row(607, "字号", &format!("{} px", prefs.size), SMALL);
        for (row, y) in [498, 531, 640, 673, 706].into_iter().enumerate() {
            self.row(
                y,
                BODY_LABELS[row],
                BODY_OPTIONS[row][prefs.body.index(row)],
                TYPOGRAPHY + 3 * row as u16,
            );
        }
        self.add(
            text::CUSTOM_STYLE,
            rect(13, 742, 151, 26),
            "自定义文档样式…",
        );
    }
    fn limit(&self) -> i32 {
        (CONTENT - self.height).max(0)
    }
    fn visible(&self, item: &Item) -> RECT {
        let dy = if item.id == STYLE_CLOSE {
            0
        } else {
            self.scroll
        };
        let r = item.box_;
        RECT {
            top: r.top - dy,
            bottom: r.bottom - dy,
            ..r
        }
    }
    fn hit(&self, x: i32, y: i32) -> Option<u16> {
        // Releasing a captured pointer over a clipped row below the panel
        // must not activate that row.
        if !(0..self.width).contains(&x) || !(0..self.height).contains(&y) {
            return None;
        }
        self.items
            .iter()
            .find(|item| {
                if item.id <= SIDE_TITLE || y < HEADER && item.id != STYLE_CLOSE {
                    return false;
                }
                let r = self.visible(item);
                (r.left..r.right).contains(&x) && (r.top..r.bottom).contains(&y)
            })
            .map(|item| item.id)
    }
    fn focus(&mut self, id: u16) {
        self.focus = Some(id);
        if id != STYLE_CLOSE
            && let Some(item) = self.items.iter().find(|e| e.id == id)
        {
            self.scroll = self
                .scroll
                .max(item.box_.bottom - self.height + 12)
                .min(item.box_.top - HEADER - 12)
                .clamp(0, self.limit());
        }
    }
    fn move_focus(&mut self, back: bool) {
        let ids = self
            .items
            .iter()
            .filter(|i| i.id > SIDE_TITLE)
            .map(|i| i.id)
            .collect::<Vec<_>>();
        let n = ids.len();
        if n == 0 {
            return;
        }
        let i = self.focus.and_then(|id| ids.iter().position(|&i| i == id));
        let next = if back {
            (i.unwrap_or(0) + n - 1) % n
        } else {
            i.map_or(0, |i| (i + 1) % n)
        };
        self.focus(ids[next]);
    }
    fn draw(&self, dc: HDC, r: RECT, p: Palette) {
        let bg = card(p);
        let edge = if matches!(ui_style(), 6 | 7) {
            p.foreground
        } else {
            p.separator
        };
        let radius = [12, 10, 8, 4, 18, 10, 5, 14][ui_style() as usize];
        let surface = if text::paper() || matches!(ui_style(), 1 | 2 | 7) {
            p.desk
        } else {
            p.background
        };
        panel(dc, r, self.px(radius), 0, surface, bg, edge);
        let px = |x| self.px(x);
        let font = unsafe {
            CreateFontW(
                -px(13),
                0,
                0,
                0,
                600,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                CLEARTYPE_QUALITY,
                0,
                w!("Microsoft YaHei UI"),
            )
        };
        let old = unsafe { SelectObject(dc, font.into()) };
        label(
            dc,
            self.scale(rect(13, 0, self.width - 60, HEADER)),
            "主题风格",
            p.foreground,
            DT_LEFT,
        );
        unsafe {
            SelectObject(dc, old);
        }
        fill(
            dc,
            self.scale(rect(1, HEADER - 1, self.width - 2, 1)),
            p.separator,
            0,
            0,
        );
        let saved = unsafe { SaveDC(dc) };
        for item in &self.items {
            let id = item.id;
            let r = self.visible(item);
            if id != STYLE_CLOSE && (r.bottom <= HEADER || r.top >= self.height) {
                continue;
            }
            let area = self.scale(r);
            let hot = self.hover == Some(id);
            let focused = self.focus == Some(id);
            let button = if hot || focused {
                mix(bg, p.accent, 28)
            } else {
                bg
            };
            let cx = (area.left + area.right) / 2;
            let cy = (area.top + area.bottom) / 2;
            let img = |name, s| {
                icon(
                    dc,
                    name,
                    rect(cx - px(s) / 2, cy - px(s) / 2, px(s), px(s)),
                    button,
                    p.secondary,
                );
            };
            match id {
                STYLE_CLOSE => {
                    if hot || focused {
                        panel(dc, area, px(6), 0, bg, button, button);
                    }
                    img("tab-close", 14);
                    unsafe {
                        IntersectClipRect(
                            dc,
                            px(2),
                            px(HEADER),
                            px(self.width - 2),
                            px(self.height - 8),
                        );
                    }
                }
                RULE => fill(dc, area, p.separator, 0, 0),
                HEADING => {
                    unsafe {
                        SelectObject(dc, font.into());
                    }
                    label(dc, area, &item.title, p.foreground, DT_LEFT);
                    unsafe {
                        SelectObject(dc, old);
                    }
                }
                SECONDARY | SIDE_TITLE => label(
                    dc,
                    area,
                    &item.title,
                    p.secondary,
                    if id == SECONDARY { DT_LEFT } else { DT_RIGHT },
                ),
                SET_STYLE..=LAST_STYLE => {
                    let style = u32::from(id - SET_STYLE);
                    let chosen = style == ui_style();
                    let base = if chosen {
                        mix(bg, p.accent, 28)
                    } else if hot {
                        button
                    } else {
                        mix(bg, p.chrome, 147)
                    };
                    panel(
                        dc,
                        area,
                        px(8),
                        0,
                        bg,
                        base,
                        if chosen { p.accent } else { p.separator },
                    );
                    let art = self.scale(rect(r.left + 6, r.top + 6, r.right - r.left - 12, 36));
                    thumbnail(dc, art, p, style, base, self.dpi);
                    label(
                        dc,
                        self.scale(rect(r.left, r.top + 45, r.right - r.left, 16)),
                        &item.title,
                        p.foreground,
                        DT_CENTER,
                    );
                }
                THEME..=40 => {
                    let t = Theme::ALL[(id - THEME) as usize];
                    let sample = t.palette(false);
                    let chosen = self.appearance.pair.contains(&t);
                    let base = if chosen {
                        mix(bg, p.accent, 31)
                    } else if hot {
                        button
                    } else {
                        mix(bg, p.foreground, 11)
                    };
                    panel(
                        dc,
                        area,
                        px(7),
                        0,
                        bg,
                        base,
                        if chosen { p.accent } else { base },
                    );
                    let chip = self.scale(rect(r.left + 7, r.top + 5, 18, 18));
                    panel(
                        dc,
                        chip,
                        px(5),
                        0,
                        base,
                        sample.background,
                        mix(sample.background, sample.foreground, 47),
                    );
                    fill(
                        dc,
                        self.scale(rect(r.left + 8, r.top + 9, 6, 10)),
                        sample.chrome,
                        0,
                        0,
                    );
                    panel(
                        dc,
                        self.scale(rect(r.left + 16, r.top + 11, 6, 6)),
                        px(3),
                        0,
                        sample.background,
                        sample.accent,
                        sample.accent,
                    );
                    label(
                        dc,
                        RECT {
                            left: area.left + px(30),
                            ..area
                        },
                        &item.title,
                        p.foreground,
                        DT_LEFT,
                    );
                }
                RESET_BODY | text::CUSTOM_STYLE => {
                    if hot || focused {
                        panel(dc, area, px(5), 0, bg, button, button);
                    }
                    label(
                        dc,
                        RECT {
                            left: area.left + px(5),
                            ..area
                        },
                        &item.title,
                        p.accent,
                        DT_LEFT,
                    );
                }
                _ => {
                    if item.title.is_empty() {
                        if hot || focused {
                            panel(dc, area, px(5), 0, bg, button, button);
                        }
                        if matches!(id, SMALL | LARGE) {
                            fill(dc, rect(cx - px(5), cy, px(10), px(1)), p.secondary, 0, 0);
                            if id == LARGE {
                                fill(dc, rect(cx, cy - px(5), px(1), px(10)), p.secondary, 0, 0);
                            }
                        } else {
                            img(
                                if (id - TYPOGRAPHY).is_multiple_of(3) {
                                    "chevron-left"
                                } else {
                                    "chevron-right"
                                },
                                14,
                            );
                        }
                    } else {
                        panel(dc, area, px(5), 0, bg, button, p.separator);
                        label(
                            dc,
                            RECT {
                                left: area.left + px(9),
                                right: area.right - px(23),
                                ..area
                            },
                            &item.title,
                            p.foreground,
                            DT_LEFT,
                        );
                        if id != RESET {
                            icon(
                                dc,
                                "chevron-down",
                                rect(area.right - px(19), cy - px(6), px(12), px(12)),
                                button,
                                p.secondary,
                            );
                        }
                    }
                }
            }
            if focused {
                unsafe {
                    let _ = DrawFocusRect(dc, &area);
                }
            }
        }
        if self.limit() > 0 {
            let (h, y) = self.thumb();
            let ink = mix(bg, p.foreground, 48);
            panel(
                dc,
                self.scale(rect(self.width - 7, y, 4, h)),
                px(2),
                0,
                bg,
                ink,
                ink,
            );
        }
        unsafe {
            let _ = RestoreDC(dc, saved);
            let _ = DeleteObject(font.into());
        }
    }
    fn thumb(&self) -> (i32, i32) {
        let h = self.height - HEADER - 8;
        let thumb = h * h / (CONTENT - HEADER);
        (
            thumb,
            HEADER + (h - thumb) * self.scroll / self.limit().max(1),
        )
    }
}

fn thumbnail(dc: HDC, r: RECT, p: Palette, style: u32, bg: u32, dpi: i32) {
    let px = |n: i32| (n * dpi + 48) / 96;
    let line = if matches!(style, 6 | 7) {
        p.foreground
    } else {
        p.separator
    };
    let canvas = if matches!(style, 1 | 2 | 7) {
        p.desk
    } else {
        p.background
    };
    let round = px(if style == 3 { 1 } else { 4 });
    panel(dc, r, round, 0, bg, canvas, line);
    let at = |x, y, w, h| rect(r.left + px(x), r.top + px(y), px(w), px(h));
    let w = (r.right - r.left) * 96 / dpi;
    let top = appearance::topbar(p, style);
    fill(dc, at(2, 1, w - 4, 6), top, 0, 0);
    let muted = mix(p.secondary, p.background, 129);
    for i in 0..3 {
        let c = if i == 0 { p.accent } else { muted };
        fill(dc, at(4 + 4 * i, 3, 2, 2), c, 0, 0);
    }
    if style != 0 && style != 4 {
        fill(dc, at(1, 7, w - 2, 1), line, 0, 0);
    }
    let pad = if style == 4 { 3 } else { 1 };
    panel(
        dc,
        at(pad, 8 + pad - 1, 14, 27 - pad * 2),
        px(if style == 4 { 4 } else { 1 }),
        0,
        canvas,
        p.chrome,
        if matches!(style, 5..=7) {
            line
        } else {
            p.chrome
        },
    );
    for i in 0..3 {
        fill(
            dc,
            at(pad + 3, 13 + i * 5, 8, 2),
            if i == 1 { p.accent } else { muted },
            0,
            0,
        );
    }
    if matches!(style, 1 | 2 | 7) {
        panel(
            dc,
            at(18, 10, w - 21, 23),
            px(if style == 7 { 4 } else { 1 }),
            0,
            canvas,
            p.background,
            line,
        );
    }
    let start = if style == 4 { 22 } else { 21 };
    fill(dc, at(start, 13, (w - 25) * 2 / 3, 3), p.foreground, 0, 0);
    fill(
        dc,
        at(start, 18, w - start - 7, 1),
        if style == 5 { p.accent } else { muted },
        0,
        0,
    );
    panel(
        dc,
        at(start, 22, w - start - 7, 7),
        px(if style == 4 { 3 } else { 1 }),
        0,
        p.background,
        p.chrome,
        if style == 6 {
            p.foreground
        } else {
            p.separator
        },
    );
}

pub(in crate::host::navigation) fn paint(item: &DRAWITEMSTRUCT, p: Palette) {
    unsafe {
        let r = item.rcItem;
        let dc = CreateCompatibleDC(Some(item.hDC));
        let bitmap = CreateCompatibleBitmap(item.hDC, r.right, r.bottom);
        if !dc.is_invalid() && !bitmap.is_invalid() {
            let old = SelectObject(dc, bitmap.into());
            let font = SendMessageW(item.hwndItem, WM_GETFONT, None, None);
            SelectObject(dc, HGDIOBJ(font.0 as _));
            PANEL.with_borrow(|panel| panel.draw(dc, r, p));
            let _ = BitBlt(item.hDC, 0, 0, r.right, r.bottom, Some(dc), 0, 0, SRCCOPY);
            SelectObject(dc, old);
        }
        if !bitmap.is_invalid() {
            let _ = DeleteObject(bitmap.into());
        }
        if !dc.is_invalid() {
            let _ = DeleteDC(dc);
        }
    }
}

pub(in crate::host::navigation) fn reset(bottom: bool) {
    PANEL.set(Panel {
        scroll: if bottom { CONTENT } else { 0 },
        ..Default::default()
    });
}

pub(in crate::host::navigation) fn anchor(window: HWND, id: u16) -> Result<POINT> {
    let handle = visible(window, STYLE).ok_or_else(Error::from_thread)?;
    let mut pt = PANEL.with_borrow(|panel| {
        panel
            .items
            .iter()
            .find(|item| item.id == id)
            .map(|item| {
                let r = panel.scale(panel.visible(item));
                POINT {
                    x: r.left,
                    y: r.bottom,
                }
            })
            .unwrap_or_default()
    });
    unsafe {
        ClientToScreen(handle, &mut pt).ok()?;
    }
    Ok(pt)
}

impl Children {
    pub(in crate::host::navigation) fn style_panel(
        &mut self,
        window: HWND,
        prefs: Preferences,
        [w, h, top]: [i32; 3],
        appearance: Appearance,
        sample: bool,
    ) -> Result<()> {
        let compact = sample && w < 700;
        let width = WIDTH.min(w - 16);
        let height = if compact {
            (h * 45 / 100).min(300)
        } else {
            CONTENT.min(h - top - 16)
        };
        let y = if compact { h - height - 8 } else { top + 8 };
        PANEL.with_borrow_mut(|panel| panel.arrange(prefs, appearance, width, height, self.dpi));
        self.place(window, STYLE, "主题风格", [8, y, width, height], false)?;
        Ok(())
    }
}

impl Host {
    pub(in crate::host::navigation) fn panel_message(&mut self, msg: &MSG) -> Result<bool> {
        let Some(hwnd) = visible(self.window, STYLE) else {
            return Ok(false);
        };
        let mut bounds = RECT::default();
        unsafe {
            GetWindowRect(hwnd, &mut bounds)?;
        }
        let inside = (bounds.left..bounds.right).contains(&msg.pt.x)
            && (bounds.top..bounds.bottom).contains(&msg.pt.y);
        let mut action = None;
        let mut repaint = false;
        let mut release = false;
        let mut capture = false;
        let handled = PANEL.with_borrow_mut(|p| {
            if msg.message == WM_KEYDOWN {
                let key = VIRTUAL_KEY(msg.wParam.0 as u16);
                if key == VK_ESCAPE {
                    return false;
                }
                let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
                let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
                if ctrl {
                    return false;
                }
                match key {
                    VK_TAB => p.move_focus(shift),
                    VK_UP | VK_LEFT => p.move_focus(true),
                    VK_DOWN | VK_RIGHT => p.move_focus(false),
                    VK_HOME => p.scroll = 0,
                    VK_END => p.scroll = p.limit(),
                    VK_PRIOR => p.scroll = (p.scroll - p.height + HEADER).max(0),
                    VK_NEXT => p.scroll = (p.scroll + p.height - HEADER).min(p.limit()),
                    VK_SPACE | VK_RETURN => action = p.focus,
                    _ => return false,
                }
                repaint = true;
                return true;
            }
            if !matches!(
                msg.message,
                WM_MOUSEMOVE | WM_MOUSEWHEEL | WM_LBUTTONDOWN | WM_LBUTTONUP
            ) {
                return false;
            }
            if !inside && msg.hwnd != hwnd {
                repaint = p.hover.take().is_some();
                return false;
            }
            let x = (msg.pt.x - bounds.left) * 96 / p.dpi;
            let y = (msg.pt.y - bounds.top) * 96 / p.dpi;
            let hit = p.hit(x, y);
            repaint = std::mem::replace(&mut p.hover, hit) != hit;
            match msg.message {
                WM_LBUTTONDOWN => {
                    p.focus = None;
                    capture = true;
                    if x >= p.width - 11 && p.limit() > 0 && y > HEADER {
                        p.dragging = Some((y, p.scroll));
                    } else {
                        p.pressed = hit;
                    }
                }
                WM_LBUTTONUP => {
                    release = true;
                    p.dragging = None;
                    action = hit.filter(|_| p.pressed == hit);
                    p.pressed = None;
                }
                WM_MOUSEWHEEL => {
                    let delta = (msg.wParam.0 >> 16) as i16 as i32;
                    p.scroll = (p.scroll - 75 * delta / 120).clamp(0, p.limit());
                    repaint = true;
                }
                WM_MOUSEMOVE => {
                    if let Some((start, scroll)) = p.dragging {
                        let (thumb, _) = p.thumb();
                        p.scroll = (scroll
                            + (y - start) * p.limit() / (p.height - HEADER - 8 - thumb).max(1))
                        .clamp(0, p.limit());
                        repaint = true;
                    }
                }
                _ => {}
            }
            true
        });
        unsafe {
            if capture {
                let _ = SetFocus(Some(hwnd));
                SetCapture(hwnd);
            }
            if release && GetCapture() == hwnd {
                let _ = ReleaseCapture();
            }
            if repaint {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
        }
        if let Some(id) = action {
            self.command(id, 0)?;
        }
        Ok(handled)
    }
}

#[test]
fn narrow_sample_scrolls_to_every_option() {
    let mut p = Panel::default();
    p.arrange(Preferences::default(), Appearance::default(), 304, 180, 144);
    assert_eq!(
        p.hit(125, 509),
        None,
        "clipped font rows must not accept clicks"
    );
    let ids = p
        .items
        .iter()
        .filter(|item| item.id > SIDE_TITLE)
        .map(|item| item.id)
        .collect::<Vec<_>>();
    for id in ids {
        p.focus(id);
        let r = p.visible(p.items.iter().find(|item| item.id == id).unwrap());
        assert!(r.top >= 0 && r.bottom <= p.height);
        assert_eq!(
            p.hit((r.left + r.right) / 2, (r.top + r.bottom) / 2),
            Some(id)
        );
    }
}

#[test]
fn font_stepper_dropdown_selection_and_cancel_keep_the_home_sample_isolated() -> Result<()> {
    with_window(|window, _| {
        let mut host = Host::new(window)?;
        host.prefs = Preferences::default();
        host.recent = Recent::default();
        host.automatic = Mode::Off;
        host.command(PAINT, 0)?;
        let target = |id: u16| -> Result<(u16, POINT)> {
            let hwnd = visible(window, STYLE).expect("style panel");
            let mut bounds = RECT::default();
            unsafe {
                GetWindowRect(hwnd, &mut bounds)?;
            }
            Ok(PANEL.with_borrow_mut(|panel| {
                panel.focus(id);
                let item = panel.items.iter().find(|item| item.id == id).unwrap();
                let r = panel.visible(item);
                let hit = panel.hit((r.left + r.right) / 2, (r.top + r.bottom) / 2);
                assert_eq!(hit, Some(id));
                let anchor = POINT {
                    x: bounds.left + panel.px(r.left),
                    y: bounds.top + panel.px(r.bottom),
                };
                (hit.unwrap(), anchor)
            }))
        };
        let check = |host: &Host, row: usize, expected: usize| {
            assert_eq!(host.prefs.body.index(row), expected);
            let sample = host.navigation.sample.as_ref().expect("read-only sample");
            assert_eq!(sample.0, host.prefs);
            assert!(host.reader.current().is_none() && host.tabs.is_empty());
            PANEL.with_borrow(|panel| {
                let center = TYPOGRAPHY + 3 * row as u16 + 1;
                let label = &panel.items.iter().find(|i| i.id == center).unwrap().title;
                assert_eq!(label, BODY_OPTIONS[row][expected]);
            });
        };
        for (row, options) in BODY_OPTIONS.iter().take(2).enumerate() {
            let enabled = (1..options.len())
                .filter(|&i| available(row, i))
                .collect::<Vec<_>>();
            let first = *enabled.first().expect("an installed reading font");
            let last = *enabled.last().unwrap();
            let left = TYPOGRAPHY + 3 * row as u16;
            let right = left + 2;
            let middle = left + 1;
            for (button, expected) in [(left, last), (right, 0), (right, first)] {
                host.command(target(button)?.0, 0)?;
                check(&host, row, expected);
            }
            let before = host.prefs;
            let (id, at) = target(middle)?;
            host.probe_type_menu(id, row, at, None)?;
            assert_eq!(host.prefs, before);
            check(&host, row, first);
            let direct = if first == last { 0 } else { last };
            let (id, at) = target(middle)?;
            host.probe_type_menu(id, row, at, Some(direct))?;
            check(&host, row, direct);
            assert_eq!(host.prefs.body.index(1 - row), before.body.index(1 - row));
            // The next dropdown must mark the newly selected face.
            let (id, at) = target(middle)?;
            host.probe_type_menu(id, row, at, None)?;
            check(&host, row, direct);
        }
        let selected = host.prefs;
        host.command(target(STYLE_CLOSE)?.0, 0)?;
        assert!(visible(window, STYLE).is_none());
        assert!(host.navigation.sample.is_none());
        assert_eq!(host.prefs, selected);
        assert!(host.reader.current().is_none() && host.tabs.is_empty());
        assert!(!unsafe { IsWindowVisible(window) }.as_bool());
        home::hide();
        Ok(())
    })
}
