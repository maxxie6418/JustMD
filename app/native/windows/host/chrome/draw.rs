use super::*;
use crate::{
    text::bgr,
    toolbar::icons::{icon, mix},
};

pub(in crate::host) fn panel(dc: HDC, r: RECT, bg: u32, line: u32, rad: i32) {
    unsafe {
        let brush = GetStockObject(DC_BRUSH);
        SetDCBrushColor(dc, bgr(bg));
        if rad <= 0 {
            FillRect(dc, &r, HBRUSH(brush.0));
        } else {
            SelectObject(dc, brush);
            SelectObject(dc, GetStockObject(DC_PEN));
            SetDCPenColor(dc, bgr(line));
            let _ = RoundRect(dc, r.left, r.top, r.right, r.bottom, 2 * rad, 2 * rad);
        }
    }
}
pub(in crate::host) fn label(dc: HDC, mut r: RECT, text: &str, fg: u32, align: DRAW_TEXT_FORMAT) {
    unsafe {
        SetTextColor(dc, bgr(fg));
        SetBkMode(dc, TRANSPARENT);
        DrawTextW(
            dc,
            &mut text.encode_utf16().collect::<Vec<_>>(),
            &mut r,
            DT_SINGLELINE | DT_VCENTER | align | DT_END_ELLIPSIS | DT_NOPREFIX,
        );
    }
}

impl Row {
    fn px(&self, v: i32) -> i32 {
        (v * self.dpi + 48) / 96
    }
    fn rect(&self, x: i32, y: i32, w: i32, h: i32) -> RECT {
        RECT {
            left: self.px(x),
            top: self.px(y),
            right: self.px(x + w),
            bottom: self.px(y + h),
        }
    }
    fn capsule(&self, dc: HDC, r: RECT, p: Palette) {
        // Fade the entire surface, including its stroke and divider.
        let backdrop = if crate::text::paper() {
            p.desk
        } else {
            p.background
        };
        let tint = |c| mix(backdrop, c, self.capsule_alpha());
        let bg = tint(p.background);
        let fg = tint(p.secondary);
        crate::toolbar::icons::panel(
            dc,
            r,
            self.px(13),
            0,
            backdrop,
            bg,
            tint(mix(p.background, p.separator, 174)),
        );
        icon(dc, "exit-focus", self.rect(11, 6, 14, 14), bg, fg);
        label(dc, self.rect(29, 0, 52, 26), "退出专注", fg, DT_LEFT);
        panel(dc, self.rect(84, 7, 1, 12), tint(p.separator), 0, 0);
        icon(dc, "focus-menu-trigger", self.rect(91, 6, 14, 14), bg, fg);
    }
    fn render(&self, dc: HDC, bounds: RECT, kind: u16, p: Palette) {
        use Action::*;
        let paper = self.paper;
        if kind == FOCUS_CAPSULE {
            self.capsule(dc, bounds, p);
            return;
        }
        let dark = p.background < p.foreground;
        let raised = if dark { p.chrome } else { p.background };
        let accent = if dark {
            p.separator
        } else {
            mix(paper, p.foreground, 25)
        };
        panel(dc, bounds, paper, 0, 0);
        if paper != p.background {
            panel(
                dc,
                self.rect(0, 33, self.geometry.width, 1),
                p.separator,
                0,
                0,
            );
        }
        panel(
            dc,
            self.rect(self.geometry.break_at, 9, 1, 16),
            p.separator,
            0,
            0,
        );
        if let Some(segment) = self.parts.iter().find(|p| p.icon == "preview-mode") {
            let gap = if self.geometry.width < 480 { 1 } else { 2 };
            panel(
                dc,
                self.rect(segment.x - 2, 4, 2 * segment.width + gap + 4, 26),
                accent,
                accent,
                self.px(6),
            );
        }
        for part in &self.parts {
            let hot = part.action.is_some() && self.highlight() == part.action;
            let keyboard = hot && self.keyboard.is_some();
            let (x, w) = (part.x, part.width);
            if w <= 0 {
                continue;
            }
            let mut bg = paper;
            let mut fg = p.secondary;
            let center = |s| self.rect(x + (w - s) / 2, (34 - s) / 2, s, s);
            let card = |bg, line| {
                panel(
                    dc,
                    self.rect(x, 5, w, 24),
                    bg,
                    line,
                    self.px(navigation::radius()),
                )
            };
            match part.action {
                Some(Minimize | Maximize | Close) => {
                    if hot {
                        if part.action == Some(Close) {
                            bg = 0xe81123;
                            fg = 0xffffff;
                        } else {
                            bg = accent;
                        }
                        panel(dc, self.rect(x, 0, w, 34), bg, 0, 0);
                    }
                }
                Some(Select(i)) => {
                    let over = hot || self.highlight() == Some(CloseTab(i));
                    bg = if part.active {
                        p.background
                    } else if over {
                        accent
                    } else {
                        mix(p.chrome, p.background, 115)
                    };
                    let border = if part.active {
                        mix(p.separator, p.accent, 82)
                    } else {
                        p.separator
                    };
                    panel(dc, self.rect(x, 5, w, 25), bg, border, self.px(5));
                    let mut left = x + 8;
                    if part.dirty {
                        panel(
                            dc,
                            self.rect(left, 14, 6, 6),
                            p.accent,
                            p.accent,
                            self.px(3),
                        );
                        left += 11;
                    }
                    label(
                        dc,
                        self.rect(left, 0, x + w - 22 - left, 34),
                        &part.label,
                        if part.active {
                            p.foreground
                        } else {
                            p.secondary
                        },
                        DT_LEFT,
                    );
                    continue;
                }
                Some(CloseTab(i)) => {
                    bg = if part.active {
                        p.background
                    } else if hot || self.highlight() == Some(Select(i)) {
                        accent
                    } else {
                        mix(p.chrome, p.background, 115)
                    };
                    if hot {
                        fg = p.accent;
                    }
                }
                _ if part.icon == "status" => {
                    let c = if self.sync.contains("失败") {
                        0xdc2626
                    } else if part.dirty {
                        0xc77b11
                    } else {
                        0x438464
                    };
                    crate::toolbar::icons::panel(
                        dc,
                        self.rect(x + ((w - 6) / 2).min(8), 14, 6, 6),
                        self.px(3),
                        0,
                        bg,
                        c,
                        c,
                    );
                    if !part.label.is_empty() {
                        label(
                            dc,
                            self.rect(x + 20, 0, w - 20, 34),
                            &part.label,
                            fg,
                            DT_LEFT,
                        );
                    }
                    continue;
                }
                _ if matches!(part.icon, "preview-mode" | "edit-mode") => {
                    if keyboard {
                        bg = mix(raised, p.accent, 23);
                        fg = p.accent;
                        card(bg, mix(paper, p.accent, 58));
                    } else if part.active {
                        bg = raised;
                        fg = p.accent;
                        panel(
                            dc,
                            self.rect(x, 7, w, 22),
                            mix(accent, 0, 15),
                            accent,
                            self.px(5),
                        );
                        panel(dc, self.rect(x, 6, w, 22), raised, raised, self.px(5));
                    } else {
                        bg = accent;
                        if hot {
                            fg = p.foreground;
                        }
                    }
                }
                _ if hot || part.active => {
                    bg = if keyboard {
                        mix(paper, p.accent, 23)
                    } else if part.active {
                        mix(paper, p.accent, 26)
                    } else {
                        accent
                    };
                    fg = if part.active || keyboard {
                        p.accent
                    } else {
                        p.foreground
                    };
                    card(bg, bg);
                }
                _ => {}
            }
            if part.icon == "logo" {
                let r = center(17);
                crate::toolbar::icons::logo(dc, r, bg);
            } else if !part.icon.is_empty() {
                icon(dc, part.icon, center(part.size), bg, fg);
            } else {
                label(
                    dc,
                    self.rect(x, if part.action.is_some() { 1 } else { 0 }, w, 34),
                    &part.label,
                    fg,
                    if part.action.is_some() {
                        DT_CENTER
                    } else {
                        DT_LEFT
                    },
                );
            }
        }
    }
}

pub(in crate::host) fn paint(item: &DRAWITEMSTRUCT) {
    ROW.with_borrow(|row| unsafe {
        let Some(p) = row.colors else { return };
        let r = item.rcItem;
        let buffer = CreateCompatibleDC(Some(item.hDC));
        let bitmap = CreateCompatibleBitmap(item.hDC, r.right, r.bottom);
        if !buffer.is_invalid() && !bitmap.is_invalid() {
            let previous = SelectObject(buffer, bitmap.into());
            let font = SendMessageW(item.hwndItem, WM_GETFONT, None, None);
            if font.0 != 0 {
                SelectObject(buffer, HGDIOBJ(font.0 as _));
            }
            row.render(buffer, r, item.CtlID as u16, p);
            let _ = BitBlt(
                item.hDC,
                0,
                0,
                r.right,
                r.bottom,
                Some(buffer),
                0,
                0,
                SRCCOPY,
            );
            SelectObject(buffer, previous);
        }
        if !bitmap.is_invalid() {
            let _ = DeleteObject(bitmap.into());
        }
        if !buffer.is_invalid() {
            let _ = DeleteDC(buffer);
        }
    });
}
