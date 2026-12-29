//! One visible RichEdit child. Hidden source controls retain native undo. Rust offsets and RichEdit character positions
//! count UTF-16 units, including exactly one unit per paragraph separator.
use crate::{
    markdown::{Grid, tags},
    offsets::{Offsets, PreviewSelection},
    preferences::{Preferences, Typography},
};
use justmd_native::appearance::Palette;
use justmd_native::commands::Edit;
use justmd_native::{
    BLOCK_CODE, CODE, ColumnKind, EMPHASIS, LINK, LIST_DEPTH_SHIFT, QUOTE, ReadingDocument, STRIKE,
    STRONG,
};
mod canvas;
pub(crate) mod custom;
mod dividers;
pub(crate) mod grid;
mod instant;
mod paging;
pub(crate) const CUSTOM_STYLE: u16 = 381;
pub(crate) use canvas::{PAPER, canvas_command, paper, release_strip};
pub(crate) mod syntax;
use std::ops::Range;
use std::rc::Rc;
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute},
        Graphics::Gdi::InvalidateRect,
        System::{DataExchange::*, Memory::*, Ole::CF_UNICODETEXT},
        UI::{
            Controls::{
                Dialogs::{FINDREPLACE_FLAGS, FR_DOWN},
                EM_EMPTYUNDOBUFFER, EM_GETFIRSTVISIBLELINE, EM_GETRECT, EM_LINEINDEX,
                EM_LINESCROLL, EM_REPLACESEL, EM_SCROLLCARET, EM_SETREADONLY, EM_SETRECT,
                EM_SETSEL, EM_UNDO,
                RichEdit::*,
            },
            HiDpi::GetDpiForWindow,
            Input::KeyboardAndMouse::*,
            Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
            WindowsAndMessaging::*,
        },
    },
    core::{Error, HSTRING, PCWSTR, PWSTR, Result},
};

// Every call is synchronous and targets a RichEdit child on the UI thread.
fn send(edit: HWND, message: u32, w: usize, l: isize) -> isize {
    unsafe { SendMessageW(edit, message, Some(WPARAM(w)), Some(LPARAM(l))).0 }
}

pub fn reader(parent: HWND) -> Result<HWND> {
    let mut after = None;
    loop {
        let hwnd = unsafe { FindWindowExW(Some(parent), after, MSFTEDIT_CLASS, None)? };
        // The two comparison panes are RichEdit children with their own
        // command IDs. Never resize, select or focus them as the document.
        if unsafe { GetDlgCtrlID(hwnd) } == 0
            && unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) } & WS_VISIBLE.0 as isize != 0
        {
            return Ok(hwnd);
        }
        after = Some(hwnd);
    }
}

// The host must not commit a partial IME composition, or hand its
// candidate-window keys to another control when focus changes.
unsafe extern "system" fn source_proc(
    hwnd: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    id: usize,
    _data: usize,
) -> LRESULT {
    unsafe {
        match msg {
            WM_IME_STARTCOMPOSITION | WM_IME_ENDCOMPOSITION => {
                SetWindowLongPtrW(
                    hwnd,
                    GWLP_USERDATA,
                    isize::from(msg == WM_IME_STARTCOMPOSITION),
                );
            }
            WM_PASTE | EM_PASTESPECIAL => {
                // Never import RTF/HTML attributes, objects or hidden text.
                return DefSubclassProc(
                    hwnd,
                    EM_PASTESPECIAL,
                    WPARAM(CF_UNICODETEXT.0.into()),
                    LPARAM(0),
                );
            }
            WM_COPY | WM_CUT => {
                if GetWindowLongPtrW(hwnd, GWLP_USERDATA) == 0
                    && let Ok(text) = selected_text(hwnd)
                    && !text.is_empty()
                    && copy_source(hwnd, &text.replace('\r', "\r\n")).is_ok()
                    && msg == WM_CUT
                {
                    send(
                        hwnd,
                        EM_REPLACESEL,
                        1,
                        windows::core::w!("").as_ptr() as isize,
                    );
                }
                return LRESULT(0);
            }
            WM_NCDESTROY => {
                let _ = RemoveWindowSubclass(hwnd, Some(source_proc), id);
            }
            _ => {}
        }
        DefSubclassProc(hwnd, msg, w, l)
    }
}

pub(crate) fn bounds(client: i32, width: u32, dpi: i32) -> (i32, i32) {
    let a = canvas::area(client, width, dpi);
    (a.left, a.right)
}

pub(crate) fn is_readonly(edit: HWND) -> bool {
    send(edit, EM_GETOPTIONS, 0, 0) as u32 & ECO_READONLY != 0
}
pub fn resize(parent: HWND, edit: HWND) {
    unsafe {
        let mut rect = RECT::default();
        if GetClientRect(parent, &mut rect).is_err() || rect.right == 0 || rect.bottom == 0 {
            return;
        }
        let _ = MoveWindow(edit, 0, 0, rect.right, rect.bottom, true);
        let dpi = GetDpiForWindow(parent) as i32;
        let area = canvas::area(
            rect.right,
            GetWindowLongPtrW(parent, GWLP_USERDATA) as u32,
            dpi,
        );
        rect.left = area.left;
        rect.right = area.right;
        let (top, bottom) = crate::dock::insets(parent);
        rect.top = (top * dpi / 96).min(rect.bottom / 3);
        rect.bottom -= (bottom * dpi / 96).min(rect.bottom / 3);
        send(edit, EM_SETRECT, 0, &rect as *const _ as isize);
    }
}

pub(super) fn bgr(rgb: u32) -> COLORREF {
    COLORREF(rgb.swap_bytes() >> 8)
}

fn highlight_ink(p: Palette) -> u32 {
    // docs/prototype-obsidian.js mixes amber into the current paper.
    let channel = |shift: u32| {
        ((((0xf2b535u32 >> shift) & 255) * 35 + ((p.background >> shift) & 255) * 65 + 50) / 100)
            << shift
    };
    channel(16) | channel(8) | channel(0)
}

fn style(flags: u32, palette: Palette, typography: Typography) -> CHARFORMAT2W {
    let heading = (flags & 7) as usize;
    let code = flags & CODE != 0;
    let title = custom::heading(heading);
    let pixels = if code {
        13
    } else {
        title.map_or(15, |h| h.size())
    };
    let font = if code {
        typography.code
    } else {
        typography.latin
    };
    let color = if flags & LINK != 0 {
        custom::link(palette, false).0
    } else if let Some(h) = title {
        h.color(palette)
    } else if flags & QUOTE != 0 {
        if flags & justmd_native::ALERT_TITLE != 0 {
            custom::tone(flags, palette)
        } else {
            custom::quote(palette).2
        }
    } else {
        palette.foreground
    };
    let mut base = CHARFORMATW {
        cbSize: size_of::<CHARFORMAT2W>() as u32,
        dwMask: CFM_BOLD | CFM_ITALIC | CFM_SIZE | CFM_FACE | CFM_COLOR | CFM_STRIKEOUT,
        yHeight: pixels * 15,
        crTextColor: bgr(if heading != 0 || flags & (QUOTE | LINK) != 0 {
            color
        } else {
            typography.ink(color, palette.background)
        }),
        ..Default::default()
    };
    if let Some(h) = title {
        base.dwMask |= CFM_WEIGHT;
        if h.weight() >= 600 {
            base.dwEffects |= CFE_BOLD;
        }
    } else if heading != 0 || flags & STRONG != 0 {
        base.dwEffects |= CFE_BOLD;
    }
    if flags & justmd_native::REFERENCE != 0 {
        base.dwMask |= CFM_SUPERSCRIPT;
        base.dwEffects |= CFE_SUPERSCRIPT;
    }
    if flags & EMPHASIS != 0 {
        base.dwEffects |= CFE_ITALIC;
    }
    if flags & STRIKE != 0 {
        base.dwEffects |= CFE_STRIKEOUT;
    }
    let highlight = flags & justmd_native::HIGHLIGHT != 0;
    if code || highlight {
        base.dwMask |= CFM_BACKCOLOR;
    }
    for (unit, slot) in font.encode_utf16().zip(&mut base.szFaceName) {
        *slot = unit;
    }
    CHARFORMAT2W {
        Base: base,
        wWeight: title.map_or(0, |h| h.weight() as u16),
        crBackColor: bgr(if highlight {
            highlight_ink(palette)
        } else {
            palette.chrome
        }),
        ..Default::default()
    }
}

fn format(edit: HWND, scope: u32, fmt: &CHARFORMAT2W) -> Result<()> {
    if send(
        edit,
        EM_SETCHARFORMAT,
        scope as usize,
        std::ptr::from_ref(fmt) as isize,
    ) == 0
    {
        return Err(Error::new(E_FAIL, "无法设置正文样式。"));
    }
    Ok(())
}

fn paragraph(edit: HWND, flags: u32, typography: Typography, before: i32) {
    let depth = ((flags >> LIST_DEPTH_SHIFT) & 15) as i32;
    let code = flags & BLOCK_CODE != 0;
    let heading = (flags & 7) as usize;
    let sizing = canvas::metrics(flags, typography);
    let indent = if flags & QUOTE != 0 {
        custom::quote_indent(flags)
    } else if code {
        14
    } else {
        custom::heading(heading).map_or(0, |h| h.inset())
    };
    let para = PARAFORMAT2 {
        Base: PARAFORMAT {
            cbSize: size_of::<PARAFORMAT2>() as u32,
            dwMask: PFM_STARTINDENT
                | PFM_OFFSET
                | PFM_SPACEBEFORE
                | PFM_SPACEAFTER
                | PFM_LINESPACING,
            dxStartIndent: (depth * 24
                + indent
                + if flags & canvas::CHECKBOX != 0 { 20 } else { 0 })
                * 15,
            dxOffset: if depth > 0 { 240 } else { 0 },
            ..Default::default()
        },
        dySpaceBefore: if heading > 1 { before * 15 } else { 0 },
        dySpaceAfter: sizing.1,
        bLineSpacingRule: 4,
        dyLineSpacing: sizing.0,
        ..Default::default()
    };
    send(edit, EM_SETPARAFORMAT, 0, (&raw const para) as isize);
}

fn select(edit: HWND, range: &Range<usize>) {
    send(edit, EM_SETSEL, range.start, range.end as isize);
}

fn style_tables(
    edit: HWND,
    doc: &ReadingDocument,
    text: &[u16],
    palette: Palette,
    typography: Typography,
    grids: &[Grid],
) -> Result<()> {
    // Use the prototype's 12 px typed table and 14 px plain GFM table at
    // 96 dpi. Keep the header transparent and preserve inline styling.
    let mut body = style(0, palette, typography);
    body.Base.dwMask = CFM_SIZE;
    let mut header = body;
    header.Base.dwMask = CFM_WEIGHT;
    for grid in grids {
        body.Base.yHeight = if grid.enhanced { 180 } else { 210 };
        header.wWeight = if grid.enhanced { 500 } else { 700 };
        select(edit, &grid.range);
        format(edit, SCF_SELECTION, &body)?;
        select(edit, &grid.header);
        format(edit, SCF_SELECTION, &header)?;
    }

    // Match the pure and charcoal tag tones in prototype-themes.css.
    let colors = if palette.background < palette.foreground {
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
    let mut date = style(CODE, palette, typography);
    date.Base.dwMask = CFM_FACE;
    let mut tag = body;
    tag.Base.dwMask = CFM_COLOR | CFM_BACKCOLOR;
    let mut budget = 4096;
    for table in &doc.elements.tables {
        let cells = table.cells.iter().skip(table.columns);
        for (cell, &kind) in cells.zip(table.kinds.iter().cycle()) {
            if budget == 0 {
                return Ok(());
            }
            if cell.len() <= 1 {
                continue;
            }
            let value = cell.start..cell.end - 1;
            match kind {
                ColumnKind::Date => {
                    select(edit, &value);
                    format(edit, SCF_SELECTION, &date)?;
                    budget -= 1;
                }
                ColumnKind::Single | ColumnKind::Multi if value.len() <= 1024 => {
                    let runs = tags(&text[value], kind == ColumnKind::Multi);
                    for (part, tone) in runs.take(budget.min(64)) {
                        let (background, foreground) = colors[tone];
                        tag.crBackColor = bgr(background);
                        tag.Base.crTextColor = bgr(foreground);
                        select(edit, &(cell.start + part.start..cell.start + part.end));
                        format(edit, SCF_SELECTION, &tag)?;
                        budget -= 1;
                    }
                }
                _ => {}
            }
        }
    }
    Ok(())
}

fn cjk_ranges(text: &[u16], start: usize) -> impl Iterator<Item = Range<usize>> + '_ {
    let is_cjk =
        |c: u16| matches!(c, 0x3000..=0x303f | 0x3400..=0x9fff | 0xf900..=0xfaff | 0xff01..=0xff60);
    let mut pos = start;
    text.chunk_by(move |a, b| is_cjk(*a) == is_cjk(*b))
        .filter_map(move |chunk| {
            let begin = pos;
            pos += chunk.len();
            is_cjk(chunk[0]).then_some(begin..pos)
        })
}

// Keep joined emoji, modifiers, keycaps and flag sequences in one shaping
// run. Text symbols (including task boxes) retain the author's typeface.
fn emoji_ranges(display: &str) -> impl Iterator<Item = Range<usize>> + '_ {
    static EMOJI: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(concat!(
            r"(?:(?:[#*0-9]\x{fe0f}?\x{20e3}|\p{Emoji}\x{fe0f}|\p{Emoji_Presentation})",
            r"(?:\x{200d}\p{Emoji}\x{fe0f}?|[\x{e0020}-\x{e007f}])*)+"
        ))
        .expect("valid emoji presentation pattern")
    });
    let (mut byte, mut unit) = (0, 0);
    EMOJI.find_iter(display).map(move |m| {
        let start = unit + display[byte..m.start()].encode_utf16().count();
        byte = m.end();
        unit = start + m.as_str().encode_utf16().count();
        start..unit
    })
}

#[test]
fn emoji_font_runs_preserve_utf16_positions_and_neighbouring_text() {
    let sample = "唯一终点 🔭 记录完成\n𠀀☐☑©✌️👩🏽‍💻☀️ 1️⃣";
    let units: Vec<_> = sample.encode_utf16().collect();
    let ranges: Vec<_> = emoji_ranges(sample).collect();
    assert_eq!(ranges[0], 5..7);
    let runs: Vec<_> = ranges
        .into_iter()
        .map(|r| String::from_utf16(&units[r]).unwrap())
        .collect();
    assert_eq!(runs, ["🔭", "✌️👩🏽‍💻☀️", "1️⃣"]);
}

// The automatic keyboard font mapper can override an explicit ZCOOL run.
// Preserve all other language options and the control's original default.
fn configure_fonts(edit: HWND, typography: Typography, auto: isize) {
    let flags = send(edit, EM_GETLANGOPTIONS, 0, 0);
    let wanted = if typography.cjk == "ZCOOL XiaoWei" {
        0
    } else {
        auto
    };
    let next = (flags & !(IMF_AUTOFONT as isize)) | wanted;
    if flags != next {
        send(edit, EM_SETLANGOPTIONS, 0, next);
    }
}

fn decorate(
    edit: HWND,
    doc: &ReadingDocument,
    text: &[u16],
    palette: Palette,
    typography: Typography,
) -> Result<Vec<Grid>> {
    send(edit, EM_SETSEL, 0, -1);
    paragraph(edit, 0, typography, 0);
    let mut spans = doc.spans.iter().peekable();
    while let Some(span) = spans.next() {
        let run = &text[span.start..span.start + span.len];
        let cjk = span.flags & CODE == 0 && run.iter().any(|unit| (0x3400..=0x9fff).contains(unit));
        if span.len == 0 || span.flags == 0 && !cjk {
            continue;
        }
        let mut end = span.start + span.len;
        // A CJK article can contain thousands of consecutive paragraphs with
        // exactly the same character format. Applying one selection per line
        // causes RichEdit to reflow the preceding text thousands of times.
        // Keep Latin-only runs, list markers and custom mixed fonts distinct.
        if span.flags == 0 && cjk && !typography.custom_fonts {
            while let Some(s) = spans.peek() {
                if s.flags != 0 || s.start != end {
                    break;
                }
                let units = &text[end..end + s.len];
                if units != [13] && !units.iter().any(|unit| (0x3400..=0x9fff).contains(unit)) {
                    break;
                }
                end += s.len;
                spans.next();
            }
        }
        send(edit, EM_SETSEL, span.start, end as isize);
        let mut fmt = style(span.flags, palette, typography);
        // Keep the symbol fallback used for ☑/☐ out of the neighbouring
        // CJK run. An explicit face gives RichEdit separate shaping runs.
        if cjk || (span.flags >> LIST_DEPTH_SHIFT) & 15 != 0 && span.flags & CODE == 0 {
            let face = if matches!(run, [0x2610 | 0x2611, 32, 32]) {
                Some("Segoe UI Symbol")
            } else if cjk && !typography.custom_fonts {
                Some(typography.cjk)
            } else {
                None
            };
            if let Some(face) = face {
                fmt.Base.szFaceName.fill(0);
                for (unit, slot) in face.encode_utf16().zip(&mut fmt.Base.szFaceName) {
                    *slot = unit;
                }
            }
        }
        format(edit, SCF_SELECTION, &fmt)?;
        if (span.start == 0 || text[span.start - 1] == 13)
            && (span.flags & (7 | QUOTE | BLOCK_CODE) != 0
                || (span.flags >> LIST_DEPTH_SHIFT) & 15 != 0)
        {
            // CSS collapses the preceding block's bottom margin into the
            // heading's 24 px top margin. Tables and tight lists have none.
            let previous = doc.spans.partition_point(|s| s.start < span.start);
            let gap = if previous == 0 {
                0
            } else if doc.spans[previous - 1].flags & (15 << LIST_DEPTH_SHIFT | BLOCK_CODE) != 0
                || doc
                    .elements
                    .tables
                    .binary_search_by_key(&span.start, |t| t.range.end)
                    .is_ok()
            {
                24
            } else if doc.spans[previous - 1].flags & 7 != 0 {
                8
            } else {
                (24 - typography.gap / 15).max(0)
            };
            paragraph(
                edit,
                span.flags
                    | if matches!(run, [0x2610 | 0x2611, 32, 32]) {
                        canvas::CHECKBOX
                    } else {
                        0
                    },
                typography,
                gap,
            );
        }
        if cjk && typography.custom_fonts {
            fmt.Base.dwMask = CFM_FACE;
            fmt.Base.szFaceName.fill(0);
            for (unit, slot) in typography.cjk.encode_utf16().zip(&mut fmt.Base.szFaceName) {
                *slot = unit;
            }
            for range in cjk_ranges(run, span.start) {
                select(edit, &range);
                format(edit, SCF_SELECTION, &fmt)?;
            }
        }
    }
    let grids: Vec<_> = doc
        .elements
        .tables
        .iter()
        .filter_map(|t| Grid::measure(t, text))
        .collect();
    style_tables(edit, doc, text, palette, typography, &grids)?;
    let mut ink = style(CODE, palette, typography);
    ink.Base.dwMask = CFM_COLOR;
    let mut budget = 4096;
    for block in &doc.elements.code_blocks {
        // Reserve the CSS padding in the actual story. The visible line
        // coordinates then stay valid for scrolling, copying and printing.
        if !block.range.is_empty() {
            for (cp, mask) in [
                (block.range.start, PFM_SPACEBEFORE),
                (block.range.end - 1, PFM_SPACEAFTER),
            ] {
                select(edit, &(cp..cp + 1));
                let para = PARAFORMAT2 {
                    Base: PARAFORMAT {
                        cbSize: size_of::<PARAFORMAT2>() as u32,
                        dwMask: mask,
                        ..Default::default()
                    },
                    dySpaceBefore: 12 * 15,
                    dySpaceAfter: 28 * 15,
                    ..Default::default()
                };
                send(edit, EM_SETPARAFORMAT, 0, (&raw const para) as isize);
            }
        }
        if budget == 0 {
            continue;
        }
        let start = block.range.start;
        let Some(units) = text.get(block.range.clone()) else {
            continue;
        };
        for (r, color) in syntax::tokens(units, &block.language, palette)
            .into_iter()
            .take(budget)
        {
            select(edit, &(start + r.start..start + r.end));
            ink.Base.crTextColor = bgr(color);
            format(edit, SCF_SELECTION, &ink)?;
            budget -= 1;
        }
    }

    // Keep the literal source searchable and selectable. Successful layouts
    // open a native viewer, malformed or unsupported input stays plain text.
    let mut figure = style(0, palette, typography);
    figure.Base.dwMask = CFM_LINK | CFM_COLOR | CFM_BACKCOLOR | CFM_FACE;
    figure.crBackColor = bgr(palette.background);
    figure.Base.dwEffects = CFE_LINK;
    for item in &doc.elements.figures {
        select(edit, &item.range);
        format(edit, SCF_SELECTION, &figure)?;
    }

    // Only explicitly parsed Markdown ranges are links. Never let RichEdit
    // infer/launch a URL from arbitrary text or code on its own.
    let mut link = style(LINK, palette, typography);
    link.Base.dwMask = CFM_LINK | CFM_UNDERLINE | CFM_COLOR;
    link.Base.dwEffects = CFE_LINK;
    let ranges = doc
        .elements
        .links
        .iter()
        .map(|l| &l.range)
        .chain(doc.elements.images.iter().map(|i| &i.range));
    for range in ranges.filter(|r| !r.is_empty()) {
        select(edit, range);
        format(edit, SCF_SELECTION, &link)?;
    }
    // An explicit CJK face can suppress RichEdit's default emoji fallback.
    // Apply only the face, after all other runs, so selected text and
    // printing use the same glyphs even without the DirectWrite overlay.
    let mut emoji = style(0, palette, typography);
    emoji.Base.dwMask = CFM_FACE;
    emoji.Base.szFaceName.fill(0);
    for (unit, slot) in "Segoe UI Emoji"
        .encode_utf16()
        .zip(&mut emoji.Base.szFaceName)
    {
        *slot = unit;
    }
    for range in emoji_ranges(&doc.display) {
        select(edit, &range);
        format(edit, SCF_SELECTION, &emoji)?;
    }
    let mask = send(edit, EM_GETEVENTMASK, 0, 0);
    send(
        edit,
        EM_SETEVENTMASK,
        0,
        mask | (ENM_LINK | ENM_SELCHANGE) as isize,
    );
    Ok(grids)
}

fn populate(
    edit: HWND,
    doc: &ReadingDocument,
    source: bool,
    palette: Palette,
    typography: Typography,
) -> Result<(Offsets, Vec<Grid>)> {
    // Insert plain text, even if a code fence contains a literal RTF header.
    let (offsets, text) = Offsets::encode(doc, source);
    // One text buffer for raw and instant editing. RichEdit needs rich
    // mode for range display attributes. All input and I/O stay plain.
    if source
        && send(
            edit,
            EM_SETTEXTMODE,
            (TM_RICHTEXT.0 | TM_MULTILEVELUNDO.0 | TM_MULTICODEPAGE.0) as usize,
            0,
        ) != 0
    {
        return Err(Error::new(E_FAIL, "无法启用原生编辑。"));
    }
    send(edit, EM_AUTOURLDETECT, 0, 0);
    send(
        edit,
        EM_SETBKGNDCOLOR,
        0,
        bgr(palette.background).0 as isize,
    );
    send(edit, EM_SETUNDOLIMIT, 0, 0);
    send(edit, EM_EXLIMITTEXT, 0, i32::MAX as isize - 1);
    send(edit, EM_REPLACESEL, 0, text.as_ptr() as isize);
    let count = text_length(edit);
    if count != (text.len() - 1) as isize {
        return Err(Error::new(E_FAIL, "文档未能完整显示。"));
    }
    if count > 0 || source {
        let mut base = style(if source { CODE } else { 0 }, palette, typography);
        if source {
            base.Base.crTextColor = bgr(palette.foreground);
        }
        base.Base.dwMask &= !CFM_BACKCOLOR;
        format(edit, if source { SCF_DEFAULT } else { SCF_ALL }, &base)?;
    }
    let grids = if source || count == 0 {
        Vec::new()
    } else {
        decorate(edit, doc, &text, palette, typography)?
    };
    send(edit, EM_SETSEL, 0, 0);
    Ok((offsets, grids))
}

// Preview controls are rebuilt on demand. Source controls survive tab switches.
pub struct Bookmark {
    pub source: bool,
    pub(crate) top: usize,
    pub(crate) selection: Range<usize>,
    extended: Option<Range<usize>>,
}

type PagingSelection = Rc<std::cell::RefCell<Option<(Range<usize>, Range<usize>)>>>;
pub struct View {
    pub(crate) page: Option<justmd_native::windowed::Page>,
    pub(crate) obsidian: bool,
    pub(crate) pending_hit: std::cell::Cell<Option<Range<usize>>>,
    pub(crate) search_origin: std::cell::Cell<Option<Range<usize>>>,
    pub(crate) carried: PagingSelection,
    edit: HWND,
    offsets: Offsets,
    rules: Rc<dividers::Rules>,
    pub dark: bool,
    pub editable: bool,
    pub dirty: bool,
    pub characters: usize,
    pub protection_status: &'static str,
    palette: Palette,
    typography: Typography,
    styles: custom::Styles,
    auto_font: isize,
    overlay: Option<crate::instant::Overlay>,
    pub overlay_stale: bool,
    pub styled_once: bool,
}

impl Drop for View {
    fn drop(&mut self) {
        PreviewSelection::forget(self.edit.0 as usize);
        unsafe {
            if IsWindow(Some(self.edit)).as_bool() {
                let _ = DestroyWindow(self.edit);
            }
        }
    }
}

impl View {
    pub fn bookmark(&self) -> Bookmark {
        Bookmark {
            source: self.offsets.source(),
            top: self.first_char(),
            selection: self.selection(),
            extended: self.extended_range(),
        }
    }

    pub fn reopen(
        parent: HWND,
        doc: &ReadingDocument,
        prefs: Preferences,
        mark: &Bookmark,
    ) -> Result<Self> {
        let view = Self::prepare(parent, doc, mark.source, prefs)?;
        let len = view.offsets.len();
        view.restore(
            mark.top.min(len),
            mark.selection.start.min(len)..mark.selection.end.min(len),
        );
        if view.page.is_some()
            && let Some(all) = &mark.extended
        {
            view.carried.replace(Some((view.selection(), all.clone())));
        }
        Ok(view)
    }

    pub fn prepare(
        parent: HWND,
        doc: &ReadingDocument,
        source: bool,
        prefs: Preferences,
    ) -> Result<Self> {
        Self::prepare_view(parent, doc, source, prefs, true)
    }

    pub(crate) fn for_print(
        parent: HWND,
        doc: &ReadingDocument,
        prefs: Preferences,
    ) -> Result<Self> {
        Self::prepare_view(parent, doc, false, prefs, false)
    }

    fn prepare_view(
        parent: HWND,
        doc: &ReadingDocument,
        source: bool,
        prefs: Preferences,
        screen: bool,
    ) -> Result<Self> {
        if doc.page().is_some() && (source || !screen) {
            return Err(Error::new(E_FAIL, "分段视图不能直接编辑或打印。"));
        }
        // Keep the current control alive and visible until its replacement is ready.
        let edit = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                MSFTEDIT_CLASS,
                None,
                WS_CHILD
                    | WS_CLIPSIBLINGS
                    | WINDOW_STYLE(
                        (ES_MULTILINE | ES_AUTOVSCROLL | ES_NOHIDESEL) as u32 | ES_NOOLEDRAGDROP,
                    ),
                0,
                0,
                0,
                0,
                Some(parent),
                None,
                None,
                None,
            )?
        };
        resize(parent, edit);
        let system_dark = prefs.system_dark();
        let dark = prefs.theme.is_dark(system_dark);
        let auto_font = send(edit, EM_GETLANGOPTIONS, 0, 0) & IMF_AUTOFONT as isize;
        configure_fonts(edit, prefs.typography(), auto_font);
        match populate(
            edit,
            doc,
            source,
            prefs.theme.palette(system_dark),
            prefs.typography(),
        ) {
            Ok((offsets, grids)) => {
                send(edit, EM_SETZOOM, prefs.size as usize, 15);
                let mut view = Self {
                    page: doc.page().cloned(),
                    obsidian: doc.obsidian(),
                    pending_hit: Default::default(),
                    search_origin: Default::default(),
                    carried: Default::default(),
                    edit,
                    offsets,
                    rules: dividers::Rules::attach(
                        edit,
                        grids,
                        doc,
                        source,
                        screen,
                        prefs.theme.palette(system_dark),
                        prefs.typography(),
                    ),
                    dark,
                    editable: false,
                    dirty: false,
                    characters: doc.characters(),
                    protection_status: if doc.page().is_some_and(|p| !p.can_edit()) {
                        "大文档 · 只读"
                    } else {
                        ""
                    },
                    palette: prefs.theme.palette(system_dark),
                    typography: prefs.typography(),
                    styles: custom::resolved(),
                    auto_font,
                    overlay: None,
                    overlay_stale: false,
                    styled_once: false,
                };
                if screen {
                    canvas::attach(edit, doc, source, prefs)?;
                    if view.page.is_some() {
                        canvas::bind_selection(edit, Rc::clone(&view.carried));
                    }
                }
                view.reflow(prefs.size);
                if source {
                    // Unknown rich objects or replaced NULs must not reach disk.
                    view.editable = crate::editing::same_text(&doc.source(), &view.content()?);
                }
                if view.editable {
                    if !unsafe { SetWindowSubclass(edit, Some(source_proc), 2, 0) }.as_bool() {
                        return Err(Error::new(E_FAIL, "无法启用输入法保护。"));
                    }
                    send(edit, EM_SETUNDOLIMIT, 256, 0);
                    send(edit, EM_EMPTYUNDOBUFFER, 0, 0);
                    let mask = send(edit, EM_GETEVENTMASK, 0, 0);
                    send(
                        edit,
                        EM_SETEVENTMASK,
                        0,
                        mask | (ENM_CHANGE | ENM_SELCHANGE) as isize,
                    );
                } else if send(edit, EM_SETREADONLY, 1, 0) == 0 {
                    return Err(Error::new(E_FAIL, "无法启用只读模式。"));
                }
                Ok(view)
            }
            Err(error) => {
                unsafe {
                    let _ = DestroyWindow(edit);
                }
                Err(error)
            }
        }
    }

    pub fn title(&self, parent: HWND, doc: &ReadingDocument) {
        let mut name = doc.path().file_name().unwrap_or_default().to_owned();
        let mode = if self.instant() {
            "即时编辑"
        } else if self.editable {
            "源码编辑"
        } else if self.source() {
            "源码（只读，含不兼容字符）"
        } else {
            "预览"
        };
        let status = if !self.protection_status.is_empty() {
            self.protection_status
        } else if self.dirty {
            "未保存"
        } else {
            "已保存"
        };
        let marker = if self.dirty { "● " } else { "" };
        name.push(format!(
            "  —  {mode} · {marker}{status} · {} 字 · 约 {} 分钟",
            self.characters,
            self.characters.div_ceil(350).max(1)
        ));
        unsafe {
            let _ = SetWindowTextW(parent, &HSTRING::from(name.as_os_str()));
        }
    }

    pub fn show(&self, parent: HWND, doc: &ReadingDocument) {
        self.title(parent, doc);
        self.show_child(parent);
    }

    pub fn show_child(&self, parent: HWND) {
        unsafe {
            let dark = self.dark as i32;
            let _ = DwmSetWindowAttribute(
                parent,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                (&raw const dark).cast(),
                size_of_val(&dark) as u32,
            );
            let _ = ShowWindow(self.edit, SW_SHOW);
            if !cfg!(test) && !IsWindowVisible(parent).as_bool() {
                crate::host::placement::show(parent);
            }
            // Replacing a background view must never activate its window.
            // On a non-input desktop SetFocus can also block for two seconds
            // while waiting for activation. WM_SETFOCUS handles a later visit.
            if IsWindowVisible(parent).as_bool() && GetActiveWindow() == parent {
                // A passive reading surface has no insertion point. Keyboard
                // navigation is forwarded by the owner until a mouse selection.
                let _ = SetFocus(Some(if self.source() { self.edit } else { parent }));
            }
        }
    }

    pub fn composing(&self) -> bool {
        self.editable && unsafe { GetWindowLongPtrW(self.edit, GWLP_USERDATA) } != 0
    }

    pub fn boundary(&self) {
        if self.editable {
            send(self.edit, EM_STOPGROUPTYPING, 0, 0);
        }
    }

    pub fn hide_source(&self) {
        self.boundary();
        unsafe {
            let _ = ShowWindow(self.edit, SW_HIDE);
        }
    }

    pub fn content(&self) -> Result<String> {
        let count = text_length(self.edit);
        if !(0..=16 * 1024 * 1024).contains(&count) {
            return Err(Error::new(
                E_FAIL,
                "无法读取完整源码或文件超过 16 MiB。修改仍保留在窗口中。",
            ));
        }
        let mut text = vec![0u16; count as usize + 1];
        let get = GETTEXTEX {
            cb: (text.len() * 2) as u32,
            flags: GT_RAWTEXT,
            codepage: 1200,
            ..Default::default()
        };
        let n = send(
            self.edit,
            EM_GETTEXTEX,
            (&raw const get) as usize,
            text.as_mut_ptr() as isize,
        );
        if n != count {
            return Err(Error::new(E_FAIL, "未能读取完整的编辑内容。"));
        }
        text.pop();
        String::from_utf16(&text).map_err(|_| Error::new(E_FAIL, "当前输入包含不完整的字符。"))
    }

    pub fn len(&self) -> Option<usize> {
        text_length(self.edit).try_into().ok()
    }

    /// One Markdown operation is one RichEdit undo record. In particular,
    /// navigating to a link target or a neighbouring cell is selection-only.
    pub fn apply_edit(&self, edit: Edit) -> Result<()> {
        if !self.editable || self.composing() {
            return Ok(());
        }
        let length = text_length(self.edit);
        let text = edit.text.replace('\n', "\r");
        let next = length - edit.range.len() as isize + text.encode_utf16().count() as isize;
        if length < 0
            || edit.range.start > edit.range.end
            || edit.range.end > length as usize
            || edit.selection.start > edit.selection.end
            || edit.selection.end > next as usize
            || next > 16 * 1024 * 1024
            || text.contains('\0')
        {
            return Err(Error::new(E_FAIL, "编辑范围无效或内容超过原生预览限制。"));
        }
        self.boundary();
        if !edit.range.is_empty() || !text.is_empty() {
            self.set_selection(edit.range.clone());
            // A protected or folded range must never redirect the change.
            if self.selection() != edit.range {
                return Err(Error::new(E_FAIL, "无法完整选中要修改的源码。"));
            }
            send(
                self.edit,
                EM_REPLACESEL,
                1,
                HSTRING::from(text).as_ptr() as isize,
            );
            self.boundary();
            if text_length(self.edit) != next {
                return Err(Error::new(
                    E_FAIL,
                    "编辑控件未能完整写入，请检查文本并撤销。",
                ));
            }
        }
        self.select_match(edit.selection);
        unsafe {
            let _ = SetFocus(Some(self.edit));
        }
        Ok(())
    }

    // Toolbar feedback is bounded even in a document with very long lines.
    // Keep source coordinates local and don't disturb the live selection.
    pub fn selection_context(&self) -> Option<(String, Range<usize>)> {
        let range = self.selection();
        if range.len() > 2048 || self.composing() {
            return None;
        }
        let start = range.start.saturating_sub(1024);
        let end = (range.end + 1024).min(text_length(self.edit).max(0) as usize);
        if end < range.end {
            return None;
        }
        let mut buffer = vec![0; 2 * (end - start) + 1];
        let mut request = TEXTRANGEW {
            chrg: CHARRANGE {
                cpMin: start as i32,
                cpMax: end as i32,
            },
            lpstrText: PWSTR(buffer.as_mut_ptr()),
        };
        let n = send(self.edit, EM_GETTEXTRANGE, 0, (&raw mut request) as isize) as usize;
        if n != end - start {
            return None;
        }
        let from = range.start - start;
        let to = range.end - start;
        let left = buffer[..from]
            .iter()
            .rposition(|&c| c == 13)
            .map_or(0, |i| i + 1);
        let right = buffer[to..n]
            .iter()
            .position(|&c| c == 13)
            .map_or(n, |i| to + i);
        Some((
            String::from_utf16_lossy(&buffer[left..right]),
            from - left..to - left,
        ))
    }

    // Intercept native shortcuts before TranslateMessage, which may
    // otherwise insert rich clipboard data without sending WM_PASTE.
    pub fn plain_key(&self, msg: &MSG) -> bool {
        if msg.hwnd != self.edit || msg.message != WM_KEYDOWN || !self.editable || self.composing()
        {
            return false;
        }
        let down = |key: VIRTUAL_KEY| unsafe { GetKeyState(key.0 as i32) < 0 };
        if down(VK_MENU) {
            return false;
        } // Preserve AltGr characters.
        let key = VIRTUAL_KEY(msg.wParam.0 as u16);
        let action = match (down(VK_CONTROL), down(VK_SHIFT), key) {
            (true, _, VK_V) | (false, true, VK_INSERT) => WM_PASTE,
            (true, false, VK_X) | (false, true, VK_DELETE) => WM_CUT,
            (true, false, VK_INSERT) => WM_COPY,
            // RichEdit formatting would not be represented in Markdown.
            (true, _, VK_B | VK_I | VK_U | VK_J | VK_L | VK_R) => return true,
            _ => return false,
        };
        send(self.edit, action, 0, 0);
        true
    }

    pub fn insert_tab(&self) {
        if self.editable && !self.composing() {
            send(
                self.edit,
                EM_REPLACESEL,
                1,
                windows::core::w!("\t").as_ptr() as isize,
            );
            send(self.edit, EM_SCROLLCARET, 0, 0);
        }
    }

    pub fn undo(&self, redo: bool) {
        if self.editable && !self.composing() {
            self.boundary();
            send(self.edit, if redo { EM_REDO } else { EM_UNDO }, 0, 0);
            send(self.edit, EM_SCROLLCARET, 0, 0);
        }
    }

    pub fn remap(&mut self, doc: &ReadingDocument) {
        self.offsets = Offsets::encode(doc, true).0;
        self.characters = doc.characters();
    }

    pub fn restyle_source(&mut self, parent: HWND, prefs: Preferences) -> Result<()> {
        let system_dark = prefs.system_dark();
        let palette = prefs.theme.palette(system_dark);
        if self.instant() && self.overlay_stale {
            self.refresh_overlay(self.content()?)?;
        }
        if self.palette == palette
            && self.typography == prefs.typography()
            && self.styles == custom::resolved()
        {
            self.layout(parent, prefs);
            return Ok(());
        }
        configure_fonts(self.edit, prefs.typography(), self.auto_font);
        let mut base = style(CODE, palette, prefs.typography());
        base.Base.crTextColor = bgr(palette.foreground);
        base.Base.dwMask &= !CFM_BACKCOLOR;
        send(
            self.edit,
            EM_SETBKGNDCOLOR,
            0,
            bgr(palette.background).0 as isize,
        );
        instant::present(self.edit, |_| format(self.edit, SCF_DEFAULT, &base))?;
        self.dark = prefs.theme.is_dark(system_dark);
        canvas::theme(self.edit, palette);
        self.theme(palette, prefs.typography())?;
        self.styles = custom::resolved();
        self.layout(parent, prefs);
        Ok(())
    }

    fn first_char(&self) -> usize {
        let line = send(self.edit, EM_GETFIRSTVISIBLELINE, 0, 0);
        send(self.edit, EM_LINEINDEX, line as usize, 0).max(0) as usize
    }

    pub fn top(&self, doc: &ReadingDocument) -> usize {
        self.offsets.display(doc, self.first_char())
    }

    pub fn display_position(&self, doc: &ReadingDocument) -> usize {
        self.offsets.display(doc, self.selection().start)
    }

    pub fn handle(&self) -> HWND {
        self.edit
    }

    pub fn owns(&self, control: usize) -> bool {
        self.edit.0 as usize == control
    }

    pub fn reflow(&self, size: u32) {
        canvas::reflow(self.edit, size);
        let mut rect = RECT::default();
        send(self.edit, EM_GETRECT, 0, (&raw mut rect) as isize);
        let dpi = unsafe { GetDpiForWindow(self.edit) }.max(1);
        let pixels = (rect.right - rect.left).max(1) as u64;
        // RichEdit paragraph tab stops are specified in pre-zoom twips.
        let twips = ((pixels * 1440 * 15) / (dpi as u64 * size as u64)).min(1_000_000) as u32;
        if self.rules.width.replace(twips) == twips {
            return;
        }
        if self.rules.grids.is_empty() {
            self.rules.reflow();
            return;
        }
        let top = self.first_char();
        let selection = self.selection();
        let visible = unsafe { IsWindowVisible(self.edit) }.as_bool();
        if visible {
            send(self.edit, WM_SETREDRAW, 0, 0);
        }
        let mask = send(self.edit, EM_GETEVENTMASK, 0, 0);
        send(
            self.edit,
            EM_SETEVENTMASK,
            0,
            mask & !(ENM_SELCHANGE as isize),
        );
        for grid in &self.rules.grids {
            let inset = grid.inset(twips) as i32;
            let mut para = PARAFORMAT2 {
                Base: PARAFORMAT {
                    cbSize: size_of::<PARAFORMAT2>() as u32,
                    dwMask: PFM_TABSTOPS
                        | PFM_STARTINDENT
                        | PFM_OFFSET
                        | PFM_SPACEBEFORE
                        | PFM_SPACEAFTER
                        | PFM_LINESPACING,
                    dxStartIndent: inset,
                    ..Default::default()
                },
                // 8 px above and below the single-spaced row.
                dySpaceBefore: 120,
                dySpaceAfter: 120,
                ..Default::default()
            };
            para.Base.cTabCount = grid.tabs(twips, &mut para.Base.rgxTabs);
            select(self.edit, &grid.range);
            send(self.edit, EM_SETPARAFORMAT, 0, (&raw const para) as isize);
        }
        self.rules.reflow();
        self.restore(top, selection);
        send(self.edit, EM_SETEVENTMASK, 0, mask);
        if visible {
            send(self.edit, WM_SETREDRAW, 1, 0);
            unsafe {
                let _ = InvalidateRect(Some(self.edit), None, true);
            }
        }
    }

    pub fn layout(&self, parent: HWND, prefs: Preferences) {
        let top = self.first_char();
        let selection = self.selection();
        unsafe {
            SetWindowLongPtrW(parent, GWLP_USERDATA, prefs.width as isize);
        }
        send(self.edit, EM_SETZOOM, prefs.size as usize, 15);
        resize(parent, self.edit);
        self.reflow(prefs.size);
        self.restore(top, selection);
    }

    pub fn refresh_theme(
        &self,
        parent: HWND,
        doc: &ReadingDocument,
        prefs: Preferences,
    ) -> Result<Self> {
        let mut view = Self::prepare(parent, doc, self.offsets.source(), prefs)?;
        view.dirty = self.dirty;
        view.protection_status = self.protection_status;
        let shown = self.selection();
        view.restore(self.first_char(), shown.clone());
        view.carried.replace(self.carried.borrow().clone());
        if let Some(exact) = PreviewSelection::observe(self.edit.0 as usize, &shown) {
            view.remember_selection(shown, exact);
        }
        view.show(parent, doc);
        Ok(view)
    }

    pub fn source(&self) -> bool {
        self.offsets.source()
    }

    pub fn find_after(
        &self,
        text: &[u16],
        flags: FINDREPLACE_FLAGS,
        from: usize,
    ) -> Option<Range<usize>> {
        if text.first() == Some(&0)
            || text.last() != Some(&0)
            || !self.source() && from >= self.offsets.len()
        {
            return None;
        }
        let mut query = FINDTEXTEXW {
            chrg: CHARRANGE {
                cpMin: from as i32,
                cpMax: -1,
            },
            lpstrText: PCWSTR(text.as_ptr()),
            ..Default::default()
        };
        let found = send(
            self.edit,
            EM_FINDTEXTEXW,
            (flags | FR_DOWN).0 as usize,
            (&raw mut query) as isize,
        );
        let range = query.chrgText;
        (found >= 0 && range.cpMin >= from as i32 && range.cpMax > range.cpMin)
            .then_some(range.cpMin as usize..range.cpMax as usize)
    }

    pub fn selected_query(&self) -> Option<String> {
        let selection = self.selection();
        if selection.is_empty()
            || selection.len() > 512
            || !self.source() && selection.end > self.offsets.len()
        {
            return None;
        }
        // A RichEdit paragraph mark occupies a single position. Allow room
        // for expanded CRLF pairs and the terminating NUL as well.
        let mut buffer = [0u16; 1025];
        let mut request = TEXTRANGEW {
            chrg: CHARRANGE {
                cpMin: selection.start as i32,
                cpMax: selection.end as i32,
            },
            lpstrText: PWSTR(buffer.as_mut_ptr()),
        };
        let n = send(self.edit, EM_GETTEXTRANGE, 0, (&raw mut request) as isize) as usize;
        let text = String::from_utf16(buffer.get(..n)?).ok()?;
        let invalid = [
            '\0', '\r', '\n', '\x0B', '\x0C', '\u{85}', '\u{2028}', '\u{2029}', '\u{FFFC}',
        ];
        (n <= 512 && !text.trim().is_empty() && !text.contains(invalid)).then_some(text)
    }

    pub fn set_selection(&self, range: Range<usize>) {
        self.carried.replace(None);
        grid::unmark(self.edit);
        PreviewSelection::observe(self.edit.0 as usize, &range);
        if self.instant() && !self.composing() {
            instant::select_source(self.edit, range.start, range.end);
        } else {
            send(self.edit, EM_SETSEL, range.start, range.end as isize);
        }
    }

    pub fn select_match(&self, range: Range<usize>) {
        self.set_selection(range);
        send(self.edit, EM_SCROLLCARET, 0, 0);
    }

    pub fn selection(&self) -> Range<usize> {
        selection(self.edit)
    }

    pub fn select_all(&self) {
        PreviewSelection::forget(self.edit.0 as usize);
        send(self.edit, EM_SETSEL, 0, -1);
        if let Some(page) = &self.page {
            self.carried
                .replace(Some((self.selection(), 0..page.text().len())));
        }
    }

    pub fn copy(&self) {
        if let Some(text) = self.carried_text() {
            let _ = copy_source(self.edit, &text);
            return;
        }
        send(self.edit, WM_COPY, 0, 0);
    }

    fn restore(&self, top: usize, selection: Range<usize>) {
        self.set_selection(selection);
        let line = send(self.edit, EM_EXLINEFROMCHAR, 0, top as isize);
        let first = send(self.edit, EM_GETFIRSTVISIBLELINE, 0, 0);
        send(self.edit, EM_LINESCROLL, 0, line - first);
    }

    fn remember_selection(&self, shown: Range<usize>, exact: Range<usize>) {
        PreviewSelection::remember(self.edit.0 as usize, shown, exact);
        let mask = send(self.edit, EM_GETEVENTMASK, 0, 0);
        send(self.edit, EM_SETEVENTMASK, 0, mask | ENM_SELCHANGE as isize);
    }

    pub fn inherit(&mut self, old: &View, doc: &ReadingDocument) {
        let top = self.offsets.viewport(doc, old.top(doc));
        let before = old.selection();
        let selection = PreviewSelection::observe(old.edit.0 as usize, &before)
            .unwrap_or_else(|| self.offsets.selection(doc, &old.offsets, before.clone()));
        self.restore(top, selection.clone());
        if !self.source() && old.source() {
            self.remember_selection(selection, before);
        }
    }

    pub fn jump(&self, doc: &ReadingDocument, offset: usize) {
        let pos = self.offsets.viewport(doc, offset);
        self.restore(pos, pos..pos);
    }

    pub fn heading(&self, doc: &ReadingDocument, next: bool) {
        if let Some(pos) = self
            .offsets
            .heading(&doc.headings, self.selection().start, next)
        {
            self.restore(pos, pos..pos);
        }
    }
}

// The clipboard receives literal Markdown, including all folded spans.
// Refuse to cut if RichEdit cannot supply the complete selection.
// Ctrl+A can include RichEdit's implicit final paragraph mark. It has a
// character position but no corresponding UTF-16 unit in GT_RAWTEXT.
fn selection(edit: HWND) -> Range<usize> {
    let mut range = CHARRANGE::default();
    send(edit, EM_EXGETSEL, 0, (&raw mut range) as isize);
    let mut end = range.cpMax.max(0) as usize;
    if range.cpMin < range.cpMax {
        let length = text_length(edit);
        if length >= 0 {
            end = end.min(length as usize);
        }
    }
    (range.cpMin.max(0) as usize).min(end)..end
}

fn text_length(edit: HWND) -> isize {
    let query = GETTEXTLENGTHEX {
        flags: GTL_PRECISE | GTL_NUMCHARS,
        codepage: 1200,
    };
    send(edit, EM_GETTEXTLENGTHEX, (&raw const query) as usize, 0)
}

fn selected_text(edit: HWND) -> Result<String> {
    let count = selection(edit).len();
    if !(0..=16 * 1024 * 1024).contains(&count) {
        return Err(Error::new(E_FAIL, "选区过大。"));
    }
    let mut units = vec![0u16; count + 1];
    let query = GETTEXTEX {
        cb: (units.len() * 2) as u32,
        flags: GETTEXTEX_FLAGS(GT_SELECTION.0 | GT_RAWTEXT.0),
        codepage: 1200,
        ..Default::default()
    };
    let n = send(
        edit,
        EM_GETTEXTEX,
        (&raw const query) as usize,
        units.as_mut_ptr() as isize,
    );
    if n != count as isize {
        return Err(Error::new(E_FAIL, "无法读取完整选区。"));
    }
    String::from_utf16(&units[..n as usize]).map_err(|_| Error::new(E_FAIL, "无法读取完整选区。"))
}

pub fn copy_source(owner: HWND, source: &str) -> Result<()> {
    if source.contains('\0') {
        return Err(Error::new(E_FAIL, "源码含有空字符，无法完整复制到剪贴板。"));
    }
    let units: Vec<_> = source.encode_utf16().chain([0]).collect();
    unsafe {
        let memory = GlobalAlloc(GMEM_MOVEABLE, size_of_val(units.as_slice()))?;
        let dst = GlobalLock(memory).cast::<u16>();
        if dst.is_null() {
            let error = Error::from_thread();
            let _ = GlobalFree(Some(memory));
            return Err(error);
        }
        dst.copy_from_nonoverlapping(units.as_ptr(), units.len());
        let _ = GlobalUnlock(memory);
        let result = OpenClipboard(Some(owner)).and_then(|_| {
            let transfer = EmptyClipboard()
                .and_then(|_| SetClipboardData(CF_UNICODETEXT.0.into(), Some(HANDLE(memory.0))));
            let _ = CloseClipboard();
            transfer
        });
        // The system owns the allocation only after a successful transfer.
        if result.is_err() {
            let _ = GlobalFree(Some(memory));
        }
        result.map(|_| ())
    }
}

#[test]
fn rich_edit_preview_and_source_roundtrip_without_showing_a_window() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("文档.md");
    std::fs::write(&path, "# 🧭\r\n\r\n**正文**\r\n").unwrap();
    let doc = ReadingDocument::open(&path).unwrap();
    crate::host::with_window(|parent, _| {
        crate::home::check_hidden(parent)?;
        instant::check(parent,&doc,&path)?;
        crate::host::check_format(parent,&path)?;
        {
            let boundary=dir.path().join("selection.md");
            let prefix="🧭".repeat(256);
            std::fs::write(&boundary,format!("{prefix}x   ")).unwrap();
            let sample=ReadingDocument::open(&boundary).unwrap();
            let view=View::prepare(parent,&sample,true,Preferences::default())?;
            view.set_selection(0..512);
            assert_eq!(view.selected_query(),Some(prefix));
            view.set_selection(0..513);
            assert!(view.selected_query().is_none());
            view.set_selection(513..516);
            assert!(view.selected_query().is_none());
        }
        let read = View::prepare(parent, &doc, false, Preferences::default())?;
        crate::dock::check_hidden(parent,&read,&doc)?;
        let term = "正文".encode_utf16().chain([0]).collect::<Vec<_>>();
        let hit = read.find_after(&term, FR_DOWN, 0).unwrap();
        assert!(read.find_after(&term, FR_DOWN, hit.end).is_none());
        read.select_match(hit);
        assert_eq!(read.selection(), 3..5);
        let saved=read.bookmark();
        let restored=View::reopen(parent,&doc,Preferences::default(),&saved)?;
        assert_eq!(restored.selection(),3..5);
        drop(restored);
        read.select_match(read.find_after(&term, FINDREPLACE_FLAGS(0),0).unwrap());
        read.layout(
            parent,
            Preferences {
                width: 600,
                size: 18,
                ..Default::default()
            },
        );
        assert_eq!(read.selection(), 3..5);
        assert_ne!(
            send(read.edit, EM_GETOPTIONS, 0, 0) as u32 & ECO_READONLY,
            0
        );
        let mut format = CHARFORMATW {
            cbSize: size_of::<CHARFORMATW>() as u32,
            ..Default::default()
        };
        send(
            read.edit,
            EM_GETCHARFORMAT,
            SCF_SELECTION as usize,
            &mut format as *mut _ as isize,
        );
        assert!(format.dwEffects.contains(CFE_BOLD));

        let source = View::prepare(
            parent,
            &doc,
            true,
            Preferences {
                theme: justmd_native::appearance::Theme::Dark,
                ..Default::default()
            },
        )?;
        assert!(source.dark);
        source.restore(
            0,
            source
                .offsets
                .selection(&doc, &read.offsets, read.selection()),
        );
        assert_eq!(source.selection(), 8..10);
        assert_eq!(send(source.edit,EM_GETOPTIONS,0,0) as u32 & ECO_READONLY,0);
        assert!(source.editable);
        assert_eq!(source.content()?,"# 🧭\r\r**正文**\r");
        assert_ne!(send(source.edit,EM_GETEVENTMASK,0,0) as u32 & ENM_CHANGE,0);
        let insert = windows::core::w!("替换😀");
        send(source.edit,EM_REPLACESEL,1,insert.as_ptr() as isize);
        assert_eq!(source.content()?,"# 🧭\r\r**替换😀**\r");
        source.hide_source();
        source.undo(false);
        assert_eq!(source.content()?,"# 🧭\r\r**正文**\r");
        source.undo(true);
        assert_eq!(source.content()?,"# 🧭\r\r**替换😀**\r");
        source.insert_tab();
        assert!(source.content()?.contains('\t'));
        source.undo(false);
        assert_eq!(source.content()?,"# 🧭\r\r**替换😀**\r");

        std::fs::write(&path,"A\0B").unwrap();
        let nul = ReadingDocument::open(&path).unwrap();
        let locked=View::prepare(parent,&nul,true,Preferences::default())?;
        assert!(!locked.editable);
        assert_ne!(send(locked.edit,EM_GETOPTIONS,0,0) as u32 & ECO_READONLY,0);
        crate::host::check_editor(parent,&path)?;

        // Verify actual RichEdit formatting without touching the clipboard,
        // launching a browser, or invoking an associated image viewer.
        let sample = "---\nlitemark_tables:\n  0:\n    columns:\n      右: { type: single_select, width: 144 }\n---\n\n| 左 | 中 | 右 |\n| --- | :---: | ---: |\n| [文档](a.md) | ~~删除~~ | 1<br>2 |\n\n![测试](图.png)\n\n~~~rust\nlet x = 2;\n~~~\n\n$$\n\\frac{1}{3}\n$$\n\n~~~mermaid\nflowchart LR\nA --> B\n~~~";
        std::fs::write(&path, sample).unwrap();
        let md = ReadingDocument::open(&path).unwrap();
        let styled = View::prepare(parent, &md, false, Preferences::default())?;
        let effects = |range: &Range<usize>| {
            select(styled.edit,range);
            let mut fmt = CHARFORMAT2W::default();
            fmt.Base.cbSize = size_of::<CHARFORMAT2W>() as u32;
            send(styled.edit, EM_GETCHARFORMAT, SCF_SELECTION as usize, (&raw mut fmt) as isize);
            fmt
        };
        let table = &md.elements.tables[0];
        let header = effects(&table.cells[0]);
        assert_eq!({header.Base.yHeight}, 180);
        assert!(header.Base.dwEffects.contains(CFE_AUTOBACKCOLOR));
        let mut para = PARAFORMAT {cbSize: size_of::<PARAFORMAT>() as u32,..Default::default()};
        send(styled.edit,EM_GETPARAFORMAT,0,(&raw mut para) as isize);
        assert_eq!(para.cTabCount,2);
        for range in [&md.elements.links[0].range,&md.elements.images[0].range] {
            assert!(effects(range).Base.dwEffects.contains(CFE_LINK));
        }
        let strike = &table.cells[4];
        assert!(effects(&(strike.start..strike.end-1)).Base.dwEffects.contains(CFE_STRIKEOUT));
        let status = table.cells[5].start;
        let status = effects(&(status..status+1));
        assert!(!status.Base.dwEffects.contains(CFE_AUTOBACKCOLOR));
        assert_eq!(md.elements.figures.len(), 2);
        for figure in &md.elements.figures {
            let first = figure.range.start;
            assert!(effects(&(first..first+1)).Base.dwEffects.contains(CFE_LINK));
            crate::viewer::check_hidden(parent,figure)?;
        }
        let block = &md.elements.code_blocks[0];
        let ink = effects(&(block.range.start..block.range.start+3));
        assert!(ink.Base.dwMask.contains(CFM_BACKCOLOR));
        assert_eq!({ink.Base.crTextColor},bgr(if styled.dark {0xcba8f5}else{0x804599}));
        assert_eq!(send(styled.edit, EM_GETEVENTMASK, 0, 0) as u32 & ENM_LINK,ENM_LINK);
        Ok(())
    })
    .unwrap();
}
