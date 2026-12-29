//! One modeless, owned figure window per UI thread. Keep a snapshot, so a
//! pending file switch cannot redirect a click or invalidate a paint callback.
use crate::{host, preferences::Preferences, text};
use justmd_native::{Figure, FigureKind, Scene, appearance::Palette};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::{
            Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute},
            Gdi::*,
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::{HiDpi::GetDpiForWindow, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
    core::{Error, HSTRING, Result, w},
};

mod draw;
pub(crate) use draw::render as render_print;

thread_local! {
    static ACTIVE: RefCell<Option<Rc<Viewer>>> = const { RefCell::new(None) };
}

struct Viewer {
    hwnd: HWND,
    scene: Scene,
    source: String,
    palette: Cell<Palette>,
    diagram: bool,
    zoom: Cell<f32>,
    pan: Cell<(f32, f32)>,
    drag: Cell<Option<(i32, i32)>>,
}

pub fn owns(hwnd: HWND) -> bool {
    ACTIVE.with_borrow(|v| v.as_ref().is_some_and(|v| v.hwnd == hwnd))
}

pub fn close() {
    if let Some(hwnd) = ACTIVE.with_borrow(|v| v.as_ref().map(|v| v.hwnd)) {
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
    }
}

pub fn open(owner: HWND, figure: &Figure, prefs: Preferences) -> Result<()> {
    let hwnd = create(owner, figure, prefs)?;
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
    }
    Ok(())
}

fn create(owner: HWND, figure: &Figure, prefs: Preferences) -> Result<HWND> {
    let diagram = figure.kind == FigureKind::Mermaid;
    let name = if diagram { "Mermaid" } else { "公式" };
    let title = HSTRING::from(format!(
        "{name}    ·    滚轮缩放    拖动平移    双击复位    Ctrl+C 复制源码"
    ));
    unsafe {
        let instance = HINSTANCE(GetModuleHandleW(None)?.0);
        let class = w!("JustMDNativeFigure");
        if GetClassInfoW(Some(instance), class, &mut WNDCLASSW::default()).is_err() {
            let wc = WNDCLASSW {
                style: CS_DBLCLKS | CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(procedure),
                hInstance: instance,
                hCursor: LoadCursorW(None, IDC_SIZEALL)?,
                lpszClassName: class,
                ..Default::default()
            };
            if RegisterClassW(&wc) == 0 {
                return Err(Error::from_thread());
            }
        }
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        GetMonitorInfoW(
            MonitorFromWindow(owner, MONITOR_DEFAULTTONEAREST),
            &mut info,
        )
        .ok()?;
        let area = info.rcWork;
        let mut parent = RECT::default();
        GetWindowRect(owner, &mut parent)?;
        let dpi = GetDpiForWindow(owner) as f32 / 96.0;
        let fit = |n: f32, max: i32| ((dpi * n).round() as i32).min(max);
        let magnify = if diagram { 1.25 } else { 3.0 };
        let width = fit(
            (figure.scene.width * magnify + 96.).clamp(520., 1100.),
            area.right - area.left,
        );
        let height = fit(
            (figure.scene.height * magnify + 128.).clamp(240., 800.),
            area.bottom - area.top,
        );
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            class,
            &title,
            WS_OVERLAPPEDWINDOW & !WS_MINIMIZEBOX,
            ((parent.left + parent.right - width) / 2).clamp(area.left, area.right - width),
            ((parent.top + parent.bottom - height) / 2).clamp(area.top, area.bottom - height),
            width,
            height,
            Some(owner),
            None,
            Some(instance),
            None,
        )?;
        close();
        ACTIVE.set(Some(Rc::new(Viewer {
            hwnd,
            scene: figure.scene.clone(),
            source: figure.source.clone(),
            palette: Cell::new(prefs.theme.palette(false)),
            diagram,
            zoom: Cell::new(1.),
            pan: Cell::new((0., 0.)),
            drag: Cell::new(None),
        })));
        refresh_theme(prefs);
        Ok(hwnd)
    }
}

pub fn refresh_theme(prefs: Preferences) {
    let Some(v) = ACTIVE.with_borrow(Clone::clone) else {
        return;
    };
    let dark = prefs.system_dark();
    v.palette.set(prefs.theme.palette(dark));
    unsafe {
        let dark_title = prefs.theme.is_dark(dark) as i32;
        let _ = DwmSetWindowAttribute(
            v.hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&raw const dark_title).cast(),
            size_of_val(&dark_title) as u32,
        );
        let _ = InvalidateRect(Some(v.hwnd), None, false);
    }
}

impl Viewer {
    fn shift(&self, x: i32, y: i32) {
        let (px, py) = self.pan.get();
        self.pan.set((px + x as f32, py + y as f32));
    }

    fn zoom_by(&self, factor: f32) {
        let previous = self.zoom.get();
        let next = (previous * factor).clamp(0.25, 32.);
        let (x, y) = self.pan.get();
        self.pan.set((x * next / previous, y * next / previous));
        self.zoom.set(next);
    }

    fn paint(&self, dc: HDC) {
        let mut rect = RECT::default();
        if unsafe { GetClientRect(self.hwnd, &mut rect) }.is_err()
            || rect.right <= 0
            || rect.bottom <= 0
        {
            return;
        }
        let (w, h) = (rect.right as f32, rect.bottom as f32);
        let dpi = unsafe { GetDpiForWindow(self.hwnd) } as f32 / 96.;
        let margin = 24. * dpi;
        let scale = ((w - 2. * margin).max(1.) / self.scene.width)
            .min((h - 2. * margin).max(1.) / self.scene.height)
            .min(dpi * if self.diagram { 2. } else { 5. })
            * self.zoom.get();
        let (x, y) = self.pan.get();
        let center = |n: f32, size: f32, shift: f32| {
            let bound = ((size * scale - n) * 0.5 + margin).max(0.);
            (n - size * scale) * 0.5 + shift.clamp(-bound, bound)
        };
        let origin = (
            center(w, self.scene.width, x),
            center(h, self.scene.height, y),
        );
        self.pan.set((
            origin.0 - (w - self.scene.width * scale) * 0.5,
            origin.1 - (h - self.scene.height * scale) * 0.5,
        ));
        draw::paint(dc, rect, &self.scene, self.palette.get(), origin, scale);
    }
}

unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // Release the RefCell borrow before calling into USER32, which can
    // synchronously dispatch more window messages, including WM_NCDESTROY.
    let current = ACTIVE.with_borrow(Clone::clone);
    unsafe {
        let Some(v) = current.filter(|v| v.hwnd == hwnd) else {
            return DefWindowProcW(hwnd, msg, wp, lp);
        };
        let xy = (lp.0 as i16 as i32, (lp.0 >> 16) as i16 as i32);
        match msg {
            WM_NCDESTROY => {
                ACTIVE.set(None);
                return DefWindowProcW(hwnd, msg, wp, lp);
            }
            WM_DPICHANGED if lp.0 != 0 => {
                let r = &*(lp.0 as *const RECT);
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
            WM_PAINT => {
                let mut paint = PAINTSTRUCT::default();
                let dc = BeginPaint(hwnd, &mut paint);
                v.paint(dc);
                let _ = EndPaint(hwnd, &paint);
            }
            WM_MOUSEWHEEL => {
                v.zoom_by(1.2f32.powf((wp.0 >> 16) as i16 as f32 / 120.));
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            WM_LBUTTONDOWN => {
                v.drag.set(Some(xy));
                SetCapture(hwnd);
            }
            WM_MOUSEMOVE if v.drag.get().is_some() => {
                if let Some((x, y)) = v.drag.replace(Some(xy)) {
                    v.shift(xy.0 - x, xy.1 - y);
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
            }
            WM_LBUTTONUP => {
                let _ = ReleaseCapture();
            }
            WM_CAPTURECHANGED => v.drag.set(None),
            WM_LBUTTONDBLCLK | WM_KEYDOWN => {
                let key = if msg == WM_LBUTTONDBLCLK {
                    VK_0
                } else {
                    VIRTUAL_KEY(wp.0 as u16)
                };
                match key {
                    VK_ESCAPE => {
                        let _ = DestroyWindow(hwnd);
                        return LRESULT(0);
                    }
                    VK_0 | VK_NUMPAD0 => {
                        v.zoom.set(1.);
                        v.pan.set((0., 0.));
                    }
                    VK_ADD | VK_OEM_PLUS => v.zoom_by(1.2),
                    VK_SUBTRACT | VK_OEM_MINUS => v.zoom_by(1. / 1.2),
                    VK_LEFT => v.shift(48, 0),
                    VK_RIGHT => v.shift(-48, 0),
                    VK_UP => v.shift(0, 48),
                    VK_DOWN => v.shift(0, -48),
                    VK_C if GetKeyState(VK_CONTROL.0.into()) < 0 => {
                        if let Err(e) = text::copy_source(hwnd, &v.source) {
                            host::alert(Some(hwnd), &e.to_string());
                        }
                    }
                    _ => return DefWindowProcW(hwnd, msg, wp, lp),
                }
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            _ => return DefWindowProcW(hwnd, msg, wp, lp),
        }
        LRESULT(0)
    }
}

#[cfg(test)]
pub fn check_hidden(owner: HWND, figure: &Figure) -> Result<()> {
    let hwnd = create(owner, figure, Preferences::default())?;
    let v = ACTIVE.with_borrow(Clone::clone).unwrap();
    assert_eq!(v.hwnd, hwnd);
    unsafe {
        assert!(!IsWindowVisible(hwnd).as_bool());
        let mut area = RECT::default();
        GetClientRect(hwnd, &mut area)?;
        let screen = GetDC(None);
        let memory = CreateCompatibleDC(Some(screen));
        let bitmap = CreateCompatibleBitmap(screen, area.right, area.bottom);
        let _ = ReleaseDC(None, screen);
        assert!(!memory.is_invalid() && !bitmap.is_invalid());
        let previous = SelectObject(memory, bitmap.into());
        v.paint(memory);
        // A fraction has a rule and a flowchart has filled nodes. Check for
        // actual GDI output without depending on installed font metrics.
        let paper = GetPixel(memory, 0, 0);
        let has_ink = (0..area.bottom).any(|y| {
            (0..area.right)
                .step_by(7)
                .any(|x| GetPixel(memory, x, y) != paper)
        });
        SelectObject(memory, previous);
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(memory);
        assert_eq!(paper, text::bgr(v.palette.get().background));
        assert!(has_ink);

        let key = |k: VIRTUAL_KEY| SendMessageW(hwnd, WM_KEYDOWN, Some(WPARAM(k.0.into())), None);
        key(VK_ADD);
        assert!(v.zoom.get() > 1.);
        key(VK_0);
        assert_eq!(v.zoom.get(), 1.);
        key(VK_ESCAPE);
        assert!(!owns(hwnd) && !IsWindow(Some(hwnd)).as_bool());
    }
    Ok(())
}
