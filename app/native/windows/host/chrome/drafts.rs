//! A live untitled tab can be selected from another application window.
//! Publish only its local serial and a recovery identifier fingerprint.
//! No document text, path, pointer, or write authority crosses windows.
//! The independent recovery-file lease is always the editor ownership check.
use super::*;
use windows::Win32::System::Threading::*;

pub(in crate::host) const ACTIVATE: u16 = 383;

const COUNT: windows_core::PCWSTR = w!("JustMD.Native.DraftCount");
const LIMIT: usize = 4096;

#[derive(Clone, Copy)]
pub(super) struct Owner {
    window: HWND,
    index: usize,
    serial: usize,
    group: usize,
}
fn key(index: usize, part: &str) -> HSTRING {
    HSTRING::from(format!("JustMD.Native.Draft.{index}.{part}"))
}
fn count(window: HWND) -> usize {
    (unsafe { GetPropW(window, COUNT) }.0 as usize).min(LIMIT)
}
fn serial_at(window: HWND, index: usize) -> usize {
    unsafe { GetPropW(window, &key(index, "Serial")).0 as usize }
}

pub(in crate::host) fn publish(window: HWND, tabs: &[Tab]) {
    let previous = count(window);
    let mut n = 0;
    for tab in tabs.iter().filter(|t| t.protection.untitled).take(LIMIT) {
        let serial = tab.protection.draft_serial;
        if serial == 0 {
            continue;
        }
        unsafe {
            if serial_at(window, n) != serial {
                let _ = RemovePropW(window, &key(n, "Checkpoint"));
                let _ = SetPropW(window, &key(n, "Serial"), Some(HANDLE(serial as _)));
            }
            if let Some(fingerprint) = tab.protection.checkpoint_id() {
                let _ = SetPropW(
                    window,
                    &key(n, "Checkpoint"),
                    Some(HANDLE(fingerprint as _)),
                );
            }
        }
        n += 1;
    }
    unsafe {
        for index in n..previous {
            let _ = RemovePropW(window, &key(index, "Serial"));
            let _ = RemovePropW(window, &key(index, "Checkpoint"));
        }
        if n != previous {
            if n == 0 {
                let _ = RemovePropW(window, COUNT);
            } else {
                let _ = SetPropW(window, COUNT, Some(HANDLE(n as _)));
            }
        }
    }
}

// Restrict discovery and activation to windows owned by this installation.
fn same_application(window: HWND) -> bool {
    let mut id = 0;
    unsafe {
        GetWindowThreadProcessId(window, Some(&mut id));
        if id == GetCurrentProcessId() {
            return true;
        }
        if cfg!(test) || id == 0 {
            return false;
        }
        let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id) else {
            return false;
        };
        let mut path = vec![0; 32768];
        let mut n = path.len() as u32;
        let success = QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_FORMAT(0),
            PWSTR(path.as_mut_ptr()),
            &mut n,
        );
        let _ = CloseHandle(process);
        success.is_ok()
            && std::env::current_exe().is_ok_and(|exe| {
                crate::recent::same_path(
                    &exe,
                    std::path::Path::new(&OsString::from_wide(&path[..n as usize])),
                )
            })
    }
}

pub(super) fn owners(exclude: HWND) -> Vec<Owner> {
    let mut result = Vec::new();
    let mut after = None;
    let mut group = 0;
    while let Ok(window) = unsafe { FindWindowExW(None, after, w!("JustMDNativePreview"), None) } {
        after = Some(window);
        if window == exclude || count(window) == 0 || !same_application(window) {
            continue;
        }
        group += 1;
        for index in 0..count(window) {
            let serial = serial_at(window, index);
            if serial != 0 {
                result.push(Owner {
                    window,
                    index,
                    serial,
                    group,
                });
            }
        }
    }
    result
}

impl Owner {
    pub(super) fn label(self) -> String {
        format!("未命名文档 {}.md\t窗口 {}", self.serial, self.group)
    }
    pub(super) fn activate(self) -> Result<()> {
        if self.serial == 0
            || serial_at(self.window, self.index) != self.serial
            || !same_application(self.window)
        {
            return Err(Error::new(E_FAIL, "这份草稿已保存或关闭。"));
        }
        unsafe {
            PostMessageW(
                Some(self.window),
                COMMAND,
                WPARAM(ACTIVATE as usize),
                LPARAM(self.serial as isize),
            )?;
            if !cfg!(test) {
                if IsIconic(self.window).as_bool() {
                    let _ = ShowWindowAsync(self.window, SW_RESTORE);
                }
                let _ = SetForegroundWindow(self.window);
            }
        }
        Ok(())
    }
}

pub(in crate::host) fn activate_checkpoint(id: &str) -> bool {
    let fingerprint = justmd_core::disk::content_revision(id.as_bytes()) as usize;
    fingerprint != 0
        && owners(HWND::default()).into_iter().any(|owner| {
            let stored =
                unsafe { GetPropW(owner.window, &key(owner.index, "Checkpoint")) }.0 as usize;
            stored == fingerprint && owner.activate().is_ok()
        })
}

#[test]
fn a_live_draft_dispatches_to_its_owner_without_copying_the_buffer() -> Result<()> {
    with_window(|window, _| {
        let mut host = Host::new(window)?;
        host.multiple = true;
        host.new_draft()?;
        host.new_draft()?;
        assert_eq!(host.current, 1);
        let owner = owners(HWND::default())
            .into_iter()
            .find(|v| v.window == window && v.serial == 1)
            .unwrap();
        let expected = window.0 as usize;
        std::thread::spawn(move || {
            with_window(|other, _| {
                let draft = owners(other)
                    .into_iter()
                    .find(|v| v.window.0 as usize == expected && v.serial == 1)
                    .unwrap();
                draft.activate()
            })
            .unwrap()
        })
        .join()
        .unwrap();
        let mut msg = MSG::default();
        loop {
            assert!(
                unsafe { PeekMessageW(&mut msg, Some(window), COMMAND, COMMAND, PM_REMOVE) }
                    .as_bool()
            );
            if msg.wParam.0 == ACTIVATE as usize {
                break;
            }
        }
        host.command(msg.wParam.0 as u16, msg.lParam.0)?;
        assert_eq!((host.current, host.tabs.len()), (0, 2));
        host.close_tab()?;
        assert!(
            owner.activate().is_err(),
            "a stale menu cannot open the next tab at the same index"
        );
        assert_eq!(host.tabs.len(), 1);
        host.close_window()
    })
}
