//! Release notes scroll within the version row's popover. Keep the rest of
//! the dialog still, including when the user wheels over a long URL.
use super::*;
use windows::{Win32::Foundation::SIZE, core::PCWSTR};

#[derive(Default, Clone, Copy)]
struct Scroll {
    top: i32,
    total: i32,
    visible: i32,
}
impl Scroll {
    fn layout(top: i32, total: i32, window_height: i32) -> Self {
        let visible = ((window_height * 28 / 100).min(140) - 18) / 16;
        let visible = visible.clamp(1, total.max(1));
        Self {
            top: top.clamp(0, (total - visible).max(0)),
            total,
            visible,
        }
    }
}
thread_local! {static VIEW:Cell<Scroll>=Cell::new(Scroll::default());}

pub(super) fn reset() {
    VIEW.set(Scroll::default());
}
pub(super) fn contains(x: i32, y: i32, w: i32) -> bool {
    (20..w - 20).contains(&x) && (111..132 + VIEW.get().visible * 16).contains(&y)
}
pub(super) fn scroll(delta: i32) {
    let mut v = VIEW.get();
    v.top = v
        .top
        .saturating_add(delta)
        .clamp(0, (v.total - v.visible).max(0));
    VIEW.set(v);
}
pub(super) fn key(key: VIRTUAL_KEY) -> bool {
    let v = VIEW.get();
    let delta = match key {
        VK_UP => -1,
        VK_DOWN => 1,
        VK_PRIOR => -v.visible,
        VK_NEXT => v.visible,
        VK_HOME => -v.total,
        VK_END => v.total,
        _ => return false,
    };
    scroll(delta);
    true
}

fn wrap(text: &[u16], measure: impl Fn(&[u16]) -> usize) -> Vec<&[u16]> {
    let mut lines = Vec::new();
    for mut line in text.split(|c| *c == 10) {
        if line.is_empty() {
            lines.push(line);
        }
        while !line.is_empty() {
            let n = line.len().min(256);
            let mut end = measure(&line[..n]).clamp(1, n);
            if end < line.len() && (0xd800..=0xdbff).contains(&line[end - 1]) {
                end = if end > 1 { end - 1 } else { 2 };
            }
            lines.push(&line[..end]);
            line = &line[end..];
        }
    }
    lines
}
pub(super) fn paint(item: &DRAWITEMSTRUCT, p: Palette, bg: u32, width: i32, dpi: i32, notes: &str) {
    let px = |n: i32| (n * dpi + 48) / 96;
    let dc = item.hDC;
    let text = notes.encode_utf16().collect::<Vec<_>>();
    let lines = wrap(&text, |line| {
        let mut count = 0;
        let mut extent = SIZE::default();
        unsafe {
            let _ = GetTextExtentExPointW(
                dc,
                PCWSTR(line.as_ptr()),
                line.len() as i32,
                px(width - 67),
                Some(&mut count),
                None,
                &mut extent,
            );
        }
        count as usize
    });
    let mut client = RECT::default();
    if let Ok(parent) = unsafe { GetParent(item.hwndItem) } {
        unsafe {
            let _ = GetClientRect(parent, &mut client);
        }
    }
    let view = Scroll::layout(VIEW.get().top, lines.len() as i32, client.bottom * 96 / dpi);
    VIEW.set(view);
    let Scroll {
        top,
        total,
        visible,
    } = view;
    let h = visible * 16 + 18;
    let surface = mix(bg, p.foreground, 7);
    panel(
        dc,
        rect(px(20), px(113), px(width - 40), px(h)),
        px(8),
        0,
        bg,
        surface,
        p.separator,
    );
    for (i, line) in lines
        .iter()
        .skip(top as usize)
        .take(visible as usize)
        .enumerate()
    {
        label(
            dc,
            rect(px(30), px(122 + 16 * i as i32), px(width - 67), px(16)),
            &String::from_utf16_lossy(line),
            p.foreground,
            DT_LEFT,
        );
    }
    if total > visible {
        let thumb = (visible * (h - 16) / total).max(8);
        let y = 121 + top * (h - 16 - thumb) / (total - visible);
        fill(
            dc,
            rect(px(width - 26), px(y), px(3), px(thumb)),
            mix(surface, p.secondary, 98),
            0,
            0,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn narrow_wrap_keeps_blank_lines_and_surrogate_pairs() {
        let source = format!("{}\n\n尾行", "界🧭".repeat(700));
        let text: Vec<_> = source.encode_utf16().collect();
        // Model measurements at different widths, including a wrap right
        // between the two UTF-16 units that encode the compass.
        for width in [1, 2, 17, 51, 256] {
            let lines = wrap(&text, |chunk| chunk.len().min(width));
            let strings: Vec<_> = lines
                .iter()
                .map(|line| String::from_utf16(line).unwrap())
                .collect();
            assert_eq!(strings.concat(), source.replace('\n', ""));
            assert_eq!(strings.iter().filter(|line| line.is_empty()).count(), 1);
            assert!(strings.last().unwrap().ends_with('行'));
        }
    }
    #[test]
    fn popover_stays_inside_narrow_windows_and_scrolls_only_to_the_last_line() {
        for (w, height) in [(288, 400), (358, 520), (416, 700)] {
            let full = Scroll::layout(0, 90, height);
            assert!(full.visible * 16 + 18 <= 140.min(height * 28 / 100));
            VIEW.set(full);
            assert!(contains(w - 21, 112, w));
            assert!(!contains(w - 19, 112, w));
            assert!(!contains(w - 24, 132 + 16 * full.visible, w));
            assert!(key(VK_NEXT));
            assert_eq!(VIEW.get().top, full.visible);
            assert!(key(VK_END));
            assert_eq!(VIEW.get().top + full.visible, full.total);
            scroll(i32::MAX);
            assert_eq!(VIEW.get().top + full.visible, full.total);
            assert!(key(VK_PRIOR));
            assert_eq!(VIEW.get().top, full.total - 2 * full.visible);
            scroll(i32::MIN);
            assert_eq!(VIEW.get().top, 0);
            assert!(!key(VK_TAB));
            VIEW.set(Scroll::layout(90, 2, height));
            assert_eq!(VIEW.get().top, 0);
            scroll(3);
            assert_eq!(VIEW.get().top, 0);
        }
        reset();
    }
}
