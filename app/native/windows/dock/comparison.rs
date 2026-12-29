//! Owner-drawn comparison frame. Two real read-only stories retain native
//! selection, keyboard scrolling, Unicode shaping and accessible text.
use super::*;
use windows::Win32::UI::Controls::{EM_REPLACESEL, EM_SETREADONLY, RichEdit::*};
thread_local! {
    static FRAME:Cell<(bool,bool)>=const{Cell::new((false,false))};
}
#[derive(Clone, Copy)]
pub(super) struct Frame {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    compact: bool,
    stale: bool,
}
impl Frame {
    fn new(w: i32, h: i32, stale: bool) -> Self {
        let compact = w < 600;
        let width = (if compact { w - 16 } else { w * 94 / 100 }).clamp(1, 1152);
        let height = (if compact { h - 16 } else { h * 84 / 100 }).clamp(1, 780);
        Self {
            x: (w - width) / 2,
            y: (h - height) / 2,
            width,
            height,
            compact,
            stale,
        }
    }
    fn body(&self) -> (i32, i32) {
        let top = self.y + 50 + if self.stale { 42 } else { 0 };
        (top, (self.y + self.height - top - 55).max(1))
    }
    fn side(&self, right: bool) -> (i32, i32, i32, i32) {
        let (top, h) = self.body();
        let i = i32::from(right);
        if self.compact {
            (
                self.x + 13,
                top + i * (h / 2) + 10,
                self.width - 26,
                h / 2 - 18,
            )
        } else {
            (
                self.x + i * self.width / 2 + 20,
                top + 16,
                self.width / 2 - 40,
                h - 34,
            )
        }
    }
}
pub(super) fn layout(
    c: &Controls,
    name: &str,
    size: (i32, i32),
    stale: bool,
    conflict: bool,
    mut place: impl FnMut(u16, i32, i32, i32, i32),
) {
    let (w, h) = size;
    let f = Frame::new(w, h, stale);
    FRAME.set((stale, conflict));
    c.label(BACK_COMPARE, name);
    place(BACK_COMPARE, 0, 0, w, h);
    for (id, right) in [(LEFT, false), (RIGHT, true)] {
        let (x, y, w, h) = f.side(right);
        place(id, x + 9, y + 37, w - 18, h - 46);
    }
    let end = f.x + f.width;
    let y = f.y + f.height - 41;
    if stale {
        c.label(REFRESH, "刷新对比");
        place(REFRESH, end - 100, f.y + 57, 82, 27);
    }
    let mut x = end - if f.compact { 10 } else { 18 };
    let mut button = |id, title: &str, width: i32| {
        c.label(id, title);
        x -= width;
        place(id, x, y, width, 28);
        x -= 6;
    };
    if conflict {
        let width = ((f.width - 44) / 4).clamp(55, 84);
        button(OVERWRITE, "覆盖更新", width);
        button(SAVE_AS, "另存为…", width);
        button(UPDATE, "抛弃当前", width);
        button(DETAILS, "取消", 49);
    } else {
        button(UPDATE, "更新", 62);
        button(IGNORE, "忽略", 62);
        button(DETAILS, "关闭详情", 73);
    }
    unsafe {
        let _ = InvalidateRect(Some(c.get(BACK_COMPARE)), None, false);
    }
}
fn tone(p: Palette, right: bool) -> (u32, u32) {
    match (p.background < p.foreground, right) {
        (false, false) => (0xffceca, 0x791d24),
        (false, true) => (0xa8ebbd, 0x13472a),
        (true, false) => (0x653238, 0xffdad6),
        (true, true) => (0x244e34, 0xd1f7dd),
    }
}
pub(super) fn paint(item: &DRAWITEMSTRUCT, p: Palette, name: &str, dpi: i32) {
    let dc = item.hDC;
    let px = |n: i32| (n * dpi + 48) / 96;
    let area = item.rcItem;
    let (stale, conflict) = FRAME.get();
    let f = Frame::new(area.right * 96 / dpi, area.bottom * 96 / dpi, stale);
    let box_ = |x, y, w, h| rect(px(x), px(y), px(w), px(h));
    let label = |text: &str, mut r: RECT, color, sz: i32, weight| unsafe {
        let font = CreateFontW(
            -px(sz),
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
            CLEARTYPE_QUALITY,
            0,
            w!("Microsoft YaHei UI"),
        );
        let old = SelectObject(dc, font.into());
        SetTextColor(dc, bgr(color));
        SetBkMode(dc, TRANSPARENT);
        DrawTextW(
            dc,
            &mut text.encode_utf16().collect::<Vec<_>>(),
            &mut r,
            DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
        );
        SelectObject(dc, old);
        let _ = DeleteObject(font.into());
    };
    let fill = |area: RECT, color| unsafe {
        SetDCBrushColor(dc, bgr(color));
        FillRect(dc, &area, HBRUSH(GetStockObject(DC_BRUSH).0));
    };
    let dim = mix(p.background, 0, 77);
    fill(area, dim);
    panel(
        dc,
        box_(f.x, f.y, f.width, f.height),
        px(16),
        0,
        dim,
        p.background,
        p.separator,
    );
    let x = f.x + 16;
    label(
        if conflict {
            "保存冲突"
        } else {
            "源文件已更新"
        },
        box_(x, f.y, 103, 50),
        p.foreground,
        14,
        650,
    );
    label(
        name,
        box_(x + 107, f.y, f.width - 144, 50),
        p.secondary,
        12,
        400,
    );
    fill(box_(f.x, f.y + 49, f.width, 1), p.separator);
    if stale {
        fill(
            box_(f.x + 1, f.y + 50, f.width - 2, 42),
            mix(p.background, 0xeaa335, 28),
        );
        label(
            "源文件再次变化",
            box_(x, f.y + 50, f.width - 130, 42),
            if p.foreground > p.background {
                0xffcf88
            } else {
                0x905409
            },
            12,
            600,
        );
    }
    let (y, h) = f.body();
    if !f.compact {
        fill(box_(f.x + f.width / 2, y, 1, h), p.separator);
    }
    fill(box_(f.x, y + h, f.width, 1), p.separator);
    if f.width > 720 {
        label(
            if conflict {
                "当前修改尚未写入源文件。"
            } else {
                "更新会重新读取源文件。"
            },
            box_(x, y + h, 300, 55),
            p.secondary,
            12,
            400,
        );
    }
    for right in [false, true] {
        let (x, y, w, h) = f.side(right);
        let (bg, fg) = tone(p, right);
        label(
            if right { "源文件" } else { "当前文档" },
            box_(x, y, 64, 21),
            p.foreground,
            13,
            650,
        );
        panel(dc, box_(x + 66, y, 58, 21), px(4), 0, p.background, bg, bg);
        label(
            if right {
                "新增内容"
            } else {
                "原有内容"
            },
            box_(x + 72, y, 50, 21),
            fg,
            11,
            600,
        );
        panel(
            dc,
            box_(x, y + 28, w, h - 28),
            px(6),
            0,
            p.background,
            p.background,
            p.separator,
        );
    }
}
pub(super) fn recolor(h: HWND, p: Palette, right: bool) {
    unsafe {
        let mut scroll = POINT::default();
        let mut selected = CHARRANGE::default();
        SendMessageW(
            h,
            EM_GETSCROLLPOS,
            None,
            Some(LPARAM((&raw mut scroll) as isize)),
        );
        SendMessageW(
            h,
            EM_EXGETSEL,
            None,
            Some(LPARAM((&raw mut selected) as isize)),
        );
        let mut buf = vec![0; GetWindowTextLengthW(h).max(0) as usize * 2 + 1];
        let n = GetWindowTextW(h, &mut buf).max(0) as usize;
        styles(h, &String::from_utf16_lossy(&buf[..n]), p, right, false);
        SendMessageW(
            h,
            EM_EXSETSEL,
            None,
            Some(LPARAM((&raw const selected) as isize)),
        );
        SendMessageW(
            h,
            EM_SETSCROLLPOS,
            None,
            Some(LPARAM((&raw const scroll) as isize)),
        );
    }
}
pub(super) fn populate(h: HWND, text: &str, p: Palette, right: bool) {
    styles(h, text, p, right, true);
}
fn styles(h: HWND, text: &str, p: Palette, right: bool, replace: bool) {
    let content = text.replace("\r\n", "\n").replace('\r', "\n");
    let send = |id, w, l| unsafe { SendMessageW(h, id, Some(WPARAM(w)), Some(LPARAM(l))) };
    send(WM_SETREDRAW, 0, 0);
    send(EM_SETREADONLY, 0, 0);
    send(EM_SETBKGNDCOLOR, 0, bgr(p.background).0 as isize);
    if replace {
        let value = HSTRING::from(&content);
        send(EM_EXLIMITTEXT, 0, 256 * 1024);
        send(EM_SETSEL, 0, -1);
        send(EM_REPLACESEL, 0, value.as_ptr() as isize);
    }
    let (bg, fg) = tone(p, right);
    let mut fmt = CHARFORMAT2W {
        Base: CHARFORMATW {
            cbSize: size_of::<CHARFORMAT2W>() as u32,
            dwMask: CFM_BACKCOLOR | CFM_COLOR | CFM_UNDERLINE | CFM_STRIKEOUT | CFM_SIZE,
            yHeight: 195,
            crTextColor: bgr(p.foreground),
            ..Default::default()
        },
        crBackColor: bgr(p.background),
        ..Default::default()
    };
    send(
        EM_SETCHARFORMAT,
        SCF_ALL as usize,
        (&raw const fmt) as isize,
    );
    fmt.Base.crTextColor = bgr(fg);
    fmt.crBackColor = bgr(bg);
    fmt.Base.dwEffects = if right { CFE_UNDERLINE } else { CFE_STRIKEOUT };
    let mut offset = 0;
    for line in content.split('\n') {
        let n = line.encode_utf16().count();
        let marker = line
            .trim_start()
            .trim_start_matches(|c: char| c.is_ascii_digit())
            .trim_start();
        if marker.starts_with(['+', '−', '-']) {
            send(EM_SETSEL, offset, (offset + n) as isize);
            send(
                EM_SETCHARFORMAT,
                SCF_SELECTION as usize,
                (&raw const fmt) as isize,
            );
        }
        offset += n + 1;
    }
    send(EM_SETSEL, 0, 0);
    send(EM_SETREADONLY, 1, 0);
    send(WM_SETREDRAW, 1, 0);
    unsafe {
        let _ = InvalidateRect(Some(h), None, true);
    }
}
