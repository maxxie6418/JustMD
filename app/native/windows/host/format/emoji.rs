//! The modeless child is owned by the reader window. It never stores a
//! reference to Host and only applies a choice to the original selection.
mod catalog;
mod paint;
use super::*;
use crate::toolbar::icons::rect;
use catalog::Group;
use justmd_native::appearance::Palette;
use std::{cell::RefCell, ops::Range, rc::Rc};
use windows::Win32::{
    Graphics::Gdi::*,
    UI::Shell::{DefSubclassProc, SetWindowSubclass},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
    Tab(usize),
    Emoji(usize),
}
use self::Target::{Emoji, Tab};

struct Picker {
    owner: HWND,
    window: HWND,
    edit: HWND,
    selected: Range<usize>,
    dpi: i32,
    at: POINT,
    colors: Palette,
    groups: Vec<Group>,
    category: Cell<usize>,
    active: Cell<Option<Target>>,
    pressed: Cell<Option<Target>>,
    fonts: Option<paint::ColorFont>,
}

thread_local! {
    static ACTIVE: RefCell<Option<Rc<Picker>>> = const { RefCell::new(None) };
}

impl Picker {
    fn px(&self, n: i32) -> i32 {
        (n * self.dpi + 48) / 96
    }
    fn group(&self) -> &Group {
        &self.groups[self.category.get()]
    }
    fn panel_height(&self) -> i32 {
        match self.group().entries.len() {
            0 => 40,
            n => n.div_ceil(8) as i32 * 34 + 7,
        }
    }
    fn height(&self) -> i32 {
        27 + self.panel_height() + 40
    }
    fn frame(&self, target: Target) -> RECT {
        let (x, y, w, h) = match target {
            Tab(i) => (7 + i as i32 * 35, self.height() - 35, 33, 30),
            Emoji(i) => (9 + (i % 8) as i32 * 35, 29 + (i / 8) as i32 * 34, 33, 33),
        };
        rect(self.px(x), self.px(y), self.px(w), self.px(h))
    }
    fn hit(&self, msg: &MSG) -> Option<Target> {
        let pt = POINT {
            x: msg.lParam.0 as i16 as i32,
            y: (msg.lParam.0 >> 16) as i16 as i32,
        };
        (0..self.group().entries.len())
            .map(Emoji)
            .chain((0..self.groups.len()).map(Tab))
            .find(|&t| unsafe { PtInRect(&self.frame(t), pt).as_bool() })
    }
    fn show(&self) -> Result<()> {
        let mut r = RECT::default();
        unsafe {
            GetClientRect(self.owner, &mut r)?;
            let w = self.px(294);
            let h = self.px(self.height());
            let margin = self.px(8);
            let x = (self.at.x - w / 2).clamp(margin, (r.right - w - margin).max(margin));
            let below = self.at.y + margin;
            let y = if below + h <= r.bottom - margin {
                below
            } else {
                (self.at.y - self.px(32) - h).max(margin)
            };
            SetWindowPos(
                self.window,
                Some(HWND_TOP),
                x,
                y,
                w,
                h,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            )?;
            let corner = self.px(24);
            let region = CreateRoundRectRgn(0, 0, w + 1, h + 1, corner, corner);
            if !region.is_invalid() && SetWindowRgn(self.window, Some(region), false) == 0 {
                let _ = DeleteObject(region.into());
            }
            let _ = InvalidateRect(Some(self.window), None, false);
        }
        Ok(())
    }

    fn select(&self, t: Option<Target>) {
        if self.active.replace(t) != t {
            let label = match t {
                Some(Emoji(i)) => self.group().entries[i].1,
                Some(Tab(i)) => self.groups[i].title,
                _ => self.group().title,
            };
            unsafe {
                let _ = SetWindowTextW(self.window, &HSTRING::from(format!("Emoji　{label}")));
                let _ = InvalidateRect(Some(self.window), None, false);
            }
        }
    }
    fn choose_tab(&self, index: usize) -> Result<()> {
        self.category.set(index);
        self.select(Some(Tab(index)));
        self.show()
    }
    fn close(&self, restore: bool) {
        ACTIVE.take();
        unsafe {
            if IsWindow(Some(self.window)).as_bool() {
                let _ = DestroyWindow(self.window);
            }
            if restore && text::reader(self.owner).ok() == Some(self.edit) {
                let _ = SetFocus(Some(self.edit));
            }
        }
    }
    fn choose(&self, host: &Host, t: Target) -> Result<()> {
        match t {
            Tab(i) => self.choose_tab(i),
            Emoji(i) => {
                self.close(true);
                let Some(view) = host.view.as_ref().filter(|v| {
                    v.handle() == self.edit
                        && v.editable
                        && !v.composing()
                        && !host.dock.comparing
                        && v.selection() == self.selected
                }) else {
                    return Ok(());
                };
                let selected = self.group().entries[i];
                let end = self.selected.start + selected.0.encode_utf16().count();
                view.apply_edit(Edit {
                    range: self.selected.clone(),
                    text: selected.0.to_owned(),
                    selection: end..end,
                })?;
                catalog::remember(&self.groups[0].entries, selected);
                Ok(())
            }
        }
    }
    fn key(&self, host: &Host, key: VIRTUAL_KEY) -> Result<()> {
        let count = self.group().entries.len();
        let current = self.active.get().unwrap_or(Tab(self.category.get()));
        let next = match (key, current) {
            (VK_ESCAPE, _) => {
                self.close(true);
                return Ok(());
            }
            (VK_RETURN | VK_SPACE, t) => return self.choose(host, t),
            (VK_TAB, Emoji(_)) => Tab(self.category.get()),
            (VK_UP | VK_DOWN | VK_TAB, Tab(_)) if count > 0 => Emoji(0),
            (VK_LEFT | VK_RIGHT, Tab(i)) => {
                let n = self.groups.len();
                return self.choose_tab((i + if key == VK_RIGHT { 1 } else { n - 1 }) % n);
            }
            (VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN, Emoji(i)) => {
                let delta = match key {
                    VK_LEFT => -1,
                    VK_UP => -8,
                    VK_DOWN => 8,
                    _ => 1,
                };
                Emoji((i as i32 + delta).rem_euclid(count as i32) as usize)
            }
            _ => return Ok(()),
        };
        self.select(Some(next));
        Ok(())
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
        if let Some(picker) = ACTIVE
            .with_borrow(Clone::clone)
            .filter(|p| p.window == window)
        {
            match msg {
                WM_ERASEBKGND => return LRESULT(1),
                WM_PAINT => {
                    let mut ps = PAINTSTRUCT::default();
                    let dc = BeginPaint(window, &mut ps);
                    picker.paint(dc);
                    let _ = EndPaint(window, &ps);
                    return LRESULT(0);
                }
                WM_PRINTCLIENT => {
                    picker.paint(HDC(w.0 as _));
                    return LRESULT(0);
                }
                WM_KILLFOCUS => {
                    let _ = ShowWindow(window, SW_HIDE);
                    let _ = PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0));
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

#[cfg(test)]
pub(in crate::host) fn dismiss() {
    if let Some(picker) = ACTIVE.take() {
        picker.close(true);
    }
}

pub(super) fn open(host: &Host, mut at: POINT) -> Result<()> {
    let Some(view) = host.view.as_ref().filter(|v| v.editable && !v.composing()) else {
        return Ok(());
    };
    if let Some(old) = ACTIVE.take() {
        old.close(false);
    }
    let groups = catalog::catalog();
    let category = usize::from(groups[0].entries.is_empty());
    unsafe {
        let owner = host.window;
        ScreenToClient(owner, &mut at).ok()?;
        at.x += 12 * GetDpiForWindow(owner) as i32 / 96;
        let child = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("STATIC"),
            w!("插入 Emoji"),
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
            return Err(Error::new(E_FAIL, "无法打开 Emoji 选择器。"));
        }
        let dpi = GetDpiForWindow(owner).max(96) as i32;
        let picker = Rc::new(Picker {
            owner,
            window: child,
            edit: view.handle(),
            selected: view.selection(),
            dpi,
            at,
            colors: host.prefs.theme.palette(host.prefs.system_dark()),
            groups,
            category: Cell::new(category),
            active: Cell::new(Some(Emoji(0))),
            pressed: Cell::new(None),
            fonts: paint::ColorFont::new(dpi).ok(),
        });
        ACTIVE.set(Some(picker.clone()));
        if let Err(e) = picker.show() {
            picker.close(true);
            return Err(e);
        }
        let _ = SetFocus(Some(child));
    }
    Ok(())
}

pub(in crate::host) fn message(host: &Host, msg: &MSG) -> Result<bool> {
    let Some(picker) = ACTIVE.with_borrow(Clone::clone) else {
        return Ok(false);
    };
    if !host
        .view
        .as_ref()
        .is_some_and(|v| v.handle() == picker.edit)
        || msg.hwnd != picker.window
            && matches!(
                msg.message,
                WM_LBUTTONDOWN | WM_MBUTTONDOWN | WM_RBUTTONDOWN | WM_NCLBUTTONDOWN
            )
        || msg.message == COMMAND && !matches!(msg.wParam.0 as u16, CARET | STATS | dock::CHECK)
    {
        picker.close(false);
        return Ok(false);
    }
    if msg.hwnd != picker.window {
        return Ok(false);
    }
    match msg.message {
        WM_KEYDOWN => picker.key(host, VIRTUAL_KEY(msg.wParam.0 as u16))?,
        WM_MOUSEMOVE => picker.select(picker.hit(msg)),
        WM_LBUTTONDOWN => {
            picker.pressed.set(picker.hit(msg));
        }
        WM_LBUTTONUP => {
            if let Some(hit) = picker.hit(msg)
                && picker.pressed.take() == Some(hit)
            {
                picker.choose(host, hit)?;
            }
        }
        WM_CHAR | WM_MOUSEWHEEL => {}
        _ => return Ok(false),
    }
    Ok(true)
}

#[cfg(test)]
pub(super) fn check(host: &mut Host) -> Result<()> {
    for (mode, placement) in [(RAW, TOP), (INSTANT, FLOATING)] {
        host.command(mode, 0)?;
        host.command(placement, 0)?;
        let original = host.view.as_ref().unwrap().content()?;
        let label = "旧码头";
        let start = original[..original.find(label).unwrap()]
            .encode_utf16()
            .count();
        let range = start..start + 3;
        let key = |host: &Host, code: VIRTUAL_KEY| -> Result<()> {
            let window = ACTIVE.with_borrow(|p| p.as_ref().unwrap().window);
            assert!(message(
                host,
                &MSG {
                    hwnd: window,
                    message: WM_KEYDOWN,
                    wParam: WPARAM(code.0 as usize),
                    ..Default::default()
                }
            )?);
            Ok(())
        };
        host.view.as_ref().unwrap().set_selection(range.clone());
        host.command(EMOJI, 0)?;
        let popup = ACTIVE.with_borrow(Clone::clone).unwrap();
        let full = popup.height();
        key(host, VK_TAB)?;
        key(host, VK_LEFT)?;
        assert_eq!(popup.category.get(), 0);
        assert!(popup.height() < full);
        key(host, VK_RIGHT)?;
        key(host, VK_DOWN)?;
        key(host, VK_RIGHT)?;
        key(host, VK_RETURN)?;
        let view = host.view.as_ref().unwrap();
        assert_eq!(view.content()?, original.replacen(label, "😊", 1));
        assert_eq!(view.selection(), start + 2..start + 2);
        assert!(!unsafe { IsWindow(Some(popup.window)) }.as_bool());
        view.undo(false);
        assert_eq!(view.content()?, original);
        view.set_selection(start..start);
        host.command(EMOJI, 0)?;
        key(host, VK_RETURN)?;
        let view = host.view.as_ref().unwrap();
        assert_eq!(view.content()?, original.replacen(label, "😀旧码头", 1));
        view.undo(false);
        host.command(EMOJI, 0)?;
        key(host, VK_ESCAPE)?;
        assert!(ACTIVE.with_borrow(Option::is_none));
        host.command(EMOJI, 0)?;
        host.view.as_ref().unwrap().set_selection(0..0);
        key(host, VK_RETURN)?;
        assert_eq!(host.view.as_ref().unwrap().content()?, original);
    }
    Ok(())
}
