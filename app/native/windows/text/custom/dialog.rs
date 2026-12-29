//! Modal document style editor, with independent scrolling in both columns.
use super::*;
use crate::toolbar::icons::{card, panel, rect};
use windows::{
    Win32::{Graphics::Gdi::*, UI::Controls::Dialogs::*},
    core::w,
};

#[derive(Copy, Clone, PartialEq, Eq)]
enum Action {
    Group(usize),
    Toggle(usize),
    Slider(usize),
    Color(usize, i32),
    Choose(usize),
    Reset,
    Close,
    Apply,
    Pane(bool),
}
use Action::*;
struct Dialog {
    draft: Styles,
    p: Palette,
    dpi: i32,
    width: i32,
    height: i32,
    group: usize,
    preview: bool,
    areas: Vec<(RECT, Action)>,
    scroll: [i32; 2],
    over: [i32; 2],
    drag: Option<(RECT, usize)>,
    focus: Option<Action>,
    preview_x: i32,
    #[cfg(test)]
    shot: Option<fn(HWND) -> Result<()>>,
}
impl Dialog {
    fn new(prefs: Preferences) -> Self {
        Self {
            draft: current(),
            p: prefs.theme.palette(prefs.system_dark()),
            dpi: 96,
            width: 0,
            height: 0,
            group: 0,
            preview: false,
            areas: vec![],
            scroll: [0, 0],
            over: [0, 0],
            drag: None,
            focus: None,
            preview_x: 0,
            #[cfg(test)]
            shot: None,
        }
    }
    fn px(&self, x: i32) -> i32 {
        (x * self.dpi + 48) / 96
    }
    fn scale(&self, r: RECT) -> RECT {
        RECT {
            left: self.px(r.left),
            right: self.px(r.right),
            top: self.px(r.top),
            bottom: self.px(r.bottom),
        }
    }
    fn text(
        &self,
        dc: HDC,
        r: RECT,
        s: &str,
        style: (i32, i32, u32),
        flags: DRAW_TEXT_FORMAT,
    ) -> i32 {
        let (px, weight, ink) = style;
        unsafe {
            let font = CreateFontW(
                -self.px(px),
                0,
                0,
                0,
                weight,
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
            let old = SelectObject(dc, font.into());
            SetTextColor(dc, bgr(ink));
            SetBkMode(dc, TRANSPARENT);
            let n = DrawTextW(
                dc,
                &mut s.encode_utf16().collect::<Vec<_>>(),
                &mut self.scale(r),
                flags | DT_NOPREFIX,
            );
            SelectObject(dc, old);
            let _ = DeleteObject(font.into());
            (n * 96 + self.dpi - 1) / self.dpi
        }
    }
    fn label(&self, dc: HDC, r: RECT, s: &str, px: i32, weight: i32, ink: u32) {
        self.text(
            dc,
            r,
            s,
            (px, weight, ink),
            DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS,
        );
    }
    fn fill(&self, dc: HDC, r: RECT, ink: u32) {
        canvas::fill(dc, self.scale(r), ink)
    }
    fn button(&mut self, dc: HDC, r: RECT, s: &str, action: Action, active: bool) {
        let p = self.p;
        let solid = action == Apply;
        let ink = if solid {
            p.background
        } else if active {
            p.accent
        } else {
            p.foreground
        };
        let bg = if solid {
            p.accent
        } else if active {
            card(p)
        } else {
            p.background
        };
        let edge = if self.focus == Some(action) || solid {
            p.accent
        } else {
            p.separator
        };
        let flat = matches!(action, Group(_)) && !active && edge != p.accent;
        if !flat {
            panel(dc, self.scale(r), self.px(6), 0, p.chrome, bg, edge);
        }
        let left = matches!(action, Group(_)) && self.width >= 768;
        let mut t = r;
        if left {
            t.left += 10;
        }
        self.text(
            dc,
            t,
            s,
            (12, 400, ink),
            DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | if left { DT_LEFT } else { DT_CENTER },
        );
        self.areas.push((r, action));
    }
    fn paint(&mut self, dc: HDC) {
        let (p, w, h) = (self.p, self.width, self.height);
        self.areas.clear();
        self.fill(dc, rect(0, 0, w, h), p.chrome);
        let small = w < 768;
        let top = if small { 46 } else { 65 };
        let end = h - 54;
        self.label(
            dc,
            rect(18, 9, w - 78, 25),
            "主题样式编辑",
            14,
            700,
            p.foreground,
        );
        if !small {
            self.label(
                dc,
                rect(18, 33, w - 90, 20),
                "调整会即时反映在预览里，保存后应用到正文。",
                12,
                400,
                p.secondary,
            );
        }
        self.button(dc, rect(w - 46, (top - 28) / 2, 28, 28), "×", Close, false);
        self.fill(dc, rect(0, top - 1, w, 1), p.separator);
        self.fill(dc, rect(0, end, w, 1), p.separator);
        let side = if small { 0 } else { (w / 5).clamp(120, 190) };
        let limit = if small { w } else { side + 296 };
        self.preview_x = if small && self.preview { 0 } else { limit };
        let mut section = top;
        if small {
            let b = (w - 32) / 2;
            self.button(
                dc,
                rect(12, top + 5, b, 27),
                "参数",
                Pane(false),
                !self.preview,
            );
            self.button(
                dc,
                rect(20 + b, top + 5, b, 27),
                "预览",
                Pane(true),
                self.preview,
            );
            section += 38;
        }
        if !small || !self.preview {
            for (g, name) in GROUPS.iter().enumerate() {
                let i = g as i32;
                let r = if small {
                    let b = (w - 24) / 3;
                    rect(12 + i % 3 * b, section + 3 + i / 3 * 31, b - 3, 28)
                } else {
                    rect(14, top + 14 + 36 * i, side - 28, 32)
                };
                self.button(dc, r, name, Group(g), self.group == g);
            }
            let y = section + if small { 69 } else { 0 };
            self.fill(dc, rect(side, y, limit - side, end - y), p.background);
            for x in [side, limit - 1] {
                self.fill(dc, rect(x, y, 1, end - y), p.separator);
            }
            self.scrollable(dc, rect(side, y, limit - side, end - y), false);
        }
        if !small || self.preview {
            self.scrollable(
                dc,
                rect(self.preview_x, section, w - self.preview_x, end - section),
                true,
            );
        }
        self.button(dc, rect(12, end + 12, 96, 30), "一键重置默认", Reset, false);
        self.button(dc, rect(w - 169, end + 12, 58, 30), "取消", Close, false);
        self.button(
            dc,
            rect(w - 103, end + 12, 91, 30),
            "保存并应用",
            Apply,
            false,
        );
    }
    fn scrollable(&mut self, dc: HDC, r: RECT, sample: bool) {
        let bounds = self.scale(r);
        let old = unsafe { SaveDC(dc) };
        unsafe {
            IntersectClipRect(dc, bounds.left, bounds.top, bounds.right, bounds.bottom);
        }
        let first = self.areas.len();
        let n = usize::from(sample);
        let y = r.top - self.scroll[n];
        let bottom = if sample {
            self.sample(dc, r.left + 16, y + 15, r.right - 16)
        } else {
            self.controls(dc, r.left + 14, y + 14, r.right - 14)
        };
        for (hit, _) in &mut self.areas[first..] {
            hit.top = hit.top.max(r.top);
            hit.bottom = hit.bottom.min(r.bottom);
        }
        self.over[n] = (bottom + 12 + self.scroll[n] - r.bottom).max(0);
        if self.over[n] > 0 {
            let h = r.bottom - r.top;
            let thumb = (h * h / (h + self.over[n])).max(18);
            let at = r.top + self.scroll[n] * (h - thumb) / self.over[n];
            self.fill(dc, rect(r.right - 5, at, 4, thumb), self.p.separator);
        }
        unsafe {
            let _ = RestoreDC(dc, old);
        }
    }
    fn controls(&mut self, dc: HDC, x: i32, mut y: i32, right: i32) -> i32 {
        let (g, p, width) = (self.group, self.p, right - x);
        let values = self.draft.group(g);
        self.label(dc, rect(x, y, width, 23), GROUPS[g], 13, 700, p.foreground);
        y += 32;
        self.fill(dc, rect(x, y, width, 1), p.separator);
        y += 5;
        if g < 3 {
            self.label(dc, rect(x, y, width, 23), "文字层级", 12, 700, p.foreground);
            y += 26;
        }
        let mut enabled = true;
        for (i, item) in FIELDS[g].iter().enumerate() {
            let v = values[i];
            let ink = if enabled { p.foreground } else { p.secondary };
            let row = rect(x, y, width, 28);
            if item.unit == "toggle" {
                self.fill(dc, rect(x, y + 5, width, 1), p.separator);
                y += 12;
                enabled = v != 0;
                let color = if enabled { p.accent } else { p.background };
                panel(
                    dc,
                    self.scale(rect(x, y + 7, 14, 14)),
                    self.px(3),
                    0,
                    p.background,
                    color,
                    p.separator,
                );
                if enabled {
                    self.label(dc, rect(x + 1, y, 16, 28), "✓", 13, 700, p.background);
                }
                self.label(
                    dc,
                    rect(x + 21, y, width - 21, 28),
                    item.label,
                    12,
                    700,
                    p.foreground,
                );
                self.areas.push((rect(x, y, width, 28), Toggle(i)));
            } else {
                self.label(dc, row, item.label, 12, 400, ink);
                if item.unit == "color" {
                    if enabled {
                        if item.default != PRIMARY {
                            self.button(
                                dc,
                                rect(right - 135, y + 3, 60, 22),
                                if item.default == INK {
                                    "默认"
                                } else {
                                    "边框色"
                                },
                                Color(i, item.default),
                                v == item.default,
                            );
                        }
                        self.button(
                            dc,
                            rect(right - 70, y + 3, 42, 22),
                            "主色",
                            Color(i, PRIMARY),
                            v == PRIMARY,
                        );
                        self.areas
                            .push((rect(right - 23, y + 3, 23, 22), Choose(i)));
                    }
                    panel(
                        dc,
                        self.scale(rect(right - 21, y + 4, 20, 20)),
                        self.px(4),
                        0,
                        p.background,
                        resolve(p, v, 100),
                        p.separator,
                    );
                } else {
                    let start = x + if g < 3 { 57 } else { 79 };
                    let len = (right - 65 - start).max(12);
                    let dist = (v - item.min) * len / (item.max - item.min);
                    let color = if enabled { p.accent } else { p.separator };
                    self.fill(dc, rect(start, y + 13, len, 3), p.separator);
                    self.fill(dc, rect(start, y + 13, dist, 3), color);
                    panel(
                        dc,
                        self.scale(rect(start + dist - 5, y + 9, 11, 11)),
                        self.px(6),
                        0,
                        p.background,
                        color,
                        color,
                    );
                    self.text(
                        dc,
                        rect(right - 56, y, 56, 28),
                        &format!("{v} {}", item.unit),
                        (12, 400, ink),
                        DT_RIGHT | DT_SINGLELINE | DT_VCENTER,
                    );
                    if enabled {
                        self.areas.push((rect(start, y, len, 28), Slider(i)));
                    }
                }
            }
            y += 29;
        }
        y
    }

    fn sample(&mut self, dc: HDC, x: i32, mut y: i32, right: i32) -> i32 {
        let (w, p) = (right - x, self.p);
        self.label(
            dc,
            rect(x, y, w, 20),
            "长文视觉层次预览",
            12,
            600,
            p.foreground,
        );
        y += 27;
        let top = y;
        let l = x + 18;
        let width = (w - 36).max(24);
        self.fill(dc, rect(x, y, w, 1600), p.background);
        self.fill(dc, rect(x, y, w, 1), p.separator);
        y += 18;
        for (g, s) in [
            (0, "长文档结构与快速视觉定位规范"),
            (
                6,
                "当一篇技术说明或阅读笔记长达数千字时，标题、正文与装饰线的层次能帮助读者定位。",
            ),
            (1, "一、用轻装饰拉开标题与正文的视觉差"),
            (6, "给标题选择适当的字号、底线和左侧标记。"),
            (2, "1.1 引用块与次级说明"),
            (3, "在一页纸上留下清楚的线索。"),
            (4, "可以用 文档链接 和 文字底线 标记重点。"),
            (5, ""),
            (1, "二、保存后统一生效"),
            (6, "阅读预览与即时编辑使用同一套样式。"),
        ] {
            let start = y;
            if g < 3 {
                let h = Heading(self.draft.group(g));
                let r = rect(l + h.inset(), y, width - h.inset(), 700);
                let n = self.text(dc, r, s, (h.size(), h.weight(), h.color(p)), DT_WORDBREAK);
                let height = h.height().max(n);
                h.decorations(p, width, height, 6, |dx, dy, w, h, c| {
                    self.fill(dc, rect(l + dx, y + dy, w, h), c)
                });
                y += height + if h.rule() > 0 { 6 + h.rule() } else { 0 };
            } else if g == 5 {
                let v = self.draft.group(g);
                self.fill(
                    dc,
                    rect(l, y + 6, width, v[0]),
                    resolve(p, p.separator as i32, v[1]),
                );
                y += 13;
            } else if g == 4 {
                let v = self.draft.group(g);
                let mut at = l;
                for (s, kind, n) in [
                    ("可以用 ", None, 51),
                    ("文档链接", Some(0), 60),
                    (" 和 ", None, 26),
                    ("文字底线", Some(2), 60),
                    (" 标记重点。", None, 85),
                ] {
                    if at + n > l + width {
                        at = l;
                        y += 25;
                    }
                    self.label(
                        dc,
                        rect(at, y, n, 25),
                        s,
                        15,
                        400,
                        if kind == Some(0) {
                            resolve(p, v[0], 100)
                        } else {
                            p.foreground
                        },
                    );
                    if let Some(i) = kind {
                        self.fill(dc, rect(at, y + 22, n, 1), resolve(p, v[i], v[i + 1]));
                    }
                    at += n;
                }
                y += 25;
            } else {
                let q = self.draft.group(3);
                let indent = if g == 3 { q[0] + 15 } else { 0 };
                let ink = if g == 3 {
                    resolve(p, p.secondary as i32, q[3])
                } else {
                    resolve(p, p.foreground as i32, 92)
                };
                let h = self
                    .text(
                        dc,
                        rect(l + indent, y, width - indent, 500),
                        s,
                        (15, 400, ink),
                        DT_WORDBREAK,
                    )
                    .max(25);
                if g == 3 {
                    self.fill(dc, rect(l, y, q[0], h), resolve(p, q[2], q[1]));
                }
                y += h;
            }
            if g < 6 {
                self.areas
                    .push((rect(l, start, width, y - start), Group(g)));
            }
            y += 14;
        }
        for a in [x, right - 1] {
            self.fill(dc, rect(a, top, 1, y - top), p.separator);
        }
        self.fill(dc, rect(x, y, w, 1), p.separator);
        self.fill(dc, rect(x, y + 1, w, 1200), p.chrome);
        y
    }
    fn slide(&mut self, r: RECT, i: usize, x: i32) {
        let f = FIELDS[self.group][i];
        let w = (r.right - r.left).max(1);
        let n = (f.max - f.min) / f.step;
        self.draft.0[self.group][i] = f.min + (((x - r.left).clamp(0, w) * n + w / 2) / w) * f.step;
    }
    fn input(&mut self, action: Action) {
        let g = self.group;
        match action {
            Group(i) => {
                self.group = i;
                self.scroll[0] = 0;
                self.preview = false;
            }
            Pane(p) => self.preview = p,
            Color(i, v) => self.draft.0[g][i] = v,
            Toggle(i) => self.draft.0[g][i] = 1 - self.draft.group(g)[i],
            Reset => {
                self.draft = Styles::default();
                self.scroll = [0, 0];
            }
            _ => {}
        }
    }
    fn at(&self, point: (i32, i32)) -> Option<(RECT, Action)> {
        self.areas.iter().copied().find(|(r, _)| {
            (r.left..r.right).contains(&point.0) && (r.top..r.bottom).contains(&point.1)
        })
    }
}
unsafe extern "system" fn handler(win: HWND, msg: u32, w: WPARAM, l: LPARAM) -> isize {
    unsafe {
        if msg == WM_INITDIALOG {
            let d = &mut *(l.0 as *mut Dialog);
            let parent = GetParent(win).unwrap_or_default();
            let mut owner = RECT::default();
            let _ = GetWindowRect(parent, &mut owner);
            d.dpi = GetDpiForWindow(win).max(96) as i32;
            let (width, height) = (owner.right - owner.left, owner.bottom - owner.top);
            let small = width < d.px(768);
            d.width = if small {
                width * 96 / d.dpi - 16
            } else {
                (width * 94 / 100) * 96 / d.dpi
            }
            .clamp(288, 1152);
            d.height = if small {
                height * 96 / d.dpi - 16
            } else {
                height * 84 / 100 * 96 / d.dpi
            }
            .clamp(300, 780);
            let (a, b) = (d.px(d.width), d.px(d.height));
            let _ = SetWindowPos(
                win,
                None,
                owner.left + (width - a) / 2,
                owner.top + (height - b) / 2,
                a,
                b,
                SWP_NOZORDER,
            );
            SetWindowLongPtrW(win, GWLP_USERDATA, l.0);
            #[cfg(test)]
            if d.shot.is_some() {
                let _ = PostMessageW(Some(win), WM_APP + 32, WPARAM(0), LPARAM(0));
            }
            return 1;
        }
        let ptr = GetWindowLongPtrW(win, GWLP_USERDATA) as *mut Dialog;
        if ptr.is_null() {
            return 0;
        }
        let d = &mut *ptr;
        let pos = |v: i16| v as i32 * 96 / d.dpi;
        let point = (pos(l.0 as i16), pos((l.0 >> 16) as i16));
        let mut action = None;
        match msg {
            #[cfg(test)]
            t if t == WM_APP + 32 => {
                let shot = d.shot.take().unwrap();
                let _ = ShowWindow(win, SW_SHOWNOACTIVATE);
                let _ = UpdateWindow(win);
                let status = if std::panic::catch_unwind(|| shot(win)).is_ok_and(|s| s.is_ok()) {
                    0
                } else {
                    -1
                };
                let _ = EndDialog(win, status);
                return 1;
            }
            WM_ERASEBKGND => return 1,
            WM_PAINT | WM_PRINTCLIENT | WM_PRINT => {
                let mut ps = PAINTSTRUCT::default();
                let dc = if msg == WM_PAINT {
                    BeginPaint(win, &mut ps)
                } else {
                    HDC(w.0 as _)
                };
                let saved = SaveDC(dc);
                d.paint(dc);
                let _ = RestoreDC(dc, saved);
                if msg == WM_PAINT {
                    let _ = EndPaint(win, &ps);
                }
                return 1;
            }
            WM_CLOSE => action = Some(Close),
            WM_COMMAND => {
                action = Some(if w.0 == IDOK.0 as usize {
                    d.focus.unwrap_or(Apply)
                } else {
                    Close
                })
            }
            WM_LBUTTONDOWN => {
                if let Some((r, a)) = d.at(point) {
                    d.focus = Some(a);
                    if let Slider(i) = a {
                        d.drag = Some((r, i));
                        d.slide(r, i, point.0);
                        SetCapture(win);
                    } else {
                        action = Some(a);
                    }
                }
            }
            WM_MOUSEMOVE if d.drag.is_some() => {
                if let Some((r, i)) = d.drag {
                    d.slide(r, i, point.0);
                }
            }
            WM_LBUTTONUP | WM_CAPTURECHANGED => {
                d.drag = None;
                if GetCapture() == win {
                    let _ = ReleaseCapture();
                }
            }
            WM_MOUSEWHEEL => {
                let mut loc = POINT {
                    x: l.0 as i16 as i32,
                    y: (l.0 >> 16) as i16 as i32,
                };
                let _ = ScreenToClient(win, &mut loc);
                let i = usize::from(loc.x >= d.px(d.preview_x));
                d.scroll[i] = (d.scroll[i] - ((w.0 >> 16) as i16 as i32) / 3).clamp(0, d.over[i]);
            }
            WM_KEYDOWN => {
                let key = VIRTUAL_KEY(w.0 as u16);
                match key {
                    VK_ESCAPE => action = Some(Close),
                    VK_SPACE | VK_RETURN => action = d.focus.or(Some(Apply)),
                    VK_TAB if !d.areas.is_empty() => {
                        let n = d.areas.len();
                        let at = d
                            .areas
                            .iter()
                            .position(|(_, a)| Some(*a) == d.focus)
                            .unwrap_or(n - 1);
                        let next = if GetKeyState(VK_SHIFT.0 as i32) < 0 {
                            (at + n - 1) % n
                        } else {
                            (at + 1) % n
                        };
                        d.focus = Some(d.areas[next].1);
                    }
                    VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN => {
                        let delta = if key == VK_LEFT || key == VK_UP {
                            -1
                        } else {
                            1
                        };
                        if let Some(Slider(i)) = d.focus {
                            let f = FIELDS[d.group][i];
                            let v = &mut d.draft.0[d.group][i];
                            *v = (*v + delta * f.step).clamp(f.min, f.max);
                        } else {
                            action = Some(Group((d.group as i32 + delta).rem_euclid(6) as usize));
                        }
                    }
                    _ => return 0,
                }
            }
            _ => return 0,
        }
        match action {
            Some(Close | Apply) => {
                let _ = EndDialog(win, isize::from(action == Some(Apply)));
                return 1;
            }
            Some(Choose(i)) => {
                let g = d.group;
                let mut colors = [COLORREF(0xffffff); 16];
                let mut pick = CHOOSECOLORW {
                    lStructSize: size_of::<CHOOSECOLORW>() as u32,
                    hwndOwner: win,
                    rgbResult: bgr(resolve(d.p, d.draft.0[g][i], 100)),
                    lpCustColors: colors.as_mut_ptr(),
                    Flags: CC_FULLOPEN | CC_RGBINIT,
                    ..Default::default()
                };
                if ChooseColorW(&mut pick).as_bool() {
                    (*ptr).draft.0[g][i] = (pick.rgbResult.0.swap_bytes() >> 8) as i32;
                }
            }
            Some(a) => d.input(a),
            None => {}
        }
        let _ = InvalidateRect(Some(win), None, false);
        1
    }
}
fn modal(owner: HWND, d: &mut Dialog) -> Result<bool> {
    // No child HWND per control. The owner-drawn canvas shares the application's
    // font, colour tokens, DPI mapping and narrow-window breakpoints.
    let mut template = [0u32; 12];
    template[0] = WS_POPUP.0;
    let status = unsafe {
        DialogBoxIndirectParamW(
            None,
            template.as_ptr().cast(),
            Some(owner),
            Some(handler),
            LPARAM(std::ptr::from_mut(d) as isize),
        )
    };
    if status < 0 {
        return Err(Error::new(E_FAIL, "无法打开主题样式编辑器。"));
    }
    if status == 1 {
        d.draft.save();
    }
    Ok(status == 1)
}
pub(crate) fn open(owner: HWND, prefs: Preferences) -> Result<bool> {
    modal(owner, &mut Dialog::new(prefs))
}
#[cfg(test)]
pub(crate) fn capture(owner: HWND, prefs: Preferences, shot: fn(HWND) -> Result<()>) -> Result<()> {
    let mut d = Dialog::new(prefs);
    d.shot = Some(shot);
    let old = current();
    d.input(Toggle(4));
    assert!(!modal(owner, &mut d)?);
    assert_eq!(old, current());
    Ok(())
}

#[cfg(test)]
#[test]
fn document_styles_apply_to_both_stories_and_reset_without_editing() -> Result<()> {
    crate::host::with_window(|owner, _| {
        let prefs = Preferences::default();
        let mut dialog = Dialog::new(prefs);
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("样式.md");
        let source = "# 大标题\n\n## 小标题\n\n> 引用\n\n[链接](https://example.com)\n\n---\n";
        std::fs::write(&path, source).unwrap();
        let document = ReadingDocument::open(&path).unwrap();
        let mut editor = View::prepare(owner, &document, true, prefs)?;
        editor.set_instant(true)?;
        let original = editor.content()?;
        for (group, fields) in FIELDS.iter().enumerate() {
            dialog.input(Group(group));
            for (i, f) in fields.iter().enumerate() {
                match f.unit {
                    "toggle" => dialog.input(Toggle(i)),
                    "color" => dialog.input(Color(i, 0x125578)),
                    _ => dialog.slide(rect(0, 0, 100, 28), i, 60),
                }
            }
        }
        assert_eq!(current(), Styles::default());
        dialog.draft.save();
        let heading = heading(1).unwrap();
        assert_eq!(heading.size(), 36);
        assert!(heading.inset() > 0);
        editor.restyle_source(owner, prefs)?;
        let preview = View::prepare(owner, &document, false, prefs)?;
        for (v, at) in [(&editor, 2), (&preview, 0)] {
            let story = instant::document(v.edit)?;
            unsafe {
                let range = story.Range(at, at + 1)?;
                assert!(
                    (range.GetPara()?.GetLeftIndent()? - heading.inset() as f32 * 0.75).abs()
                        < 0.15
                );
                assert!((range.GetFont()?.GetSize()? - heading.size() as f32 * 0.75).abs() < 0.1);
            }
        }
        dialog.input(Reset);
        dialog.draft.save();
        editor.restyle_source(owner, prefs)?;
        assert_eq!(current(), Styles::default());
        assert_eq!(editor.content()?, original);
        assert_eq!(
            send(editor.edit, windows::Win32::UI::Controls::EM_CANUNDO, 0, 0),
            0
        );
        assert_eq!(std::fs::read_to_string(path).unwrap(), source);
        Ok(())
    })
}
