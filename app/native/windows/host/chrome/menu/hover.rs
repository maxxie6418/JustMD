//! Exercise the actual TrackPopupMenu loop without using the input desktop,
//! positioning a cursor, pressing a button or invoking an export. Only the
//! popup belonging to this test's HMENU receives the move. Report separately
//! when Win32 needs explicit highlight or navigation on the non-input desktop.
use super::*;
use std::time::{Duration, Instant};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::core::BOOL;

const POLL: usize = 0x5391;
const DEADLINE: usize = 0x5392;
const LIMIT: Duration = Duration::from_millis(1750);

#[derive(Clone, Copy)]
struct Run {
    owner: HWND,
    main: HMENU,
    export: HMENU,
    position: u32,
    started: Instant,
    target: Option<(HWND, POINT, LPARAM)>,
    row: RECT,
    root: RECT,
    submenu: Option<RECT>,
    filtered: bool,
    read: bool,
    assisted: Option<bool>,
    navigation: usize,
    at: [i8; 24],
    last_right: Option<Instant>,
    highlighted: bool,
    time_out: bool,
}
thread_local! {static RUN:Cell<Option<Run>>=const {Cell::new(None)};}

struct Windows {
    main: HMENU,
    export: HMENU,
    root: Option<HWND>,
    child: Option<HWND>,
}
unsafe extern "system" fn collect(hwnd: HWND, data: LPARAM) -> BOOL {
    unsafe {
        let mut name = [0u16; 32];
        if GetWindowThreadProcessId(hwnd, None) != GetCurrentThreadId()
            || !IsWindowVisible(hwnd).as_bool()
            || GetClassNameW(hwnd, &mut name) != 6
            || &name[..6] != w!("#32768").as_wide()
        {
            return BOOL(1);
        }
        let handles = &mut *(data.0 as *mut Windows);
        let menu = HMENU(SendMessageW(hwnd, MN_GETHMENU, None, None).0 as _);
        if menu == handles.main {
            handles.root = Some(hwnd);
        }
        if menu == handles.export {
            handles.child = Some(hwnd);
        }
        BOOL(1)
    }
}

// A posted WM_MOUSEMOVE has client coordinates in lParam, but the queue
// supplies the physical cursor as MSG.pt. Amend only the one message we
// posted to our own popup. The system and other windows receive no input.
unsafe extern "system" fn dequeued(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        if code == HC_ACTION as i32
            && l.0 != 0
            && let Some(mut run) = RUN.get()
        {
            let msg = &mut *(l.0 as *mut MSG);
            if msg.message == WM_MOUSEMOVE
                && let Some((hwnd, at, coords)) = run.target
                && msg.hwnd == hwnd
                && msg.lParam == coords
            {
                // A menu may peek without removing and then read the same
                // message. Supply its popup-local point on both calls.
                msg.pt = at;
                run.read = true;
                RUN.set(Some(run));
            }
        }
        CallNextHookEx(None, code, w, l)
    }
}
unsafe extern "system" fn filter(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        if code == MSGF_MENU as i32
            && l.0 != 0
            && let Some(mut run) = RUN.get()
        {
            let msg = &mut *(l.0 as *mut MSG);
            if run.started.elapsed() >= LIMIT
                || (msg.message == WM_TIMER && msg.hwnd == run.owner && msg.wParam.0 == DEADLINE)
            {
                run.time_out = true;
                RUN.set(Some(run));
                let _ = EndMenu();
            } else if msg.message == WM_MOUSEMOVE
                && let Some((hwnd, at, coordinates)) = run.target
                && msg.hwnd == hwnd
                && msg.lParam == coordinates
            {
                msg.pt = at;
                run.filtered = true;
                RUN.set(Some(run));
            }
        }
        CallNextHookEx(None, code, w, l)
    }
}
unsafe extern "system" fn timer(owner: HWND, _: u32, id: usize, _: u32) {
    let Some(mut run) = RUN.get().filter(|r| r.owner == owner) else {
        return;
    };
    unsafe {
        if id == DEADLINE || run.started.elapsed() >= LIMIT {
            run.time_out = true;
            RUN.set(Some(run));
            let _ = EndMenu();
            return;
        }
        let mut menus = Windows {
            main: run.main,
            export: run.export,
            root: None,
            child: None,
        };
        let _ = EnumThreadWindows(
            GetCurrentThreadId(),
            Some(collect),
            LPARAM((&raw mut menus) as isize),
        );
        let Some(hwnd) = menus.root else { return };
        if run.target.is_none() {
            if GetMenuItemRect(None, run.main, run.position, &mut run.row).is_err()
                || GetWindowRect(hwnd, &mut run.root).is_err()
            {
                return;
            }
            let at = POINT {
                x: (run.row.left + run.row.right) / 2,
                y: (run.row.top + run.row.bottom) / 2,
            };
            if MenuItemFromPoint(None, run.main, at) != run.position as i32 {
                return;
            }
            let mut local = at;
            if !ScreenToClient(hwnd, &mut local).as_bool() {
                return;
            }
            let coords = LPARAM(((local.y as u16 as u32) << 16 | local.x as u16 as u32) as isize);
            if PostMessageW(Some(hwnd), WM_MOUSEMOVE, WPARAM(0), coords).is_ok() {
                run.target = Some((hwnd, at, coords));
                RUN.set(Some(run));
            }
            return;
        }
        let selected = GetMenuState(run.main, run.position, MF_BYPOSITION) & MF_HILITE.0 != 0;
        run.highlighted |= selected;
        if let Some(child) = menus.child {
            let mut bounds = RECT::default();
            let mut third = RECT::default();
            if GetWindowRect(child, &mut bounds).is_ok()
                && GetMenuItemRect(None, run.export, 2, &mut third).is_ok()
                && bounds.bottom >= third.bottom
                && bounds.right > bounds.left
            {
                run.submenu = Some(bounds);
                RUN.set(Some(run));
                let _ = EndMenu();
                return;
            }
        }
        // A private desktop has no physical pointing device. Give the native
        // hover path its own observation interval. Never report a subsequent
        // HiliteMenuItem or VK_RIGHT expansion as a pure mouse hover.
        let elapsed = run.started.elapsed().as_millis();
        if elapsed >= 600 && run.assisted.is_none() && !selected {
            run.assisted = Some(
                HiliteMenuItem(owner, run.main, run.position, (MF_BYPOSITION | MF_HILITE).0)
                    .as_bool(),
            );
        } else if elapsed >= 875 && run.navigation < run.at.len() {
            // Post only to this thread's already identified #32768. Neither
            // the keyboard state nor the input queue of another app changes.
            let current = (0..GetMenuItemCount(Some(run.main)))
                .find(|&i| GetMenuState(run.main, i as u32, MF_BYPOSITION) & MF_HILITE.0 != 0);
            run.at[run.navigation] = current.unwrap_or(-1) as i8;
            let key = if run
                .last_right
                .is_some_and(|at| at.elapsed() < Duration::from_millis(135))
            {
                None
            } else if run.navigation == 0 || run.last_right.take().is_some() {
                // HiliteMenuItem changes the painted state, not USER32's
                // keyboard selection. Clear it before walking actual rows.
                let _ = HiliteMenuItem(
                    owner,
                    run.main,
                    run.position,
                    (MF_BYPOSITION | MF_UNHILITE).0,
                );
                Some(VK_HOME)
            } else if current == Some(run.position as i32) {
                run.last_right = Some(Instant::now());
                Some(VK_RIGHT)
            } else {
                Some(VK_DOWN)
            };
            if let Some(key) = key
                && PostMessageW(
                    Some(hwnd),
                    WM_KEYDOWN,
                    WPARAM(usize::from(key.0)),
                    LPARAM(0x01000001),
                )
                .is_ok()
            {
                run.navigation += 1;
            }
        }
        RUN.set(Some(run));
    }
}

struct Scope(HWND, HHOOK, Option<HHOOK>);
impl Drop for Scope {
    fn drop(&mut self) {
        RUN.set(None);
        unsafe {
            let _ = KillTimer(Some(self.0), POLL);
            let _ = KillTimer(Some(self.0), DEADLINE);
            let _ = UnhookWindowsHookEx(self.1);
            if let Some(hook) = self.2 {
                let _ = UnhookWindowsHookEx(hook);
            }
        }
    }
}

#[test]
#[ignore = "requires JUSTMD_TEST_EXPORT_HOVER=1 on the private verify_secondary.py desktop"]
fn native_export_hover_or_menu_navigation_opens_a_side_menu_without_clicking() -> Result<()> {
    let Some(area) = isolated_area("JUSTMD_TEST_EXPORT_HOVER") else {
        return Ok(());
    };
    with_window(|window, _| {
        let dpi = unsafe { GetDpiForWindow(window).max(96) } as i32;
        let px = |v: i32| v * dpi / 96;
        assert!(area.right - area.left >= px(680) && area.bottom - area.top >= px(560));
        let anchor = POINT {
            x: area.left + px(56),
            y: area.top + px(56),
        };
        unsafe {
            let monitor = MonitorFromPoint(anchor, MONITOR_DEFAULTTONULL);
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            GetMonitorInfoW(monitor, &mut info).ok()?;
            assert_eq!(info.dwFlags & 1, 0, "menu must be on a secondary monitor");
            SetWindowPos(
                window,
                None,
                area.left + px(8),
                area.top + px(8),
                px(650),
                px(530),
                SWP_NOACTIVATE | SWP_NOZORDER | SWP_SHOWWINDOW,
            )?;
        }
        let mut host = Host::new(window)?;
        host.recent = Recent::default();
        host.prefs = Preferences::default();
        host.navigation_layout()?;
        let sample =
            ReadingDocument::edited(std::path::Path::new("样例.md"), "", "# 导出菜单", false, 0)
                .map_err(|why| Error::new(E_FAIL, why))?;
        host.view = Some(text::View::prepare(window, &sample, false, host.prefs)?);
        ITEMS.with_borrow_mut(Vec::clear);
        let file = Popup::new()?;
        file.populate(&host, 0)?;
        let targets = [export::MARKDOWN, export::HTML, export::PDF];
        let (position, export) = unsafe {
            (0..GetMenuItemCount(Some(file.0)))
                .find_map(|i| {
                    let child = GetSubMenu(file.0, i);
                    (!child.is_invalid()
                        && GetMenuItemCount(Some(child)) == 3
                        && targets
                            .iter()
                            .enumerate()
                            .all(|(n, id)| GetMenuItemID(child, n as i32) == u32::from(*id)))
                    .then_some((i as u32, child))
                })
                .expect("export submenu")
        };
        let state = unsafe { GetMenuState(file.0, position, MF_BYPOSITION) };
        assert_eq!(state & (MF_GRAYED | MF_DISABLED).0, 0);
        let hook =
            unsafe { SetWindowsHookExW(WH_MSGFILTER, Some(filter), None, GetCurrentThreadId())? };
        let mut scope = Scope(window, hook, None);
        scope.2 = Some(unsafe {
            SetWindowsHookExW(WH_GETMESSAGE, Some(dequeued), None, GetCurrentThreadId())?
        });
        // Do not enter the modal loop unless both cancellation paths exist.
        unsafe {
            assert_ne!(SetTimer(Some(window), DEADLINE, 1700, Some(timer)), 0);
            assert_ne!(SetTimer(Some(window), POLL, 25, Some(timer)), 0);
        }
        RUN.set(Some(Run {
            owner: window,
            main: file.0,
            export,
            position,
            started: Instant::now(),
            target: None,
            row: RECT::default(),
            root: RECT::default(),
            submenu: None,
            filtered: false,
            read: false,
            assisted: None,
            navigation: 0,
            at: [-1; 24],
            last_right: None,
            highlighted: false,
            time_out: false,
        }));
        let id = file.track(window, anchor);
        let run = RUN.take().unwrap();
        drop(scope);
        eprintln!(
            "Export target row={}, keyboard rows={:?}",
            run.position,
            &run.at[..run.navigation]
        );
        let path = if run.navigation > 0 {
            "menu navigation"
        } else if run.assisted.is_some() {
            "explicit HiliteMenuItem"
        } else {
            "native hover"
        };
        eprintln!(
            "Export path: {path}, dequeued={}, HiliteMenuItem={:?}, navigation messages={}",
            run.read, run.assisted, run.navigation
        );
        eprintln!(
            "Export hover: target={:?}, filtered={}, highlighted={}, timeout={}, root={:?}, row={:?}, child={:?}, elapsed={:?}",
            run.target,
            run.filtered,
            run.highlighted,
            run.time_out,
            run.root,
            run.row,
            run.submenu,
            run.started.elapsed()
        );
        assert!(
            run.started.elapsed() < Duration::from_secs(2),
            "menu loop exceeded its two-second budget"
        );
        assert_eq!(id, 0, "hover must not choose a command");
        assert!(
            run.filtered,
            "the private popup did not receive the targeted move"
        );
        let child = run
            .submenu
            .expect("export did not expand before the deadline");
        assert!(!run.time_out);
        assert!(
            child.left >= area.left
                && child.right <= area.right
                && child.top >= area.top
                && child.bottom <= area.bottom
        );
        assert!(
            child.left >= run.root.right - px(12) || child.right <= run.root.left + px(12),
            "submenu should open to one side"
        );
        assert!(
            child.top < run.row.bottom && child.bottom > run.row.top,
            "submenu should line up with its trigger"
        );
        Ok(())
    })
}
