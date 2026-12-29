use super::*;
use windows::Win32::UI::Controls::RichEdit::{EM_GETSCROLLPOS, EM_SETSCROLLPOS};

fn popup() -> Rc<Popup> {
    ACTIVE
        .with_borrow(Clone::clone)
        .expect("the line must open the insertion menu")
}

// Use a real temporary editor. No posted input, system clipboard or global
// accelerators. Restore the original text, selection and viewport afterwards.
pub(in crate::host) fn sample(
    host: &mut Host,
    input: &str,
    capture: impl FnOnce(&mut Host) -> Result<()>,
) -> Result<()> {
    let view = host.view.as_ref().unwrap();
    let control = view.handle();
    let original = view.content()?;
    let selected = view.selection();
    let mut scroll = POINT::default();
    unsafe {
        SendMessageW(
            control,
            EM_GETSCROLLPOS,
            None,
            Some(LPARAM((&raw mut scroll) as isize)),
        );
    }
    let start = view.len().unwrap();
    let text = format!("\r\r{input}");
    let end = start + text.encode_utf16().count();
    view.apply_edit(Edit {
        range: start..start,
        text,
        selection: end..end,
    })?;
    host.edited(None)?;
    let view = host.view.as_ref().unwrap();
    view.select_match(end..end);
    refresh(host, view, None)?;
    let menu = popup();
    let result = capture(host);
    let view = host.view.as_ref().unwrap();
    assert!(key(view, &menu, VK_ESCAPE)?);
    assert!(ACTIVE.with_borrow(Option::is_none));
    assert_eq!(view.content()?, format!("{original}\r\r{input}"));
    view.undo(false);
    view.set_selection(selected.clone());
    host.edited(None)?;
    let view = host.view.as_ref().unwrap();
    view.set_selection(selected.clone());
    unsafe {
        SendMessageW(
            control,
            EM_SETSCROLLPOS,
            None,
            Some(LPARAM((&raw mut scroll) as isize)),
        );
    }
    assert_eq!(view.content()?, original);
    assert_eq!(view.selection(), selected);
    result
}

pub(in crate::host::format) fn check(host: &mut Host) -> Result<()> {
    for mode in [RAW, INSTANT] {
        host.command(mode, 0)?;
        super::sample(host, "/", |host| {
            let menu = popup();
            assert_eq!(menu.items.len(), 11);
            let view = host.view.as_ref().unwrap();
            assert!(key(view, &menu, VK_UP)?);
            assert_eq!(menu.selected.get(), 10);
            assert!(key(view, &menu, VK_DOWN)?);
            assert_eq!(menu.selected.get(), 0);
            Ok(())
        })?;
        let view = host.view.as_ref().unwrap();
        let original = view.content()?;
        let start = view.len().unwrap();
        let at = start + 3;
        let editor = view.handle();
        let notification = |id: u16| {
            dispatch(
                host,
                &MSG {
                    hwnd: host.window,
                    message: COMMAND,
                    wParam: WPARAM(id as usize),
                    lParam: LPARAM(editor.0 as isize),
                    ..Default::default()
                },
                || editor,
            )
        };
        view.apply_edit(Edit {
            range: start..start,
            text: "\r\r／".into(),
            selection: at..at,
        })?;
        assert!(!notification(MODIFIED)?);
        let initial = popup();
        let end = at + 2;
        view.apply_edit(Edit {
            range: at..at,
            text: "H2".into(),
            selection: end..end,
        })?;
        assert!(!notification(MODIFIED)?);
        let menu = popup();
        assert_eq!(initial.window, menu.window);
        assert_eq!(menu.items.len(), 1);
        assert_eq!(menu.items[0].0, "二级标题");
        assert!(key(view, &menu, VK_RETURN)?);
        assert_eq!(view.content()?, format!("{original}\r\r## 标题"));
        assert_eq!(view.selection(), start + 5..start + 7);
        view.undo(false);
        assert_eq!(view.content()?, format!("{original}\r\r／H2"));
        view.undo(false);
        view.undo(false);
        assert_eq!(view.content()?, original);
        let end = start + 5;
        view.apply_edit(Edit {
            range: start..start,
            text: "\r\r、表格".into(),
            selection: end..end,
        })?;
        unsafe {
            SendMessageW(editor, WM_IME_STARTCOMPOSITION, None, None);
        }
        assert!(!notification(MODIFIED)?);
        assert!(ACTIVE.with_borrow(Option::is_none));
        unsafe {
            SendMessageW(editor, WM_IME_ENDCOMPOSITION, None, None);
        }
        assert!(!notification(STATS)?);
        let menu = popup();
        assert_eq!(menu.items[0].0, "表格");
        view.set_selection(0..0);
        assert!(key(view, &menu, VK_RETURN)?);
        assert_eq!(view.content()?, format!("{original}\r\r、表格"));
        view.undo(false);
        assert_eq!(view.content()?, original);
        view.apply_edit(Edit {
            range: start..start,
            text: "\r\r/zz".into(),
            selection: end..end,
        })?;
        assert!(!notification(MODIFIED)?);
        let menu = popup();
        assert!(menu.items.is_empty());
        assert!(!key(view, &menu, VK_RETURN)?);
        assert!(ACTIVE.with_borrow(Option::is_none));
        view.undo(false);
        assert_eq!(view.content()?, original);
    }
    Ok(())
}
