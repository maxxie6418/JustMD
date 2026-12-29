//! DirectWrite grayscale text for visible, homogeneous lines. Native text
//! remains in charge of wrapping and hit testing. Keep its original pixels
//! for selections, IME, mixed runs and any line with different advances.
use super::*;
use windows::Win32::Graphics::{
    Direct2D::{Common::*, *},
    DirectWrite::*,
    Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
};
use windows::Win32::UI::Controls::{EM_GETLINECOUNT, EM_LINELENGTH};

#[cfg(test)]
mod tests;

struct Surface {
    target: ID2D1DCRenderTarget,
    fonts: IDWriteFactory,
    installed: IDWriteFontCollection,
    dc: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
    width: i32,
    height: i32,
}
impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.dc);
        }
    }
}
fn color(rgb: u32) -> D2D1_COLOR_F {
    let c = |shift: u32| ((rgb >> shift) & 255) as f32 / 255.;
    D2D1_COLOR_F {
        r: c(16),
        g: c(8),
        b: c(0),
        a: 1.,
    }
}
impl Surface {
    fn new(dc: HDC, width: i32, height: i32) -> Result<Self> {
        unsafe {
            let d2d: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let fonts: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let mut installed = None;
            fonts.GetSystemFontCollection(&mut installed, false)?;
            let installed = installed.ok_or_else(|| Error::from(E_FAIL))?;
            let target = d2d.CreateDCRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_IGNORE,
                },
                dpiX: 96.,
                dpiY: 96.,
                ..Default::default()
            })?;
            let bitmap = CreateCompatibleBitmap(dc, width, height);
            if bitmap.is_invalid() {
                return Err(Error::from_thread());
            }
            let memory = CreateCompatibleDC(Some(dc));
            if memory.is_invalid() {
                let _ = DeleteObject(bitmap.into());
                return Err(Error::from_thread());
            }
            let old = SelectObject(memory, bitmap.into());
            let surface = Self {
                target,
                fonts,
                installed,
                dc: memory,
                bitmap,
                old,
                width,
                height,
            };
            surface.target.BindDC(
                memory,
                &RECT {
                    left: 0,
                    top: 0,
                    right: width,
                    bottom: height,
                },
            )?;
            surface
                .target
                .SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            Ok(surface)
        }
    }
    fn render(&self, edit: HWND, dc: HDC, p: Palette, lines: &[Line]) -> Result<()> {
        unsafe {
            let mut formats = HashMap::new();
            for line in lines {
                let key = (&line.family, line.height, line.weight, line.ink);
                if let std::collections::hash_map::Entry::Vacant(entry) = formats.entry(key) {
                    // GDI private faces are not necessarily in DirectWrite's
                    // collection. Never replace them with an unrelated font.
                    let family = HSTRING::from(line.family.as_str());
                    let (mut index, mut exists) = (0, windows::core::BOOL::default());
                    self.installed
                        .FindFamilyName(&family, &mut index, &mut exists)?;
                    if !exists.as_bool() {
                        continue;
                    }
                    let format = self.fonts.CreateTextFormat(
                        &family,
                        None,
                        DWRITE_FONT_WEIGHT(line.weight),
                        DWRITE_FONT_STYLE_NORMAL,
                        DWRITE_FONT_STRETCH_NORMAL,
                        line.height as f32 / 10.,
                        w!("zh-CN"),
                    )?;
                    format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                    format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                    let brush = self.target.CreateSolidColorBrush(&color(line.ink), None)?;
                    entry.insert((format, brush));
                }
                let (fmt, brush) = &formats[&key];
                let r = line.rect;
                let height = (r.bottom - r.top) as f32;
                let mut layout =
                    self.fonts
                        .CreateTextLayout(&line.text, fmt, self.width as f32, height)?;
                let at = |i| position(edit, i);
                let width = if let Some(width) = line.width(&layout, at) {
                    width
                } else {
                    layout = self.fonts.CreateGdiCompatibleTextLayout(
                        &line.text,
                        fmt,
                        self.width as f32,
                        height,
                        1.,
                        None,
                        false,
                    )?;
                    let Some(width) = line.width(&layout, at) else {
                        continue;
                    };
                    width
                };
                // Draw exactly the checked layout, including its advances.
                // Only copy complete draws, never expose lost-device pixels.
                self.target.BeginDraw();
                self.target.Clear(Some(&color(p.background)));
                self.target.DrawTextLayout(
                    Default::default(),
                    &layout,
                    brush,
                    D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                );
                self.target.EndDraw(None, None)?;
                BitBlt(
                    dc,
                    r.left,
                    r.top,
                    (width + 4).min(self.width),
                    r.bottom - r.top,
                    Some(self.dc),
                    0,
                    0,
                    SRCCOPY,
                )?;
            }
            Ok(())
        }
    }
}
struct Line {
    text: Vec<u16>,
    rect: RECT,
    // At a soft wrap rect.right is the available column edge, not the caret.
    wrapped: Option<(usize, i32)>,
    family: String,
    height: i32,
    weight: i32,
    ink: u32,
}
impl Line {
    fn width(&self, layout: &IDWriteTextLayout, at: impl FnOnce(usize) -> POINT) -> Option<i32> {
        let mut bounds = DWRITE_TEXT_METRICS::default();
        unsafe { layout.GetMetrics(&mut bounds) }.ok()?;
        let full = bounds.widthIncludingTrailingWhitespace;
        let available = self.rect.right - self.rect.left;
        if bounds.lineCount != 1 || full <= 0. {
            return None;
        }
        let Some((start, top)) = self.wrapped else {
            return ((full - available as f32).abs() <= 3.).then_some(available);
        };
        // EM_POSFROMCHAR at a soft line end already refers to the next
        // line. Compare advances up to the last cluster on this line.
        // Hit-test UTF-16, then ask RichEdit at the cluster's leading edge,
        // never at the low surrogate or inside a combining sequence.
        let mut cluster = DWRITE_HIT_TEST_METRICS::default();
        let (mut x, mut y) = (0., 0.);
        unsafe {
            layout.HitTestTextPosition(
                (self.text.len() - 1) as u32,
                false,
                &mut x,
                &mut y,
                &mut cluster,
            )
        }
        .ok()?;
        let index = cluster.textPosition as usize;
        if index + cluster.length as usize != self.text.len()
            || cluster.bidiLevel != 0
            || (0xdc00..=0xdfff).contains(self.text.get(index)?)
            || full > available as f32 + 2.
        {
            return None;
        }
        let anchor = at(start + index);
        let prefix = anchor.x - self.rect.left;
        if anchor.y != top || prefix < 0 || (cluster.left - prefix as f32).abs() > 3. {
            return None;
        }
        // Preserve enough of the strip to cover the old native ink even
        // when the two rasterizers round the final advance differently.
        Some(full.ceil() as i32 + (prefix - cluster.left.round() as i32).max(0))
    }
}
// A strip is scratch storage, never a document cache. Sharing it across
// tabs avoids a separate Direct2D device and worker pool per reopened view.
thread_local! {static STRIP:RefCell<Option<Surface>>=const{RefCell::new(None)};}
pub(crate) fn release_strip() {
    STRIP.with_borrow_mut(|s| *s = None);
}
#[derive(Default)]
pub(super) struct Lettering {
    skip: RefCell<Vec<Range<usize>>>,
    prefixes: RefCell<HashMap<usize, usize>>,
}
impl Lettering {
    pub fn exclude(&self, mut ranges: Vec<Range<usize>>) {
        ranges.sort_by_key(|r| r.start);
        self.skip.replace(ranges);
    }
    pub fn prefixes(&self, prefixes: HashMap<usize, usize>) {
        self.prefixes.replace(prefixes);
    }
    pub fn paint(&self, edit: HWND, dc: HDC, body: RECT, p: Palette, scale: f32, source: bool) {
        let width = body.right - body.left;
        if !(16..=8192).contains(&width) {
            return;
        }
        let Some(story) = instant::document(edit).ok() else {
            return;
        };
        let Ok(range) = (unsafe { story.Range(0, 0) }) else {
            return;
        };
        let sel = selection(edit);
        let skip = self.skip.borrow();
        let prefixes = self.prefixes.borrow();
        let mut lines = Vec::new();
        let mut max_height = 0;
        let start = send(edit, EM_GETFIRSTVISIBLELINE, 0, 0).max(0);
        let end = send(edit, EM_GETLINECOUNT, 0, 0).min(start + 256);
        for i in start..end {
            let at = send(edit, EM_LINEINDEX, i as usize, 0);
            if at < 0 {
                break;
            }
            let begin = at as usize;
            let origin = position(edit, begin);
            if origin.y >= body.bottom {
                break;
            }
            let n = send(edit, EM_LINELENGTH, begin, 0);
            if !(1..=1024).contains(&n) {
                continue;
            }
            let limit = begin + n as usize;
            if (source && sel.start <= limit && sel.end >= begin)
                || sel.start < limit && sel.end > begin
                || skip
                    .get(skip.partition_point(|r| r.end <= begin))
                    .is_some_and(|r| r.start < limit)
            {
                continue;
            }
            let begin = prefixes.get(&begin).copied().unwrap_or(begin);
            if begin >= limit {
                continue;
            }
            let origin = position(edit, begin);
            let right = position(edit, limit);
            let wrapped = right.y > origin.y;
            if right.y < origin.y || !wrapped && (right.x <= origin.x || right.x > body.right + 2) {
                continue;
            }
            let right = if wrapped { body.right } else { right.x };
            let Ok(mut line) =
                (unsafe { Self::measure(&range, begin..limit, origin, right, scale) })
            else {
                continue;
            };
            line.wrapped = wrapped.then_some((begin, origin.y));
            max_height = max_height.max(line.rect.bottom - line.rect.top);
            lines.push(line);
        }
        if lines.is_empty() || !(1..=512).contains(&max_height) {
            return;
        }
        STRIP.with(|strip| {
            let Ok(mut current) = strip.try_borrow_mut() else {
                return;
            };
            if current
                .as_ref()
                .is_none_or(|s| s.width < width + 4 || s.height < max_height)
            {
                *current = Surface::new(dc, width + 4, max_height.max(60)).ok();
            }
            if let Some(surface) = current.as_ref()
                && surface.render(edit, dc, p, &lines).is_err()
            {
                *current = None;
            }
        });
    }
    unsafe fn measure(
        range: &ITextRange,
        at: Range<usize>,
        origin: POINT,
        right: i32,
        scale: f32,
    ) -> Result<Line> {
        unsafe {
            range.SetRange(at.start as i32, at.end as i32)?;
            let font = range.GetFont()?;
            let size = font.GetSize()?;
            let ink = font.GetForeColor()?;
            let weight = font.GetWeight()?;
            if size <= 0.
                || ink < 0
                || weight == tomUndefined.0
                || font.GetHidden()? != 0
                || font.GetItalic()? != 0
                || font.GetStrikeThrough()? != 0
                || font.GetUnderline()? != 0
                || font.GetBackColor()? != tomAutoColor.0
            {
                return Err(E_FAIL.into());
            }
            let para = range.GetPara()?;
            let height = (para.GetLineSpacing()? * scale * 4. / 3.).round() as i32;
            let mut y = origin.y;
            let before = para.GetSpaceBefore()?;
            if before > 0. {
                let start = range.GetDuplicate()?;
                start.StartOf(tomParagraph.0, tomMove.0)?;
                if start.GetStart()? == at.start as i32 {
                    y += (before * scale * 4. / 3.).round() as i32;
                }
            }
            let family = font.GetName()?.to_string();
            let text = range.GetText()?.to_vec();
            if text.is_empty()
                || text.len() != at.len()
                || text.iter().any(|c| matches!(c, 9 | 124 | 0x2610 | 0x2611))
                || family.is_empty()
                || !(1..=512).contains(&height)
            {
                return Err(E_FAIL.into());
            }
            Ok(Line {
                text,
                wrapped: None,
                rect: RECT {
                    left: origin.x,
                    top: y,
                    right,
                    bottom: y + height,
                },
                family,
                height: (size * scale * 40. / 3.).round() as i32,
                weight,
                ink: (ink as u32).swap_bytes() >> 8,
            })
        }
    }
}
