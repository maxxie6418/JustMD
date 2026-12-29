//! Modeless child. It never receives input focus or owns a second text field.
use super::*;
use crate::toolbar::icons::{card, mix, panel, rect};
use justmd_native::appearance::Palette;
use windows::Win32::{
    Graphics::Gdi::*,
    UI::Shell::{DefSubclassProc, SetWindowSubclass},
};

const ROW: i32 = 26;
const PAD: i32 = 5;

pub(super) struct Popup {
    pub window: HWND,
    pub edit: HWND,
    pub query: Query,
    pub items: Vec<&'static Item>,
    pub selected: Cell<usize>,
    pub pressed: Cell<Option<usize>>,
    first: Cell<usize>,
    rows: usize,
    dpi: i32,
    width: i32,
    colors: Palette,
}

impl Popup {
    pub fn show(
        host: &Host,
        view: &text::View,
        query: Query,
        previous: Option<&Self>,
    ) -> Result<()> {
        let items = query.choices();
        let owner = host.window;
        unsafe {
            let dpi = GetDpiForWindow(owner).max(96) as i32;
            let px = |n: i32| (n * dpi + 48) / 96;
            let mut frame = RECT::default();
            GetClientRect(owner, &mut frame)?;
            let margin = px(8);
            let width = px(172).min((frame.right - margin * 2).max(1));
            let available = px(240).min(frame.bottom / 2);
            let rows = ((available - px(2 * PAD)) / px(ROW)).max(1) as usize;
            let rows = rows.min(items.len().max(1));
            let height = px(PAD * 2) + rows as i32 * px(ROW);
            let mut at = POINT::default();
            // EM_POSFROMCHAR for RichEdit takes a POINTL pointer.
            SendMessageW(
                view.handle(),
                WM_USER + 38,
                Some(WPARAM((&raw mut at) as usize)),
                Some(LPARAM(query.range.end as isize)),
            );
            ClientToScreen(view.handle(), &mut at).ok()?;
            ScreenToClient(owner, &mut at).ok()?;
            let x =
                at.x.clamp(margin, (frame.right - width - margin).max(margin));
            let below = at.y + px(27);
            let y = if below + height <= frame.bottom - margin {
                below
            } else {
                at.y - height - px(7)
            };
            let y = y.clamp(margin, (frame.bottom - height - margin).max(margin));
            let window = if let Some(old) = previous {
                old.window
            } else {
                let child = CreateWindowExW(
                    WINDOW_EX_STYLE::default(),
                    w!("STATIC"),
                    w!("插入元素"),
                    WS_CHILD | WS_CLIPSIBLINGS | WINDOW_STYLE(0x100),
                    0,
                    0,
                    0,
                    0,
                    Some(owner),
                    None,
                    None,
                    None,
                )?;
                if !SetWindowSubclass(child, Some(events), 1, 0).as_bool() {
                    let _ = DestroyWindow(child);
                    return Err(Error::new(E_FAIL, "无法显示元素创建菜单。"));
                }
                child
            };
            let popup = Rc::new(Self {
                window,
                edit: view.handle(),
                query,
                items,
                rows,
                dpi,
                width,
                colors: host.prefs.theme.palette(host.prefs.system_dark()),
                selected: Cell::new(0),
                pressed: Cell::new(None),
                first: Cell::new(0),
            });
            ACTIVE.set(Some(popup.clone()));
            let corner = px(20);
            let region = CreateRoundRectRgn(0, 0, width + 1, height + 1, corner, corner);
            if !region.is_invalid() && SetWindowRgn(window, Some(region), false) == 0 {
                let _ = DeleteObject(region.into());
            }
            SetWindowPos(
                window,
                Some(HWND_TOP),
                x,
                y,
                width,
                height,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            )?;
            popup.select(0);
        }
        Ok(())
    }

    fn px(&self, n: i32) -> i32 {
        (n * self.dpi + 48) / 96
    }

    pub fn hit(&self, msg: &MSG) -> Option<usize> {
        let x = msg.lParam.0 as i16 as i32;
        let y = (msg.lParam.0 >> 16) as i16 as i32;
        let pad = self.px(PAD);
        if !(pad..self.width - pad).contains(&x) || y < pad {
            return None;
        }
        let row = ((y - pad) / self.px(ROW)) as usize;
        let index = self.first.get() + row;
        (row < self.rows && index < self.items.len()).then_some(index)
    }

    pub fn select(&self, index: usize) {
        self.selected.set(index);
        self.first.set(
            self.first
                .get()
                .clamp((index + 1).saturating_sub(self.rows), index),
        );
        let name = self
            .items
            .get(index)
            .map_or("没有匹配的元素", |item| item.0);
        unsafe {
            let _ = SetWindowTextW(self.window, &HSTRING::from(format!("插入元素　{name}")));
            let _ = InvalidateRect(Some(self.window), None, false);
        }
    }

    pub fn wheel(&self, msg: &MSG) -> bool {
        let mut r = RECT::default();
        unsafe {
            if GetWindowRect(self.window, &mut r).is_err() || !PtInRect(&r, msg.pt).as_bool() {
                return false;
            }
            let step = (msg.wParam.0 >> 16) as i16;
            self.first.set(
                self.first
                    .get()
                    .saturating_add_signed(-3 * isize::from(step.signum()))
                    .min(self.items.len().saturating_sub(self.rows)),
            );
            let _ = InvalidateRect(Some(self.window), None, false);
        }
        true
    }

    fn paint(&self, dc: HDC) {
        let p = self.colors;
        let px = |n| self.px(n);
        let bg = card(p);
        let row = px(ROW);
        let height = px(2 * PAD) + row * self.rows as i32;
        let w = self.width;
        unsafe {
            let state = SaveDC(dc);
            if state == 0 {
                return;
            }
            let font = CreateFontW(
                -px(12),
                0,
                0,
                0,
                400,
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
            SelectObject(dc, font.into());
            panel(
                dc,
                rect(0, 0, w, height),
                px(10),
                0,
                p.background,
                bg,
                p.separator,
            );
            for i in 0..self.rows {
                let index = self.first.get() + i;
                let y = px(PAD) + i as i32 * row;
                let item = self.items.get(index);
                if item.is_some() && index == self.selected.get() {
                    let active = mix(bg, p.accent, 27);
                    panel(
                        dc,
                        rect(px(PAD), y, w - px(2 * PAD), row),
                        px(5),
                        0,
                        bg,
                        active,
                        active,
                    );
                }
                let label = item.map_or("没有匹配的元素", |item| item.0);
                let fg = if item.is_some() {
                    p.foreground
                } else {
                    p.secondary
                };
                chrome::draw::label(
                    dc,
                    rect(px(14), y, (w - px(28)).max(1), row),
                    label,
                    fg,
                    DT_LEFT,
                );
            }
            if self.items.len() > self.rows {
                let unit = (height - px(16)) / self.items.len() as i32;
                let thumb = mix(bg, p.secondary, 80);
                chrome::draw::panel(
                    dc,
                    rect(
                        w - px(4),
                        px(8) + self.first.get() as i32 * unit,
                        px(2),
                        unit * self.rows as i32,
                    ),
                    thumb,
                    thumb,
                    px(1),
                );
            }
            let _ = RestoreDC(dc, state);
            let _ = DeleteObject(font.into());
        }
    }
}

unsafe extern "system" fn events(
    window: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    unsafe {
        if let Some(popup) = ACTIVE
            .with_borrow(Clone::clone)
            .filter(|p| p.window == window)
        {
            match msg {
                WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
                WM_ERASEBKGND => return LRESULT(1),
                WM_PAINT => {
                    let mut ps = PAINTSTRUCT::default();
                    let dc = BeginPaint(window, &mut ps);
                    popup.paint(dc);
                    let _ = EndPaint(window, &ps);
                    return LRESULT(0);
                }
                WM_PRINTCLIENT => {
                    popup.paint(HDC(w.0 as _));
                    return LRESULT(0);
                }
                WM_NCDESTROY => {
                    ACTIVE.take();
                }
                _ => {}
            }
        }
        DefSubclassProc(window, msg, w, l)
    }
}
