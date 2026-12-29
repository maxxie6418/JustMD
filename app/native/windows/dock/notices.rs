//! Per-session feedback. Each transient notice keeps its own remaining time
//! while the separate source-update actions stay pinned below this stack.
use super::*;
use std::{
    cell::RefCell,
    rc::Rc,
    time::{Duration, Instant},
};

const TIMER_ID: usize = 0x5290;
const UPDATE_FEEDBACK: u32 = WM_APP + 347;
const ITEM: u16 = 7440;
const REMOVE: u16 = 7441;
const DETAIL: u16 = 7442;
const LIFETIME: Duration = Duration::from_secs(4);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Level {
    Normal,
    Warning,
    Important,
}
impl Level {
    fn label(self) -> &'static str {
        match self {
            Self::Normal => "普通反馈",
            Self::Warning => "需留意",
            Self::Important => "重要",
        }
    }
    pub(super) fn color(self) -> u32 {
        match self {
            Self::Normal => 0x64748b,
            Self::Warning => 0xc77b11,
            Self::Important => 0xdc2626,
        }
    }
}

#[derive(Clone, Copy)]
struct Lifetime {
    left: Duration,
    since: Option<Instant>,
}
impl Lifetime {
    fn advance(&mut self, now: Instant, paused: bool) {
        if let Some(start) = self.since {
            self.left = self
                .left
                .saturating_sub(now.saturating_duration_since(start));
        }
        self.since = (!paused).then_some(now);
    }
}

#[derive(Clone, Copy)]
struct Area {
    dpi: i32,
    colors: Palette,
    x: i32,
    bottom: i32,
    width: i32,
    height: i32,
    screen: i32,
}
impl Area {
    fn px(self, u: i32) -> i32 {
        (u * self.dpi + 48) / 96
    }
    fn rows(self) -> usize {
        (self.height * 2 / 5 / 31).max(1) as usize
    }
}

#[derive(Clone, Copy)]
struct Pair {
    body: HWND,
    close: HWND,
}

struct Entry {
    level: Level,
    title: String,
    detail: String,
    lifetime: Cell<Lifetime>,
    controls: Cell<Option<Pair>>,
    truncated: Cell<bool>,
    y: Cell<i32>,
}
impl Entry {
    fn owns(&self, h: HWND) -> bool {
        self.controls
            .get()
            .is_some_and(|pair| pair.body == h || pair.close == h)
    }
    fn detach(&self) {
        if let Some(pair) = self.controls.take() {
            for h in [pair.body, pair.close] {
                unsafe {
                    if IsWindow(Some(h)).as_bool() {
                        let _ = DestroyWindow(h);
                    }
                }
            }
        }
    }
}

struct Board {
    window: HWND,
    items: RefCell<Vec<Rc<Entry>>>,
    offset: Cell<usize>,
    area: Cell<Area>,
    popup: Cell<HWND>,
    expanded: RefCell<Option<Rc<Entry>>>,
    popup_text: RefCell<String>,
    detail_offset: Cell<i32>,
    detail_max: Cell<i32>,
    hot: Cell<HWND>,
}

thread_local! {
    static KEEP:Cell<bool>=Cell::new(!cfg!(test) && registry::read(registry::KEY,w!("KeepNotices"))==Some(1));
    static BOARD:RefCell<Option<Rc<Board>>>=const {RefCell::new(None)};
}

fn get(window: HWND) -> Option<Rc<Board>> {
    BOARD
        .with_borrow(Clone::clone)
        .filter(|board| board.window == window)
}

pub fn preserve_notices() -> bool {
    KEEP.get()
}

pub fn toggle_notices(window: HWND) {
    KEEP.set(!KEEP.get());
    if !cfg!(test) {
        registry::write(w!("KeepNotices"), u32::from(KEEP.get()));
    }
    if let Some(board) = get(window) {
        board.update(false);
    }
}

pub fn notice(window: HWND, level: Level, title: &str, detail: &str) {
    if title.trim().is_empty() {
        return;
    }
    let board = get(window).unwrap_or_else(|| {
        let colors = COLORS
            .get()
            .unwrap_or_else(|| Preferences::default().theme.palette(false));
        home(window, colors, 0);
        get(window).expect("feedback area")
    });
    let item = Rc::new(Entry {
        level,
        title: title.to_owned(),
        detail: detail.to_owned(),
        lifetime: Cell::new(Lifetime {
            left: LIFETIME,
            since: None,
        }),
        controls: Cell::new(None),
        truncated: Cell::new(false),
        y: Cell::new(0),
    });
    board.items.borrow_mut().push(item);
    board.offset.set(0);
    board.update(true);
}

pub(crate) fn home(window: HWND, colors: Palette, side: i32) {
    let mut bounds = RECT::default();
    let dpi = unsafe {
        let _ = GetClientRect(window, &mut bounds);
        GetDpiForWindow(window).max(96) as i32
    };
    let (width, height) = (bounds.right * 96 / dpi, bounds.bottom * 96 / dpi);
    layout(
        window,
        colors,
        dpi,
        side + 14,
        height - 20,
        width - 28 - side,
    );
}

pub(super) fn layout(window: HWND, colors: Palette, dpi: i32, x: i32, bottom: i32, width: i32) {
    let mut bounds = RECT::default();
    unsafe {
        let _ = GetClientRect(window, &mut bounds);
    }
    let area = Area {
        dpi,
        colors,
        x,
        bottom,
        width: width.clamp(96, 440),
        height: bounds.bottom * 96 / dpi,
        screen: bounds.right * 96 / dpi,
    };
    if let Some(board) = get(window) {
        board.area.set(area);
        if !board.items.borrow().is_empty() {
            board.update(true);
        }
    } else {
        BOARD.set(Some(Rc::new(Board {
            window,
            area: Cell::new(area),
            items: RefCell::new(Vec::new()),
            offset: Cell::new(0),
            popup: Cell::new(HWND::default()),
            expanded: RefCell::new(None),
            popup_text: RefCell::new(String::new()),
            detail_offset: Cell::new(0),
            detail_max: Cell::new(0),
            hot: Cell::new(HWND::default()),
        })));
    }
}

fn button(window: HWND, id: u16, label: &str) -> Result<HWND> {
    unsafe {
        let handle = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("BUTTON"),
            &HSTRING::from(label),
            WS_CHILD | WS_CLIPSIBLINGS | WINDOW_STYLE(BS_OWNERDRAW as u32),
            0,
            0,
            0,
            0,
            Some(window),
            Some(HMENU(id as usize as _)),
            None,
            None,
        )?;
        let _ = SetWindowSubclass(handle, Some(events), 1, window.0 as usize);
        Ok(handle)
    }
}

unsafe extern "system" fn events(
    hwnd: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    _id: usize,
    parent: usize,
) -> LRESULT {
    let window = HWND(parent as _);
    unsafe {
        match msg {
            WM_MOUSEMOVE
            | WM_SETFOCUS
            | WM_KILLFOCUS
            | windows::Win32::UI::Controls::WM_MOUSELEAVE => {
                if msg == WM_MOUSEMOVE {
                    let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        ..Default::default()
                    });
                }
                let _ = PostMessageW(Some(window), UPDATE_FEEDBACK, WPARAM(0), LPARAM(0));
            }
            WM_MOUSEWHEEL => {
                if let Some(board) = get(window) {
                    board.scroll(hwnd, ((w.0 >> 16) as i16) > 0);
                }
                return LRESULT(0);
            }
            WM_KEYDOWN => {
                let key = VIRTUAL_KEY(w.0 as u16);
                if let Some(board) = get(window) {
                    if matches!(key, VK_DELETE | VK_RETURN)
                        && (key == VK_DELETE || GetDlgCtrlID(hwnd) == REMOVE as i32)
                    {
                        board.dismiss(hwnd);
                        return LRESULT(0);
                    }
                    if matches!(key, VK_UP | VK_DOWN) {
                        board.scroll(hwnd, key == VK_UP);
                        return LRESULT(0);
                    }
                    if key == VK_ESCAPE {
                        board.restore_focus();
                        return LRESULT(0);
                    }
                }
            }
            _ => {}
        }
        DefSubclassProc(hwnd, msg, w, l)
    }
}

fn font(dpi: i32) -> HFONT {
    unsafe {
        CreateFontW(
            -12 * dpi / 96,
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
        )
    }
}

fn measure(window: HWND, area: Area, value: &str, wrap: Option<i32>) -> (i32, i32) {
    if value.is_empty() {
        return (0, 0);
    }
    unsafe {
        let dc = GetDC(Some(window));
        let f = font(area.dpi);
        let prior = SelectObject(dc, f.into());
        let mut r = rect(0, 0, area.px(wrap.unwrap_or(0)), 0);
        let flags = if wrap.is_some() {
            DT_WORDBREAK | DT_EDITCONTROL
        } else {
            DT_SINGLELINE
        };
        DrawTextW(
            dc,
            &mut value.encode_utf16().collect::<Vec<_>>(),
            &mut r,
            flags | DT_NOPREFIX | DT_CALCRECT,
        );
        SelectObject(dc, prior);
        let _ = DeleteObject(f.into());
        ReleaseDC(Some(window), dc);
        (
            (r.right * 96 + area.dpi - 1) / area.dpi,
            (r.bottom * 96 + area.dpi - 1) / area.dpi,
        )
    }
}

impl Board {
    fn restore_focus(&self) {
        unsafe {
            let target = text::reader(self.window).unwrap_or(self.window);
            let _ = SetFocus(Some(target));
        }
    }
    fn dismiss(&self, h: HWND) {
        let Some(item) = self.find(h) else {
            return;
        };
        if item.owns(unsafe { GetFocus() }) {
            self.restore_focus();
        }
        self.items
            .borrow_mut()
            .retain(|other| !Rc::ptr_eq(&item, other));
        item.detach();
        self.update(true);
    }
    fn find(&self, h: HWND) -> Option<Rc<Entry>> {
        self.items.borrow().iter().find(|e| e.owns(h)).cloned()
    }
    fn scroll(&self, target: HWND, up: bool) {
        if target == self.popup.get() && !target.is_invalid() {
            let offset = (self.detail_offset.get() + if up { -36 } else { 36 })
                .clamp(0, self.detail_max.get());
            if self.detail_offset.replace(offset) != offset {
                unsafe {
                    let _ = InvalidateRect(Some(target), None, false);
                }
            }
            return;
        }
        let max = self
            .items
            .borrow()
            .len()
            .saturating_sub(self.area.get().rows());
        let offset = self
            .offset
            .get()
            .saturating_add_signed(if up { 1 } else { -1 })
            .min(max);
        if self.offset.replace(offset) != offset {
            self.update(true);
        }
    }
    fn position(&self, h: HWND, x: i32, y: i32, w: i32, d: i32) {
        let area = self.area.get();
        unsafe {
            let _ = SetWindowPos(
                h,
                Some(HWND_TOP),
                area.px(x),
                area.px(y),
                area.px(w),
                area.px(d),
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
            let _ = InvalidateRect(Some(h), None, false);
        }
    }
    fn place(&self, items: &[Rc<Entry>]) {
        let area = self.area.get();
        let count = area.rows();
        let start = self.offset.get().min(items.len().saturating_sub(count));
        self.offset.set(start);
        for (i, item) in items.iter().rev().enumerate() {
            if !(start..start + count).contains(&i) {
                if item.owns(unsafe { GetFocus() }) {
                    self.restore_focus();
                }
                item.detach();
                continue;
            }
            let pair = if let Some(pair) = item.controls.get() {
                pair
            } else {
                let label = format!("{}　{}　{}", item.level.label(), item.title, item.detail);
                let Ok(body) = button(self.window, ITEM, &label) else {
                    continue;
                };
                let Ok(close) = button(self.window, REMOVE, &format!("关闭{}", item.title))
                else {
                    unsafe {
                        let _ = DestroyWindow(body);
                    }
                    continue;
                };
                let pair = Pair { body, close };
                item.controls.set(Some(pair));
                pair
            };
            let natural = measure(self.window, area, &item.title, None).0 + 55;
            let width = natural.min(area.width);
            item.truncated.set(natural > area.width);
            let y = area.bottom - 26 - (i - start) as i32 * 31;
            item.y.set(y);
            self.position(pair.body, area.x - 3, y - 3, width + 6, 32);
            self.position(pair.close, area.x + width - 27, y + 4, 18, 18);
        }
    }
    fn update(&self, layout: bool) {
        let items = self.items.borrow().clone();
        let now = Instant::now();
        let mut cursor = POINT::default();
        let (hot, focus) = unsafe {
            let _ = KillTimer(Some(self.window), TIMER_ID);
            let _ = GetCursorPos(&mut cursor);
            (WindowFromPoint(cursor), GetFocus())
        };
        let prior = self.hot.replace(hot);
        let mut next = None::<Duration>;
        let mut expired = false;
        let popup = self.popup.get();
        let over_popup = !popup.is_invalid() && (hot == popup || focus == popup);
        let mut selected = if over_popup {
            self.expanded.borrow().clone()
        } else {
            None
        };
        for item in &items {
            let hovered = item.owns(hot);
            let focused = item.owns(focus);
            if hovered || (focused && selected.is_none()) {
                selected = Some(item.clone());
            }
            let pause = preserve_notices()
                || hovered
                || focused
                || over_popup && selected.as_ref().is_some_and(|c| Rc::ptr_eq(c, item));
            let mut time = item.lifetime.get();
            time.advance(now, pause);
            item.lifetime.set(time);
            if !pause {
                if time.left.is_zero() {
                    expired = true;
                    item.detach();
                } else {
                    next = Some(next.unwrap_or(time.left).min(time.left));
                }
            }
            if prior != hot
                && (hovered || item.owns(prior))
                && let Some(pair) = item.controls.get()
            {
                unsafe {
                    let _ = InvalidateRect(Some(pair.body), None, false);
                    let _ = InvalidateRect(Some(pair.close), None, false);
                }
            }
        }
        if expired {
            self.items
                .borrow_mut()
                .retain(|e| !e.lifetime.get().left.is_zero() || e.lifetime.get().since.is_none());
        }
        if expired || layout {
            let visible = self.items.borrow().clone();
            self.place(&visible);
        }
        if let Some(time) = next {
            unsafe {
                SetTimer(
                    Some(self.window),
                    TIMER_ID,
                    time.as_millis().max(1) as u32,
                    None,
                );
            }
        }
        self.detail(selected, cursor, layout || expired);
    }
    fn detail(&self, item: Option<Rc<Entry>>, mut cursor: POINT, force: bool) {
        let area = self.area.get();
        let text = item.as_ref().and_then(|item| {
            let pair = item.controls.get()?;
            unsafe {
                let _ = ScreenToClient(pair.body, &mut cursor);
            }
            if self.hot.get() == pair.body && cursor.x <= area.px(21) {
                Some(item.level.label().to_owned())
            } else if !item.detail.is_empty() {
                Some(item.detail.clone())
            } else if item.truncated.get() {
                Some(item.title.clone())
            } else {
                None
            }
        });
        let mut popup = self.popup.get();
        let (Some(item), Some(text)) = (item, text) else {
            if self.expanded.take().is_some() && !popup.is_invalid() {
                unsafe {
                    let _ = ShowWindow(popup, SW_HIDE);
                }
            }
            return;
        };
        let retained = self
            .expanded
            .borrow()
            .as_ref()
            .is_some_and(|e| Rc::ptr_eq(e, &item))
            && self.popup_text.borrow().as_str() == text;
        if retained && !force {
            return;
        }
        if popup.is_invalid() {
            let Ok(new) = button(self.window, DETAIL, &text) else {
                return;
            };
            popup = new;
            self.popup.set(popup);
        }
        let width = (area.screen - area.x - 14).clamp(80, 340);
        let (w, h) = measure(self.window, area, &text, Some(width - 24));
        let height = (h + 18)
            .min(area.height * 2 / 5)
            .min(item.y.get() - 8)
            .max(26);
        let limit = (h + 18 - height).max(0);
        self.detail_max.set(limit);
        self.detail_offset.set(if retained {
            self.detail_offset.get().min(limit)
        } else {
            0
        });
        unsafe {
            let _ = SetWindowTextW(popup, &HSTRING::from(text.as_str()));
        }
        self.popup_text.replace(text);
        let top = item.y.get() - height - 4;
        self.expanded.replace(Some(item));
        self.position(
            popup,
            area.x - 4,
            top - 4,
            (w + 24).min(width) + 8,
            height + 8,
        );
    }
    fn paint(&self, item: &DRAWITEMSTRUCT) {
        let area = self.area.get();
        let px = |v| area.px(v);
        let p = area.colors;
        let pill = surface(p, false);
        let dc = item.hDC;
        let mut bounds = item.rcItem;
        let (w, h) = (bounds.right, bounds.bottom);
        let active = self.hot.get() == item.hwndItem
            || item.itemState.0 & (ODS_FOCUS.0 | ODS_SELECTED.0) != 0;
        unsafe {
            let saved = SaveDC(dc);
            if saved == 0 {
                return;
            }
            let f = font(area.dpi);
            SelectObject(dc, f.into());
            SetBkMode(dc, TRANSPARENT);
            SetTextColor(dc, bgr(p.foreground));
            match item.CtlID as u16 {
                REMOVE => {
                    let bg = if active {
                        mix(pill, p.foreground, 24)
                    } else {
                        pill
                    };
                    panel(dc, bounds, px(5), 0, pill, bg, bg);
                    icon(dc, "document-find-close", bounds, bg, p.secondary);
                }
                ITEM => {
                    if let Some(entry) = self.find(item.hwndItem) {
                        capsule(item.hwndItem, dc, bounds, px(3), p, false, active);
                        let d = px(6);
                        let ink = entry.level.color();
                        panel(
                            dc,
                            rect(px(12), (h - d) / 2, d, d),
                            d / 2,
                            0,
                            pill,
                            ink,
                            ink,
                        );
                        let mut value = entry.title.encode_utf16().collect::<Vec<_>>();
                        if !value.is_empty() {
                            DrawTextW(
                                dc,
                                &mut value,
                                &mut rect(px(24), 0, w - px(59), h),
                                DT_LEFT
                                    | DT_NOPREFIX
                                    | DT_VCENTER
                                    | DT_SINGLELINE
                                    | DT_END_ELLIPSIS,
                            );
                        }
                    }
                }
                DETAIL => {
                    panel(
                        dc,
                        bounds,
                        px(10),
                        px(4),
                        p.background,
                        card(p),
                        p.separator,
                    );
                    let mut text = self.popup_text.borrow().encode_utf16().collect::<Vec<_>>();
                    if !text.is_empty() {
                        let _ = InflateRect(&mut bounds, -px(16), -px(12));
                        IntersectClipRect(dc, bounds.left, bounds.top, bounds.right, bounds.bottom);
                        bounds.top -= px(self.detail_offset.get());
                        bounds.bottom += px(self.detail_max.get() - self.detail_offset.get());
                        DrawTextW(
                            dc,
                            &mut text,
                            &mut bounds,
                            DT_LEFT | DT_NOPREFIX | DT_WORDBREAK | DT_EDITCONTROL,
                        );
                    }
                }
                _ => {}
            }
            let _ = RestoreDC(dc, saved);
            let _ = DeleteObject(f.into());
        }
    }
}

pub(crate) fn buttons(window: HWND, buttons: &mut Vec<HWND>) {
    if let Some(board) = get(window) {
        for entry in board.items.borrow().iter() {
            if let Some(pair) = entry.controls.get() {
                buttons.extend([pair.body, pair.close]);
            }
        }
    }
}

// Windows can direct wheel messages to the focused editor. Scrolling the
// feedback stack or its detail must leave both the caret and page still.
pub(crate) fn wheel(msg: &MSG) -> bool {
    if msg.message != WM_MOUSEWHEEL {
        return false;
    }
    let Some(board) = BOARD.with_borrow(Clone::clone) else {
        return false;
    };
    let target = unsafe { WindowFromPoint(msg.pt) };
    if !target.is_invalid() && (target == board.popup.get() || board.find(target).is_some()) {
        board.scroll(target, (msg.wParam.0 >> 16) as i16 > 0);
        return true;
    }
    false
}

pub(super) unsafe fn message(window: HWND, msg: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
    let id = w.0 as u16;
    if !matches!(
        msg,
        WM_TIMER | WM_DRAWITEM | WM_COMMAND | UPDATE_FEEDBACK | WM_NCDESTROY
    ) {
        return None;
    }
    let board = get(window)?;
    match msg {
        WM_TIMER if w.0 == TIMER_ID => board.update(false),
        UPDATE_FEEDBACK => board.update(false),
        WM_DRAWITEM if (ITEM..=DETAIL).contains(&id) && l.0 != 0 => {
            board.paint(unsafe { &*(l.0 as *const DRAWITEMSTRUCT) });
            return Some(LRESULT(1));
        }
        WM_COMMAND
            if (ITEM..=DETAIL).contains(&id) && w.0 >> 16 == BN_CLICKED as usize && l.0 != 0 =>
        {
            if id == REMOVE {
                board.dismiss(HWND(l.0 as _));
            } else {
                board.update(false);
            }
        }
        WM_NCDESTROY => {
            BOARD.take();
            return None;
        }
        _ => return None,
    }
    Some(LRESULT(0))
}

#[test]
fn pausing_preserves_each_notice_deadline() {
    let start = Instant::now();
    let mut first = Lifetime {
        left: LIFETIME,
        since: Some(start),
    };
    let mut next = Lifetime {
        left: LIFETIME,
        since: Some(start + Duration::from_secs(2)),
    };
    first.advance(start + Duration::from_secs(3), true);
    first.advance(start + Duration::from_secs(10), false);
    next.advance(start + Duration::from_secs(10), false);
    assert_eq!(first.left, Duration::from_secs(1));
    assert_eq!(next.left, Duration::ZERO);
    first.advance(start + Duration::from_secs(11), false);
    assert_eq!(first.left, Duration::ZERO);
}

#[test]
fn overlay_stack_caps_height_and_preserves_each_timeout() -> Result<()> {
    crate::host::with_window(|window, _| {
        let p = Preferences::default().theme.palette(false);
        layout(window, p, 96, 14, 400, 230);
        let board = get(window).unwrap();
        let slots = board.area.get().rows();
        let focus = unsafe { GetFocus() };
        toggle_notices(window);
        for index in 0..slots + 2 {
            notice(window, Level::Normal, &format!("已复制 {index}"), "");
        }
        notice(
            window,
            Level::Important,
            "重要反馈",
            &"长详情\n".repeat(120),
        );
        let rows = board.items.borrow().clone();
        let last = rows.last().unwrap();
        let first = &rows[0];
        assert!(rows.iter().all(|row| row.lifetime.get().since.is_none()));
        assert_eq!(
            rows.iter()
                .filter(|row| row.controls.get().is_some())
                .count(),
            slots
        );
        assert!(first.controls.get().is_none());
        assert_eq!(last.y.get(), 374);
        let pair = last.controls.get().unwrap();
        board.detail(Some(last.clone()), POINT::default(), true);
        assert!(board.detail_max.get() > 0);
        board.scroll(board.popup.get(), false);
        assert_eq!(board.detail_offset.get(), 36);
        board.scroll(pair.body, true);
        assert!(last.controls.get().is_none());
        assert_eq!(board.offset.get(), 1);
        board.scroll(HWND::default(), false);
        let pair = last.controls.get().unwrap();
        assert_eq!(board.offset.get(), 0);
        toggle_notices(window);
        assert!(rows.iter().all(|row| row.lifetime.get().since.is_some()));
        first.lifetime.set(Lifetime {
            left: Duration::ZERO,
            since: Some(Instant::now()),
        });
        board.update(false);
        assert_eq!(board.items.borrow().len(), rows.len() - 1);
        board.dismiss(pair.close);
        assert_eq!(board.items.borrow().len(), rows.len() - 2);
        assert!(last.controls.get().is_none());
        assert_eq!(unsafe { GetFocus() }, focus);
        Ok(())
    })?;
    assert!(BOARD.with_borrow(Option::is_none));
    Ok(())
}

pub(super) fn obscure(window: HWND) {
    if let Some(board) = get(window) {
        for entry in board.items.borrow().iter() {
            if let Some(pair) = entry.controls.get() {
                for child in [pair.close, pair.body] {
                    unsafe {
                        let _ = ShowWindow(child, SW_HIDE);
                    }
                }
            }
        }
    }
}
