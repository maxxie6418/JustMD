//! The sidebar, heading ruler and popover use the same logical coordinates
//! as their Win32 hit targets. Listbox item data carries only depth and kind.
//! The model retains ownership of document paths and heading offsets.
use super::*;
use crate::toolbar::icons::{icon, mix, panel, rect};
use chrome::draw::{label, panel as fill};

// The value column is 154 logical px at 12 px Microsoft YaHei UI. Bound
// each line independently so the longest pause notices also fit at high DPI.
pub(super) fn status_rows(text: &str) -> Vec<(&'static str, &str)> {
    let mut rows = Vec::new();
    for (title, line) in ["同步状态", "源格式", "当前模式"]
        .into_iter()
        .zip(text.lines())
    {
        let mut value = line;
        let mut key = title;
        while let Some((at, _)) = value
            .char_indices()
            .nth(if value.is_ascii() { 20 } else { 12 })
        {
            let end = value[..at].rfind('，').map_or(at, |i| i + '，'.len_utf8());
            rows.push((key, &value[..end]));
            value = &value[end..];
            key = "";
        }
        rows.push((key, value));
    }
    rows
}

#[test]
fn long_sync_details_wrap_without_losing_the_source_format_or_mode() {
    let input = "源文件变化，自动保存已暂停\nUTF-8 BOM · CRLF\n即时编辑";
    let rows = status_rows(input);
    assert!(
        rows.len() > 3
            && rows
                .iter()
                .all(|(_, value)| value.is_ascii() || value.chars().count() <= 12)
    );
    assert_eq!(rows[1].0, "");
    assert_eq!(
        rows.iter().map(|row| row.1).collect::<String>(),
        input.replace('\n', "")
    );
}

fn title(item: &DRAWITEMSTRUCT, list: bool) -> String {
    unsafe {
        if list {
            let i = Some(WPARAM(item.itemID as usize));
            let n = SendMessageW(item.hwndItem, LB_GETTEXTLEN, i, None).0;
            if !(0..=65536).contains(&n) {
                return String::new();
            }
            let mut text = vec![0; n as usize + 1];
            SendMessageW(
                item.hwndItem,
                LB_GETTEXT,
                i,
                Some(LPARAM(text.as_mut_ptr() as isize)),
            );
            String::from_utf16_lossy(&text[..n as usize])
        } else {
            let mut text = [0; 256];
            let n = GetWindowTextW(item.hwndItem, &mut text) as usize;
            String::from_utf16_lossy(&text[..n])
        }
    }
}

pub(super) fn paint(item: &DRAWITEMSTRUCT, p: Palette) {
    let id = item.CtlID as u16;
    if matches!(id, BAR | FOCUS_CAPSULE) {
        chrome::paint(item);
        return;
    }
    let dc = item.hDC;
    let save = unsafe { SaveDC(dc) };
    if save == 0 {
        return;
    }
    unsafe {
        let font = SendMessageW(item.hwndItem, WM_GETFONT, None, None);
        if font.0 != 0 {
            SelectObject(dc, HGDIOBJ(font.0 as _));
        }
    }
    draw(item, p);
    unsafe {
        let _ = RestoreDC(dc, save);
    }
}

fn draw(item: &DRAWITEMSTRUCT, p: Palette) {
    let id = item.CtlID as u16;
    let dc = item.hDC;
    let dpi = unsafe { GetDpiForWindow(item.hwndItem) }.max(96) as i32;
    let px = |n: i32| (n * dpi + 48) / 96;
    let mut r = item.rcItem;
    let cy = (r.top + r.bottom) / 2;
    let list = matches!(id, HEADINGS | FILES | STYLE);
    let active = item.itemState.0 & (ODS_SELECTED.0 | ODS_FOCUS.0) != 0
        || !list && unsafe { GetWindowLongPtrW(item.hwndItem, GWLP_USERDATA) } != 0;
    let bg = match id {
        SCALE if crate::text::paper() || matches!(ui_style(), 1 | 2 | 7) => p.desk,
        SCALE | PIN | HINT | HEADINGS | STYLE => p.background,
        _ => p.chrome,
    };
    fill(dc, r, bg, 0, 0);
    if list && item.itemID == u32::MAX {
        return;
    }
    let index = item.itemID as usize;
    let text = title(item, list);
    let fg = if active { p.accent } else { p.foreground };
    let tick = |level: u8, y: i32, near: usize| {
        let (length, alpha) = match near {
            0 => (22, 255),
            1 => (16, 143),
            2 => (13, 97),
            _ => (
                match level {
                    1 => 12,
                    2 => 8,
                    _ => 5,
                },
                71,
            ),
        };
        let color = if near == 0 {
            p.accent
        } else {
            mix(bg, p.secondary, alpha)
        };
        let height = if near == 0 { 3 } else { 2 };
        fill(
            dc,
            rect(r.right - px(4 + length), y - px(1), px(length), px(height)),
            color,
            0,
            0,
        );
    };
    match id {
        SCALE => MARKS.with_borrow(|levels| {
            for (i, &level) in levels.iter().enumerate() {
                let near = HOVER.get().map_or(3, |hover| i.abs_diff(hover));
                let y = (2 * i + 1) as i32 * r.bottom / (2 * levels.len()) as i32;
                tick(level, y, near);
            }
        }),
        HEADINGS => {
            let level = MARKS.with_borrow(|marks| marks.get(index).copied().unwrap_or(1));
            tick(level, cy, if active { 0 } else { 3 });
            r.left += px(5);
            r.right -= px(30);
            label(
                dc,
                r,
                &text,
                if active { p.accent } else { p.secondary },
                DT_LEFT,
            );
        }
        PIN => {
            icon(
                dc,
                "pin-outline",
                rect(r.right - px(19), cy - px(7), px(14), px(14)),
                bg,
                if active { p.accent } else { p.secondary },
            );
            r.left += px(6);
            r.right -= px(20);
            label(dc, r, &text, p.secondary, DT_LEFT);
        }
        HINT => label(dc, r, &text, p.foreground, DT_CENTER),
        FILES => {
            let data = item.itemData;
            let kind = data & 3;
            let depth = (data >> 2).min(24) as i32;
            let line = if active { mix(bg, p.accent, 31) } else { bg };
            r.left += px(8);
            r.right -= px(2);
            r.bottom -= px(2);
            if active {
                panel(dc, r, px(radius()), 0, bg, line, line);
            }
            let gap = px(14).min((r.right - r.left - px(90)).max(0) / depth.max(1));
            r.left += px(8) + depth * gap;
            if kind != 0 {
                let name = match kind {
                    2 => "chevron-down",
                    3 => "chevron-right",
                    _ => "file",
                };
                icon(
                    dc,
                    name,
                    rect(r.left, cy - px(8), px(14), px(14)),
                    line,
                    if active { p.accent } else { p.secondary },
                );
                r.left += px(19);
            }
            label(
                dc,
                r,
                &text,
                if kind == 0 { p.secondary } else { fg },
                DT_LEFT,
            );
        }
        FOLDER => {
            icon(
                dc,
                "workspace-icon",
                rect(px(12), px(16), px(14), px(14)),
                bg,
                p.accent,
            );
            r.left += px(30);
            r.top += px(8);
            if let Some((root, count)) = text.split_once(" · ") {
                let mut count_rect = r;
                count_rect.left = (r.right - px(36)).max(r.left);
                label(dc, count_rect, count, p.secondary, DT_RIGHT);
                r.right = count_rect.left - px(4);
                label(dc, r, root, fg, DT_LEFT);
            } else {
                label(dc, r, &text, fg, DT_LEFT);
            }
        }
        SIDE_NEW | CHANGE_FOLDER => {
            let name = if id == SIDE_NEW {
                "tree-new-file"
            } else {
                "change-folder"
            };
            icon(
                dc,
                name,
                rect(px(6), px(16), px(14), px(14)),
                bg,
                if active { p.accent } else { p.secondary },
            );
        }
        FILTER_LABEL => {
            if !text.is_empty() {
                panel(
                    dc,
                    rect(px(12), px(4), r.right - px(18), px(26)),
                    px(6),
                    0,
                    bg,
                    p.background,
                    p.separator,
                );
            }
            fill(
                dc,
                rect(0, r.bottom - px(9), r.right, px(1)),
                p.separator,
                0,
                0,
            );
        }
        TREE_EMPTY => {
            r.left += px(16);
            let line = RECT {
                bottom: px(23),
                ..r
            };
            label(dc, line, "尚未打开文件夹", p.secondary, DT_LEFT);
            label(dc, RECT { top: px(27), ..r }, &text, p.accent, DT_LEFT);
        }
        GRIP => {
            let fade = px(48).min(r.bottom * 18 / 100).max(1);
            let intensity = match unsafe { GetWindowLongPtrW(item.hwndItem, GWLP_USERDATA) } {
                1 => 117,
                2 => 77,
                _ => return,
            };
            let line = |y, height, alpha| {
                fill(
                    dc,
                    rect(r.right - 1, y, 1, height),
                    mix(bg, p.accent, alpha),
                    0,
                    0,
                )
            };
            line(fade, r.bottom - fade * 2, intensity);
            for y in 0..fade {
                let alpha = intensity * y as u32 / fade as u32;
                line(y, 1, alpha);
                line(r.bottom - y - 1, 1, alpha);
            }
        }
        STYLE => style::panel::paint(item, p),
        INFO_CARD => about::paint(item, p),
        MODE_HINT => {
            let surface = crate::toolbar::icons::card(p);
            panel(dc, r, px(6), 0, p.background, surface, p.separator);
            label(dc, r, &text, p.foreground, DT_CENTER);
        }
        SAVE_DETAILS => {
            let surface = crate::toolbar::icons::card(p);
            panel(dc, r, px(9), 0, p.background, surface, p.separator);
            for (i, (title, value)) in status_rows(&text).into_iter().enumerate() {
                let y = px(9 + 22 * i as i32);
                label(
                    dc,
                    rect(px(12), y, px(60), px(22)),
                    title,
                    p.secondary,
                    DT_LEFT,
                );
                label(
                    dc,
                    rect(px(76), y, px(154), px(22)),
                    value,
                    p.foreground,
                    DT_LEFT,
                );
            }
        }
        _ => label(dc, r, &text, fg, DT_CENTER),
    }
}

// The stock cue banner can disappear in dark mode or when common controls
// v6 are unavailable. Paint only the empty unfocused field.
pub(super) unsafe fn placeholder(edit: HWND) {
    use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
    unsafe extern "system" fn field(
        hwnd: HWND,
        msg: u32,
        w: WPARAM,
        l: LPARAM,
        id: usize,
        _data: usize,
    ) -> LRESULT {
        unsafe {
            if msg == WM_NCDESTROY {
                let _ = RemoveWindowSubclass(hwnd, Some(field), id);
            }
            let result = DefSubclassProc(hwnd, msg, w, l);
            if matches!(msg, WM_KILLFOCUS | WM_SETFOCUS) {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            if matches!(msg, WM_PAINT | WM_PRINTCLIENT)
                && GetWindowTextLengthW(hwnd) == 0
                && GetFocus() != hwnd
                && let Some(colors) = COLORS.get()
            {
                let dc = if msg == WM_PAINT {
                    GetDC(Some(hwnd))
                } else {
                    HDC(w.0 as _)
                };
                let saved = SaveDC(dc);
                let mut r = RECT::default();
                let _ = GetClientRect(hwnd, &mut r);
                let font = SendMessageW(hwnd, WM_GETFONT, None, None);
                SelectObject(dc, HGDIOBJ(font.0 as _));
                label(dc, r, "筛选 .md 文件...", colors.secondary, DT_LEFT);
                let _ = RestoreDC(dc, saved);
                if msg == WM_PAINT {
                    ReleaseDC(Some(hwnd), dc);
                }
            }
            result
        }
    }
    unsafe {
        let _ = SetWindowSubclass(edit, Some(field), 0x5290, 0);
    }
}
