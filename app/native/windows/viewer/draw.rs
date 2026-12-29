//! Paint the same device-independent scene as AppKit. A compatible bitmap
//! keeps individual paths and labels from flashing during drag and zoom.
use crate::text::bgr;
use justmd_native::{Face, Ink, Primitive, Scene, Shape, appearance::Palette};
use windows::{
    Win32::{Foundation::*, Graphics::Gdi::*},
    core::w,
};

fn color(p: Palette, ink: Ink) -> COLORREF {
    bgr(match ink {
        Ink::Text => p.foreground,
        Ink::Muted => p.secondary,
        Ink::Accent => p.accent,
        Ink::Border => p.separator,
        Ink::Paper | Ink::Clear => p.background,
        Ink::Panel => p.chrome,
        Ink::Tint => {
            let blend =
                |s: u32| (((p.accent >> s) & 255u32) + 7 * ((p.background >> s) & 255u32)) / 8;
            (blend(16) << 16) | (blend(8) << 8) | blend(0)
        }
    })
}

// Never delete a GDI object while selected in a device context.
fn use_object(dc: HDC, object: HGDIOBJ, draw: impl FnOnce()) {
    if object.is_invalid() {
        return;
    }
    unsafe {
        let saved = SelectObject(dc, object);
        if !saved.is_invalid() {
            draw();
            SelectObject(dc, saved);
        }
        let _ = DeleteObject(object);
    }
}

fn label(dc: HDC, text: &str, mut rect: RECT, face: Face, size: f32) {
    let font = match face {
        Face::Italic | Face::Math => w!("Cambria Math"),
        _ => w!("Segoe UI"),
    };
    let width = rect.right - rect.left;
    if width <= 0 || text.is_empty() {
        return;
    }
    let mut units: Vec<u16> = text.encode_utf16().collect();
    let mut pixels = size.round().clamp(1., 1024.) as i32;
    for pass in 0..2 {
        let mut smaller = None;
        unsafe {
            let handle = CreateFontW(
                -pixels,
                0,
                0,
                0,
                if face == Face::Bold { 600 } else { 400 },
                (face == Face::Italic).into(),
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                CLEARTYPE_QUALITY,
                0,
                font,
            );
            use_object(dc, handle.into(), || {
                let mut extent = SIZE::default();
                if pass == 0
                    && GetTextExtentPoint32W(dc, &units, &mut extent).as_bool()
                    && extent.cx > width + 1
                {
                    smaller = Some((pixels * width / extent.cx).max(1));
                } else {
                    DrawTextW(
                        dc,
                        &mut units,
                        &mut rect,
                        DT_SINGLELINE | DT_NOPREFIX | DT_CENTER | DT_VCENTER | DT_NOCLIP,
                    );
                }
            });
        }
        let Some(next) = smaller else {
            break;
        };
        pixels = next;
    }
}

pub(super) fn paint(
    dc: HDC,
    rect: RECT,
    scene: &Scene,
    palette: Palette,
    origin: (f32, f32),
    scale: f32,
) {
    unsafe {
        // Cap scratch memory on large or virtual displays.
        if i64::from(rect.right) * i64::from(rect.bottom) <= 16_777_216 {
            let buffer = CreateCompatibleDC(Some(dc));
            if !buffer.is_invalid() {
                let bitmap = CreateCompatibleBitmap(dc, rect.right, rect.bottom);
                let mut blitted = false;
                use_object(buffer, bitmap.into(), || {
                    render(buffer, rect, scene, palette, origin, scale);
                    blitted = BitBlt(
                        dc,
                        0,
                        0,
                        rect.right,
                        rect.bottom,
                        Some(buffer),
                        0,
                        0,
                        SRCCOPY,
                    )
                    .is_ok();
                });
                let _ = DeleteDC(buffer);
                if blitted {
                    return;
                }
            }
        }
        render(dc, rect, scene, palette, origin, scale);
    }
}

pub(crate) fn render(
    dc: HDC,
    rect: RECT,
    scene: &Scene,
    palette: Palette,
    origin: (f32, f32),
    scale: f32,
) {
    let x = |a: f32| (origin.0 + a * scale).round() as i32;
    let y = |b: f32| (origin.1 + b * scale).round() as i32;
    let pen_width = |stroke: f32| (stroke * scale).round().max(1.) as i32;
    let rgb = |ink| color(palette, ink);
    unsafe {
        let saved = SaveDC(dc);
        let brush = GetStockObject(DC_BRUSH);
        SetDCBrushColor(dc, rgb(Ink::Paper));
        FillRect(dc, &rect, HBRUSH(brush.0));
        SetBkMode(dc, TRANSPARENT);
        for part in &scene.items {
            match *part {
                Primitive::Line {
                    x1,
                    y1,
                    x2,
                    y2,
                    stroke,
                    ink,
                    dashed,
                } => {
                    if ink == Ink::Clear || stroke <= 0. {
                        continue;
                    }
                    let width = pen_width(stroke);
                    let pen = if dashed {
                        let style = LOGBRUSH {
                            lbStyle: BS_SOLID,
                            lbColor: rgb(ink),
                            ..Default::default()
                        };
                        ExtCreatePen(
                            PS_GEOMETRIC | PS_DASH | PS_ENDCAP_FLAT,
                            width as u32,
                            &style,
                            None,
                        )
                    } else {
                        CreatePen(PS_SOLID, width, rgb(ink))
                    };
                    use_object(dc, pen.into(), || {
                        let _ = MoveToEx(dc, x(x1), y(y1), None);
                        let _ = LineTo(dc, x(x2), y(y2));
                    });
                }
                Primitive::Shape {
                    shape,
                    x: a,
                    y: b,
                    w,
                    h,
                    stroke,
                    outline,
                    fill,
                } => {
                    let (l, t, r, d) = (x(a), y(b), x(a + w), y(b + h));
                    SetDCBrushColor(dc, rgb(fill));
                    SelectObject(
                        dc,
                        if fill == Ink::Clear {
                            GetStockObject(NULL_BRUSH)
                        } else {
                            brush
                        },
                    );
                    let draw = || {
                        let _ = match shape {
                            Shape::Rect => Rectangle(dc, l, t, r, d),
                            Shape::Ellipse => Ellipse(dc, l, t, r, d),
                            Shape::Round | Shape::Capsule => {
                                let size = if shape == Shape::Capsule {
                                    d - t
                                } else {
                                    pen_width(14.)
                                };
                                RoundRect(dc, l, t, r, d, size, size)
                            }
                            Shape::Diamond => Polygon(
                                dc,
                                &[
                                    POINT {
                                        x: (l + r) / 2,
                                        y: t,
                                    },
                                    POINT {
                                        x: r,
                                        y: (t + d) / 2,
                                    },
                                    POINT {
                                        x: (l + r) / 2,
                                        y: d,
                                    },
                                    POINT {
                                        x: l,
                                        y: (t + d) / 2,
                                    },
                                ],
                            ),
                        };
                    };
                    if stroke > 0. && outline != Ink::Clear {
                        use_object(
                            dc,
                            CreatePen(PS_SOLID, pen_width(stroke), rgb(outline)).into(),
                            draw,
                        );
                    } else {
                        SelectObject(dc, GetStockObject(NULL_PEN));
                        draw();
                    }
                }
                Primitive::Text {
                    ref text,
                    x: a,
                    y: b,
                    w,
                    h,
                    size,
                    face,
                    ink,
                } => {
                    if ink == Ink::Clear {
                        continue;
                    }
                    SetTextColor(dc, rgb(ink));
                    let bounds = RECT {
                        left: x(a),
                        top: y(b),
                        right: x(a + w),
                        bottom: y(b + h),
                    };
                    label(dc, text, bounds, face, size * scale);
                }
            }
        }
        let _ = RestoreDC(dc, saved);
    }
}
