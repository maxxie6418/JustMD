//! Recolour only native background pixels. Selection bounds, bidi runs,
//! IME and text measurement stay under RichEdit's control.
use super::*;
use crate::toolbar::icons::mix;

#[repr(C)]
struct HighContrast {
    size: u32,
    flags: u32,
    scheme: PWSTR,
}
fn system_colors() -> bool {
    let size = size_of::<HighContrast>() as u32;
    let mut info = HighContrast {
        size,
        flags: 0,
        scheme: PWSTR::null(),
    };
    unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            size,
            Some((&raw mut info).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS::default(),
        )
        .is_err()
            || info.flags & 1 != 0
    }
}
fn process(dc: HDC, rect: RECT, change: impl FnOnce(&mut [u32], i32, i32)) {
    let w = rect.right - rect.left;
    let h = rect.bottom - rect.top;
    if !(1..=8192).contains(&w) || !(1..=1024).contains(&h) {
        return;
    }
    unsafe {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut pixels = std::ptr::null_mut();
        let Ok(bmp) = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut pixels, None, 0)
        else {
            return;
        };
        let tmp = CreateCompatibleDC(Some(dc));
        if !tmp.is_invalid() {
            let old = SelectObject(tmp, bmp.into());
            if BitBlt(tmp, 0, 0, w, h, Some(dc), rect.left, rect.top, SRCCOPY).is_ok()
                && !pixels.is_null()
            {
                let _ = GdiFlush();
                change(
                    std::slice::from_raw_parts_mut(pixels.cast(), (w * h) as usize),
                    w,
                    h,
                );
                let _ = BitBlt(dc, rect.left, rect.top, w, h, Some(tmp), 0, 0, SRCCOPY);
            }
            SelectObject(tmp, old);
            let _ = DeleteDC(tmp);
        }
        let _ = DeleteObject(bmp.into());
    }
}
pub(super) fn trim(dc: HDC, rect: RECT, from: u32, to: u32) {
    process(dc, rect, |pixels, _, _| {
        for pixel in pixels {
            if *pixel & 0xffffff == from {
                *pixel = to;
            }
        }
    });
}
pub(super) fn alert(dc: HDC, r: RECT, p: Palette, tone: u32, first: bool, last: bool, radius: i32) {
    let bg = mix(p.background, tone, 18);
    let border = mix(p.background, tone, 77);
    process(dc, r, |pixels, w, h| {
        for (i, v) in pixels.iter_mut().enumerate() {
            let (x, y) = (i as i32 % w, i as i32 / w);
            let edge = x.min(w - 1 - x);
            let dy = if first && y < radius {
                y
            } else if last {
                h - 1 - y
            } else {
                radius
            };
            let d = (radius - edge).max(0).pow(2) + (radius - dy).max(0).pow(2);
            if d > radius.pow(2) {
                continue;
            }
            if d > (radius - 1).pow(2) {
                *v = border;
            } else if *v & 0xffffff == p.background {
                *v = bg;
            }
        }
    });
}

pub(super) fn selection(
    edit: HWND,
    dc: HDC,
    body: RECT,
    p: Palette,
    sel: Range<usize>,
    scale: f32,
) {
    if sel.is_empty() || system_colors() {
        return;
    }
    let first = send(edit, EM_GETFIRSTVISIBLELINE, 0, 0).max(0);
    let from = send(edit, EM_EXLINEFROMCHAR, 0, sel.start as isize).max(first);
    let to = send(edit, EM_EXLINEFROMCHAR, 0, sel.end as isize).min(from + 512);
    let color = mix(
        p.background,
        p.accent,
        if p.foreground > p.background { 79 } else { 59 },
    );
    let radius = (2. * scale).round().max(1.) as i32;
    let Ok(story) = instant::document(edit) else {
        return;
    };
    for i in from..=to {
        let at = send(edit, EM_LINEINDEX, i as usize, 0);
        if at < 0 {
            break;
        }
        let start = sel.start.max(at as usize);
        let a = position(edit, start);
        if a.y >= body.bottom {
            break;
        }
        let count = send(
            edit,
            windows::Win32::UI::Controls::EM_LINELENGTH,
            at as usize,
            0,
        );
        if count <= 0 {
            continue;
        }
        let end = sel.end.min(at as usize + count as usize);
        if end <= start {
            continue;
        }
        let b = position(edit, end);
        let left = a.x.max(body.left);
        let right = if a.y == b.y {
            b.x.min(body.right)
        } else {
            body.right
        };
        if right <= left {
            continue;
        }
        let Ok(para) = (unsafe {
            story
                .Range(start as i32, start as i32 + 1)
                .and_then(|r| r.GetPara())
        }) else {
            continue;
        };
        let step = |n: f32| (n * scale * 4. / 3.).round() as i32;
        let height = step(unsafe { para.GetLineSpacing() }.unwrap_or(0.));
        let after = step(unsafe { para.GetSpaceAfter() }.unwrap_or(0.));
        let following = send(edit, EM_LINEINDEX, (i + 1) as usize, 0);
        let extent = if following > 0 {
            position(edit, following as usize).y - a.y
        } else {
            height.max(step(18.)) + after
        };
        let text = if height > 0 { height } else { extent };
        let r = RECT {
            left,
            top: a.y.max(body.top),
            right,
            bottom: (a.y + extent).min(body.bottom),
        };
        process(dc, r, |pixels, w, h| {
            // Use a flat colour sampled inside the selection, so a changed
            // system palette doesn't require an assumed Windows blue.
            let y = (h.min(text) / 6).clamp(0, h - 1);
            let row = &pixels[(y * w) as usize..((y + 1) * w) as usize];
            let mut counts = [(0u32, 0u16); 8];
            for &v in row.iter().step_by((w as usize / 96).max(1)) {
                let rgb = v & 0xffffff;
                if let Some((_, n)) = counts.iter_mut().find(|(c, n)| *n > 0 && *c == rgb) {
                    *n += 1;
                } else if let Some(slot) = counts.iter_mut().find(|(_, n)| *n == 0) {
                    *slot = (rgb, 1);
                }
            }
            let (original, n) = counts.into_iter().max_by_key(|&(_, n)| n).unwrap();
            if n < 2 || original == p.foreground || original == p.background || original == p.chrome
            {
                return;
            }
            for (j, v) in pixels.iter_mut().enumerate() {
                if *v & 0xffffff != original {
                    continue;
                }
                let (x, y) = (j as i32 % w, j as i32 / w);
                let dx = (radius - x.min(w - x - 1) - 1).max(0);
                let dy = (radius - y.min(text - y - 1) - 1).max(0);
                *v = if y >= text
                    || dx * dx + dy * dy >= (radius - 1).max(1).pow(2) && dx > 0 && dy > 0
                {
                    p.background
                } else {
                    color
                };
            }
        });
    }
}
