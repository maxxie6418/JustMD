//! Use native baseline metrics for paragraphs that mix literal text and
//! typeset math. Non-math paragraphs still go through RichEdit.
use super::*;
use justmd_native::{Figure, FigureKind, Scene};
use std::ops::Range;

pub(super) struct Paragraph<'a> {
    pub range: Range<usize>,
    math: Vec<&'a Figure>,
}

pub(super) fn paragraphs<'a>(doc: &'a ReadingDocument, text: &[u16]) -> Vec<Paragraph<'a>> {
    let mut out = Vec::<Paragraph<'a>>::new();
    for f in &doc.elements.figures {
        if f.kind != FigureKind::Inline || f.range.end > text.len() {
            continue;
        }
        if let Some(p) = out.last_mut()
            && p.range.end > f.range.start
        {
            if f.range.end <= p.range.end {
                p.math.push(f);
            }
            continue;
        }
        let tables = &doc.elements.tables;
        let index = tables.partition_point(|t| t.range.end <= f.range.start);
        if tables
            .get(index)
            .is_some_and(|t| t.range.contains(&f.range.start))
        {
            continue;
        }
        let start = text[..f.range.start]
            .iter()
            .rposition(|&n| n == 13)
            .map_or(0, |n| n + 1);
        let end = text[f.range.end..]
            .iter()
            .position(|&n| n == 13)
            .map_or(text.len(), |n| f.range.end + n + 1);
        if end - start > 16384 || text[start..end].contains(&9) {
            continue;
        }
        out.push(Paragraph {
            range: start..end,
            math: vec![f],
        });
    }
    out
}

enum Run<'a> {
    Text(i32, &'a [u16]),
    Math(i32, &'a Scene, f32),
}
struct Font(HFONT);
impl Drop for Font {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteObject(self.0.into());
        }
    }
}

pub(super) fn draw(
    dc: HDC,
    p: &Paragraph<'_>,
    text: &[u16],
    paper: RECT,
    top: i32,
    dpi: i32,
) -> Option<i32> {
    let units = |n: i32| n * dpi / 1440;
    let left = units(paper.left);
    let width = units(paper.right) - left;
    let mut y = units(top);
    let mut pos = p.range.start;
    let font = Font(unsafe {
        CreateFontW(
            -units(240),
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
            ANTIALIASED_QUALITY,
            0,
            w!("Microsoft YaHei"),
        )
    });
    if font.0.is_invalid() {
        return None;
    }
    let mut formulas = p.math.iter().peekable();
    let mut end = p.range.end;
    if text[end - 1] == 13 {
        end -= 1;
    }
    while pos < end {
        let mut line = Vec::new();
        let mut x = 0;
        let mut metrics = TEXTMETRICW::default();
        let old = unsafe { SelectObject(dc, font.0.into()) };
        if old.is_invalid() {
            return None;
        }
        let mut ok = unsafe { GetTextMetricsW(dc, &mut metrics).as_bool() };
        let mut up = metrics.tmAscent;
        let mut down = metrics.tmDescent;
        while pos < end && x < width {
            if let Some(f) = formulas.peek()
                && f.range.start == pos
            {
                let s = &f.scene;
                let scale = (dpi as f32 / 96.)
                    .min(width as f32 / s.width)
                    .min(units(1800) as f32 / s.height);
                let w = (s.width * scale).ceil() as i32;
                if x > 0 && x + w > width {
                    break;
                }
                line.push(Run::Math(left + x, s, scale));
                up = up.max((s.baseline * scale).ceil() as i32);
                down = down.max(((s.height - s.baseline) * scale).ceil() as i32);
                x += w;
                pos = f.range.end;
                formulas.next();
            } else {
                let until = formulas.peek().map_or(end, |f| f.range.start);
                if until <= pos {
                    ok = false;
                    break;
                }
                let mut fits = 0;
                let mut size = SIZE::default();
                let data = &text[pos..until];
                ok &= unsafe {
                    GetTextExtentExPointW(
                        dc,
                        PCWSTR(data.as_ptr()),
                        data.len() as i32,
                        width - x,
                        Some(&mut fits),
                        None,
                        &mut size,
                    )
                    .as_bool()
                };
                if !ok || fits <= 0 {
                    break;
                }
                let mut n = (fits as usize).min(data.len());
                if (0xd800..=0xdbff).contains(&data[n - 1]) {
                    n -= 1;
                }
                if n == 0 {
                    break;
                }
                ok &= unsafe { GetTextExtentPoint32W(dc, &data[..n], &mut size).as_bool() };
                line.push(Run::Text(left + x, &data[..n]));
                x += size.cx;
                pos += n;
                if pos < until {
                    break;
                }
            }
        }
        unsafe {
            SelectObject(dc, old);
        }
        if !ok || line.is_empty() {
            return None;
        }
        let height = up + down + units(75);
        if y + height > units(paper.bottom) {
            if unsafe { EndPage(dc) <= 0 || StartPage(dc) <= 0 } {
                return None;
            }
            y = units(paper.top);
        }
        let baseline = y + up + units(25);
        unsafe {
            let saved = SaveDC(dc);
            if saved == 0 {
                return None;
            }
            SetBkMode(dc, TRANSPARENT);
            SetTextColor(dc, text::bgr(0x242528));
            SelectObject(dc, font.0.into());
            for run in line {
                match run {
                    Run::Text(x, data) => {
                        ok &= TextOutW(dc, x, baseline - metrics.tmAscent, data).as_bool()
                    }
                    Run::Math(x, s, scale) => {
                        let origin = (x as f32, baseline as f32 - scale * s.baseline);
                        let clip = RECT {
                            left: x,
                            top: origin.1 as i32,
                            right: x + (s.width * scale).ceil() as i32,
                            bottom: (origin.1 + s.height * scale).ceil() as i32,
                        };
                        viewer::render_print(
                            dc,
                            clip,
                            s,
                            Theme::Light.palette(false),
                            origin,
                            scale,
                        );
                    }
                }
            }
            let _ = RestoreDC(dc, saved);
        }
        if !ok {
            return None;
        }
        y += height;
    }
    Some(y * 1440 / dpi + 125)
}
