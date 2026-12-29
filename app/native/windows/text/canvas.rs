//! The RichEdit story remains the sole source for hit testing, IME, selection
//! and history. Paper and embedded figures use its actual line coordinates.
use super::*;
use crate::{
    host,
    preferences::{WIDTH, WIDTHS, registry},
};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
};
use windows::{Win32::Graphics::Gdi::*, core::w};
mod lettering;
mod media;
pub(crate) use lettering::release_strip;
mod code;
mod tint;

pub(crate) const PAPER: u16 = 295;
const RESIZE: u16 = 294;
pub(super) const CHECKBOX: u32 = 1 << 25;
thread_local! {
    static SHEET:Cell<bool>=Cell::new(!cfg!(test) && registry::read(registry::KEY,w!("Paper"))==Some(1));
    static PRESET:Cell<u32>=Cell::new(registry::read(registry::KEY,w!("WidthPreset")).filter(|v|WIDTHS.contains(v)).unwrap_or(760));
    static VIEWS:RefCell<HashMap<usize,Rc<Canvas>>>=RefCell::new(HashMap::new());
}
pub(crate) fn paper() -> bool {
    SHEET.get()
}

pub(crate) fn canvas_command(window: HWND, cmd: u16, tag: isize, prefs: &mut Preferences) -> bool {
    if let Some(value) = cmd.checked_sub(WIDTH).and_then(|i| WIDTHS.get(i as usize)) {
        PRESET.set(*value);
        registry::write(w!("WidthPreset"), *value);
    }
    match cmd {
        PAPER => {
            SHEET.set(!paper());
            registry::write(w!("Paper"), paper() as u32);
        }
        RESIZE => {
            let width = if tag < 0 {
                PRESET.get()
            } else {
                tag.clamp(240, 2200) as u32
            };
            prefs.width = width;
            unsafe {
                SetWindowLongPtrW(window, GWLP_USERDATA, width as isize);
            }
            registry::write(w!("Width"), width);
        }
        _ => return false,
    }
    if let Ok(edit) = reader(window) {
        resize(window, edit);
        unsafe {
            let _ = InvalidateRect(Some(edit), None, true);
            let _ = PostMessageW(
                Some(window),
                host::COMMAND,
                WPARAM(host::REFLOW as usize),
                LPARAM(0),
            );
        }
    }
    true
}

pub(super) struct Area {
    pub left: i32,
    pub right: i32,
    edge: i32,
    end: i32,
    cap: i32,
}
pub(super) fn area(client: i32, width: u32, dpi: i32) -> Area {
    geometry(client, width, dpi, host::navigation::has_workspace())
}
fn geometry(client: i32, width: u32, dpi: i32, workspace: bool) -> Area {
    let px = |n: i32| (n * dpi + 48) / 96;
    let (start, end) = if client >= px(768) {
        (if workspace { 256 } else { 56 }, 56)
    } else if client >= px(640) {
        (16, 56)
    } else {
        (16, 16)
    };
    let left = px(start)
        .min(client / 4 + if workspace { px(64) } else { 0 })
        .min(client / 2);
    let cap = (client - left - px(end).min(client / 4)).max(1);
    let sheet = if width == 0 {
        cap
    } else {
        cap.min(px(width as i32))
    };
    let edge = left + (cap - sheet) / 2;
    let padding = px(if client < px(640) { 28 } else { 48 }).min(sheet / 4);
    Area {
        left: edge + padding,
        right: edge + sheet - padding,
        edge,
        end: edge + sheet,
        cap,
    }
}

// Absolute line heights (twips), independent of the font's internal leading.
pub(super) fn metrics(flags: u32, typo: Typography) -> (i32, i32) {
    let level = (flags & 7) as usize;
    if flags & justmd_native::ALERT_TITLE != 0 {
        return (25 * 15, 0);
    }
    if let Some(h) = custom::heading(level) {
        let gap = if level == 1 { 18 } else { 10 };
        return (
            h.height() * 15,
            (gap + if h.rule() == 0 {
                0
            } else {
                h.rule() + if level == 1 { 8 } else { 6 }
            }) * 15,
        );
    }
    if level != 0 {
        return ((25 - level as i32) * 15, 10 * 15);
    }
    if flags & BLOCK_CODE != 0 {
        return (22 * 15, 0);
    }
    let height = (225 * typo.spacing + 50) / 100;
    (
        height,
        if (flags >> LIST_DEPTH_SHIFT) & 15 != 0 {
            0
        } else {
            typo.gap
        },
    )
}
#[derive(Clone, Copy)]
enum Mark {
    Heading(usize, usize),
    Line(usize, bool),
    Inline(usize, bool),
    Quote(u32),
    Rule,
    Task(bool),
    Bullet,
}
fn inline_marks(marks: &mut Vec<(usize, Mark)>, flags: u32, start: usize, n: usize) {
    if flags & (CODE | justmd_native::HIGHLIGHT) != 0
        && flags & (justmd_native::MARKER | BLOCK_CODE) == 0
        && n > 0
    {
        marks.push((
            start,
            Mark::Inline(n, flags & justmd_native::HIGHLIGHT != 0),
        ));
    }
    if flags & (LINK | justmd_native::UNDERLINE) != 0
        && flags & (justmd_native::MARKER | justmd_native::REFERENCE) == 0
        && n > 0
    {
        marks.push((start, Mark::Line(n, flags & LINK == 0)));
    }
}
#[derive(Clone, Copy)]
enum Drag {
    Width(i32, i32, i32),
    Scroll(i32, i32),
}
struct Canvas {
    page: Option<justmd_native::windowed::Page>,
    seek: Cell<Option<i32>>,
    wheel: Cell<i32>,
    selection: RefCell<Option<PagingSelection>>,
    palette: Cell<Palette>,
    size: Cell<u32>,
    source: bool,
    drag: Cell<Option<Drag>>,
    hover: Cell<i32>,
    marks: RefCell<Vec<(usize, Mark)>>,
    media: RefCell<media::Objects>,
    typeface: lettering::Lettering,
    code: code::Blocks,
    editing: Cell<bool>,
    stale: Cell<bool>,
}
fn view(edit: HWND) -> Option<Rc<Canvas>> {
    VIEWS.with_borrow(|map| map.get(&(edit.0 as usize)).cloned())
}
pub(super) fn attach(
    edit: HWND,
    doc: &ReadingDocument,
    source: bool,
    prefs: Preferences,
) -> Result<()> {
    let mut marks = vec![];
    let palette = prefs.theme.palette(prefs.system_dark());
    if !source {
        let mut pos = 0;
        for line in doc.display.split_inclusive('\n') {
            let n = doc.spans.partition_point(|s| s.start <= pos);
            let flags = if n > 0 { doc.spans[n - 1].flags } else { 0 };
            let length = line.encode_utf16().count();
            let mark = if matches!(flags & 7, 1..=3) {
                Some(Mark::Heading(
                    (flags & 7) as usize,
                    length.saturating_sub(2),
                ))
            } else if flags & QUOTE != 0 {
                Some(Mark::Quote(flags))
            } else if line == "────────\n" {
                Some(Mark::Rule)
            } else if (flags >> LIST_DEPTH_SHIFT) & 15 != 0 && line.starts_with(['☑', '☐']) {
                Some(Mark::Task(line.starts_with('☑')))
            } else {
                None
            };
            if let Some(k) = mark {
                marks.push((pos, k));
            }
            pos += length;
        }
        for span in &doc.spans {
            inline_marks(&mut marks, span.flags, span.start, span.len);
        }
        marks.sort_by_key(|m| m.0);
    }
    let typeface = lettering::Lettering::default();
    if !source {
        typeface.prefixes(
            marks
                .iter()
                .filter_map(|&(at, mark)| matches!(mark, Mark::Task(_)).then_some((at, at + 3)))
                .collect(),
        );
        typeface.exclude(
            doc.elements
                .tables
                .iter()
                .map(|t| t.range.clone())
                .chain(doc.elements.figures.iter().map(|f| f.range.clone()))
                .chain(doc.elements.code_blocks.iter().map(|b| b.range.clone()))
                .chain(doc.elements.images.iter().map(|i| i.range.clone()))
                .collect(),
        );
    }
    let data = Canvas {
        page: doc.page().cloned(),
        seek: Cell::new(None),
        wheel: Cell::new(0),
        selection: RefCell::new(None),
        code: code::Blocks::new(doc, source),
        typeface,
        editing: Cell::new(false),
        stale: Cell::new(false),
        palette: Cell::new(palette),
        size: Cell::new(prefs.size),
        source,
        drag: Cell::new(None),
        hover: Cell::new(0),
        marks: RefCell::new(marks),
        media: RefCell::new(media::Objects::new(doc, source, palette)),
    };
    unsafe {
        SetWindowSubclass(edit, Some(proc), 39, 0).ok()?;
    }
    VIEWS.with_borrow_mut(|map| map.insert(edit.0 as usize, Rc::new(data)));
    Ok(())
}
impl View {
    #[cfg(test)]
    pub(crate) fn sample_width_drag(&self, side: i32) {
        let data = view(self.edit).unwrap();
        let area = bounds(self.edit);
        let x = if side < 0 { area.edge } else { area.end };
        data.drag
            .set((side != 0).then_some(Drag::Width(x, area.end - area.edge, side)));
    }
    pub(crate) fn invalidate_projection(&mut self) {
        self.overlay_stale = self.instant();
        grid::changed(self.edit);
        if self.overlay_stale
            && let Some(data) = view(self.edit)
        {
            data.stale.set(true);
            data.code.press.set(None);
        }
    }
}
pub(super) fn update_editor(edit: HWND, model: Option<&crate::instant::Overlay>) {
    let Some(data) = view(edit) else { return };
    data.editing.set(model.is_some());
    data.code.update(model);
    let mut marks = vec![];
    if let Some(model) = model {
        let spans = model.spans(0..model.len);
        let mut prefixes = HashMap::new();
        let mut units = model.raw().encode_utf16();
        let mut cursor = 0;
        let mut previous = None;
        for span in spans {
            let f = span.flags;
            if f & (justmd_native::MARKER
                | justmd_native::BULLET_MARKER
                | justmd_native::TASK_MARKER)
                != 0
            {
                let para = model.paragraphs(span.start..span.start);
                if span.start == para.start || f & justmd_native::TASK_MARKER != 0 {
                    let extra = usize::from(
                        f & (justmd_native::BULLET_MARKER | justmd_native::TASK_MARKER) != 0,
                    );
                    prefixes.insert(para.start, span.start + span.length + extra);
                }
            }
            if f & (QUOTE | 7) != 0 {
                let para = model.paragraphs(span.start..span.start);
                if previous != Some(para.start) {
                    if f & QUOTE != 0 {
                        let title = model
                            .spans(para.clone())
                            .iter()
                            .filter(|s| {
                                s.flags & justmd_native::MARKER == 0 && s.flags & QUOTE != 0
                            })
                            .max_by_key(|s| {
                                (
                                    s.flags & justmd_native::ALERT_TITLE != 0,
                                    justmd_native::quote_depth(s.flags),
                                )
                            });
                        if let Some(t) = title {
                            marks.push((para.start, Mark::Quote(t.flags)));
                        }
                    } else if f & 7 <= 3 {
                        marks.push((
                            para.start,
                            Mark::Heading((f & 7) as usize, para.len().saturating_sub(2)),
                        ));
                    }
                    previous = Some(para.start);
                }
            }
            if f & justmd_native::TASK_MARKER != 0 && span.length == 3 && span.start >= cursor {
                let done = units.nth(span.start + 1 - cursor) != Some(32);
                cursor = span.start + 2;
                marks.push((span.start, Mark::Task(done)));
            }
            if f & justmd_native::DIVIDER != 0 {
                marks.push((span.start, Mark::Rule));
            }
            if f & justmd_native::BULLET_MARKER != 0 {
                marks.push((span.start, Mark::Bullet));
            }
            inline_marks(&mut marks, f, span.start, span.length);
        }
        marks.sort_by_key(|m| m.0);
        data.typeface.prefixes(prefixes);
    }
    data.marks.replace(marks);
    let media = data.media.borrow().instant(model, data.palette.get());
    media.layout(edit, data.size.get());
    data.media.replace(media);
    data.stale.set(false);
}
pub(super) fn theme(edit: HWND, palette: Palette) {
    if let Some(data) = view(edit) {
        data.palette.set(palette);
    }
}
pub(super) fn reflow(edit: HWND, size: u32) {
    if let Some(data) = view(edit) {
        data.size.set(size);
        if !data.stale.get() {
            data.media.borrow().layout(edit, size);
        }
    }
}

fn position(edit: HWND, index: usize) -> POINT {
    let mut p = POINT::default();
    send(edit, WM_USER + 38, (&raw mut p) as usize, index as isize);
    p
}
fn column(edit: HWND) -> RECT {
    let mut r = RECT::default();
    send(edit, EM_GETRECT, 0, (&raw mut r) as isize);
    r
}
pub(super) fn fill(dc: HDC, r: RECT, rgb: u32) {
    if r.left >= r.right || r.top >= r.bottom {
        return;
    }
    unsafe {
        SetDCBrushColor(dc, bgr(rgb));
        FillRect(dc, &r, HBRUSH(GetStockObject(DC_BRUSH).0));
    }
}
fn client(edit: HWND) -> RECT {
    let mut r = RECT::default();
    let _ = unsafe { GetClientRect(edit, &mut r) };
    r
}
fn bounds(edit: HWND) -> Area {
    unsafe {
        let parent = GetParent(edit).unwrap_or_default();
        area(
            client(edit).right,
            GetWindowLongPtrW(parent, GWLP_USERDATA) as u32,
            GetDpiForWindow(edit) as i32,
        )
    }
}
fn scroll(edit: HWND) -> (i32, i32) {
    let mut pos = POINT::default();
    send(edit, EM_GETSCROLLPOS, 0, (&raw mut pos) as isize);
    let body = column(edit);
    let height = (body.bottom - body.top).max(1);
    let end = position(edit, text_length(edit).max(0) as usize);
    let total = (end.y + pos.y - body.top + 24).max(height);
    (pos.y, total)
}

impl Canvas {
    fn page_scroll(&self, offset: i32, total: i32, viewport: i32) -> (i32, i32) {
        let Some(page) = &self.page else {
            return (offset, total);
        };
        // The thumb represents the whole document. Only the local window
        // needs real line heights from the text engine.
        let range = page.range();
        let start = page.fraction(range.start);
        let end = page.fraction(range.end);
        let all = (total as f64 / (end - start).max(0.000001))
            .clamp(viewport as f64 + 1., i32::MAX as f64) as i32;
        let maximum = all - viewport;
        let pos = if let Some(drag) = self.seek.get() {
            (drag as i64 * maximum as i64 / 1_000_000) as i32
        } else {
            ((start * all as f64) as i32)
                .saturating_add(offset)
                .clamp(0, maximum)
        };
        (pos, all)
    }
    fn paint(&self, edit: HWND, dc: HDC) {
        let p = self.palette.get();
        let body = column(edit);
        let a = bounds(edit);
        let client = client(edit);
        let dpi = unsafe { GetDpiForWindow(edit) }.max(1) as i32;
        let px = |i: i32| (i * dpi + 48) / 96;
        let scale = dpi as f32 / 96. * self.size.get() as f32 / 15.;
        let saved = unsafe { SaveDC(dc) };
        if saved == 0 {
            return;
        }
        let (offset, total) = scroll(edit);
        let top = px(host::navigation::bar_height(unsafe {
            GetParent(edit).unwrap_or_default()
        }));
        // RichEdit can paint the last visible line below EM_GETRECT.
        // Clear only its overflow, before the paper edge and desk are
        // painted. The selection and text below share the same clip.
        fill(
            dc,
            RECT {
                top: body.bottom,
                bottom: client.bottom,
                ..body
            },
            p.background,
        );
        if paper() || matches!(host::navigation::ui_style(), 1 | 7) {
            let l = a.edge;
            let r = a.end;
            let b = client.bottom - px(if paper() { 24 } else { 8 });
            let y = (body.top - px(36) - offset).max(top);
            fill(
                dc,
                RECT {
                    left: 0,
                    top,
                    right: l,
                    bottom: client.bottom,
                },
                p.desk,
            );
            fill(
                dc,
                RECT {
                    left: r,
                    top,
                    right: client.right,
                    bottom: client.bottom,
                },
                p.desk,
            );
            fill(
                dc,
                RECT {
                    left: l,
                    top,
                    right: r,
                    bottom: y,
                },
                p.desk,
            );
            let last = total - offset <= body.bottom - body.top + 1;
            let bottom = if last {
                b.max(body.bottom)
            } else {
                client.bottom
            };
            if last {
                fill(
                    dc,
                    RECT {
                        left: l,
                        top: bottom,
                        right: r,
                        bottom: client.bottom,
                    },
                    p.desk,
                );
                for d in [5, 3, 0].into_iter().filter(|d| paper() || *d == 0) {
                    fill(
                        dc,
                        RECT {
                            left: l + d,
                            top: bottom,
                            right: r - d,
                            bottom: bottom + d + 1,
                        },
                        p.separator,
                    );
                    fill(
                        dc,
                        RECT {
                            left: l + d + 1,
                            top: bottom + 1,
                            right: r - d - 1,
                            bottom: bottom + d,
                        },
                        p.background,
                    );
                }
            }
            if y > top {
                fill(
                    dc,
                    RECT {
                        left: l,
                        top: y,
                        right: r,
                        bottom: y + 1,
                    },
                    p.separator,
                );
            }
            for x in [l, r - 1] {
                fill(
                    dc,
                    RECT {
                        left: x,
                        top: y,
                        right: x + 1,
                        bottom,
                    },
                    p.separator,
                );
            }
        }
        if !paper() && host::navigation::ui_style() == 2 {
            for y in [body.top - px(24), client.bottom - px(14)] {
                fill(
                    dc,
                    RECT {
                        left: a.edge,
                        top: y,
                        right: a.end,
                        bottom: y + 1,
                    },
                    p.separator,
                );
            }
        }
        let dragging_width = matches!(self.drag.get(), Some(Drag::Width(..)));
        if self.hover.get() != 0 || dragging_width {
            let intensity = if dragging_width { 117 } else { 77 };
            let backdrop = if paper() || matches!(host::navigation::ui_style(), 1 | 2 | 7) {
                p.separator
            } else {
                p.background
            };
            let guide = |alpha| crate::toolbar::icons::mix(backdrop, p.accent, alpha);
            for (side, x) in [(-1, a.edge), (1, a.end - 1)] {
                if !dragging_width && self.hover.get() != side {
                    continue;
                }
                let t = body.top - px(16);
                let b = body.bottom;
                let fade = px(48).min((b - t) * 18 / 100).max(1);
                fill(
                    dc,
                    RECT {
                        left: x,
                        top: t + fade,
                        right: x + 1,
                        bottom: b - fade,
                    },
                    guide(intensity),
                );
                for d in 0..fade {
                    let color = guide(intensity * d as u32 / fade as u32);
                    for y in [t + d, b - d - 1] {
                        fill(
                            dc,
                            RECT {
                                left: x,
                                top: y,
                                right: x + 1,
                                bottom: y + 1,
                            },
                            color,
                        );
                    }
                }
            }
            if dragging_width {
                let mut label = format!("{} px", (a.end - a.edge) * 96 / dpi)
                    .encode_utf16()
                    .collect::<Vec<_>>();
                let mut box_ = RECT {
                    left: (a.edge + a.end) / 2 - px(42),
                    top: body.top - px(31),
                    right: (a.edge + a.end) / 2 + px(42),
                    bottom: body.top - px(6),
                };
                fill(dc, box_, p.chrome);
                unsafe {
                    SelectObject(dc, GetStockObject(DEFAULT_GUI_FONT));
                    SetTextColor(dc, bgr(p.secondary));
                    SetBkMode(dc, TRANSPARENT);
                    DrawTextW(
                        dc,
                        &mut label,
                        &mut box_,
                        DT_CENTER | DT_SINGLELINE | DT_VCENTER,
                    );
                }
            }
        }
        let viewport = (body.bottom - body.top).max(1);
        let (offset, total) = self.page_scroll(offset, total, viewport);
        if total > viewport {
            let track = client.bottom - top;
            let height =
                ((i64::from(track) * i64::from(viewport) / i64::from(total)) as i32).max(px(24));
            let y = top
                + ((track - height) as i64 * offset as i64 / i64::from(total - viewport)) as i32;
            unsafe {
                SetDCBrushColor(dc, bgr(p.separator));
                SelectObject(dc, GetStockObject(DC_BRUSH));
                SelectObject(dc, GetStockObject(NULL_PEN));
                let _ = RoundRect(
                    dc,
                    client.right - px(6),
                    y,
                    client.right,
                    y + height,
                    px(6),
                    px(6),
                );
            }
        }
        unsafe {
            IntersectClipRect(dc, body.left, body.top, body.right, body.bottom);
        }
        // A pending EN_CHANGE invalidates every stored source offset until
        // the new projection is installed. The native story still paints.
        if self.stale.get() {
            unsafe {
                let _ = RestoreDC(dc, saved);
            }
            return;
        }
        let first = send(
            edit,
            EM_LINEINDEX,
            send(edit, EM_GETFIRSTVISIBLELINE, 0, 0) as usize,
            0,
        )
        .max(0) as usize;
        if !self.source
            || self.editing.get() && unsafe { GetWindowLongPtrW(edit, GWLP_USERDATA) == 0 }
        {
            self.typeface.paint(edit, dc, body, p, scale, self.source);
        }
        let marks = self.marks.borrow();
        let selected = selection(edit);
        if !selected.is_empty() && unsafe { GetWindowLongPtrW(edit, GWLP_USERDATA) == 0 } {
            let state = unsafe { SaveDC(dc) };
            if state != 0 {
                grid::exclude_selection(edit, dc);
                tint::selection(edit, dc, body, p, selected.clone(), scale);
                unsafe {
                    let _ = RestoreDC(dc, state);
                }
            }
        }
        for &(index, kind) in &marks[marks.partition_point(|(i, _)| *i < first).saturating_sub(1)..]
        {
            let point = position(edit, index);
            if point.y >= body.bottom {
                break;
            }
            let x = body.left;
            let y = point.y;
            let unit = |v: i32| (v as f32 * scale).round() as i32;
            match kind {
                Mark::Heading(level, length) => {
                    let Some(h) = custom::heading(level) else {
                        continue;
                    };
                    if h.inset() == 0 && h.rule() == 0 {
                        continue;
                    }
                    let last = position(edit, index + length);
                    let height = h.height() + ((last.y - y).max(0) as f32 / scale).round() as i32;
                    let before = if level > 1
                        && let Ok(doc) = instant::document(edit)
                    {
                        unsafe {
                            doc.Range(index as i32, index as i32 + 1)
                                .and_then(|r| r.GetPara())
                                .and_then(|para| para.GetSpaceBefore())
                                .unwrap_or_default()
                                * 4.
                                / 3.
                        }
                    } else {
                        0.
                    };
                    let y = y + unit(before.round() as i32);
                    h.decorations(
                        p,
                        ((body.right - x) as f32 / scale) as i32,
                        height,
                        if level == 1 { 8 } else { 6 },
                        |dx, dy, w, h, c| {
                            fill(
                                dc,
                                RECT {
                                    left: x + unit(dx),
                                    top: y + unit(dy),
                                    right: x + unit(dx + w),
                                    bottom: y + unit(dy + h),
                                },
                                c,
                            );
                        },
                    );
                }
                Mark::Inline(n, highlight) => {
                    // RichEdit extends CHARFORMAT background through the paragraph
                    // gap. Trim that colour only, keeping selected glyphs intact.
                    let last = position(edit, index + n);
                    let Ok(story) = instant::document(edit) else {
                        continue;
                    };
                    let Ok(para) = (unsafe {
                        story
                            .Range(index as i32, index as i32 + 1)
                            .and_then(|r| r.GetPara())
                    }) else {
                        continue;
                    };
                    let to_pixels = |points: f32| (points * scale * 4. / 3.).round() as i32;
                    let (height, after) = unsafe {
                        (
                            to_pixels(para.GetLineSpacing().unwrap_or_default()),
                            to_pixels(para.GetSpaceAfter().unwrap_or_default()),
                        )
                    };
                    if height <= 0 || after <= 0 {
                        continue;
                    }
                    let line = send(edit, EM_EXLINEFROMCHAR, 0, (index + n - 1) as isize);
                    let next = send(edit, EM_LINEINDEX, (line + 1) as usize, 0);
                    let bottom = if next > 0 {
                        position(edit, next as usize).y
                    } else {
                        last.y + height + after
                    };
                    if bottom - last.y <= height || last.x <= x {
                        continue;
                    }
                    let color = if highlight {
                        highlight_ink(p)
                    } else {
                        p.chrome
                    };
                    tint::trim(
                        dc,
                        RECT {
                            left: if y == last.y { point.x } else { x },
                            top: (bottom - after).max(last.y + height).max(body.top),
                            right: last.x.min(body.right),
                            bottom: bottom.min(body.bottom),
                        },
                        color,
                        p.background,
                    );
                }
                Mark::Line(n, is_u) => {
                    let (_, ink) = custom::link(p, is_u);
                    let mut start = index;
                    let mut at = point;
                    while start < index + n && at.y < body.bottom {
                        let line = send(edit, EM_EXLINEFROMCHAR, 0, start as isize);
                        let next = send(edit, EM_LINEINDEX, (line + 1) as usize, 0);
                        let limit = if next <= 0 {
                            index + n
                        } else {
                            (next as usize).min(index + n)
                        };
                        if limit <= start {
                            break;
                        }
                        let last = position(edit, limit);
                        let right = if last.y == at.y { last.x } else { body.right };
                        let top = at.y + unit(22);
                        fill(
                            dc,
                            RECT {
                                left: at.x,
                                top,
                                right,
                                bottom: top + px(1),
                            },
                            ink,
                        );
                        start = limit;
                        at = last;
                    }
                }
                Mark::Quote(flags) => {
                    let end = send(edit, EM_EXLINEFROMCHAR, 0, index as isize);
                    let next = send(edit, EM_LINEINDEX, (end + 1) as usize, 0);
                    let mut height = unit(25);
                    let mut next = next;
                    let mut line = end;
                    // Wrapped fragments start at the same quote indentation.
                    while next > 0 && line - end < 256 {
                        let pt = position(edit, next as usize);
                        if pt.y <= y
                            || pt.y >= body.bottom
                            || (pt.x - point.x).abs() > unit(1)
                            || pt.y - y > height + unit(2)
                        {
                            break;
                        }
                        height = pt.y - y + unit(25);
                        line += 1;
                        next = send(edit, EM_LINEINDEX, (line + 1) as usize, 0);
                    }
                    let (width, color, _) = custom::quote(p);
                    let kind = justmd_native::alert(flags);
                    if kind == 0 {
                        for i in 0..justmd_native::quote_depth(flags) {
                            let left = x + unit(20 * i as i32);
                            fill(
                                dc,
                                RECT {
                                    left,
                                    top: y,
                                    right: left + unit(width),
                                    bottom: y + height,
                                },
                                color,
                            );
                        }
                        if justmd_native::quote_depth(flags) == 1 {
                            // Use the same opening quotation mark as reader.css,
                            // not the toolbar's outlined double-quote glyph.
                            let mut r = RECT {
                                left: point.x - unit(15),
                                top: y + unit(2),
                                right: point.x,
                                bottom: y + height,
                            };
                            unsafe {
                                let font = CreateFontW(
                                    -unit(20),
                                    0,
                                    0,
                                    0,
                                    600,
                                    0,
                                    0,
                                    0,
                                    DEFAULT_CHARSET,
                                    OUT_DEFAULT_PRECIS,
                                    CLIP_DEFAULT_PRECIS,
                                    ANTIALIASED_QUALITY,
                                    0,
                                    w!("Segoe UI"),
                                );
                                let old = SelectObject(dc, font.into());
                                SetBkMode(dc, TRANSPARENT);
                                SetTextColor(dc, bgr(p.accent));
                                DrawTextW(
                                    dc,
                                    &mut ['“' as u16],
                                    &mut r,
                                    DT_SINGLELINE | DT_CENTER | DT_TOP,
                                );
                                SelectObject(dc, old);
                                let _ = DeleteObject(font.into());
                            }
                        }
                    } else {
                        let color = custom::tone(flags, p);
                        let left = x + unit(20 * (justmd_native::quote_depth(flags) as i32 - 1));
                        let title = flags & justmd_native::ALERT_TITLE != 0;
                        let follow = if next > 0 {
                            position(edit, next as usize).y
                        } else {
                            y + height + unit(16)
                        };
                        let last = follow > y + height + unit(3)
                            || (self.source
                                && next > 0
                                && send(
                                    edit,
                                    windows::Win32::UI::Controls::EM_LINELENGTH,
                                    next as usize,
                                    0,
                                ) == 0);
                        let r = RECT {
                            left,
                            top: y - if title { unit(6) } else { 0 },
                            right: body.right,
                            bottom: if last { y + height + unit(6) } else { follow },
                        };
                        tint::alert(dc, r, p, color, title, last, unit(8));
                        if title {
                            let r = RECT {
                                left: left + unit(12),
                                top: y + unit(3),
                                right: left + unit(30),
                                bottom: y + unit(21),
                            };
                            crate::toolbar::icons::panel(
                                dc,
                                r,
                                unit(9),
                                0,
                                p.background,
                                color,
                                color,
                            );
                            unsafe {
                                let f = CreateFontW(
                                    -unit(13),
                                    0,
                                    0,
                                    0,
                                    700,
                                    0,
                                    0,
                                    0,
                                    DEFAULT_CHARSET,
                                    OUT_DEFAULT_PRECIS,
                                    CLIP_DEFAULT_PRECIS,
                                    ANTIALIASED_QUALITY,
                                    0,
                                    w!("Segoe UI Symbol"),
                                );
                                let old = SelectObject(dc, f.into());
                                SetTextColor(dc, bgr(p.background));
                                SetBkMode(dc, TRANSPARENT);
                                let mut label = ["", "i", "✓", "✦", "!", "×"][kind]
                                    .encode_utf16()
                                    .collect::<Vec<_>>();
                                let mut r = r;
                                DrawTextW(
                                    dc,
                                    &mut label,
                                    &mut r,
                                    DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                                );
                                SelectObject(dc, old);
                                let _ = DeleteObject(f.into());
                            }
                        }
                    }
                }
                Mark::Rule
                    if !selected.contains(&index)
                        && !(self.source && (index..=index + 3).contains(&selected.start)) =>
                {
                    fill(
                        dc,
                        RECT {
                            left: x,
                            top: y,
                            right: x + unit(140),
                            bottom: y + unit(24),
                        },
                        p.background,
                    );
                    let (width, color) = custom::divider(p);
                    fill(
                        dc,
                        RECT {
                            left: x,
                            top: y + unit(12),
                            right: body.right,
                            bottom: y + unit(12 + width),
                        },
                        color,
                    );
                }
                Mark::Bullet if !(selected.start <= index && selected.end >= index) => {
                    let right = position(edit, index + 1).x;
                    if right <= point.x {
                        continue;
                    }
                    fill(
                        dc,
                        RECT {
                            left: point.x,
                            top: y,
                            right,
                            bottom: y + unit(24),
                        },
                        p.background,
                    );
                    unsafe {
                        SelectObject(dc, GetStockObject(DC_BRUSH));
                        SelectObject(dc, GetStockObject(NULL_PEN));
                        SetDCBrushColor(dc, bgr(p.secondary));
                        let _ = Ellipse(dc, point.x, y + unit(10), point.x + unit(5), y + unit(15));
                    }
                }
                Mark::Task(done) if !(selected.start < index + 3 && selected.end >= index) => {
                    let right = position(edit, index + 3).x;
                    if right <= point.x + unit(12) {
                        continue;
                    }
                    let l = point.x;
                    fill(
                        dc,
                        RECT {
                            left: l,
                            top: y,
                            right,
                            bottom: y + unit(26),
                        },
                        p.background,
                    );
                    unsafe {
                        SelectObject(dc, GetStockObject(DC_BRUSH));
                        SelectObject(dc, GetStockObject(NULL_PEN));
                        SetDCBrushColor(dc, bgr(p.secondary));
                        if !self.source {
                            let _ =
                                Ellipse(dc, l - unit(19), y + unit(10), l - unit(14), y + unit(15));
                        }
                        let outline = crate::toolbar::icons::mix(
                            p.background,
                            p.foreground,
                            if p.foreground > p.background { 104 } else { 57 },
                        );
                        SetDCBrushColor(dc, bgr(outline));
                        let _ = RoundRect(dc, l, y + unit(5), l + unit(13), y + unit(18), 4, 4);
                        if !done {
                            SetDCBrushColor(dc, bgr(p.chrome));
                            let _ = RoundRect(
                                dc,
                                l + 1,
                                y + unit(5) + 1,
                                l + unit(13) - 1,
                                y + unit(18) - 1,
                                4,
                                4,
                            );
                        } else {
                            SelectObject(dc, GetStockObject(DC_PEN));
                            SetDCPenColor(dc, bgr(p.background));
                            let _ = MoveToEx(dc, l + unit(3), y + unit(11), None);
                            let _ = LineTo(dc, l + unit(6), y + unit(14));
                            let _ = LineTo(dc, l + unit(10), y + unit(8));
                        }
                    }
                }
                _ => {}
            }
        }
        self.code.paint(edit, dc, p, body, scale, first);
        self.media.borrow().paint(edit, dc, p, body, scale, first);
        self.code
            .diagrams(edit, dc, p, body, scale, self.media.borrow().diagrams());
        unsafe {
            let _ = RestoreDC(dc, saved);
        }
    }
}

pub(super) fn bind_selection(edit: HWND, selection: PagingSelection) {
    if let Some(canvas) = view(edit) {
        canvas.selection.replace(Some(selection));
    }
}
fn page_message(edit: HWND, request: isize) {
    unsafe {
        if let Ok(parent) = GetParent(edit) {
            let _ = PostMessageW(
                Some(parent),
                host::PAGE_SCROLL,
                WPARAM(edit.0 as usize),
                LPARAM(request),
            );
        }
    }
}

unsafe extern "system" fn proc(
    edit: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    unsafe {
        if msg == WM_NCDESTROY {
            VIEWS.with_borrow_mut(|map| map.remove(&(edit.0 as usize)));
            let _ = RemoveWindowSubclass(edit, Some(proc), id);
        }
        let Some(data) = view(edit) else {
            return DefSubclassProc(edit, msg, w, l);
        };
        // Our paper has no WS_VSCROLL. A wheel detent must still scroll
        // a read-only story, even if Windows does not move the native caret.
        // Preserve high-resolution wheel deltas and the system line count.
        if !data.source && msg == WM_MOUSEWHEEL && w.0 & 12 == 0 {
            let mut lines = 3u32;
            let _ = SystemParametersInfoW(
                SPI_GETWHEELSCROLLLINES,
                0,
                Some((&raw mut lines).cast()),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            );
            let delta = (w.0 >> 16) as i16 as i32;
            let step = if lines == u32::MAX {
                1
            } else {
                lines.min(100) as i32
            };
            let ticks = data.wheel.get() - delta * step;
            data.wheel.set(ticks % 120);
            let amount = ticks / 120;
            if amount != 0 {
                if lines == u32::MAX {
                    send(
                        edit,
                        WM_VSCROLL,
                        if amount < 0 {
                            SB_PAGEUP.0
                        } else {
                            SB_PAGEDOWN.0
                        } as usize,
                        0,
                    );
                } else {
                    send(edit, EM_LINESCROLL, 0, amount as isize);
                }
                let _ = InvalidateRect(Some(edit), None, false);
                if data.page.is_some() {
                    page_message(edit, -1);
                }
            }
            return LRESULT(0);
        }
        if data.page.is_some() {
            if msg == WM_LBUTTONDOWN && w.0 & 4 != 0 {
                let p = POINT {
                    x: l.0 as i16 as i32,
                    y: (l.0 >> 16) as i16 as i32,
                };
                let at = send(
                    edit,
                    windows::Win32::UI::Controls::EM_CHARFROMPOS,
                    0,
                    (&raw const p) as isize,
                );
                if at >= 0
                    && let Ok(parent) = GetParent(edit)
                {
                    let _ = PostMessageW(
                        Some(parent),
                        host::PAGE_SELECT,
                        WPARAM(edit.0 as usize),
                        LPARAM(at),
                    );
                    return LRESULT(0);
                }
            }
            if (matches!(
                msg,
                WM_LBUTTONDOWN | WM_LBUTTONDBLCLK | EM_SETSEL | EM_EXSETSEL
            ) || msg == WM_KEYDOWN
                && matches!(w.0, 0x21..=0x28)
                && GetKeyState(VK_SHIFT.0 as i32) < 0)
                && let Some(selection) = data.selection.borrow().as_ref()
            {
                selection.replace(None);
            }
            if msg == WM_KEYDOWN
                && matches!(w.0, 0x23 | 0x24)
                && GetKeyState(VK_SHIFT.0 as i32) >= 0
            {
                page_message(edit, if w.0 == 0x23 { 1_000_000 } else { 0 });
                return LRESULT(0);
            }
            if matches!(msg, WM_MOUSEWHEEL | WM_VSCROLL)
                || msg == WM_KEYDOWN && matches!(w.0, 0x21..=0x28)
            {
                let result = DefSubclassProc(edit, msg, w, l);
                if IsWindow(Some(edit)).as_bool() {
                    page_message(edit, -1);
                }
                return result;
            }
        }
        match msg {
            WM_PAINT | WM_PRINTCLIENT | WM_PRINT => {
                let result = DefSubclassProc(edit, msg, w, l);
                if IsWindow(Some(edit)).as_bool() {
                    let dc = if msg == WM_PAINT {
                        GetDC(Some(edit))
                    } else {
                        HDC(w.0 as _)
                    };
                    if !dc.is_invalid() {
                        data.paint(edit, dc);
                    }
                    if msg == WM_PAINT {
                        ReleaseDC(Some(edit), dc);
                    }
                }
                return result;
            }
            WM_SETFOCUS if !data.source => {
                let r = DefSubclassProc(edit, msg, w, l);
                let _ = DestroyCaret();
                return r;
            }
            windows::Win32::UI::Controls::WM_MOUSELEAVE => {
                if data.hover.replace(0) != 0 {
                    let _ = InvalidateRect(Some(edit), None, false);
                }
            }
            WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONDBLCLK | WM_LBUTTONUP => {
                let point = POINT {
                    x: l.0 as i16 as i32,
                    y: (l.0 >> 16) as i16 as i32,
                };
                let a = bounds(edit);
                let dpi = GetDpiForWindow(edit).max(1) as i32;
                let parent = GetParent(edit).unwrap_or_default();
                let near = (point.x - a.edge).abs().min((point.x - a.end).abs()) <= 8 * dpi / 96;
                let side = if !near {
                    0
                } else if point.x < a.left {
                    -1
                } else {
                    1
                };
                if data.hover.replace(side) != side {
                    if near && !cfg!(test) {
                        let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT {
                            cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                            dwFlags: TME_LEAVE,
                            hwndTrack: edit,
                            ..Default::default()
                        });
                    }
                    let _ = InvalidateRect(Some(edit), None, false);
                }
                if let Some(drag) = data.drag.get() {
                    if msg == WM_LBUTTONUP {
                        data.drag.set(None);
                        if let Some(fraction) = data.seek.take() {
                            page_message(edit, fraction as isize);
                        }
                        let _ = ReleaseCapture();
                        let _ = InvalidateRect(Some(edit), None, true);
                    } else if msg == WM_MOUSEMOVE {
                        match drag {
                            Drag::Width(x, width, sign) => {
                                let size = (width + sign * 2 * (point.x - x))
                                    .clamp((460 * dpi / 96).min(a.cap), a.cap);
                                let _ = PostMessageW(
                                    Some(parent),
                                    host::COMMAND,
                                    WPARAM(RESIZE as usize),
                                    LPARAM(((size * 96 + dpi / 2) / dpi) as isize),
                                );
                            }
                            Drag::Scroll(start, at) => {
                                if data.page.is_some() {
                                    let bar = host::navigation::bar_height(parent) * dpi / 96;
                                    let travel = (client(edit).bottom - bar - 24 * dpi / 96).max(1);
                                    data.seek.set(Some(
                                        (at as i64
                                            + (point.y - start) as i64 * 1_000_000 / travel as i64)
                                            .clamp(0, 1_000_000)
                                            as i32,
                                    ));
                                    let _ = InvalidateRect(Some(edit), None, false);
                                    return LRESULT(0);
                                }
                                let (_, total) = scroll(edit);
                                let mut pos = POINT {
                                    x: 0,
                                    y: (at
                                        + ((point.y - start) as i64 * total as i64
                                            / client(edit).bottom.max(1) as i64)
                                            as i32)
                                        .max(0),
                                };
                                send(edit, EM_SETSCROLLPOS, 0, (&raw mut pos) as isize);
                                let _ = InvalidateRect(Some(edit), None, false);
                            }
                        }
                    }
                    return LRESULT(0);
                }
                if near && GetCapture().is_invalid() {
                    if !cfg!(test)
                        && let Ok(cursor) = LoadCursorW(None, IDC_SIZEWE)
                    {
                        SetCursor(Some(cursor));
                    }
                    if msg == WM_LBUTTONDBLCLK {
                        let _ = PostMessageW(
                            Some(parent),
                            host::COMMAND,
                            WPARAM(RESIZE as usize),
                            LPARAM(-1),
                        );
                    } else if msg == WM_LBUTTONDOWN {
                        data.drag
                            .set(Some(Drag::Width(point.x, a.end - a.edge, side)));
                        let _ = InvalidateRect(Some(edit), None, false);
                        SetCapture(edit);
                    }
                    return LRESULT(0);
                }
                if msg == WM_LBUTTONDOWN && point.x >= client(edit).right - 8 * dpi / 96 {
                    let (offset, total) = scroll(edit);
                    let at = if data.page.is_some() {
                        let r = column(edit);
                        let h = (r.bottom - r.top).max(1);
                        let (p, t) = data.page_scroll(offset, total, h);
                        (p as i64 * 1_000_000 / (t - h).max(1) as i64) as i32
                    } else {
                        offset
                    };
                    data.drag.set(Some(Drag::Scroll(point.y, at)));
                    SetCapture(edit);
                    return LRESULT(0);
                }
                if data.stale.get() {
                    return DefSubclassProc(edit, msg, w, l);
                }
                if let Some(pos) = data.code.hit(point) {
                    if let Ok(cursor) = LoadCursorW(None, IDC_HAND) {
                        SetCursor(Some(cursor));
                    }
                    if msg == WM_LBUTTONDOWN {
                        data.code.press.set(Some(pos));
                    }
                    if msg == WM_LBUTTONUP && data.code.press.take() == Some(pos) {
                        let _ = PostMessageW(
                            Some(parent),
                            host::COPY_BLOCK,
                            WPARAM(edit.0 as usize),
                            LPARAM(pos as isize),
                        );
                    }
                    return LRESULT(0);
                } else if msg != WM_MOUSEMOVE {
                    data.code.press.set(None);
                }
                let hit = data.media.borrow().hit(point);
                if let Some(pos) = hit {
                    if data.source {
                        if msg == WM_LBUTTONDOWN && GetWindowLongPtrW(edit, GWLP_USERDATA) == 0 {
                            let _ = SetFocus(Some(edit));
                            send(edit, EM_SETSEL, pos, pos as isize);
                            let _ = InvalidateRect(Some(edit), None, false);
                            return LRESULT(0);
                        }
                        return DefSubclassProc(edit, msg, w, l);
                    }
                    if let Ok(cursor) = LoadCursorW(None, IDC_HAND) {
                        SetCursor(Some(cursor));
                    }
                    if matches!(msg, WM_LBUTTONDOWN | WM_LBUTTONUP) {
                        let _ = PostMessageW(
                            Some(parent),
                            if msg == WM_LBUTTONDOWN {
                                host::LINK_PRESS
                            } else {
                                host::LINK_CLICK
                            },
                            WPARAM(edit.0 as usize),
                            LPARAM(pos as isize),
                        );
                        return LRESULT(0);
                    }
                }
            }
            WM_CAPTURECHANGED => {
                data.seek.set(None);
                data.drag.set(None);
            }
            _ => {}
        }
        DefSubclassProc(edit, msg, w, l)
    }
}

#[test]
fn sheet_bounds_follow_desktop_and_narrow_css() {
    let a = geometry(1000, 760, 96, false);
    assert_eq!((a.edge, a.left, a.right, a.end), (120, 168, 832, 880));
    let b = geometry(2000, 760, 192, false);
    assert_eq!((b.edge, b.left, b.right, b.end), (240, 336, 1664, 1760));
    assert_eq!(geometry(390, 760, 96, false).left, 44);
    assert_eq!(geometry(1360, 760, 96, true).left, 448);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::with_window;
    use windows::Win32::UI::Controls::EM_CANUNDO;

    #[test]
    fn figures_keep_source_history_and_clear_the_next_line() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("example.md");
        let sample = "# 图文\r\n\r\n坐标 $x^2$ 轴。\r\n\r\n~~~mermaid\r\nflowchart LR\r\n A --> B\r\n~~~\r\n\r\n~~~mermaid\r\nsequenceDiagram\r\n A->>B: 提交\r\n B-->>A: 确认\r\n~~~\r\n\r\n结尾";
        std::fs::write(&path, sample).unwrap();
        let raw = sample.replace("\r\n", "\r");
        let doc = ReadingDocument::open(&path).unwrap();
        with_window(|parent, _| {
            let mut prefs = Preferences::default();
            let resize_window = |width| unsafe {
                SetWindowPos(
                    parent,
                    None,
                    0,
                    0,
                    width,
                    720,
                    SWP_NOMOVE | SWP_NOACTIVATE | SWP_NOZORDER,
                )
            };
            resize_window(1000)?;
            let preview = View::prepare(parent, &doc, false, prefs)?;
            for w in [390, 1000] {
                resize_window(w)?;
                preview.layout(parent, prefs);
                assert_ne!(
                    send(preview.edit, EM_GETOPTIONS, 0, 0) as u32 & ECO_READONLY,
                    0
                );
                assert!(
                    view(preview.edit)
                        .unwrap()
                        .media
                        .borrow()
                        .verify(preview.edit, 3)
                );
                assert_eq!(preview.content()?, doc.display.replace('\n', "\r"));
            }
            let mut editor = View::prepare(parent, &doc, true, prefs)?;
            editor.set_instant(true)?;
            assert!(
                view(editor.edit)
                    .unwrap()
                    .media
                    .borrow()
                    .verify(editor.edit, 3)
            );
            for (i, block) in doc.elements.code_blocks.iter().enumerate() {
                let start = if i == 0 {
                    raw.find("~~~mermaid")
                } else {
                    raw.rfind("~~~mermaid")
                }
                .unwrap();
                let at = raw[..start].encode_utf16().count();
                let from_editor = editor.block_content(&doc, at).unwrap();
                let from_view = preview.block_content(&doc, block.range.start).unwrap();
                assert_eq!(from_editor.replace('\r', ""), from_view.replace('\r', ""));
                assert!(!from_view.contains("~~~"));
            }
            let pos = raw[..raw.find("$x").unwrap()].encode_utf16().count();
            editor.set_selection(pos..pos);
            editor.reveal()?;
            assert!(
                view(editor.edit)
                    .unwrap()
                    .media
                    .borrow()
                    .verify(editor.edit, 2)
            );
            prefs.size = 18;
            editor.restyle_source(parent, prefs)?;
            assert_eq!(editor.content()?, raw);
            assert_eq!(send(editor.edit, EM_CANUNDO, 0, 0), 0);
            editor.set_instant(false)?;
            assert_eq!(editor.content()?, raw);
            editor.set_selection(pos + 1..pos + 2);
            send(editor.edit, EM_REPLACESEL, 1, w!("y").as_ptr() as isize);
            editor.set_instant(true)?;
            assert!(editor.content()?.contains("$y^2$"));
            editor.undo(false);
            assert_eq!(editor.content()?, raw);
            Ok(())
        })
        .unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), sample);
    }
}
