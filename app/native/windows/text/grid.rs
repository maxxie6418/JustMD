//! Measure table text with the same fonts used for painting. RichEdit still
//! owns every UTF-16 unit, the document scroll position and native undo.
use super::{ColumnKind, Palette, ReadingDocument, Typography, bgr, dividers, instant, send, tags};
use justmd_native::{
    CODE, EMPHASIS, HIGHLIGHT, LINK, STRIKE, STRONG, UNDERLINE,
    table_edit::{self, Alignment, Region},
};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    ops::Range,
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        UI::{
            Controls::{EM_GETFIRSTVISIBLELINE, EM_GETRECT, EM_LINEINDEX, RichEdit::*},
            HiDpi::GetDpiForWindow,
            WindowsAndMessaging::*,
        },
    },
    core::{HSTRING, PCWSTR},
};

#[derive(Clone)]
pub(crate) struct Hit {
    pub field: Range<usize>,
    pub rect: RECT,
    pub caret: usize,
    // The selection caret snaps to the nearest run even in padding. Only
    // an actual glyph (or an object) may activate a preview target.
    pub glyph: Option<usize>,
    pub url: bool,
    pub menu: bool,
    pub row: usize,
    pub column: usize,
    pub table: usize,
}
// A native linear range would include Markdown pipes, headings and the
// intervening paragraphs between tables. Keep only the anchor cell selected
// in RichEdit and project the rectangular / multi-table gesture separately.
#[derive(Copy, Clone, PartialEq, Eq)]
struct Mark {
    start: (usize, usize, usize),
    end: (usize, usize, usize),
    anchor: (usize, usize),
}
impl Mark {
    fn columns(&self, table: usize, row: usize, count: usize) -> Range<usize> {
        let (t, r, c) = self.start;
        let (u, s, d) = self.end;
        if row == 0 || (table, row) < (t, r) || (table, row) > (u, s) {
            return 0..0;
        }
        if t == u {
            return c.min(d)..c.max(d) + 1;
        }
        let first = if (table, row) == (t, r) { c } else { 0 };
        let last = if (table, row) == (u, s) { d + 1 } else { count };
        first..last
    }
}

pub(crate) struct Selected {
    pub blocks: Vec<String>,
    pub cells: Vec<Range<usize>>,
}
pub(crate) fn selected(hwnd: HWND, range: Range<usize>) -> Option<Selected> {
    let rules = dividers::get(hwnd)?;
    let layout = rules.layout.try_borrow().ok()?;
    let mark = layout.mark_for(&range)?;
    let mut blocks = Vec::new();
    let mut cells = Vec::new();
    for table in mark.start.0..=mark.end.0 {
        let block = layout.blocks.get(table)?;
        let count = block.data.columns.len();
        let mut rows = vec![];
        for row in 1..block.data.rows.len() {
            let cols = mark.columns(table, row, count);
            if cols.is_empty() {
                continue;
            }
            let mut values = vec![];
            for c in cols {
                let i = row * count + c;
                cells.push(block.data.cells[i].clone());
                let item = &block.items[i];
                let value = String::from_utf16_lossy(item.original.as_ref().unwrap_or(&item.text))
                    .replace('\u{b}', "<br>")
                    .replace('\t', " ");
                values.push(if layout.source {
                    value.replace("\\|", "|")
                } else {
                    value
                });
            }
            rows.push(values.join("\t"));
        }
        if !rows.is_empty() {
            blocks.push(rows.join("\r\n"));
        }
    }
    (!cells.is_empty()).then_some(Selected { blocks, cells })
}
pub(crate) fn unmark(hwnd: HWND) {
    if let Some(rules) = dividers::get(hwnd)
        && let Ok(layout) = rules.layout.try_borrow()
        && layout.mark.take().is_some()
    {
        selection_changed(hwnd);
        unsafe {
            let _ = InvalidateRect(Some(hwnd), None, false);
        }
    }
}
fn selection_changed(hwnd: HWND) {
    // Projected cells share a single native anchor. A changed rectangle
    // therefore needs the same debounced status refresh as EN_SELCHANGE.
    unsafe {
        if let Ok(parent) = GetParent(hwnd) {
            SetTimer(Some(parent), crate::host::CARET_TIMER, 15, None);
        }
    }
}
pub(crate) fn hit(hwnd: HWND, pt: POINT) -> Option<Hit> {
    dividers::get(hwnd)?.layout.try_borrow().ok()?.hit(pt)
}
// The table has already rendered selection at its own cell boundaries.
// Exclude it from the later RichEdit text selection tint, whose native
// anchor deliberately occupies only the first cell of a mouse gesture.
pub(super) fn exclude_selection(hwnd: HWND, dc: HDC) {
    let Some(rules) = dividers::get(hwnd) else {
        return;
    };
    let Ok(layout) = rules.layout.try_borrow() else {
        return;
    };
    if layout.stale.get() || layout.metrics.is_none() {
        return;
    }
    for block in &layout.blocks {
        let Ok(rows) = block.visible.try_borrow() else {
            continue;
        };
        if let (Some((_, first)), Some((_, last))) = (rows.first(), rows.last()) {
            unsafe {
                ExcludeClipRect(dc, first.left, first.top, last.right, last.bottom);
            }
        }
    }
}
// EN_CHANGE is authoritative. Copy, a no-op undo and cancelled IME input
// must never invalidate layout while waiting for a change that won't arrive.
pub(crate) fn changed(hwnd: HWND) {
    if let Some(rules) = dividers::get(hwnd)
        && let Ok(layout) = rules.layout.try_borrow()
        && layout.source
    {
        layout.stale.set(true);
    }
}
pub(crate) fn field(hwnd: HWND, pos: usize) -> Option<RECT> {
    dividers::get(hwnd)?.layout.try_borrow().ok()?.at(pos)
}
pub(crate) struct InlineEdit {
    pub rect: RECT,
    pub font: LOGFONTW,
    pub alignment: Alignment,
    pub background: u32,
    pub foreground: u32,
}
pub(crate) fn input(hwnd: HWND, pos: usize) -> Option<InlineEdit> {
    let rules = dividers::get(hwnd)?;
    let layout = rules.layout.try_borrow().ok()?;
    let mut r = layout.at(pos)?;
    let m = layout.metrics.as_ref()?;
    for block in &layout.blocks {
        let n = block.data.cells.partition_point(|f| f.end < pos);
        if block.data.cells.get(n).is_none_or(|f| f.start > pos) {
            continue;
        }
        let cols = block.data.columns.len();
        let item = &block.items[n];
        let header = n < cols;
        let mut font = LOGFONTW::default();
        if unsafe {
            GetObjectW(
                m.font(
                    item.style
                        | if block.kind(n) == ColumnKind::Date {
                            CODE
                        } else {
                            0
                        },
                )
                .into(),
                size_of::<LOGFONTW>() as i32,
                Some((&raw mut font).cast()),
            )
        } == 0
        {
            return None;
        }
        let p = layout.palette;
        let background = if m.dark && header {
            mix(p.chrome, p.accent, 130)
        } else if m.dark || m.warm && header {
            p.chrome
        } else {
            p.background
        };
        r.left += block.start_x(m, n);
        r.right -= m.pad
            + if header && block.enhanced {
                m.px(12)
            } else {
                0
            };
        r.top += (r.bottom - r.top - item.height) / 2;
        r.bottom = r.top + m.line;
        let body = rect(hwnd);
        r.left = r.left.max(body.left);
        r.right = r.right.min(body.right);
        if r.right <= r.left || r.top < body.top || r.bottom > body.bottom {
            return None;
        }
        return Some(InlineEdit {
            rect: r,
            font,
            alignment: block.data.columns[n % cols].0,
            background,
            foreground: if item.style & LINK != 0 {
                p.accent
            } else {
                layout.typography.ink(p.foreground, p.background)
            },
        });
    }
    None
}
pub(crate) fn editing(hwnd: HWND, field: Option<usize>) {
    if let Some(rules) = dividers::get(hwnd)
        && let Ok(layout) = rules.layout.try_borrow()
    {
        layout.editing.set(field);
        unsafe {
            let _ = InvalidateRect(Some(hwnd), None, false);
        }
    }
}
pub(crate) fn reveal(hwnd: HWND, pos: usize) {
    let Some(rules) = dividers::get(hwnd) else {
        return;
    };
    let Ok(layout) = rules.layout.try_borrow() else {
        return;
    };
    if layout.metrics.is_none() || layout.stale.get() {
        return;
    }
    let r = rect(hwnd);
    let width = r.right - r.left;
    if width <= 0 {
        return;
    }
    for block in &layout.blocks {
        let n = block.data.cells.partition_point(|cell| cell.end < pos);
        if block.data.cells.get(n).is_none_or(|cell| cell.start > pos) {
            continue;
        }
        let col = n % block.data.columns.len();
        let min = block.edges[col];
        let max = (block.edges[col + 1] - width).clamp(0, min);
        let next = block.offset.get().clamp(max, min);
        if block.offset.replace(next) != next {
            unsafe {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
        }
        break;
    }
}
pub(crate) fn pressed(hwnd: HWND, hit: &Hit) -> bool {
    dividers::get(hwnd).is_some_and(|r| {
        r.drag
            .borrow()
            .as_ref()
            .is_some_and(|h| h.field == hit.field && h.glyph == hit.glyph && h.url == hit.url)
    })
}
pub(crate) fn copy(hwnd: HWND, selection: Range<usize>) -> Option<String> {
    if let Some(mark) = selected(hwnd, selection.clone()) {
        return Some(mark.blocks.join("\r\n\r\n"));
    }
    if selection.is_empty() {
        return None;
    }
    let rules = dividers::get(hwnd)?;
    let layout = rules.layout.try_borrow().ok()?;
    if layout.source || layout.stale.get() {
        return None;
    }
    for b in &layout.blocks {
        let start = b
            .data
            .cells
            .partition_point(|range| range.end < selection.start);
        let after = b
            .data
            .cells
            .partition_point(|range| range.start <= selection.end);
        if start + 1 >= after
            || b.data.cells[start].start != selection.start
            || b.data.cells[after - 1].end != selection.end
        {
            continue;
        }
        let cols = b.data.columns.len();
        let (a, z) = (start % cols, (after - 1) % cols);
        let mut clipboard = String::new();
        for row in start / cols..=(after - 1) / cols {
            if row > start / cols {
                clipboard.push_str("\r\n");
            }
            for col in a.min(z)..=a.max(z) {
                if col > a.min(z) {
                    clipboard.push('\t');
                }
                clipboard.push_str(
                    &String::from_utf16_lossy(&b.items[row * cols + col].text)
                        .replace('\u{b}', "<br>"),
                );
            }
        }
        return Some(clipboard);
    }
    None
}
pub(crate) fn inside(r: RECT, pt: POINT) -> bool {
    (r.left..r.right).contains(&pt.x) && (r.top..r.bottom).contains(&pt.y)
}
pub(super) fn position(hwnd: HWND, offset: usize) -> POINT {
    let mut p = POINT::default();
    send(hwnd, WM_USER + 38, (&raw mut p) as usize, offset as isize);
    p
}
pub(super) fn rect(hwnd: HWND) -> RECT {
    let mut r = RECT::default();
    send(hwnd, EM_GETRECT, 0, (&raw mut r) as isize);
    r
}

thread_local! { static EXTENDED:Cell<bool>=const{ Cell::new(false) }; }
pub(crate) fn extended(enabled: bool) {
    if EXTENDED.replace(enabled) != enabled {
        dividers::refresh_all();
    }
}
fn mix(base: u32, ink: u32, permille: u32) -> u32 {
    [0, 8, 16]
        .into_iter()
        .map(|shift| {
            let c = (base >> shift) & 255u32;
            let v = (ink >> shift) & 255u32;
            ((c * (1000 - permille) + v * permille + 500) / 1000) << shift
        })
        .sum()
}

const INLINE: u32 = STRONG | EMPHASIS | CODE | LINK | STRIKE | UNDERLINE | HIGHLIGHT;

struct FontSet(RefCell<HashMap<u32, HFONT>>);
impl Drop for FontSet {
    fn drop(&mut self) {
        for (_, font) in self.0.get_mut().drain() {
            unsafe {
                let _ = DeleteObject(font.into());
            }
        }
    }
}
struct Metrics {
    fonts: FontSet,
    typography: Typography,
    scale: f32,
    line: i32,
    pad: i32,
    gap: i32,
    head: i32,
    warm: bool,
    dark: bool,
}
impl Metrics {
    fn new(typography: Typography, p: Palette, scale: f32) -> Self {
        let px = |n: i32| ((n as f32 * scale).round() as i32).max(1);
        let warm = p.foreground == 0x322b22;
        let dark = p.foreground > p.background;
        Self {
            fonts: FontSet(RefCell::default()),
            typography,
            scale,
            line: px(16),
            pad: px(12),
            gap: px(if warm {
                6
            } else if dark {
                9
            } else {
                8
            }),
            head: px(if dark { 9 } else { 8 }),
            warm,
            dark,
        }
    }
    fn px(&self, n: i32) -> i32 {
        (n as f32 * self.scale).round() as i32
    }
    fn font(&self, style: u32) -> HFONT {
        let mut fonts = self.fonts.0.borrow_mut();
        *fonts.entry(style & !HIGHLIGHT).or_insert_with(|| unsafe {
            let face = if style & CODE != 0 {
                self.typography.code
            } else {
                self.typography.cjk
            };
            CreateFontW(
                -self.px(12).max(1),
                0,
                0,
                0,
                if style & STRONG != 0 { 600 } else { 400 },
                u32::from(style & EMPHASIS != 0),
                u32::from(style & (LINK | UNDERLINE) != 0),
                u32::from(style & STRIKE != 0),
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                CLEARTYPE_QUALITY,
                0,
                &HSTRING::from(face),
            )
        })
    }
    fn set(&self, dc: HDC, style: u32) {
        unsafe {
            SelectObject(dc, self.font(style).into());
        }
    }
}
fn extent(dc: HDC, s: &[u16]) -> i32 {
    let mut size = SIZE::default();
    unsafe {
        let _ = GetTextExtentPoint32W(dc, s, &mut size);
    }
    size.cx
}
fn fits(dc: HDC, s: &[u16], width: i32) -> usize {
    let mut n = 0;
    let mut size = SIZE::default();
    unsafe {
        let _ = GetTextExtentExPointW(
            dc,
            PCWSTR(s.as_ptr()),
            s.len().min(2048) as i32,
            width,
            Some(&mut n),
            None,
            &mut size,
        );
    }
    let mut end = (n.max(1) as usize).min(s.len());
    if end < s.len() && (0xd800..=0xdbff).contains(&s[end - 1]) {
        if end == 1 {
            end += 1;
        } else {
            end -= 1;
        }
    }
    end
}
#[derive(Default)]
struct Run {
    range: Range<usize>,
    style: u32,
    x: i32,
    y: i32,
    width: i32,
    tag: Option<usize>,
}
impl Run {
    fn distance(&self, x: i32, y: i32, line: i32) -> (i32, i32) {
        // Adjacent styles share an edge. The pixel at the right edge
        // belongs to the next run, including when it starts a link.
        let gap = |p: i32, start: i32, len: i32| (start - p).max(p - start - len + 1).max(0);
        (gap(y, self.y, line), gap(x, self.x, self.width))
    }
}
#[derive(Default)]
struct Item {
    text: Vec<u16>,
    original: Option<Vec<u16>>,
    offsets: Vec<usize>,
    style: u32,
    // Only mixed cells need a separate style per visible UTF-16 unit.
    styles: Vec<u32>,
    runs: Vec<Run>,
    height: i32,
    scene: Option<justmd_native::Scene>,
}
impl Item {
    fn scene_rect(&self, cell: RECT, align: Alignment, m: &Metrics) -> Option<(RECT, f32)> {
        let s = self.scene.as_ref()?;
        let scale = (self.height as f32 / s.height)
            .min((cell.right - cell.left - 2 * m.pad) as f32 / s.width);
        let width = (s.width * scale).ceil() as i32;
        let left = match align {
            Alignment::Center => (cell.left + cell.right - width) / 2,
            Alignment::Right => cell.right - m.pad - width,
            _ => cell.left + m.pad,
        };
        let top = (cell.top + cell.bottom - self.height) / 2;
        Some((
            RECT {
                left,
                right: left + width,
                top,
                bottom: top + self.height,
            },
            scale,
        ))
    }
    fn set_styles(&mut self, styles: Vec<u32>) {
        if let Some(&first) = styles.first()
            && styles.iter().all(|&s| s == first)
        {
            self.style = first;
        } else {
            self.styles = styles;
        }
    }
    fn format_preview(&mut self, spans: &[justmd_native::Span], cell: &Range<usize>) {
        let start = spans.partition_point(|span| span.start + span.len <= cell.start);
        let mut styles = Vec::new();
        for span in spans[start..].iter().take_while(|s| s.start < cell.end) {
            let style = span.flags & INLINE;
            if style == 0 {
                continue;
            }
            if span.start <= cell.start && span.start + span.len >= cell.end {
                self.style = style;
                return;
            }
            styles.resize(self.text.len(), 0);
            let from = span.start.saturating_sub(cell.start);
            let to = (span.start + span.len).min(cell.end) - cell.start;
            styles[from..to].fill(style);
        }
        self.set_styles(styles);
    }
    fn style_at(&self, pos: usize) -> u32 {
        self.styles.get(pos).copied().unwrap_or(self.style)
    }
    fn style_end(&self, at: usize, end: usize) -> usize {
        if self.styles.is_empty() {
            return end;
        }
        let style = self.styles[at];
        self.styles[at..end]
            .iter()
            .position(|&s| s != style)
            .map_or(end, |len| at + len)
    }
    // Instant mode keeps the literal delimiters in the control. The
    // per-glyph map lets selection and drag return original UTF-16 units.
    fn format_source(&mut self, budget: &mut usize) {
        if *budget == 0
            || !self
                .text
                .iter()
                .any(|ch| matches!(*ch, 36 | 42 | 60 | 91 | 92 | 95 | 96 | 126))
        {
            return;
        }
        *budget -= 1;
        let text = String::from_utf16_lossy(&self.text);
        if text.starts_with('$')
            && text.ends_with('$')
            && text.len() <= 1024
            && let Some(f) = justmd_native::instant_figures(&text)
                .into_iter()
                .find(|f| f.range == (0..self.text.len()))
        {
            self.scene = Some(f.scene);
            return;
        }
        let mut visible = Vec::new();
        let mut offsets = Vec::new();
        let mut flags = vec![0; self.text.len()];
        for span in justmd_native::instant_spans(&text) {
            flags[span.start..span.start + span.length].fill(span.flags);
        }
        let mut styles = Vec::new();
        let mut i = 0;
        while i < self.text.len() {
            if flags[i] & justmd_native::MARKER != 0
                || self.text[i] == 92 && self.text.get(i + 1) == Some(&124)
            {
                i += 1;
                continue;
            }
            offsets.push(i);
            styles.push(flags[i] & INLINE);
            if self.text[i] == 60
                && flags[i] & CODE == 0
                && let Some(len) = ["<br>", "<br/>", "<br />"].iter().find_map(|br| {
                    self.text
                        .get(i..i + br.len())
                        .filter(|s| s.iter().copied().eq(br.encode_utf16()))
                        .map(|s| s.len())
                })
            {
                visible.push(11);
                i += len;
            } else {
                visible.push(self.text[i]);
                i += 1;
            }
        }
        self.set_styles(styles);
        if !visible.is_empty() && visible != self.text {
            offsets.push(offsets.last().unwrap() + 1);
            self.offsets = offsets;
            self.original = Some(std::mem::replace(&mut self.text, visible));
        }
    }
    fn natural_width(&self, dc: HDC, m: &Metrics, kind: ColumnKind) -> i32 {
        let mut widest = 0;
        let mut start = 0;
        for line in self.text.split(|c| matches!(*c, 11 | 13 | 0x2028)) {
            let mut width = 0;
            let mut at = start;
            let end = start + line.len().min(256);
            while at < end {
                let next = self.style_end(at, end);
                m.set(
                    dc,
                    self.style_at(at) | if kind == ColumnKind::Date { CODE } else { 0 },
                );
                width += extent(dc, &self.text[at..next]);
                at = next;
            }
            widest = widest.max(width);
            start += line.len() + 1;
        }
        widest
    }
    fn measure(&mut self, dc: HDC, m: &Metrics, kind: ColumnKind, width: i32, align: Alignment) {
        self.runs.clear();
        let is_tag = matches!(kind, ColumnKind::Single | ColumnKind::Multi);
        let inset = if is_tag { m.px(7) } else { 0 };
        let step = m.line + if is_tag { m.px(2) } else { 0 };
        let mut y = 0;
        let mut x = 0;
        m.set(dc, self.style);
        let ranges: Vec<_> = if is_tag {
            tags(&self.text, kind == ColumnKind::Multi)
                .map(|(r, c)| (r, Some(c)))
                .collect()
        } else {
            let mut start = 0;
            self.text
                .split(|c| matches!(*c, 11 | 13 | 0x2028))
                .map(|line| {
                    let r = start..start + line.len();
                    start = r.end + 1;
                    (r, None)
                })
                .collect()
        };
        for (i, (r, tag)) in ranges.into_iter().enumerate() {
            let mut at = r.start;
            if (!is_tag && i > 0)
                || (x > 0 && x + extent(dc, &self.text[r.clone()]) + 2 * inset > width)
            {
                y += step;
                x = 0;
            }
            while at < r.end {
                // Each tag is one pill. Plain cells can change font without
                // introducing a gap or a forced line break between runs.
                let (end, style) = if is_tag {
                    (r.end, self.style)
                } else {
                    (
                        self.style_end(at, r.end),
                        self.style_at(at) | if kind == ColumnKind::Date { CODE } else { 0 },
                    )
                };
                m.set(dc, style);
                while at < end {
                    let n = fits(dc, &self.text[at..end], (width - x - 2 * inset).max(1));
                    let range = at..at + n;
                    let w = extent(dc, &self.text[range.clone()]) + 2 * inset;
                    if x > 0 && x + w > width {
                        y += step;
                        x = 0;
                        continue;
                    }
                    self.runs.push(Run {
                        range,
                        style,
                        x,
                        y,
                        width: w,
                        tag,
                    });
                    at += n;
                    x += w + if is_tag { m.px(4) } else { 0 };
                    if at < end {
                        y += step;
                        x = 0;
                    }
                }
            }
        }
        for line in self.runs.chunk_by_mut(|a, b| a.y == b.y) {
            let w = line.last().map_or(0, |run| run.x + run.width);
            let extra = (width - w).max(0);
            let shift = match align {
                Alignment::Center => extra / 2,
                Alignment::Right => extra,
                _ => 0,
            };
            for run in line {
                run.x += shift;
            }
        }
        self.height = y + step;
    }
}

struct Block {
    data: Region,
    items: Vec<Item>,
    edges: Vec<i32>,
    heights: Vec<i32>,
    offset: Cell<i32>,
    scroll: Cell<Option<RECT>>,
    visible: RefCell<Vec<(usize, RECT)>>,
    enhanced: bool,
}
impl Block {
    fn new(data: Region, text: &[u16]) -> Option<Self> {
        if data.rows.is_empty()
            || data.cells.len() != data.columns.len() * data.rows.len()
            || data.cells.len() > 65_536
            || data.rows.len() > 8192
        {
            return None;
        }
        let mut items = Vec::with_capacity(data.cells.len());
        let mut total = 0;
        for range in &data.cells {
            let raw = text.get(range.clone())?;
            total += raw.len();
            if raw.len() > 8192 || total > 1_048_576 {
                return None;
            }
            items.push(Item {
                text: raw.to_vec(),
                ..Default::default()
            });
        }
        Some(Self {
            data,
            items,
            edges: vec![],
            heights: vec![],
            offset: Cell::new(0),
            scroll: Cell::new(None),
            visible: RefCell::new(Vec::new()),
            enhanced: false,
        })
    }
    fn kind(&self, n: usize) -> ColumnKind {
        if self.enhanced && n >= self.data.columns.len() {
            self.data.columns[n % self.data.columns.len()].1
        } else {
            ColumnKind::Text
        }
    }
    fn measure(&mut self, dc: HDC, m: &Metrics, width: i32) {
        let cols = &self.data.columns;
        let count = cols.len();
        self.enhanced = EXTENDED.get();
        let mut min = vec![m.px(72); count];
        let mut want = min.clone();
        let mut flexible = vec![true; count];
        for (n, item) in self.items.iter().enumerate().take(128 * count) {
            let c = n % count;
            let kind = self.kind(n);
            let preset = cols[c].2;
            if self.enhanced && preset != 0 {
                min[c] = m.px(i32::from(preset).clamp(72, 560));
                want[c] = min[c];
                flexible[c] = false;
                continue;
            }
            let extra = match kind {
                ColumnKind::Single => m.px(14),
                ColumnKind::Multi => m.px(18 * tags(&item.text, true).count() as i32),
                ColumnKind::Url => m.px(26),
                _ if n < count && self.enhanced => m.px(32),
                _ => 0,
            };
            let natural = item.natural_width(dc, m, kind);
            let required = (natural + 2 * m.pad + extra).min(m.px(420));
            want[c] = want[c].max(required);
            if n < count {
                min[c] = min[c].max(required.min(m.px(150)));
            }
        }
        let need: i32 = min.iter().sum();
        let total: i32 = want.iter().sum();
        let mut widths = want.clone();
        let mut remaining = width.max(need) - total;
        let grow = remaining > 0;
        let all_fixed = !flexible.contains(&true);
        let mut weights = vec![0; count];
        for i in 0..count {
            weights[i] = if grow && (flexible[i] || all_fixed) {
                want[i]
            } else if !grow {
                want[i] - min[i]
            } else {
                0
            };
        }
        let mut sum: i32 = weights.iter().sum();
        for i in 0..count {
            if sum == 0 {
                break;
            }
            let add = (i64::from(remaining) * i64::from(weights[i]) / i64::from(sum)) as i32;
            widths[i] += add;
            remaining -= add;
            sum -= weights[i];
        }
        self.edges = vec![0];
        for w in &widths {
            self.edges.push(self.edges.last().unwrap() + w);
        }
        self.offset.set(
            self.offset
                .get()
                .clamp(0, (self.edges[count] - width).max(0)),
        );
        self.heights.clear();
        for (r, row) in self.items.chunks_exact_mut(count).enumerate() {
            let mut height = m.line;
            for (c, item) in row.iter_mut().enumerate() {
                let kind = if self.enhanced && r > 0 {
                    cols[c].1
                } else {
                    ColumnKind::Text
                };
                let extra = if r == 0 && self.enhanced {
                    m.px(32)
                } else if kind == ColumnKind::Url {
                    m.px(26)
                } else {
                    0
                };
                item.measure(
                    dc,
                    m,
                    kind,
                    (widths[c] - m.pad * 2 - extra).max(m.px(12)),
                    cols[c].0,
                );
                if let Some(s) = &item.scene {
                    let scale = (m.px(25) as f32 / s.height).min(m.scale);
                    item.height = (s.height * scale).ceil() as i32;
                }
                height = height.max(item.height);
            }
            let gap = if r == 0 { m.head } else { m.gap };
            self.heights.push(height + 2 * gap + 1);
        }
        if self.edges[count] > width {
            *self.heights.last_mut().unwrap() += m.px(12);
        }
        self.heights[0] += m.px(4);
        self.visible.borrow_mut().clear();
        self.scroll.set(None);
    }
    fn cell_rect(&self, c: usize, row: RECT) -> RECT {
        let x = row.left - self.offset.get();
        RECT {
            left: x + self.edges[c],
            right: x + self.edges[c + 1],
            ..row
        }
    }
    fn start_x(&self, m: &Metrics, n: usize) -> i32 {
        m.pad
            + if self.enhanced && n < self.edges.len() - 1 {
                m.px(20)
            } else if self.kind(n) == ColumnKind::Url {
                m.px(26)
            } else {
                0
            }
    }
}

pub(super) struct Layout {
    blocks: Vec<Block>,
    metrics: Option<Metrics>,
    palette: Palette,
    typography: Typography,
    pub source: bool,
    pub stale: Cell<bool>,
    pub hover: Cell<Option<(usize, usize)>>,
    editing: Cell<Option<usize>>,
    mark: Cell<Option<Mark>>,
}
impl Layout {
    pub fn new(
        doc: &ReadingDocument,
        source: bool,
        palette: Palette,
        typography: Typography,
    ) -> Self {
        let mut this = Self {
            blocks: Vec::new(),
            metrics: None,
            palette,
            typography,
            source,
            stale: Cell::new(false),
            hover: Cell::new(None),
            editing: Cell::new(None),
            mark: Cell::new(None),
        };
        if source || doc.elements.tables.is_empty() {
            return this;
        }
        let text = doc.display.encode_utf16().collect::<Vec<_>>();
        for table in &doc.elements.tables {
            let region = Region {
                rows: table
                    .cells
                    .chunks_exact(table.columns)
                    .map(|row| row[0].start..row.last().unwrap().end)
                    .collect(),
                cells: table
                    .cells
                    .iter()
                    .map(|r| r.start..r.end.saturating_sub(1))
                    .collect(),
                columns: table
                    .alignments
                    .iter()
                    .zip(&table.kinds)
                    .zip(&table.widths)
                    .map(|((&a, &k), &w)| {
                        (
                            match a {
                                1 => Alignment::Center,
                                2 => Alignment::Right,
                                _ => Alignment::Left,
                            },
                            k,
                            w,
                        )
                    })
                    .collect(),
            };
            if let Some(mut block) = Block::new(region, &text) {
                for (item, cell) in block.items.iter_mut().zip(&block.data.cells) {
                    item.format_preview(&doc.spans, cell);
                    let i = doc
                        .elements
                        .figures
                        .partition_point(|f| f.range.start < cell.start);
                    if let Some(f) = doc.elements.figures.get(i).filter(|f| &f.range == cell) {
                        item.scene = Some(f.scene.clone());
                    }
                }
                this.blocks.push(block);
            }
        }
        this
    }
    pub fn update(&mut self, body: Option<&str>, palette: Palette, typography: Typography) {
        self.palette = palette;
        self.typography = typography;
        self.metrics = None;
        self.stale.set(false);
        self.hover.set(None);
        self.mark.set(None);
        let last = std::mem::take(&mut self.blocks);
        let Some(source) = body.filter(|s| s.contains('|')) else {
            return;
        };
        let regions = table_edit::regions(source);
        if regions.is_empty() {
            return;
        }
        let text = source.encode_utf16().collect::<Vec<_>>();
        let mut budget = 512;
        for (index, region) in regions.into_iter().enumerate() {
            if let Some(mut block) = Block::new(region, &text) {
                for item in &mut block.items {
                    item.format_source(&mut budget);
                }
                if let Some(previous) = last.get(index) {
                    block.offset.set(previous.offset.get());
                }
                self.blocks.push(block);
            }
        }
    }
    pub fn empty(&self) -> bool {
        self.blocks.is_empty()
    }
    pub(super) fn mark(&self, hwnd: HWND, start: &Hit, end: &Hit) -> bool {
        let a = (start.table, start.row, start.column);
        let b = (end.table, end.row, end.column);
        let mark = (start.row > 0 && end.row > 0).then_some(Mark {
            start: a.min(b),
            end: a.max(b),
            anchor: (start.field.start, start.field.end),
        });
        if self.mark.replace(mark) == mark {
            return false;
        }
        selection_changed(hwnd);
        true
    }
    fn mark_for(&self, range: &Range<usize>) -> Option<Mark> {
        if self.stale.get() || self.editing.get().is_some() {
            return None;
        }
        self.mark
            .get()
            .filter(|mark| mark.anchor == (range.start, range.end))
    }
    pub fn reflow(&mut self, edit: HWND) {
        let area = rect(edit);
        let width = area.right - area.left;
        if width < 32 || self.blocks.is_empty() {
            return;
        }
        let mut num = 0i32;
        let mut den = 0i32;
        send(
            edit,
            EM_GETZOOM,
            (&raw mut num) as usize,
            (&raw mut den) as isize,
        );
        let scale = unsafe { GetDpiForWindow(edit) }.max(96) as f32 / 96.0
            * if num > 0 && den > 0 {
                num as f32 / den as f32
            } else {
                1.
            };
        let metrics = Metrics::new(self.typography, self.palette, scale);
        unsafe {
            let dc = GetDC(Some(edit));
            if dc.is_invalid() {
                return;
            }
            let state = SaveDC(dc);
            for b in &mut self.blocks {
                b.measure(dc, &metrics, width);
            }
            let _ = RestoreDC(dc, state);
            ReleaseDC(Some(edit), dc);
        }
        // RichEdit does not recompute wrapped line indices while TOM is
        // frozen. Measure them outside the edit and then format in one batch.
        let counts: Vec<Vec<f32>> = self
            .blocks
            .iter()
            .map(|b| {
                b.data
                    .rows
                    .iter()
                    .map(|row| {
                        let first = send(edit, EM_EXLINEFROMCHAR, 0, row.start as isize);
                        let last = send(
                            edit,
                            EM_EXLINEFROMCHAR,
                            0,
                            row.end.saturating_sub(1) as isize,
                        );
                        (last - first + 1).max(1) as f32
                    })
                    .collect()
            })
            .collect();
        let applied = instant::present(edit, |doc| unsafe {
            let range = doc.Range(0, 0)?;
            for (b, counts) in self.blocks.iter().zip(&counts) {
                for ((row, &height), count) in b.data.rows.iter().zip(&b.heights).zip(counts) {
                    range.SetRange(row.start as i32, row.end.saturating_sub(1) as i32)?;
                    let para = range.GetPara()?;
                    para.SetSpaceBefore(0.)?;
                    para.SetSpaceAfter(0.)?;
                    para.SetLineSpacing(
                        tomLineSpaceExactly.0,
                        (height as f32 * 0.75 / scale / count).max(1.),
                    )?;
                }
            }
            Ok(())
        });
        if applied.is_ok() {
            let mut corrections = Vec::new();
            for (block, counts) in self.blocks.iter().zip(&counts) {
                for ((r, &wanted), &count) in block.data.rows.iter().zip(&block.heights).zip(counts)
                {
                    let real = position(edit, r.end).y - position(edit, r.start).y;
                    if real > 0 && (real - wanted).abs() > 2 {
                        let lines = (real as f32 * count / wanted as f32).round().max(1.);
                        corrections.push((r, wanted as f32 * 0.75 / scale / lines));
                    }
                }
            }
            if !corrections.is_empty() {
                let _ = instant::present(edit, |doc| unsafe {
                    for (r, spacing) in corrections {
                        doc.Range(r.start as i32, r.end.saturating_sub(1) as i32)?
                            .GetPara()?
                            .SetLineSpacing(tomLineSpaceExactly.0, spacing.max(1.))?;
                    }
                    Ok(())
                });
            }
        }
        self.metrics = applied.ok().map(|_| metrics);
    }
    pub fn scroll(&self, edit: HWND, p: POINT, amount: i32, track: bool) -> bool {
        let Some(m) = &self.metrics else { return false };
        for b in &self.blocks {
            if let Some(r) = b.scroll.get() {
                let span = r.right - r.left;
                let total = *b.edges.last().unwrap();
                let max = total - span;
                if max <= 0 {
                    continue;
                }
                let x = if track && inside(r, p) {
                    (((p.x - r.left) as i64 * total as i64) / span as i64) as i32 - span / 2
                } else if !track
                    && (inside(r, p) || b.visible.borrow().iter().any(|(_, r)| inside(*r, p)))
                {
                    b.offset.get() + m.px(amount)
                } else {
                    continue;
                };
                b.offset.set(x.clamp(0, max));
                unsafe {
                    let _ = InvalidateRect(Some(edit), None, false);
                }
                return true;
            }
        }
        false
    }
    fn at(&self, pos: usize) -> Option<RECT> {
        if self.stale.get() || self.metrics.is_none() {
            return None;
        }
        for b in &self.blocks {
            let n = b.data.cells.partition_point(|r| r.end < pos);
            if b.data.cells.get(n).is_none_or(|r| r.start > pos) {
                continue;
            }
            let cols = b.data.columns.len();
            if let Some((_, row)) = b.visible.borrow().iter().find(|(r, _)| *r == n / cols) {
                return Some(b.cell_rect(n % cols, *row));
            }
        }
        None
    }
    fn hit(&self, p: POINT) -> Option<Hit> {
        let m = self.metrics.as_ref()?;
        if self.stale.get() {
            return None;
        }
        for (table, b) in self.blocks.iter().enumerate() {
            for &(row, r) in b.visible.borrow().iter() {
                if !inside(r, p) {
                    continue;
                }
                let c = b
                    .edges
                    .partition_point(|x| *x <= p.x - r.left + b.offset.get())
                    .checked_sub(1)?;
                let cols = b.data.columns.len();
                if c >= cols {
                    return None;
                }
                let n = row * cols + c;
                let field = b.data.cells[n].clone();
                let rect = b.cell_rect(c, r);
                let item = &b.items[n];
                let x = p.x - rect.left - b.start_x(m, n);
                let y = p.y - rect.top - (rect.bottom - rect.top - item.height) / 2;
                let mut caret = field.start;
                let url = b.kind(n) == ColumnKind::Url
                    && (-m.px(26)..0).contains(&x)
                    && (p.y - (rect.top + rect.bottom) / 2).abs() <= m.line / 2;
                let mut glyph = url.then_some(field.start);
                if let Some((bounds, _)) = item.scene_rect(rect, b.data.columns[c].0, m) {
                    glyph = inside(bounds, p).then_some(field.start);
                } else if let Some(run) = item
                    .runs
                    .iter()
                    .min_by_key(|run| run.distance(x, y, m.line))
                {
                    let s = &item.text[run.range.clone()];
                    let inset = if run.tag.is_some() { m.px(7) } else { 0 };
                    let dx = x - run.x - inset;
                    let width = run.width - 2 * inset;
                    let mut n = if dx <= 0 {
                        0
                    } else if dx >= width {
                        s.len()
                    } else {
                        unsafe {
                            let dc = GetDC(None);
                            let old = SelectObject(dc, m.font(run.style).into());
                            let mut fit = 0;
                            let mut size = SIZE::default();
                            let _ = GetTextExtentExPointW(
                                dc,
                                PCWSTR(s.as_ptr()),
                                s.len() as i32,
                                dx,
                                Some(&mut fit),
                                None,
                                &mut size,
                            );
                            SelectObject(dc, old);
                            ReleaseDC(None, dc);
                            fit.max(0) as usize
                        }
                    };
                    if n > 0 && n < s.len() && (0xd800..=0xdbff).contains(&s[n - 1]) {
                        n -= 1;
                    }
                    let at = run.range.start + n;
                    caret += item.offsets.get(at).copied().unwrap_or(at);
                    if n < s.len()
                        && (0..width).contains(&dx)
                        && (run.y..run.y + m.line).contains(&y)
                    {
                        glyph = Some(caret);
                    }
                }
                return Some(Hit {
                    table,
                    row,
                    column: c,
                    field,
                    rect,
                    caret,
                    glyph,
                    url,
                    menu: self.source && b.enhanced && row == 0 && p.x > rect.right - m.px(24),
                });
            }
        }
        None
    }
    pub fn render(&self, edit: HWND, dc: HDC, selection: Range<usize>) {
        if self.stale.get() {
            return;
        }
        let Some(m) = &self.metrics else { return };
        let area = rect(edit);
        let first = send(
            edit,
            EM_LINEINDEX,
            send(edit, EM_GETFIRSTVISIBLELINE, 0, 0) as usize,
            0,
        )
        .max(0) as usize;
        let p = self.palette;
        let text = self.typography.ink(p.foreground, p.background);
        let state = unsafe { SaveDC(dc) };
        unsafe {
            IntersectClipRect(dc, area.left, area.top, area.right, area.bottom);
            SetBkMode(dc, TRANSPARENT);
        }
        let marked = self.mark_for(&selection);
        for (table, block) in self.blocks.iter().enumerate() {
            let mut visible = block.visible.borrow_mut();
            visible.clear();
            block.scroll.set(None);
            let count = block.data.columns.len();
            let last = block.data.rows.len() - 1;
            let editing = self
                .editing
                .get()
                .filter(|at| *at >= block.data.rows[0].start && *at < block.data.rows[last].end);
            let scroll = block.edges[count] > area.right - area.left;
            let start = block
                .data
                .rows
                .partition_point(|row| row.end <= first)
                .saturating_sub(1);
            for row in start..=last {
                let span = &block.data.rows[row];
                let top = position(edit, span.start).y;
                if top >= area.bottom {
                    break;
                }
                let end = position(edit, span.end).y;
                let bottom = if end > top {
                    end
                } else {
                    top + block.heights[row]
                };
                if bottom <= area.top {
                    continue;
                }
                let mut row_rect = RECT {
                    left: area.left,
                    right: area.right,
                    top,
                    bottom,
                };
                if row == 0 {
                    color_rect(
                        dc,
                        RECT {
                            bottom: top + m.px(4),
                            ..row_rect
                        },
                        p.background,
                    );
                    row_rect.top += m.px(4);
                }
                let fill = if row == 0 && m.dark {
                    mix(p.chrome, p.accent, 130)
                } else if m.dark || row == 0 && m.warm {
                    p.chrome
                } else {
                    p.background
                };
                let hover = self.hover.get() == Some((table, row));
                let fill = if row > 0 && hover && editing.is_none() {
                    mix(fill, p.foreground, 25)
                } else {
                    fill
                };
                color_rect(dc, row_rect, fill);
                if scroll && row == last {
                    row_rect.bottom -= m.px(12);
                    let bar = RECT {
                        top: row_rect.bottom,
                        bottom,
                        ..row_rect
                    };
                    block.scroll.set(Some(bar));
                    let span = bar.right - bar.left;
                    let ratio = span as f32 / block.edges[count] as f32;
                    let left = bar.left + (block.offset.get() as f32 * ratio) as i32;
                    let track = RECT {
                        left,
                        right: left + (span as f32 * ratio) as i32,
                        top: bar.top + m.px(3),
                        bottom: bar.bottom - m.px(3),
                    };
                    round(dc, track, m.px(6), mix(fill, p.foreground, 235));
                }
                visible.push((row, row_rect));
                let rule = if row == 0 {
                    mix(fill, p.foreground, 120)
                } else {
                    mix(fill, p.foreground, 55)
                };
                if row < last {
                    color_rect(
                        dc,
                        RECT {
                            top: row_rect.bottom - 1,
                            ..row_rect
                        },
                        rule,
                    );
                }
                let selection_cells = block
                    .data
                    .cells
                    .partition_point(|r| r.end < selection.start)
                    ..block
                        .data
                        .cells
                        .partition_point(|r| r.start <= selection.end);
                let rect_select = if !selection.is_empty()
                    && selection_cells.len() > 1
                    && span.start.max(selection.start) < span.end.min(selection.end)
                    && selection.start >= block.data.rows[0].start
                    && selection.end <= block.data.rows[last].end
                {
                    let a = selection_cells.start % count;
                    let b = (selection_cells.end - 1) % count;
                    Some(a.min(b)..=a.max(b))
                } else {
                    None
                };
                for col in 0..count {
                    let i = row * count + col;
                    let cell = block.cell_rect(col, row_rect);
                    if cell.left >= area.right || cell.right <= area.left {
                        continue;
                    }
                    let clip = unsafe { SaveDC(dc) };
                    unsafe {
                        IntersectClipRect(dc, cell.left, cell.top, cell.right, cell.bottom);
                    }
                    let sel = if let Some(mark) = &marked {
                        if mark.columns(table, row, count).contains(&col) {
                            0..usize::MAX
                        } else {
                            0..0
                        }
                    } else if let Some(columns) = &rect_select {
                        if columns.contains(&col) {
                            0..usize::MAX
                        } else {
                            0..0
                        }
                    } else {
                        selection.clone()
                    };
                    let field = &block.data.cells[i];
                    let input = editing == Some(field.start);
                    if !input && !sel.is_empty() && sel.start <= field.start && sel.end >= field.end
                    {
                        color_rect(dc, cell, mix(fill, p.accent, 130));
                    }
                    if row == 0 && col > 0 && (m.dark || m.warm || self.source) {
                        color_rect(
                            dc,
                            RECT {
                                right: cell.left + 1,
                                ..cell
                            },
                            if m.dark || m.warm { p.background } else { rule },
                        );
                    }
                    let header = row == 0 && block.enhanced;
                    let label = if header {
                        Some(match block.data.columns[col].1 {
                            ColumnKind::Text => "Aa",
                            ColumnKind::Single => "◉",
                            ColumnKind::Multi => "☰",
                            ColumnKind::Date => "◷",
                            ColumnKind::Url => "↗",
                        })
                    } else if block.kind(i) == ColumnKind::Url {
                        Some("↗")
                    } else {
                        None
                    };
                    if let Some(icon) = label {
                        m.set(dc, CODE);
                        let ink = if header {
                            mix(fill, p.secondary, 550)
                        } else {
                            p.accent
                        };
                        let x = cell.left + m.pad;
                        let y = (cell.top + cell.bottom) / 2;
                        if icon == "Aa" {
                            put(dc, x, y - m.line / 2, &[65, 97], ink);
                        } else {
                            symbol(dc, x, y, m, icon, ink);
                        }
                    }
                    if self.source && header {
                        symbol(
                            dc,
                            cell.right - m.px(19),
                            (cell.top + cell.bottom) / 2,
                            m,
                            "…",
                            mix(fill, p.secondary, if hover { 850 } else { 350 }),
                        );
                    }
                    if input {
                        unsafe {
                            let _ = RestoreDC(dc, clip);
                        }
                        continue;
                    }
                    let item = &block.items[i];
                    if let Some(s) = &item.scene
                        && let Some((bounds, scale)) =
                            item.scene_rect(cell, block.data.columns[col].0, m)
                    {
                        crate::viewer::render_print(
                            dc,
                            bounds,
                            s,
                            Palette {
                                background: fill,
                                ..p
                            },
                            (bounds.left as f32, bounds.top as f32),
                            scale,
                        );
                        unsafe {
                            let _ = RestoreDC(dc, clip);
                        }
                        continue;
                    }
                    for run in &item.runs {
                        m.set(dc, run.style);
                        let x = cell.left + block.start_x(m, i) + run.x;
                        let y = (cell.top + cell.bottom - item.height) / 2 + run.y;
                        let s = &item.text[run.range.clone()];
                        let mut fg = if run.style & LINK != 0 {
                            p.accent
                        } else {
                            text
                        };
                        let mut dx = 0;
                        if let Some(index) = run.tag {
                            let (back, ink) = tag_palette(m.dark, index);
                            fg = ink;
                            dx = m.px(7);
                            round(
                                dc,
                                RECT {
                                    left: x,
                                    top: y,
                                    right: x + run.width,
                                    bottom: y + m.line,
                                },
                                m.px(10),
                                back,
                            );
                        } else if run.style & (HIGHLIGHT | CODE) != 0
                            && block.kind(i) != ColumnKind::Date
                        {
                            let ink = if run.style & HIGHLIGHT != 0 {
                                super::highlight_ink(p)
                            } else {
                                p.chrome
                            };
                            color_rect(
                                dc,
                                RECT {
                                    left: x,
                                    right: x + run.width,
                                    top: y,
                                    bottom: y + m.line,
                                },
                                ink,
                            );
                        }
                        if sel.start > field.start || sel.end < field.end {
                            let index = |i: usize| {
                                let pos = i.saturating_sub(field.start);
                                let at = if item.offsets.is_empty() {
                                    pos
                                } else {
                                    item.offsets.partition_point(|v| *v < pos)
                                };
                                at.saturating_sub(run.range.start).min(s.len())
                            };
                            let a = index(sel.start);
                            let b = index(sel.end);
                            if b > a {
                                color_rect(
                                    dc,
                                    RECT {
                                        left: x + dx + extent(dc, &s[..a]),
                                        right: x + dx + extent(dc, &s[..b]),
                                        top: y,
                                        bottom: y + m.line,
                                    },
                                    mix(fill, p.accent, 255),
                                );
                            }
                        }
                        put(dc, x + dx, y, s, fg);
                    }
                    unsafe {
                        let _ = RestoreDC(dc, clip);
                    }
                }
                if m.dark || m.warm {
                    let r = RECT { bottom, ..row_rect };
                    if m.warm {
                        color_rect(
                            dc,
                            RECT {
                                right: r.left + 1,
                                ..r
                            },
                            p.separator,
                        );
                        color_rect(
                            dc,
                            RECT {
                                left: r.right - 1,
                                ..r
                            },
                            p.separator,
                        );
                    }
                    if row == 0 {
                        corners(dc, r, true, m, p);
                    }
                    if row == last {
                        corners(dc, r, false, m, p);
                    }
                }
            }
            if editing.is_some() && !visible.is_empty() {
                // The original table frame uses a one-pixel inset outline.
                // Never move the text or introduce an extra focus fill.
                let top = position(edit, block.data.rows[0].start).y + m.px(4);
                let end = position(edit, block.data.rows[last].end).y;
                let bottom = if end > top {
                    end
                } else {
                    top + block.heights.iter().sum::<i32>() - m.px(4)
                };
                let diameter = m.px(if m.dark {
                    28
                } else if m.warm {
                    10
                } else {
                    16
                });
                unsafe {
                    let old_pen = SelectObject(dc, GetStockObject(DC_PEN));
                    let old_brush = SelectObject(dc, GetStockObject(NULL_BRUSH));
                    SetDCPenColor(
                        dc,
                        bgr(mix(
                            if m.dark { p.chrome } else { p.background },
                            p.accent,
                            260,
                        )),
                    );
                    let _ = RoundRect(dc, area.left, top, area.right, bottom, diameter, diameter);
                    SelectObject(dc, old_brush);
                    SelectObject(dc, old_pen);
                }
            }
        }
        unsafe {
            let _ = RestoreDC(dc, state);
        }
    }
}

fn corners(dc: HDC, r: RECT, top: bool, m: &Metrics, p: Palette) {
    let radius = m
        .px(if m.dark { 14 } else { 5 })
        .min((r.bottom - r.top) / 2);
    for k in 0..radius {
        let y = if top { r.top + k } else { r.bottom - k - 1 };
        let x = (radius as f32
            - ((radius * radius) as f32 - (radius as f32 - k as f32 - 0.5).powi(2)).sqrt())
        .round() as i32;
        let line = RECT {
            top: y,
            bottom: y + 1,
            ..r
        };
        color_rect(
            dc,
            RECT {
                right: r.left + x,
                ..line
            },
            p.background,
        );
        color_rect(
            dc,
            RECT {
                left: r.right - x,
                ..line
            },
            p.background,
        );
        if m.warm {
            if k == 0 {
                color_rect(
                    dc,
                    RECT {
                        left: r.left + x,
                        right: r.right - x,
                        ..line
                    },
                    p.separator,
                );
            } else {
                color_rect(
                    dc,
                    RECT {
                        left: r.left + x,
                        right: r.left + x + 1,
                        ..line
                    },
                    p.separator,
                );
                color_rect(
                    dc,
                    RECT {
                        left: r.right - x - 1,
                        right: r.right - x,
                        ..line
                    },
                    p.separator,
                );
            }
        }
    }
}

fn put(dc: HDC, x: i32, y: i32, s: &[u16], color: u32) {
    unsafe {
        SetTextColor(dc, bgr(color));
        let _ = TextOutW(dc, x, y, s);
    }
}
fn color_rect(dc: HDC, r: RECT, color: u32) {
    unsafe {
        SetDCBrushColor(dc, bgr(color));
        FillRect(dc, &r, HBRUSH(GetStockObject(DC_BRUSH).0));
    }
}
fn round(dc: HDC, r: RECT, radius: i32, color: u32) {
    unsafe {
        SetDCBrushColor(dc, bgr(color));
        let brush = SelectObject(dc, GetStockObject(DC_BRUSH));
        let pen = SelectObject(dc, GetStockObject(NULL_PEN));
        let _ = RoundRect(dc, r.left, r.top, r.right + 1, r.bottom + 1, radius, radius);
        SelectObject(dc, pen);
        SelectObject(dc, brush);
    }
}
fn tag_palette(dark: bool, i: usize) -> (u32, u32) {
    let colors = if dark {
        [
            (0x26333e, 0xa2bed4),
            (0x24352c, 0x93c4ab),
            (0x362f23, 0xd1b78d),
            (0x2f2a39, 0xbeb0d6),
            (0x38272b, 0xd69fa8),
        ]
    } else {
        [
            (0xebf1f6, 0x3b5870),
            (0xeaf3ed, 0x376148),
            (0xf6efe3, 0x785932),
            (0xf1edf6, 0x5d4b73),
            (0xf6eaec, 0x7e444d),
        ]
    };
    colors[i]
}

// Symbol coverage varies across Windows fonts. Draw the small column marks
// explicitly so the clock, selection state and menu never become tofu.
fn symbol(dc: HDC, x: i32, y: i32, m: &Metrics, shape: &str, ink: u32) {
    unsafe {
        let state = SaveDC(dc);
        SelectObject(dc, GetStockObject(DC_PEN));
        SelectObject(dc, GetStockObject(NULL_BRUSH));
        SetDCPenColor(dc, bgr(ink));
        let dx = |n| x + m.px(n);
        let dy = |n| y + m.px(n);
        let stroke = |a, b, c, d| {
            let _ = MoveToEx(dc, dx(a), dy(b), None);
            let _ = LineTo(dc, dx(c), dy(d));
        };
        match shape {
            "◷" | "◉" => {
                let _ = Ellipse(dc, dx(1), dy(-5), dx(12), dy(6));
                if shape == "◷" {
                    stroke(6, -3, 6, 0);
                    stroke(6, 0, 10, 0);
                } else {
                    round(
                        dc,
                        RECT {
                            left: dx(4),
                            right: dx(8),
                            top: dy(-2),
                            bottom: dy(2),
                        },
                        m.px(4),
                        ink,
                    );
                }
            }
            "☰" => {
                for offset in [-3, 0, 3] {
                    stroke(1, offset, 12, offset);
                }
            }
            "↗" => {
                stroke(2, 4, 11, -5);
                stroke(5, -5, 12, -5);
                stroke(11, -5, 11, 2);
            }
            _ => {
                for n in [1, 5, 9] {
                    color_rect(
                        dc,
                        RECT {
                            left: dx(n),
                            right: dx(n + 2),
                            top: dy(-1),
                            bottom: dy(1),
                        },
                        ink,
                    );
                }
            }
        }
        let _ = RestoreDC(dc, state);
    }
}

#[cfg(test)]
#[test]
fn mixed_grid_styles_follow_visible_utf16_units() {
    let source = "前 [**甲🌊**](a.md) 与 [乙](b.md) ~~删~~ `示例`";
    let mut item = Item {
        text: source.encode_utf16().collect(),
        ..Default::default()
    };
    item.format_source(&mut 1);
    assert_eq!(
        String::from_utf16_lossy(&item.text),
        "前 甲🌊 与 乙 删 示例"
    );
    for (label, expected) in [
        ("前", 0),
        ("甲🌊", LINK | STRONG),
        ("与", 0),
        ("乙", LINK),
        ("删", STRIKE),
        ("示例", CODE),
    ] {
        let start = source[..source.find(label).unwrap()].encode_utf16().count();
        let at = item.offsets.iter().position(|&p| p == start).unwrap();
        for i in 0..label.encode_utf16().count() {
            assert_eq!(item.style_at(at + i), expected, "{label}");
            assert_eq!(item.offsets[at + i], start + i);
        }
    }
}

#[cfg(test)]
#[test]
fn grid_preview_targets_only_the_painted_link_under_the_pointer() {
    use crate::markdown::{Target, target_at};
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("links.md");
    std::fs::write(
        &path,
        "| 说明 |\n| :---: |\n| 前🌊[**甲**](a.md)与[乙](b.md)[丙](c.md) |",
    )
    .unwrap();
    let doc = ReadingDocument::open(&path).unwrap();
    let prefs = super::Preferences::default();
    let mut layout = Layout::new(&doc, false, prefs.theme.palette(false), prefs.typography());
    layout.metrics = Some(Metrics::new(layout.typography, layout.palette, 1.));
    let m = layout.metrics.as_ref().unwrap();
    let block = &mut layout.blocks[0];
    let dc = unsafe { CreateCompatibleDC(None) };
    assert!(!dc.is_invalid());
    block.measure(dc, m, 480);
    let item = &block.items[1];
    let row = RECT {
        left: 24,
        right: 504,
        top: 20,
        bottom: 20 + block.heights[1],
    };
    block.visible.borrow_mut().push((1, row));
    let text_x = row.left + block.start_x(m, 1);
    let y = (row.top + row.bottom) / 2;
    let runs = &item.runs;
    assert_eq!(
        runs.iter().map(|r| r.style).collect::<Vec<_>>(),
        [0, LINK | STRONG, 0, LINK]
    );
    for pair in runs.windows(2) {
        assert_eq!(pair[0].x + pair[0].width, pair[1].x);
    }
    let [prefix, a, plain, bc] = std::array::from_fn(|i| text_x + runs[i].x);
    m.set(dc, LINK);
    let c = bc + extent(dc, &['乙' as u16]);
    unsafe {
        let _ = DeleteDC(dc);
    }
    let target = |x| {
        let pos = layout.hit(POINT { x, y })?.glyph?;
        match target_at(&doc.elements, pos)? {
            Target::Link(href) => Some(href),
            _ => None,
        }
    };
    assert_eq!(target(prefix), None);
    assert_eq!(target(a), Some("a.md"));
    assert_eq!(target(plain), None);
    assert_eq!(target(bc), Some("b.md"));
    assert_eq!(target(c), Some("c.md"));
    for (x, y) in [(prefix - 1, y), (a, row.top + 1), (row.right - 1, y)] {
        assert_eq!(layout.hit(POINT { x, y }).unwrap().glyph, None);
    }
}

#[cfg(test)]
#[test]
fn inline_grid_hit_copy_scroll_and_live_undo() -> windows::core::Result<()> {
    use super::{Preferences, View};
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("单元格.md");
    let source = "---\nlitemark_tables:\n  0:\n    columns:\n      任务: {type: text, width: 144}\n      状态: {type: multi_select, width: 152}\n      日期: {type: date, width: 172}\n      换算: {type: text, width: 145}\n---\n\n| 任务 | 状态 | 日期 | 换算 |\n| --- | --- | :---: | ---: |\n| **甲🌊** | 早, 晚 | 2026-12-29 | $x^2$ |\n| 换行很长的一段说明文字应该留在当前列中 | 早 | 2026-12-30 | $x^3$ |\n\n不遮挡尾段";
    std::fs::write(&path, source).unwrap();
    let doc = ReadingDocument::open(&path).unwrap();
    let prefs = Preferences::default();
    crate::host::with_window(|parent, _| unsafe {
        SetWindowPos(
            parent,
            None,
            0,
            0,
            544,
            890,
            SWP_NOMOVE | SWP_NOACTIVATE | SWP_NOZORDER,
        )?;
        let saved = EXTENDED.get();
        extended(true);
        let paint = |hwnd: HWND| {
            let dc = CreateCompatibleDC(None);
            assert!(!dc.is_invalid());
            SendMessageW(
                hwnd,
                WM_PRINTCLIENT,
                Some(WPARAM(dc.0 as usize)),
                Some(LPARAM(PRF_CLIENT as isize)),
            );
            let _ = DeleteDC(dc);
        };
        let preview = View::prepare(parent, &doc, false, prefs)?;
        let hwnd = preview.handle();
        preview.show(parent, &doc);
        paint(hwnd);
        let cells = &doc.elements.tables[0].cells;
        let start = field(hwnd, cells[4].start).expect("first displayed cell");
        let last = field(hwnd, cells[9].start).expect("following row");
        let second = field(hwnd, cells[8].start).unwrap();
        assert_eq!(start.left, second.left);
        assert!(second.bottom - second.top > start.bottom - start.top);
        assert_eq!(start.bottom, last.top);
        assert!(position(hwnd, doc.elements.tables[0].range.end).y >= last.bottom);
        // Cell boundaries stay on one vertical line irrespective of centered
        // labels, wrapped lines and which glyph is nearest a divider.
        for row in cells.as_chunks::<4>().0 {
            let one = field(hwnd, row[0].start).unwrap();
            let two = field(hwnd, row[1].start).unwrap();
            assert_eq!((one.right, two.left), (start.right, start.right));
            let y = (one.top + one.bottom) / 2;
            for (x, col) in [(one.right - 1, 0), (one.right, 1)] {
                assert_eq!(hit(hwnd, POINT { x, y }).unwrap().column, col);
            }
        }
        let event = |msg: u32, p: POINT, w: usize| {
            SendMessageW(
                hwnd,
                msg,
                Some(WPARAM(w)),
                Some(LPARAM(((p.y << 16) | (p.x & 65535)) as isize)),
            );
        };
        let point = |r: RECT| POINT {
            x: r.left + 14,
            y: (r.top + r.bottom) / 2,
        };
        event(WM_LBUTTONDOWN, point(start), 0);
        assert_eq!(preview.selection(), cells[4].start..cells[4].end - 1);
        event(WM_MOUSEMOVE, point(last), 1);
        event(WM_LBUTTONUP, point(last), 0);
        assert_eq!(
            copy(hwnd, preview.selection()).unwrap(),
            "甲🌊\t早, 晚\r\n换行很长的一段说明文字应该留在当前列中\t早"
        );
        let mut p = point(last);
        ClientToScreen(hwnd, &mut p).ok()?;
        event(WM_MOUSEHWHEEL, p, 1920 << 16);
        paint(hwnd);
        let math = field(hwnd, cells[7].start).unwrap();
        assert_eq!(math.right, rect(hwnd).right);
        assert_eq!(hit(hwnd, point(math)).unwrap().column, 3);
        assert!(
            preview.rules.layout.borrow().blocks[0].items[7]
                .scene
                .is_some()
        );
        drop(preview);

        let mut view = View::prepare(parent, &doc, true, prefs)?;
        view.show(parent, &doc);
        view.set_instant(true)?;
        let hwnd = view.handle();
        paint(hwnd);
        let raw = view.content()?;
        let bold = table_edit::cell(&raw, 0, 1, 0).unwrap();
        let area = field(hwnd, bold.range.start).unwrap();
        let drag = |msg, x| {
            let y = (area.top + area.bottom) / 2;
            send(hwnd, msg, 0, ((y << 16) | x) as isize);
        };
        drag(WM_LBUTTONDOWN, area.right - 1);
        assert_eq!(view.selection(), bold.range);
        drag(WM_MOUSEMOVE, area.left + 1);
        drag(WM_LBUTTONUP, area.left + 1);
        let text = bold.range.start + 2..bold.range.end - 2;
        assert_eq!(
            view.selection(),
            text,
            "reverse drag excludes both bold markers"
        );
        view.apply_edit(justmd_native::commands::Edit {
            range: text.clone(),
            selection: text.start..text.start + 1,
            text: "乙".into(),
        })?;
        assert_eq!(view.content()?, raw.replace("**甲🌊**", "**乙**"));
        view.undo(false);
        assert_eq!(view.content()?, raw);
        view.refresh_overlay(raw.clone())?;
        paint(hwnd);
        let active = table_edit::cell(&raw, 0, 1, 1).unwrap();
        let target = field(hwnd, active.range.start).unwrap();
        let typed = hit(hwnd, point(target)).unwrap();
        assert_eq!(typed.field, active.range);
        assert_eq!(typed.row, 1);
        assert!(
            view.rules.layout.borrow().blocks[0].items[7]
                .scene
                .is_some()
        );
        view.set_selection(active.range.start..active.range.start);
        send(hwnd, WM_IME_STARTCOMPOSITION, 0, 0);
        send(hwnd, WM_IME_ENDCOMPOSITION, 0, 0);
        assert_eq!(view.content()?, raw);
        paint(hwnd);
        assert_eq!(hit(hwnd, point(target)).unwrap().field, active.range);
        let change = table_edit::edit(
            &raw,
            typed.field.start,
            table_edit::Action::Choose("早, 新🌊"),
        )
        .unwrap();
        view.apply_edit(change)?;
        changed(hwnd);
        assert!(hit(hwnd, point(target)).is_none());
        view.refresh_overlay(view.content()?)?;
        paint(hwnd);
        let changed = view.content()?;
        assert_eq!(changed.matches("新🌊").count(), 2);
        view.undo(false);
        view.refresh_overlay(view.content()?)?;
        assert_eq!(view.content()?, raw);
        view.set_instant(false)?;
        assert!(view.rules.layout.borrow().empty());
        view.undo(true);
        assert_eq!(view.content()?, changed);
        extended(saved);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), source);
        Ok(())
    })
}
