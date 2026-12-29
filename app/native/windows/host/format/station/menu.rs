//! Exercise the native right-click popup on a verified isolated desktop.
use super::super::context::{ALL, CLIP_COPY, CUT, PASTE};
use super::*;
use windows::core::BOOL;

const TIMER: usize = 0x4864;
const CANCEL: u16 = u16::MAX;
#[derive(Clone, Copy)]
struct Trial {
    owner: HWND,
    expected: &'static [u16],
    area: RECT,
    popup: Option<HWND>,
    command: u16,
    ticks: usize,
    keys: usize,
    history: [i8; 24],
    confirmed: Option<usize>,
    outside: bool,
}
thread_local! {static ACTIVE:Cell<Option<Trial>>=const{Cell::new(None)};}

// Enumerate only the test thread. Match the full command list, including
// owner-drawn dividers, and pin all subsequent messages to that popup.
unsafe extern "system" fn find_popup(hwnd: HWND, data: LPARAM) -> BOOL {
    unsafe {
        let run = &mut *(data.0 as *mut Trial);
        let mut class = [0u16; 32];
        if run.popup.is_some_and(|w| w != hwnd)
            || GetWindowThreadProcessId(hwnd, None) != GetCurrentThreadId()
            || !IsWindowVisible(hwnd).as_bool()
            || GetClassNameW(hwnd, &mut class) != 6
            || &class[..6] != w!("#32768").as_wide()
        {
            return BOOL(1);
        }
        let menu = HMENU(SendMessageW(hwnd, MN_GETHMENU, None, None).0 as _);
        if menu.is_invalid()
            || GetMenuItemCount(Some(menu)) != run.expected.len() as i32
            || !run
                .expected
                .iter()
                .enumerate()
                .all(|(row, &cmd)| GetMenuItemID(menu, row as i32) == u32::from(cmd))
        {
            return BOOL(1);
        }
        run.popup = Some(hwnd);
        if !inside(hwnd, run.area) {
            run.outside = true;
            let _ = EndMenu();
            return BOOL(0);
        }
        let state = |index: usize| GetMenuState(menu, index as u32, MF_BYPOSITION);
        let current = (0..run.expected.len()).find(|&i| state(i) & MF_HILITE.0 != 0);
        if let Some(row) = run.history.get_mut(run.keys) {
            *row = current.map_or(-1, |i| i as i8);
        }
        // USER32 consumes keyboard selection asynchronously. Check the
        // actual highlighted row before every step, especially separators.
        let key = if run.command == CANCEL {
            VK_ESCAPE
        } else if run.keys == 0 {
            VK_HOME
        } else if current.is_some_and(|i| {
            run.expected[i] == run.command && state(i) & (MF_DISABLED | MF_GRAYED).0 == 0
        }) {
            VK_RETURN
        } else {
            VK_DOWN
        };
        if let Some(tick) = run.confirmed
            && run.ticks - tick < 4
        {
            return BOOL(0);
        }
        let (msg, flags) = if key == VK_RETURN && run.confirmed.is_some() {
            (WM_CHAR, 0x001c0001)
        } else {
            (WM_KEYDOWN, 0x01000001)
        };
        if PostMessageW(Some(hwnd), msg, WPARAM(usize::from(key.0)), LPARAM(flags)).is_ok() {
            run.keys += 1;
            if matches!(key, VK_RETURN | VK_ESCAPE) {
                run.confirmed = Some(run.ticks);
            }
        }
        BOOL(0)
    }
}

unsafe extern "system" fn drive(window: HWND, _msg: u32, id: usize, _time: u32) {
    let Some(mut run) = ACTIVE.get().filter(|r| id == TIMER && r.owner == window) else {
        return;
    };
    unsafe {
        run.ticks += 1;
        if run.ticks > 60 {
            let _ = EndMenu();
        } else {
            let _ = EnumThreadWindows(
                GetCurrentThreadId(),
                Some(find_popup),
                LPARAM((&raw mut run) as isize),
            );
        }
        ACTIVE.set(Some(run));
    }
}

fn right_click(host: &mut Host, id: u16) -> Result<()> {
    verify()?;
    let area = work_area()?;
    let view = host.view.as_ref().unwrap();
    let edit = view.handle();
    let mut at = POINT::default();
    unsafe {
        SendMessageW(
            edit,
            WM_USER + 38,
            Some(WPARAM((&raw mut at) as usize)),
            Some(LPARAM(view.selection().start as isize)),
        );
        let coords = at.x as u16 as u32 | ((at.y as u16 as u32) << 16);
        ClientToScreen(edit, &mut at).ok()?;
        at.x = at.x.clamp(area.left + 12, area.right - 350);
        at.y = at.y.clamp(area.top + 12, area.bottom - 440);
        let msg = MSG {
            hwnd: edit,
            message: WM_RBUTTONUP,
            lParam: LPARAM(coords as isize),
            pt: at,
            ..Default::default()
        };
        let expected: &'static [u16] = if view.editable {
            &[CUT, CLIP_COPY, PASTE, ALL, 0, BOLD, ITALIC, STRIKE, CODE]
        } else {
            &[CLIP_COPY, ALL]
        };
        if SetTimer(Some(host.window), TIMER, 45, Some(drive)) == 0 {
            return Err(Error::from_thread());
        }
        ACTIVE.set(Some(Trial {
            owner: host.window,
            expected,
            area,
            command: id,
            popup: None,
            ticks: 0,
            keys: 0,
            history: [-2; 24],
            confirmed: None,
            outside: false,
        }));
        let result = host.format_input(&msg, false, false, false);
        let run = ACTIVE.take().unwrap();
        let _ = KillTimer(Some(host.window), TIMER);
        assert!(result?);
        assert!(
            run.confirmed.is_some() && run.ticks <= 60 && !run.outside,
            "menu {id} ticks={} keys={} highlighted={:?} outside={}",
            run.ticks,
            run.keys,
            run.history,
            run.outside
        );
        eprintln!(
            "Local popup command {id}, highlighted {:?}",
            &run.history[..run.keys.min(run.history.len())]
        );
    }
    Ok(())
}

fn clipboard(host: &Host) -> Result<String> {
    verify()?;
    if local() {
        return data::read();
    }
    tables::clipboard(host.window)
}

#[test]
#[ignore = "requires verify_station.py or JUSTMD_TEST_LOCAL_FORMAT=1 with verify_secondary.py"]
fn right_click_private_clipboard() -> Result<()> {
    fixture(|host, _| {
        let count = SAMPLE.encode_utf16().count();
        host.command(PREVIEW, 0)?;
        host.view.as_ref().unwrap().set_selection(0..2);
        right_click(host, CLIP_COPY)?;
        assert_eq!(clipboard(host)?, "海岸");
        right_click(host, ALL)?;
        assert!(host.view.as_ref().unwrap().selection().end >= count);
        for mode in [RAW, INSTANT] {
            host.command(mode, 0)?;
            host.view.as_ref().unwrap().set_selection(0..2);
            right_click(host, CANCEL)?;
            assert_eq!(host.view.as_ref().unwrap().selection(), 0..2);
            right_click(host, CLIP_COPY)?;
            assert_eq!(clipboard(host)?, "海岸");
            right_click(host, ALL)?;
            assert_eq!(host.view.as_ref().unwrap().selection(), 0..count);
            right_click(host, PASTE)?;
            assert_eq!(host.view.as_ref().unwrap().content()?, "海岸");
            host.command(UNDO, 0)?;
            let view = host.view.as_ref().unwrap();
            assert_eq!(view.content()?, SAMPLE);
            view.set_selection(0..count);
            right_click(host, CUT)?;
            assert_eq!(clipboard(host)?, SAMPLE);
            assert_eq!(host.view.as_ref().unwrap().content()?, "");
            host.command(UNDO, 0)?;
            let view = host.view.as_ref().unwrap();
            assert_eq!(view.content()?, SAMPLE);
            view.set_selection(0..2);
            right_click(host, BOLD)?;
            assert_eq!(host.view.as_ref().unwrap().content()?, "**海岸**🧭");
            host.command(UNDO, 0)?;
            host.view.as_ref().unwrap().set_selection(0..0);
            right_click(host, CODE)?;
            let view = host.view.as_ref().unwrap();
            assert_eq!(view.content()?, format!("``{SAMPLE}"));
            assert_eq!(view.selection(), 1..1);
            host.command(UNDO, 0)?;
            host.sync()?;
            assert_eq!(host.view.as_ref().unwrap().content()?, SAMPLE);
            assert!(!host.tabs[0].draft.dirty());
        }
        Ok(())
    })
}
