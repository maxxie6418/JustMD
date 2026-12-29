use super::*;
use crate::toolbar::icons::{card, icon, mix, panel};
use windows::Win32::Graphics::{
    Direct2D::{Common::*, *},
    DirectWrite::*,
    Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
};

pub(super) struct ColorFont {
    target: ID2D1DCRenderTarget,
    format: IDWriteTextFormat,
}

fn color(rgb: u32) -> D2D1_COLOR_F {
    let channel = |shift: u32| ((rgb >> shift) & 255) as f32 / 255.;
    D2D1_COLOR_F {
        r: channel(16),
        g: channel(8),
        b: channel(0),
        a: 1.,
    }
}

impl ColorFont {
    pub fn new(dpi: i32) -> Result<Self> {
        unsafe {
            let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let fonts: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let target = factory.CreateDCRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_IGNORE,
                },
                dpiX: 96.,
                dpiY: 96.,
                ..Default::default()
            })?;
            let format = fonts.CreateTextFormat(
                w!("Segoe UI Emoji"),
                None,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                20. * dpi as f32 / 96.,
                w!("zh-CN"),
            )?;
            format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            Ok(Self { target, format })
        }
    }
    fn grid(&self, dc: HDC, picker: &Picker, back: u32, hot: u32) -> Result<()> {
        let px = |n| picker.px(n);
        let bounds = rect(px(7), px(27), px(280), px(picker.panel_height()));
        unsafe {
            self.target.BindDC(dc, &bounds)?;
            let ink = self
                .target
                .CreateSolidColorBrush(&color(picker.colors.foreground), None)?;
            let hover = self.target.CreateSolidColorBrush(&color(hot), None)?;
            self.target.BeginDraw();
            self.target.Clear(Some(&color(back)));
            for (i, &(entry, _)) in picker.group().entries.iter().enumerate() {
                let r = picker.frame(Emoji(i));
                let area = D2D_RECT_F {
                    left: (r.left - bounds.left) as f32,
                    top: (r.top - bounds.top) as f32,
                    right: (r.right - bounds.left) as f32,
                    bottom: (r.bottom - bounds.top) as f32,
                };
                if picker.active.get() == Some(Emoji(i)) {
                    self.target.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: area,
                            radiusX: px(6) as f32,
                            radiusY: px(6) as f32,
                        },
                        &hover,
                    );
                }
                self.target.DrawText(
                    &entry.encode_utf16().collect::<Vec<_>>(),
                    &self.format,
                    &area,
                    &ink,
                    D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }
            self.target.EndDraw(None, None)
        }
    }
}

impl Picker {
    pub(super) fn paint(&self, dc: HDC) {
        let p = self.colors;
        let px = |n| self.px(n);
        let h = self.height();
        let bg = card(p);
        let hot = mix(bg, p.accent, 27);
        let current = self.active.get();
        let label = chrome::draw::label;
        unsafe {
            let saved = SaveDC(dc);
            if saved == 0 {
                return;
            }
            let font = |size, weight, name| {
                CreateFontW(
                    -px(size),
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
                    name,
                )
            };
            let title = font(12, 600, w!("Microsoft YaHei UI"));
            SelectObject(dc, title.into());
            SetBkMode(dc, TRANSPARENT);
            panel(
                dc,
                rect(0, 0, px(294), px(h)),
                px(12),
                0,
                p.background,
                bg,
                p.separator,
            );
            label(
                dc,
                rect(px(11), px(6), px(160), px(19)),
                self.group().title,
                p.secondary,
                DT_LEFT,
            );
            if let Some(target) = current {
                let description = match target {
                    Emoji(i) => self.group().entries[i].1,
                    Tab(i) => self.groups[i].title,
                };
                label(
                    dc,
                    rect(px(148), px(6), px(132), px(19)),
                    description,
                    p.secondary,
                    DT_RIGHT,
                );
            }
            if self.group().entries.is_empty() {
                label(
                    dc,
                    rect(px(8), px(27), px(278), px(self.panel_height())),
                    "还没有最近使用的 Emoji",
                    p.secondary,
                    DT_CENTER,
                );
            } else if self
                .fonts
                .as_ref()
                .is_none_or(|fonts| fonts.grid(dc, self, bg, hot).is_err())
            {
                let fallback = font(20, 400, w!("Segoe UI Emoji"));
                SelectObject(dc, fallback.into());
                for (i, &(value, _)) in self.group().entries.iter().enumerate() {
                    let r = self.frame(Emoji(i));
                    if current == Some(Emoji(i)) {
                        panel(dc, r, px(6), 0, bg, hot, hot);
                    }
                    label(dc, r, value, p.foreground, DT_CENTER);
                }
                SelectObject(dc, title.into());
                let _ = DeleteObject(fallback.into());
            }
            let split = px(h - 40);
            panel(
                dc,
                rect(1, split, px(294) - 2, 1),
                0,
                0,
                bg,
                p.separator,
                p.separator,
            );
            for (i, g) in self.groups.iter().enumerate() {
                let r = self.frame(Tab(i));
                let selected = i == self.category.get();
                let fill = if selected {
                    mix(bg, p.accent, 31)
                } else if current == Some(Tab(i)) {
                    hot
                } else {
                    bg
                };
                panel(dc, r, px(5), 0, bg, fill, fill);
                let side = px(16);
                icon(
                    dc,
                    g.icon,
                    rect(
                        (r.left + r.right - side) / 2,
                        (r.top + r.bottom - side) / 2,
                        side,
                        side,
                    ),
                    fill,
                    if selected { p.accent } else { p.secondary },
                );
            }
            let _ = RestoreDC(dc, saved);
            let _ = DeleteObject(title.into());
        }
    }
}
