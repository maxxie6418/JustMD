//! Read only the selected RichEdit range. Paragraph marks use one native
//! position and may come back as CRLF. Count Unicode scalars, ignoring space.
use super::*;
use std::ops::Range;
use windows::{
    Win32::UI::Controls::RichEdit::{CHARRANGE, EM_GETTEXTRANGE, TEXTRANGEW},
    core::PWSTR,
};

#[derive(Default)]
pub(super) struct Counter {
    owner: HWND,
    span: Range<usize>,
    selected: usize,
    marked: bool,
    extended: Option<Range<usize>>,
}

fn count(edit: HWND, span: Range<usize>) -> usize {
    if span.is_empty() {
        return 0;
    }
    const BATCH: usize = 8192;
    let mut buffer = vec![0u16; span.len().min(BATCH) * 2 + 1];
    let mut total = 0;
    for start in span.clone().step_by(BATCH) {
        let mut request = TEXTRANGEW {
            chrg: CHARRANGE {
                cpMin: start as i32,
                cpMax: span.end.min(start + BATCH) as i32,
            },
            lpstrText: PWSTR(buffer.as_mut_ptr()),
        };
        let n = unsafe {
            SendMessageW(
                edit,
                EM_GETTEXTRANGE,
                None,
                Some(LPARAM((&raw mut request) as isize)),
            )
        }
        .0 as usize;
        let Some(units) = buffer.get(..n) else { break };
        // A non-BMP character may cross a batch boundary. Count it once,
        // at the high surrogate. RichEdit object placeholders are not text.
        total += units
            .iter()
            .filter(|&&u| {
                !matches!(u, 0xdc00..=0xdfff | 0xfffc | 0xfeff)
                    && !char::from_u32(u as u32).is_some_and(char::is_whitespace)
            })
            .count();
    }
    total
}

fn grouped(n: usize) -> String {
    let mut value = n.to_string();
    for index in (1..value.len()).rev().skip(2).step_by(3) {
        value.insert(index, ',');
    }
    value
}

impl Counter {
    pub(super) fn update(&mut self, view: &View) -> bool {
        let owner = view.handle();
        let span = view.selection();
        // Multi-cell gestures keep the native anchor fixed. The painted
        // rectangle can grow without changing either RichEdit endpoint.
        let cells = text::grid::selected(owner, span.clone());
        let extended = view.extended_range();
        if self.extended == extended
            && owner == self.owner
            && span == self.span
            && cells.is_none()
            && !self.marked
        {
            return false;
        }
        self.marked = cells.is_some();
        self.extended = extended;
        let selected = if let (Some(page), Some(range)) = (&view.page, &self.extended) {
            page.selected_characters(range.clone())
        } else if let Some(cells) = cells {
            cells
                .blocks
                .iter()
                .flat_map(|s| s.chars())
                .filter(|c| !c.is_whitespace())
                .count()
        } else if let Some(text) = text::grid::copy(owner, span.clone()) {
            text.chars().filter(|c| !c.is_whitespace()).count()
        } else {
            count(owner, span.clone())
        };
        self.owner = owner;
        self.span = span;
        let changed = selected != self.selected;
        self.selected = selected;
        changed
    }

    pub(super) fn label(&self, total: usize) -> (String, i32) {
        if self.selected == 0 {
            let number = grouped(total);
            (format!("{number} 字"), 43 + number.len() as i32 * 7)
        } else {
            let number = grouped(self.selected);
            (format!("选中 {number} 字"), 75 + number.len() as i32 * 7)
        }
    }
}

#[test]
fn overlay_status_groups_markdown_counts() {
    assert_eq!(grouped(0), "0");
    assert_eq!(grouped(1000), "1,000");
    assert_eq!(grouped(12345678), "12,345,678");
}
