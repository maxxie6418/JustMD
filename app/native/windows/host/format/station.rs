//! An isolated desktop on WinSta0 still shares the user's clipboard. Only
//! verify_station.py may run clipboard calls. verify_secondary.py instead uses
//! a RichEdit IDataObject passed directly between commands in this process.
pub(super) mod data;
pub(super) mod image;
mod menu;
use super::*;
use std::{ffi::c_void, fs, path::Path};
use windows::Win32::System::Threading::GetCurrentThreadId;

#[link(name = "user32")]
unsafe extern "system" {
    fn GetProcessWindowStation() -> HANDLE;
    fn GetThreadDesktop(thread: u32) -> HANDLE;
    fn GetUserObjectInformationW(
        object: HANDLE,
        index: i32,
        output: *mut c_void,
        size: u32,
        needed: *mut u32,
    ) -> i32;
}

fn denied() -> Error {
    Error::new(
        E_ACCESSDENIED,
        "缺少与验证模式匹配的隔离桌面，已拒绝运行桌面测试。",
    )
}

pub(super) fn local() -> bool {
    std::env::var("JUSTMD_TEST_LOCAL_FORMAT").as_deref() == Ok("1")
}

pub(super) fn verify() -> Result<()> {
    const UOI_FLAGS: i32 = 1;
    const UOI_NAME: i32 = 2;
    const WSF_VISIBLE: u32 = 1;
    if std::env::var_os("JUSTMD_TEST_WORK_AREA").is_none() {
        return Err(denied());
    }
    let read = |object: HANDLE, index: i32, data: *mut c_void, size: usize| {
        let mut needed = 0u32;
        if object.is_invalid()
            || unsafe { GetUserObjectInformationW(object, index, data, size as u32, &mut needed) }
                == 0
            || needed == 0
            || needed as usize > size
        {
            return Err(denied());
        }
        Ok(())
    };
    let name = |object| {
        let mut buf = [0u16; 160];
        read(object, UOI_NAME, buf.as_mut_ptr().cast(), size_of_val(&buf))?;
        let end = buf.iter().position(|&n| n == 0).ok_or_else(denied)?;
        String::from_utf16(&buf[..end]).map_err(|_| denied())
    };
    let desktop = name(unsafe { GetThreadDesktop(GetCurrentThreadId()) })?;
    let valid = |token: &str| token.len() == 32 && token.bytes().all(|b| b.is_ascii_hexdigit());
    if local() {
        return if desktop.strip_prefix("JustMDValidation_").is_some_and(valid) {
            Ok(())
        } else {
            Err(denied())
        };
    }
    let token = std::env::var("JUSTMD_TEST_STATION_TOKEN").map_err(|_| denied())?;
    if std::env::var("JUSTMD_TEST_ALLOW_STATION").as_deref() != Ok("1") || !valid(&token) {
        return Err(denied());
    }
    let station = unsafe { GetProcessWindowStation() };
    let actual = name(station)?;
    // USEROBJECTFLAGS is BOOL, BOOL, DWORD, also on 64-bit Windows.
    let mut flags = [0u32; 3];
    read(
        station,
        UOI_FLAGS,
        flags.as_mut_ptr().cast(),
        size_of_val(&flags),
    )?;
    if actual.eq_ignore_ascii_case("WinSta0")
        || actual != format!("JustMDStation_{token}")
        || flags[2] & WSF_VISIBLE != 0
        || desktop != format!("JustMDDesktop_{token}")
    {
        return Err(denied());
    }
    Ok(())
}

const SAMPLE: &str = "海岸🧭";

fn work_area() -> Result<RECT> {
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MONITOR_DEFAULTTONULL, MONITORINFO, MonitorFromPoint,
    };
    let area = crate::host::test_area().ok_or_else(denied)?;
    let anchor = POINT {
        x: area.left + 8,
        y: area.top + 8,
    };
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        let monitor = MonitorFromPoint(anchor, MONITOR_DEFAULTTONULL);
        GetMonitorInfoW(monitor, &mut info).ok()?;
    }
    if info.dwFlags & 1 != 0
        || info.rcWork != area
        || area.right - area.left < 640
        || area.bottom - area.top < 480
    {
        return Err(denied());
    }
    Ok(area)
}

fn inside(hwnd: HWND, area: RECT) -> bool {
    let mut frame = RECT::default();
    unsafe {
        GetWindowRect(hwnd, &mut frame).is_ok()
            && frame.left >= area.left
            && frame.right <= area.right
            && frame.top >= area.top
            && frame.bottom <= area.bottom
            && frame.right > frame.left
            && frame.bottom > frame.top
    }
}

fn place(hwnd: HWND, area: RECT, owner: bool) -> Result<()> {
    unsafe {
        if GetWindowThreadProcessId(hwnd, None) != GetCurrentThreadId() {
            return Err(denied());
        }
        let mut frame = RECT::default();
        GetWindowRect(hwnd, &mut frame)?;
        let width = (frame.right - frame.left).min(area.right - area.left - 16);
        let height = (frame.bottom - frame.top).min(area.bottom - area.top - 16);
        let flags = SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOOWNERZORDER;
        let (left, top, flags) = if owner {
            (area.left + 8, area.top + 8, flags | SWP_SHOWWINDOW)
        } else {
            (
                (area.left + area.right - width) / 2,
                (area.top + area.bottom - height) / 2,
                flags,
            )
        };
        SetWindowPos(hwnd, None, left, top, width, height, flags)?;
        if !inside(hwnd, area) {
            return Err(denied());
        }
    }
    Ok(())
}

fn fixture(run: impl FnOnce(&mut Host, &Path) -> Result<()>) -> Result<()> {
    verify()?;
    if local() {
        eprintln!("Verified isolated desktop. In-process IDataObject only; no OS clipboard.");
    } else {
        eprintln!("Verified private non-interactive station, desktop and explicit opt-in.");
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("临时图文.md");
    fs::write(&path, SAMPLE).unwrap();
    let doc = ReadingDocument::open(&path).unwrap();
    with_window(|window, _| {
        verify()?;
        place(window, work_area()?, true)?;
        let mut host = Host::new(window)?;
        host.automatic = Mode::Off;
        host.prefs = Preferences::default();
        let view = text::View::prepare(window, &doc, true, host.prefs)?;
        view.show(window, &doc);
        let ticket = host.reader.begin_open();
        host.reader.accept(ticket, doc);
        host.view = Some(view);
        host.tabs.push(Tab {
            path: path.clone(),
            parked: None,
            notice: Notice::default(),
            editor: None,
            draft: Draft::default(),
            protection: Protection::default(),
        });
        host.layout()?;
        let _data = data::Scope;
        run(&mut host, dir.path())?;
        assert_eq!(fs::read_to_string(&path).unwrap(), SAMPLE);
        Ok(())
    })
}
