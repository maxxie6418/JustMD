//! Alpha masks generated from the desktop application's own SVGs. Decode
//! lazily once per process. No browser or system symbol font at runtime.
use justmd_native::appearance::Palette;
use std::{io::Cursor, sync::OnceLock};
use windows::Win32::{
    Foundation::{HWND, LPARAM, RECT},
    Graphics::Gdi::*,
    UI::{Controls::EM_GETRECT, HiDpi::GetDpiForWindow, WindowsAndMessaging::*},
};

const TILE: usize = 64;
const NAMES: &str = include_str!("../../assets/icons.txt");

pub(crate) fn card(p: Palette) -> u32 {
    // --card in docs/prototype-themes.css.
    match p.background {
        0xf7f2e7 => 0xfbf8f1,
        0xf2f7f3 => 0xf8fbf9,
        0xf7f5f1 => 0xfcfbf8,
        0x1d1f21 => 0x25282b,
        0x1d232d => 0x262e3b,
        0x1f1b17 => 0x2a2420,
        _ => 0xffffff,
    }
}

pub(crate) fn surface(p: Palette, toolbar: bool) -> u32 {
    match crate::host::navigation::ui_style() {
        3 => p.chrome,
        5 if toolbar => p.chrome,
        0 if !toolbar => p.background,
        _ => card(p),
    }
}

// In paper mode a capsule can straddle the page and the desk. Use the
// live formatting rect instead of assuming a centered, fixed-width page.
fn paper_span(child: HWND) -> Option<std::ops::Range<i32>> {
    if !crate::text::paper() && !matches!(crate::host::navigation::ui_style(), 1 | 7) {
        return None;
    }
    unsafe {
        let edit = crate::text::reader(GetParent(child).ok()?).ok()?;
        let mut target = RECT::default();
        let mut page = RECT::default();
        let mut column = RECT::default();
        GetWindowRect(child, &mut target).ok()?;
        GetWindowRect(edit, &mut page).ok()?;
        SendMessageW(
            edit,
            EM_GETRECT,
            None,
            Some(LPARAM((&raw mut column) as isize)),
        );
        let dpi = GetDpiForWindow(edit).max(96) as i32;
        let inset = if (page.right - page.left) * 96 < 640 * dpi {
            28
        } else {
            48
        };
        let padding = (inset * dpi + 48) / 96;
        let x = page.left - target.left;
        Some(x + column.left - padding..x + column.right + padding)
    }
}

pub(crate) fn capsule(
    child: HWND,
    dc: HDC,
    mut area: RECT,
    pad: i32,
    p: Palette,
    toolbar: bool,
    active: bool,
) {
    let paper = paper_span(child);
    let background = |x: i32| {
        if paper.as_ref().is_none_or(|sheet| sheet.contains(&x)) {
            p.background
        } else {
            p.desk
        }
    };
    let style = crate::host::navigation::ui_style();
    let fill = surface(p, toolbar);
    let unit = if toolbar { 6 } else { 4 };
    let radius = match style {
        1 => 5,
        2 | 6 => 4,
        3 => 2,
        5 => 6,
        _ => 999,
    } * pad
        / unit;
    let edge = match style {
        1 => mix(
            p.separator,
            p.foreground,
            if p.background < p.foreground { 41 } else { 26 },
        ),
        2 => mix(p.separator, p.foreground, 36),
        4 => fill,
        6 if toolbar => p.foreground,
        _ => p.separator,
    };
    let edge = if active {
        mix(edge, p.accent, 65)
    } else {
        edge
    };
    let shadow = if matches!(style, 3 | 6) {
        unsafe {
            SetDCBrushColor(dc, crate::text::bgr(background(area.left)));
            FillRect(dc, &area, HBRUSH(GetStockObject(DC_BRUSH).0));
        }
        area.left += pad;
        area.top += pad;
        area.right -= pad;
        area.bottom -= pad;
        0
    } else {
        pad
    };
    draw_panel(dc, area, radius, shadow, background, fill, edge);
}

pub(crate) fn rect(x: i32, y: i32, w: i32, h: i32) -> RECT {
    RECT {
        left: x,
        top: y,
        right: x + w,
        bottom: y + h,
    }
}

// All lengths are physical pixels. The optional padding is reserved for
// a soft outside shadow and is excluded from the visible capsule metrics.
pub(crate) fn panel(dc: HDC, area: RECT, radius: i32, pad: i32, bg: u32, fill: u32, edge: u32) {
    draw_panel(dc, area, radius, pad, |_| bg, fill, edge);
}

fn draw_panel(
    dc: HDC,
    area: RECT,
    radius: i32,
    pad: i32,
    background: impl Fn(i32) -> u32,
    fill: u32,
    edge: u32,
) {
    let (w, h) = (area.right - area.left, area.bottom - area.top);
    if w <= 0 || h <= 0 {
        return;
    }
    let r = radius.min(w / 2 - pad).min(h / 2 - pad).max(0);
    let mut out = vec![fill; w as usize * h as usize];
    for y in 0..h {
        let dy = pad + r - y.min(h - 1 - y);
        for x in 0..w {
            let dx = pad + r - x.min(w - 1 - x);
            if dy < r - 1 && dx < r - 1 && (dx <= 0 || dy <= 0) {
                continue;
            }
            let distance = if dx <= 0 || dy <= 0 {
                dx.max(dy) as f32 - 0.5
            } else {
                ((dx as f32 - 0.5).powi(2) + (dy as f32 - 0.5).powi(2)).sqrt()
            } - r as f32;
            let bg = background(area.left + x);
            let outer = if pad > 0 && distance > -0.5 {
                let strength = (1.0 - distance.max(0.0) / pad as f32).max(0.0).powi(2);
                mix(
                    bg,
                    0x141517,
                    (strength * if y > h / 2 { 25. } else { 14. }) as u32,
                )
            } else {
                bg
            };
            let aa = |v: f32| (255.0 * v.clamp(0.0, 1.0)).round() as u32;
            let border = mix(outer, edge, aa(0.5 - distance));
            out[(y * w + x) as usize] = mix(border, fill, aa(-0.5 - distance));
        }
    }
    blit(dc, area, &out);
}

fn masks() -> &'static [u8] {
    static MASKS: OnceLock<Vec<u8>> = OnceLock::new();
    MASKS.get_or_init(|| {
        let bytes = include_bytes!("../../assets/icons.png");
        let mut reader = png::Decoder::new(Cursor::new(bytes))
            .read_info()
            .expect("icon atlas");
        let mut data = vec![0; reader.output_buffer_size().expect("icon dimensions")];
        let info = reader.next_frame(&mut data).expect("icon pixels");
        assert_eq!(info.color_type, png::ColorType::Rgba);
        assert_eq!(info.width as usize, TILE);
        assert_eq!(info.height as usize, NAMES.lines().count() * TILE);
        data.as_chunks::<4>().0.iter().map(|px| px[3]).collect()
    })
}

#[test]
fn overlay_icons_have_ink_and_transparent_padding() {
    for (name, tile) in NAMES.lines().zip(masks().as_chunks::<{ TILE * TILE }>().0) {
        assert!(tile.contains(&0), "{name} is opaque");
        assert!(tile.iter().any(|&alpha| alpha > 128), "{name} is blank");
    }
}

pub(crate) fn mix(bg: u32, fg: u32, a: u32) -> u32 {
    let c = |b: u32| (((bg >> b & 255) * (255 - a) + (fg >> b & 255) * a + 127) / 255) << b;
    c(16) | c(8) | c(0)
}

pub(crate) fn blit(dc: HDC, rect: RECT, pixels: &[u32]) {
    let (w, h) = (rect.right - rect.left, rect.bottom - rect.top);
    if w <= 0 || h <= 0 || pixels.len() != w as usize * h as usize {
        return;
    }
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    unsafe {
        StretchDIBits(
            dc,
            rect.left,
            rect.top,
            w,
            h,
            0,
            0,
            w,
            h,
            Some(pixels.as_ptr().cast()),
            &info,
            DIB_RGB_COLORS,
            SRCCOPY,
        );
    }
}

pub(crate) fn icon(dc: HDC, name: &str, rect: RECT, bg: u32, fg: u32) -> bool {
    let Some(index) = NAMES.lines().position(|v| v == name) else {
        return false;
    };
    let size = (rect.right - rect.left).min(rect.bottom - rect.top);
    if !(1..=128).contains(&size) {
        return false;
    }
    let x = (rect.left + rect.right - size) / 2;
    let y = (rect.top + rect.bottom - size) / 2;
    let raw = &masks()[index * TILE * TILE..];
    let n = size as usize;
    let mut out = vec![0u32; n * n];
    // Area sample in fixed-point coordinates so non-integer display scales
    // give the same coverage as integral DPI factors.
    for j in 0..n {
        for i in 0..n {
            let (u, v) = (i * TILE, j * TILE);
            let mut a = 0;
            for r in v / n..(v + TILE).div_ceil(n) {
                let h = ((r + 1) * n).min(v + TILE) - (r * n).max(v);
                for c in u / n..(u + TILE).div_ceil(n) {
                    let w = ((c + 1) * n).min(u + TILE) - (c * n).max(u);
                    a += raw[r * TILE + c] as usize * w * h;
                }
            }
            out[j * n + i] = mix(bg, fg, (a / (TILE * TILE)) as u32);
        }
    }
    blit(
        dc,
        RECT {
            left: x,
            top: y,
            right: x + size,
            bottom: y + size,
        },
        &out,
    );
    true
}

pub(crate) fn logo(dc: HDC, area: RECT, bg: u32) {
    static LOGO: OnceLock<Vec<u8>> = OnceLock::new();
    let raw = LOGO.get_or_init(|| {
        let bytes = include_bytes!("../../../src-tauri/icons/icon.png");
        let mut decoder = png::Decoder::new(Cursor::new(bytes));
        decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
        let mut reader = decoder.read_info().expect("desktop icon");
        let mut bytes = vec![0; reader.output_buffer_size().expect("logo dimensions")];
        let info = reader.next_frame(&mut bytes).expect("logo pixels");
        assert_eq!(info.color_type, png::ColorType::Rgba);
        assert_eq!((info.width, info.height), (128, 128));
        bytes
    });
    let n = (area.right - area.left).min(area.bottom - area.top);
    if !(1..=256).contains(&n) {
        return;
    }
    let (x, y) = (
        (area.left + area.right - n) / 2,
        (area.top + area.bottom - n) / 2,
    );
    let n = n as usize;
    let mut out = vec![0u32; n * n];
    for j in 0..n {
        for i in 0..n {
            let (u, v) = (i * 128, j * 128);
            let mut rgb = [0usize; 3];
            for r in v / n..(v + 128).div_ceil(n) {
                let h = ((r + 1) * n).min(v + 128) - (r * n).max(v);
                for c in u / n..(u + 128).div_ceil(n) {
                    let w = ((c + 1) * n).min(u + 128) - (c * n).max(u);
                    let pixel = &raw[(r * 128 + c) * 4..];
                    let a = pixel[3] as usize;
                    for channel in 0..3 {
                        let base = (bg >> (16 - 8 * channel) & 255) as usize;
                        rgb[channel] += (pixel[channel] as usize * a + base * (255 - a)) * w * h;
                    }
                }
            }
            out[j * n + i] = rgb
                .into_iter()
                .fold(0, |v, n| (v << 8) | (n / (128 * 128 * 255)) as u32);
        }
    }
    blit(dc, rect(x, y, n as i32, n as i32), &out);
}
