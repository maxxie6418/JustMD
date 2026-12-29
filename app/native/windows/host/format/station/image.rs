//! Test the Explorer-style GetOpenFileNameW dialog, including its actual
//! validation and cancellation. Only the dialog that created the hook
//! receives WM_COMMAND. No global keyboard/mouse events or clipboard.
use super::*;
use std::cell::RefCell;

const POLL: usize = 0x4831;
thread_local! {
    static FILE:RefCell<Option<Vec<u16>>> = const { RefCell::new(None) };
    static BUTTON:Cell<i32> = const { Cell::new(0) };
    static CLICKED:Cell<bool>=const { Cell::new(false) };
    static ACCEPTED:Cell<bool>=const { Cell::new(false) };
    static FAILED:Cell<bool>=const { Cell::new(false) };
    static AREA:Cell<RECT>=Cell::default();
    static TICKS:Cell<usize>=const{Cell::new(0)};
    static DIALOG:Cell<HWND>=Cell::default();
}

pub(in crate::host::format) fn prepare(
    dialog: &mut OPENFILENAMEW,
    buffer: &mut [u16],
) -> Result<()> {
    verify()?;
    AREA.set(work_area()?);
    DIALOG.take();
    TICKS.set(0);
    let path = FILE.with_borrow(Clone::clone).ok_or_else(denied)?;
    buffer
        .get_mut(..path.len())
        .ok_or_else(denied)?
        .copy_from_slice(&path);
    dialog.Flags |= OFN_ENABLEHOOK | OFN_DONTADDTORECENT;
    dialog.lpfnHook = Some(hook);
    Ok(())
}

fn filepath(dialog: HWND) -> Vec<u16> {
    let mut buf = vec![0u16; 32768];
    unsafe {
        SendMessageW(
            dialog,
            CDM_GETFILEPATH,
            Some(WPARAM(buf.len())),
            Some(LPARAM(buf.as_mut_ptr() as isize)),
        );
    }
    let end = buf.iter().position(|&u| u == 0).unwrap_or(buf.len() - 1);
    buf.truncate(end + 1);
    buf
}

// Explorer may resolve the initial filename against a different folder.
// Fill edt1 with the absolute fixture path, then check what Explorer will
// actually open. Never confirm a different file.
fn selected_fixture(dialog: HWND) -> bool {
    let Some(path) = FILE.with_borrow(Clone::clone) else {
        return false;
    };
    if filepath(dialog) != path {
        unsafe {
            SendMessageW(
                dialog,
                CDM_SETCONTROLTEXT,
                Some(WPARAM(0x480)),
                Some(LPARAM(path.as_ptr() as isize)),
            );
        }
    }
    filepath(dialog) == path
}

fn reject_error(dialog: HWND) {
    unsafe {
        let Ok(alert) = GetWindow(dialog, GW_ENABLEDPOPUP) else {
            return;
        };
        if alert == dialog
            || GetWindowThreadProcessId(alert, None) != GetCurrentThreadId()
            || GetWindow(alert, GW_OWNER).ok() != Some(dialog)
        {
            return;
        }
        let _ = place(alert, AREA.get(), false);
        let _ = PostMessageW(Some(alert), WM_CLOSE, WPARAM(0), LPARAM(0));
        FAILED.set(true);
    }
}

unsafe extern "system" fn hook(child: HWND, msg: u32, w: WPARAM, l: LPARAM) -> usize {
    unsafe {
        if msg == WM_INITDIALOG
            && let Ok(dialog) = GetParent(child)
        {
            let _ = place(dialog, AREA.get(), false);
        }
        if msg == WM_NOTIFY && l.0 != 0 {
            let notification = (*(l.0 as *const NMHDR)).code;

            if notification == CDN_INITDONE
                && let Ok(dialog) = GetParent(child)
                && GetWindowThreadProcessId(dialog, None) == GetCurrentThreadId()
            {
                DIALOG.set(dialog);
                let _ = place(dialog, AREA.get(), false);
                if SetTimer(Some(child), POLL, 120, None) == 0 {
                    FAILED.set(true);
                    let _ = PostMessageW(
                        Some(dialog),
                        WM_COMMAND,
                        WPARAM(IDCANCEL.0 as usize),
                        LPARAM(0),
                    );
                }
            } else if notification == CDN_FILEOK {
                ACCEPTED.set(true);
            }
        }
        if msg == WM_TIMER
            && w.0 == POLL
            && let Ok(dialog) = GetParent(child)
            && dialog == DIALOG.get()
            && GetWindowThreadProcessId(dialog, None) == GetCurrentThreadId()
        {
            let ticks = TICKS.get() + 1;
            TICKS.set(ticks);
            if !IsWindowEnabled(dialog).as_bool() {
                if ticks % 5 == 2 {
                    reject_error(dialog);
                }
                return 0;
            }
            if FAILED.get()
                || !inside(dialog, AREA.get()) && place(dialog, AREA.get(), false).is_err()
                || ticks > 40
            {
                FAILED.set(true);
                let _ = KillTimer(Some(child), POLL);
                let _ = PostMessageW(
                    Some(dialog),
                    WM_COMMAND,
                    WPARAM(IDCANCEL.0 as usize),
                    LPARAM(0),
                );
            } else if ticks % 5 == 2
                && let Ok(button) = GetDlgItem(Some(dialog), BUTTON.get())
                && GetWindowThreadProcessId(button, None) == GetCurrentThreadId()
                && IsWindowEnabled(button).as_bool()
                && (BUTTON.get() == IDCANCEL.0 || selected_fixture(dialog))
            {
                // The inactive desktop cannot grant focus to a button.
                // Notify its parent after the file list has initialized.
                let sent = PostMessageW(
                    Some(dialog),
                    WM_COMMAND,
                    WPARAM(BUTTON.get() as usize),
                    LPARAM(0),
                )
                .is_ok();
                CLICKED.set(CLICKED.get() || sent);
            }
        }
    }
    0
}

#[test]
#[ignore = "requires verify_station.py or JUSTMD_TEST_LOCAL_FORMAT=1 with verify_secondary.py"]
fn native_picker_cancel_and_accept() -> Result<()> {
    fixture(|host, folder| {
        let image = folder.join("海 面(1).png");
        fs::write(&image, include_bytes!("../../../../assets/icons.png")).unwrap();
        let href = "%E6%B5%B7%20%E9%9D%A2%281%29.png";
        for mode in [INSTANT, RAW] {
            host.command(mode, 0)?;
            for button in [IDCANCEL, IDOK] {
                verify()?;
                let view = host.view.as_ref().unwrap();
                view.set_selection(0..2);
                FILE.set(Some(image.as_os_str().encode_wide().chain([0]).collect()));
                BUTTON.set(button.0);
                ACCEPTED.set(false);
                CLICKED.set(false);
                FAILED.set(false);
                host.command(IMAGE, 0)?;
                FILE.take();
                assert!(
                    CLICKED.get() && !FAILED.get(),
                    "mode {mode} button {} ticks={} posted={} file_ok={}",
                    button.0,
                    TICKS.get(),
                    CLICKED.get(),
                    ACCEPTED.get()
                );
                assert_eq!(ACCEPTED.get(), button == IDOK);
                let view = host.view.as_ref().unwrap();
                if button == IDCANCEL {
                    assert_eq!(view.content()?, SAMPLE);
                    assert_eq!(view.selection(), 0..2);
                    continue;
                }
                assert_eq!(view.content()?, format!("![海岸]({href})🧭"));
                host.edited(None)?;
                host.sync()?;
                let doc = host.reader.current().unwrap();
                assert_eq!(doc.elements.images.len(), 1);
                assert_eq!(doc.elements.images[0].alt, "海岸");
                assert_eq!(doc.elements.images[0].target, href);
                assert_eq!(doc.image_path(href).unwrap(), image.canonicalize().unwrap());
                host.command(UNDO, 0)?;
                host.sync()?;
                assert_eq!(host.view.as_ref().unwrap().content()?, SAMPLE);
                assert!(!host.tabs[0].draft.dirty());
            }
            eprintln!(
                "Native picker mode {mode}: cancel preserved selection; accepted relative PNG and undid once."
            );
        }
        Ok(())
    })
}
