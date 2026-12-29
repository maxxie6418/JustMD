//! RichEdit tab stops are screen-sized. Compose tables for the printable
//! width instead. Retain every column, including URLs and manual line breaks.
use super::*;
use justmd_native::Table;

type Lines<'a> = Vec<&'a [u16]>;

fn wrap(dc: HDC, raw: &[u16], available: i32) -> Option<Lines<'_>> {
    let mut lines = Vec::new();
    for mut part in raw.split(|u| matches!(*u, 11 | 13 | 0x2028)) {
        if part.is_empty() {
            lines.push(part);
        }
        while !part.is_empty() {
            let mut fits = 0;
            let mut size = SIZE::default();
            let mut count = part.len().min(4096);
            if (0xd800..=0xdbff).contains(&part[count - 1]) {
                count -= 1;
            }
            unsafe {
                GetTextExtentExPointW(
                    dc,
                    PCWSTR(part.as_ptr()),
                    count as i32,
                    available,
                    Some(&mut fits),
                    None,
                    &mut size,
                )
                .ok()
                .ok()?;
            }
            let mut n = usize::try_from(fits).ok()?.min(count);
            if n > 0 && (0xd800..=0xdbff).contains(&part[n - 1]) {
                n -= 1;
            }
            if n == 0 {
                return None;
            }
            if n < part.len()
                && let Some(i) = part[..n].iter().rposition(|c| *c == 32)
                && i > n / 2
            {
                n = i + 1;
            }
            lines.push(&part[..n]);
            part = &part[n..];
        }
    }
    Some(lines)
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
    table: &Table,
    figures: &[justmd_native::Figure],
    text: &[u16],
    paper: RECT,
    top: i32,
    dpi: i32,
) -> Option<i32> {
    let unit = |twips: i32| twips * dpi / 1440;
    let padding = unit(85);
    let line = unit(295);
    let mut y = unit(top);
    let base = unit(paper.top);
    let bottom = unit(paper.bottom);
    let width = unit(paper.right) - unit(paper.left);
    let make = |weight| unsafe {
        Font(CreateFontW(
            -unit(195),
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
            ANTIALIASED_QUALITY,
            0,
            w!("Microsoft YaHei"),
        ))
    };
    let head = make(600);
    let body = make(400);
    if body.0.is_invalid() || head.0.is_invalid() || line <= 0 {
        return None;
    }
    // Very wide tables continue as another set of columns under the same
    // header row. Never squeeze a cell below the width of a CJK glyph.
    for start in (0..table.columns).step_by(8) {
        let end = (start + 8).min(table.columns);
        let weights: Vec<i32> = table.widths[start..end]
            .iter()
            .map(|&w| {
                if w == 0 {
                    128
                } else {
                    i32::from(w).clamp(90, 320)
                }
            })
            .collect();
        let total = weights.iter().sum::<i32>();
        let mut x = unit(paper.left);
        let bounds: Vec<_> = weights
            .iter()
            .map(|w| {
                let left = x;
                x += width * w / total;
                left..x
            })
            .collect();
        let compose = |row: &[std::ops::Range<usize>]| -> Option<Vec<Lines<'_>>> {
            row[start..end]
                .iter()
                .zip(&bounds)
                .map(|(cell, area)| {
                    let data = text.get(cell.clone())?;
                    let count = data
                        .len()
                        .saturating_sub(usize::from(matches!(data.last(), Some(9 | 13))));
                    wrap(dc, &data[..count], area.end - area.start - 2 * padding)
                })
                .collect()
        };
        let mut header = None;
        for (i, row) in table.cells.chunks_exact(table.columns).enumerate() {
            let old =
                unsafe { SelectObject(dc, if i == 0 { head.0.into() } else { body.0.into() }) };
            if old.is_invalid() {
                return None;
            }
            let row = compose(row);
            unsafe {
                SelectObject(dc, old);
            }
            let row = row?;
            let height =
                |data: &Vec<Lines<'_>>| data.iter().map(Vec::len).max().unwrap_or(1) as i32;
            let rows = height(&row);
            let paint = |cells: &Vec<Lines<'_>>,
                         is_head: bool,
                         y: i32,
                         first: i32,
                         n: i32|
             -> Option<i32> {
                let end_y = y + 2 * padding + n * line;
                unsafe {
                    let saved = SaveDC(dc);
                    if saved == 0 {
                        return None;
                    }
                    let font = if is_head { head.0 } else { body.0 };
                    SelectObject(dc, font.into());
                    SetBkMode(dc, TRANSPARENT);
                    SetTextColor(dc, text::bgr(0x202833));
                    let background =
                        CreateSolidBrush(text::bgr(if is_head { 0xeff3f6 } else { 0xffffff }));
                    let border = CreateSolidBrush(text::bgr(0xc5ced6));
                    let mut ok = true;
                    for (col, (area, cell)) in bounds.iter().zip(cells).enumerate() {
                        let rect = RECT {
                            left: area.start,
                            top: y,
                            right: area.end,
                            bottom: end_y,
                        };
                        FillRect(dc, &rect, background);
                        let edge = unit(11).max(1);
                        for band in [
                            RECT {
                                bottom: y + edge,
                                ..rect
                            },
                            RECT {
                                top: end_y - edge,
                                ..rect
                            },
                            RECT {
                                right: area.start + edge,
                                ..rect
                            },
                            RECT {
                                left: area.end - edge,
                                ..rect
                            },
                        ] {
                            FillRect(dc, &band, border);
                        }
                        let source = &table.cells[if is_head {
                            start + col
                        } else {
                            i * table.columns + start + col
                        }];
                        let k = figures.partition_point(|f| f.range.start < source.start);
                        if first == 0
                            && let Some(f) = figures.get(k)
                            && f.range.start == source.start
                            && f.range.end + 1 == source.end
                        {
                            let s = &f.scene;
                            let scale = ((area.end - area.start - 2 * padding) as f32 / s.width)
                                .min(line as f32 / s.height)
                                .min(dpi as f32 / 100.);
                            let w = (s.width * scale).ceil() as i32;
                            let left = match table.alignments[start + col] {
                                1 => (area.start + area.end - w) / 2,
                                2 => area.end - padding - w,
                                _ => area.start + padding,
                            };
                            let clip = RECT {
                                left,
                                top: y + padding,
                                right: left + w,
                                bottom: y + padding + line,
                            };
                            viewer::render_print(
                                dc,
                                clip,
                                s,
                                Theme::Light.palette(false),
                                (left as f32, clip.top as f32),
                                scale,
                            );
                            continue;
                        }
                        for (j, line_text) in cell
                            .iter()
                            .skip(first as usize)
                            .take(n as usize)
                            .enumerate()
                        {
                            if line_text.is_empty() {
                                continue;
                            }
                            let mut size = SIZE::default();
                            ok &= GetTextExtentPoint32W(dc, line_text, &mut size).as_bool();
                            let x = match table.alignments[start + col] {
                                1 => (area.start + area.end - size.cx) / 2,
                                2 => area.end - padding - size.cx,
                                _ => area.start + padding,
                            };
                            ok &=
                                TextOutW(dc, x, y + padding + line * j as i32, line_text).as_bool();
                        }
                    }
                    let _ = DeleteObject(background.into());
                    let _ = DeleteObject(border.into());
                    let _ = RestoreDC(dc, saved);
                    ok.then_some(end_y)
                }
            };
            let mut first = 0;
            while first < rows {
                let room = (bottom - y - 2 * padding) / line;
                let keep = if i == 0 && table.cells.len() > table.columns {
                    2
                } else {
                    0
                };
                let fresh =
                    (bottom - base - 4 * padding) / line - header.as_ref().map_or(0, height);
                if room < 1
                    || (rows - first + keep > room
                        && y > base
                        && first == 0
                        && rows + keep <= fresh)
                {
                    if unsafe { EndPage(dc) <= 0 || StartPage(dc) <= 0 } {
                        return None;
                    }
                    y = base;
                    if let Some(data) = &header {
                        y = paint(data, true, y, 0, height(data))?;
                    }
                    if y + line + 2 * padding > bottom {
                        return None;
                    }
                }
                let n = (rows - first).min((bottom - y - 2 * padding) / line);
                y = paint(&row, i == 0, y, first, n)?;
                first += n;
            }
            if i == 0 && rows * line < (bottom - base) / 3 {
                header = Some(row);
            }
        }
        y += padding;
    }
    Some(y * 1440 / dpi + 60)
}
