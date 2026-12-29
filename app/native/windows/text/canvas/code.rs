//! The source of a copy operation is the parser's exact code block. Fences,
//! wrapped lines and the preview's synthetic final CR never enter the clipboard.
use super::*;
use crate::toolbar::icons::{panel, rect};
#[derive(Default)]
pub(super) struct Blocks {
    ranges: RefCell<Vec<Range<usize>>>,
    source: bool,
    buttons: RefCell<Vec<(RECT, usize)>>,
    pub press: Cell<Option<usize>>,
}
impl Blocks {
    pub fn new(doc: &ReadingDocument, source: bool) -> Self {
        if source {
            return Self {
                source,
                ..Self::default()
            };
        }
        Self {
            ranges: RefCell::new(
                doc.elements
                    .code_blocks
                    .iter()
                    .filter(|b| {
                        !doc.elements
                            .figures
                            .iter()
                            .any(|f| f.range.start == b.range.start)
                    })
                    .map(|b| b.range.clone())
                    .collect(),
            ),
            ..Self::default()
        }
    }
    pub fn update(&self, model: Option<&crate::instant::Overlay>) {
        self.ranges
            .replace(model.map(syntax::source_blocks).unwrap_or_default());
        self.buttons.borrow_mut().clear();
        self.press.set(None);
    }
    pub fn hit(&self, point: POINT) -> Option<usize> {
        self.buttons
            .borrow()
            .iter()
            .find(|(r, _)| {
                (r.left..r.right).contains(&point.x) && (r.top..r.bottom).contains(&point.y)
            })
            .map(|(_, cp)| *cp)
    }
    pub fn paint(&self, edit: HWND, dc: HDC, p: Palette, body: RECT, scale: f32, first: usize) {
        let px = |n: i32| (n as f32 * scale).round() as i32;
        let mut buttons = vec![];
        let x = body.left;
        let right = body.right;
        let ranges = self.ranges.borrow();
        for range in &ranges[ranges.partition_point(|r| r.end <= first)..] {
            if range.is_empty() {
                continue;
            }
            let origin = position(edit, range.start);
            if origin.y >= body.bottom {
                break;
            }
            let last = position(edit, range.end - 1);
            let bottom = last.y
                + px(if self.source {
                    22
                } else if last.y == origin.y {
                    46
                } else {
                    34
                });
            let mut line = send(edit, EM_EXLINEFROMCHAR, 0, range.start.max(first) as isize);
            let end = send(edit, EM_EXLINEFROMCHAR, 0, (range.end - 1) as isize);
            if line < 0 || end < line || bottom <= body.top {
                continue;
            }
            let width = right - x;
            let mut y = origin.y;
            if !self.source {
                fill(dc, rect(x, y, width, px(12)), p.chrome);
                fill(dc, rect(x, bottom - px(12), width, px(12)), p.chrome);
            }
            while line <= end {
                let at = send(edit, EM_LINEINDEX, line as usize, 0);
                if at < 0 {
                    break;
                }
                let a = position(edit, at as usize);
                let n = send(
                    edit,
                    windows::Win32::UI::Controls::EM_LINELENGTH,
                    at as usize,
                    0,
                );
                let b = position(edit, (at + n.max(0)) as usize);
                y = a.y
                    + if !self.source && at as usize == range.start {
                        px(12)
                    } else {
                        0
                    };
                if y > body.bottom {
                    break;
                }
                fill(dc, rect(x, y, a.x - x, px(22)), p.chrome);
                if b.y == a.y && b.x >= a.x && b.x < right {
                    fill(dc, rect(b.x + 1, y, right - b.x - 1, px(22)), p.chrome);
                }
                line += 1;
            }
            if !self.source {
                fill(dc, rect(x, bottom, width, px(16)), p.background);
            }
            for side in [x, right - 1] {
                fill(dc, rect(side, origin.y, 1, bottom - origin.y), p.separator);
            }
            for y in [origin.y, bottom - 1] {
                fill(dc, rect(x, y, width, 1), p.separator);
            }
            // Put the icon in the padding if the first code line is full.
            let n = send(
                edit,
                windows::Win32::UI::Controls::EM_LINELENGTH,
                range.start,
                0,
            );
            let tail = position(edit, range.start + n.max(0) as usize);
            let size = if tail.y == origin.y && tail.x < right - px(32) {
                24
            } else {
                12
            };
            let r = rect(right - px(size + 4), origin.y + px(2), px(size), px(size));
            if r.top >= body.top && r.bottom < body.bottom {
                let s = px(size / 2);
                let x = r.left + (px(size) - s) / 2 - 1;
                let y = r.top + (px(size) - s) / 2 - 1;
                panel(
                    dc,
                    rect(x, y, s, s),
                    px(2),
                    0,
                    p.chrome,
                    p.chrome,
                    p.secondary,
                );
                panel(
                    dc,
                    rect(x + px(3), y + px(3), s, s),
                    px(2),
                    0,
                    p.chrome,
                    p.chrome,
                    p.secondary,
                );
                buttons.push((r, range.start));
            }
        }
        self.buttons.replace(buttons);
    }
    pub fn diagrams(
        &self,
        edit: HWND,
        dc: HDC,
        p: Palette,
        body: RECT,
        scale: f32,
        items: impl Iterator<Item = usize>,
    ) {
        let px = |n: i32| (n as f32 * scale).round() as i32;
        for at in items {
            let point = position(edit, at);
            let r = rect(body.right - px(24), point.y + px(2), px(22), px(22));
            if r.top < body.top || r.bottom > body.bottom {
                continue;
            }
            panel(dc, r, px(5), 0, p.background, p.chrome, p.separator);
            for d in [4, 7] {
                panel(
                    dc,
                    rect(r.left + px(d), r.top + px(d), px(10), px(10)),
                    px(2),
                    0,
                    p.chrome,
                    p.chrome,
                    p.secondary,
                );
            }
            self.buttons.borrow_mut().push((r, at));
        }
    }
}
