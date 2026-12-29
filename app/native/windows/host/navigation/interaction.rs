//! Screen coordinates come from verify_secondary.py. The integration cases
//! deliver messages to owned controls only and never inject system input.
use super::*;
use justmd_native::table_edit;
use windows::Win32::UI::Controls::EM_GETRECT;

fn resize(window: HWND, area: RECT, width: i32, height: i32) -> Result<()> {
    unsafe {
        let dpi = GetDpiForWindow(window).max(96) as i32;
        SetWindowPos(
            window,
            None,
            area.left + 8,
            area.top + 8,
            (width * dpi / 96).min(area.right - area.left - 16),
            (height * dpi / 96).min(area.bottom - area.top - 16),
            SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW,
        )?;
        let mut r = RECT::default();
        GetWindowRect(window, &mut r)?;
        assert!(
            r.left >= area.left
                && r.top >= area.top
                && r.right <= area.right
                && r.bottom <= area.bottom
        );
        println!(
            "secondary {} {} {} {} dpi {dpi}",
            r.left, r.top, r.right, r.bottom
        );
    }
    Ok(())
}

fn secondary(check: impl FnOnce(&mut Host, HACCEL, RECT) -> Result<()>) -> Result<()> {
    let Some(area) = test_area() else {
        eprintln!("No secondary work area supplied by verify_secondary.py. No window created.");
        return Ok(());
    };
    assert!(area.right <= 0 || area.bottom <= 0 || area.left > 0 || area.top > 0);
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("移动.md");
    let source = "# 操作验证\r\n\r\n正文\r\n\r\n| 列一 | 列二 |\r\n| --- | --- |\r\n| 一 | 二 |\r\n| 三 | 四 |\r\n";
    std::fs::write(&path, source).unwrap();
    with_window(|window, keys| {
        let mut host = Host::new(window)?;
        host.automatic = Mode::Off;
        host.multiple = false;
        host.prefs = Preferences {
            theme: Theme::Light,
            width: 600,
            ..Default::default()
        };
        unsafe {
            SetWindowLongPtrW(window, GWLP_USERDATA, 600);
        }
        resize(window, area, 1260, 720)?;
        let doc = ReadingDocument::open(&path).unwrap();
        let ticket = host.reader.begin_open();
        host.tabs.push(Tab {
            path: path.clone(),
            editor: None,
            parked: None,
            draft: Draft::default(),
            notice: Notice::default(),
            protection: Protection::default(),
        });
        let view = text::View::prepare(window, &doc, false, host.prefs)?;
        view.show(window, &doc);
        host.reader.accept(ticket, doc);
        host.view = Some(view);
        host.menus();
        host.layout()?;
        check(&mut host, keys, area)?;
        assert_eq!(std::fs::read_to_string(&path).unwrap(), source);
        Ok(())
    })
}

fn key(hwnd: HWND, vk: VIRTUAL_KEY) -> MSG {
    MSG {
        hwnd,
        message: WM_KEYDOWN,
        wParam: WPARAM(usize::from(vk.0)),
        ..Default::default()
    }
}

#[test]
fn secondary_keyboard_scopes_and_editor_accelerator() -> Result<()> {
    secondary(|host, keys, _| {
        // Inspect the actual Win32 accelerator table. Deliver its command
        // directly so Ctrl never needs to be set on any keyboard.
        let n = unsafe { CopyAcceleratorTableW(keys, None) };
        assert!(n > 0);
        let mut entries = vec![ACCEL::default(); n as usize];
        assert_eq!(
            unsafe { CopyAcceleratorTableW(keys, Some(&mut entries)) },
            n
        );
        let control = |vk: VIRTUAL_KEY| {
            entries
                .iter()
                .find(|a| a.key == vk.0 && a.fVirt == (FVIRTKEY | FCONTROL))
                .unwrap()
                .cmd
        };
        assert_eq!(control(VK_E), TOGGLE);
        assert_eq!(control(VK_TAB), TAB_NEXT);
        assert!(
            !entries
                .iter()
                .any(|a| a.key == VK_TAB.0 && a.fVirt == FVIRTKEY)
        );
        let preview = host.view.as_ref().unwrap().handle();
        unsafe {
            let _ = SetFocus(Some(host.window));
        }
        assert!(host.dock.keyboard(&key(host.window, VK_TAB)));
        assert_eq!(unsafe { GetFocus() }, host.window);
        unsafe {
            let _ = SetFocus(Some(preview));
        }
        let tab = key(preview, VK_TAB);
        assert!(!host.editor_message(&tab)?);
        assert!(host.dock.keyboard(&tab));
        assert_eq!(unsafe { GetFocus() }, preview);
        assert!(!host.view.as_ref().unwrap().source());

        host.command(FIND, 0)?;
        let input = unsafe { GetDlgItem(Some(host.window), dock::INPUT.into())? };
        assert_eq!(unsafe { GetFocus() }, input);
        let mut next = input;
        for i in 0..4 {
            assert!(host.dock.keyboard(&key(next, VK_TAB)));
            next = unsafe { GetFocus() };
            assert!(unsafe { IsChild(host.window, next) }.as_bool());
            assert_ne!(next, preview);
            if next == input {
                assert!(i > 0);
                break;
            }
        }
        assert_eq!(next, input);
        host.command(INSTANT, 0)?;
        let view = host.view.as_ref().unwrap();
        let edit = view.handle();
        let first = table_edit::cell(&view.content()?, 0, 1, 0).unwrap().range;
        view.set_selection(first.clone());
        host.check_title_tab(edit)?;
        assert_eq!(host.view.as_ref().unwrap().selection(), first);
        host.navigate(PAINT)?;
        // The panel starts without a focused item. Tab focuses its close
        // control even when RichEdit is the previous keyboard target.
        assert!(host.editor_message(&key(edit, VK_TAB))?);
        let panel = visible(host.window, STYLE).unwrap();
        assert!(host.editor_message(&key(panel, VK_RETURN))?);
        assert!(visible(host.window, STYLE).is_none());
        assert_eq!(host.view.as_ref().unwrap().selection(), first);
        host.about_card(settings::ABOUT)?;
        let about = visible(host.window, INFO_CARD).unwrap();
        assert!(host.editor_message(&key(about, VK_TAB))?);
        assert!(host.editor_message(&key(about, VK_ESCAPE))?);
        assert!(visible(host.window, INFO_CARD).is_none());
        assert_eq!(host.view.as_ref().unwrap().selection(), first);
        host.check_table_tab()?;
        for instant in [true, false] {
            if !instant {
                host.command(RAW, 0)?;
            }
            host.command(control(VK_E), 0)?;
            assert!(!host.view.as_ref().unwrap().source());
            host.command(control(VK_E), 0)?;
            let view = host.view.as_ref().unwrap();
            assert!(view.source());
            assert_eq!(view.instant(), instant);
            assert!(view.content()?.contains("确认🌊"));
        }
        Ok(())
    })
}

#[test]
fn secondary_home_tab_stays_in_the_open_disclosure() -> Result<()> {
    let Some(area) = test_area() else {
        return Ok(());
    };
    with_window(|window, _| {
        resize(window, area, 880, 660)?;
        let recent = Recent {
            paths: vec!["甲.md".into(), "乙.md".into()],
            hidden: false,
        };
        home::show(window, Preferences::default(), &recent)?;
        let button = |id: u16| unsafe { GetDlgItem(Some(window), id.into()).unwrap() };
        let open = button(OPEN);
        unsafe {
            let _ = SetFocus(Some(open));
        }
        assert!(home::keyboard(&key(open, VK_TAB)));
        assert_eq!(unsafe { GetFocus() }, open);
        let toggle = button(home::FIRST_RECENT - 1);
        unsafe {
            let _ = SetFocus(Some(toggle));
        }
        assert!(home::keyboard(&key(toggle, VK_DOWN)));
        let a = button(home::FIRST_RECENT);
        let b = button(home::FIRST_RECENT + 1);
        for (start, end) in [(a, b), (b, toggle), (toggle, a)] {
            assert_eq!(unsafe { GetFocus() }, start);
            assert!(home::keyboard(&key(start, VK_TAB)));
            assert_eq!(unsafe { GetFocus() }, end);
        }
        assert!(home::keyboard(&key(a, VK_ESCAPE)));
        assert!(!unsafe { IsWindowVisible(a) }.as_bool());
        home::hide();
        Ok(())
    })
}

fn paper(edit: HWND) -> RECT {
    let mut rect = RECT::default();
    unsafe {
        SendMessageW(
            edit,
            EM_GETRECT,
            None,
            Some(LPARAM((&raw mut rect) as isize)),
        );
    }
    rect
}

// Only the application's own drawing is inspected. Never sample the screen.
fn pixels(
    hwnd: HWND,
    paint: impl FnOnce(HDC, RECT),
    points: &[(i32, i32)],
) -> Result<Vec<COLORREF>> {
    unsafe {
        let mut r = RECT::default();
        GetClientRect(hwnd, &mut r)?;
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: r.right,
                biHeight: r.bottom,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let bitmap = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0)?;
        let dc = CreateCompatibleDC(None);
        let prior = SelectObject(dc, bitmap.into());
        paint(dc, r);
        let colors = points.iter().map(|&(x, y)| GetPixel(dc, x, y)).collect();
        SelectObject(dc, prior);
        let _ = DeleteDC(dc);
        let _ = DeleteObject(bitmap.into());
        Ok(colors)
    }
}

#[test]
fn secondary_tree_drag_keeps_body_stationary_and_fades_both_ends() -> Result<()> {
    secondary(|host, _, area| {
        let window = host.window;
        let edit = host.view.as_ref().unwrap().handle();
        let before = paper(edit);
        host.navigation.tree.width = 204;
        host.navigate(TREE)?;
        let grip = visible(window, GRIP).unwrap();
        let dpi = host.navigation.children.dpi;
        let px = |n: i32| (n * dpi + 48) / 96;
        let mut bounds = RECT::default();
        unsafe {
            GetWindowRect(grip, &mut bounds)?;
        }
        let x = bounds.left + 1;
        let y = (bounds.top + bounds.bottom) / 2;
        let pointer = |host: &mut Host, message: u32, x: i32| -> Result<()> {
            assert!(host.navigation_message(&MSG {
                hwnd: grip,
                message,
                pt: POINT { x, y },
                ..Default::default()
            })?);
            Ok(())
        };
        let p = host.prefs.theme.palette(false);
        let verify = |alpha| -> Result<()> {
            let mut rc = RECT::default();
            unsafe {
                GetClientRect(grip, &mut rc)?;
            }
            let x = rc.right - 1;
            let middle = rc.bottom / 2;
            let colors = pixels(
                grip,
                |dc, r| {
                    render::paint(
                        &DRAWITEMSTRUCT {
                            hwndItem: grip,
                            CtlID: GRIP.into(),
                            hDC: dc,
                            rcItem: r,
                            ..Default::default()
                        },
                        p,
                    );
                },
                &[
                    (x, 0),
                    (x, rc.bottom - 1),
                    (x - 1, middle),
                    (x, middle),
                    (x, px(12)),
                    (x, rc.bottom - 1 - px(12)),
                ],
            )?;
            let bg = text::bgr(p.chrome);
            assert_eq!(&colors[..3], &[bg; 3]);
            assert_eq!(
                colors[3],
                text::bgr(crate::toolbar::icons::mix(p.chrome, p.accent, alpha))
            );
            assert_eq!(colors[4], colors[5]);
            assert_ne!(colors[4], bg);
            assert_ne!(colors[4], colors[3]);
            Ok(())
        };
        pointer(host, WM_MOUSEMOVE, x)?;
        verify(77)?;
        pointer(host, WM_LBUTTONDOWN, x)?;
        assert_eq!(unsafe { GetCapture() }, grip);
        pointer(host, WM_MOUSEMOVE, x)?;
        assert_eq!(host.navigation.tree.width, 204);
        verify(117)?;
        for delta in [32, -32, 64, 24] {
            let pos = x + delta * dpi / 96;
            pointer(host, WM_MOUSEMOVE, pos)?;
            assert_eq!(
                host.navigation.tree.width,
                (204 + delta).clamp(180, host.navigation.max_width)
            );
            assert_eq!(paper(edit), before);
            let mut moved = RECT::default();
            unsafe {
                GetWindowRect(grip, &mut moved)?;
            }
            assert_eq!(
                moved.right - bounds.right,
                host.navigation.tree.width * dpi / 96 - 204 * dpi / 96
            );
        }
        pointer(host, WM_LBUTTONUP, x + px(24))?;
        assert!(host.navigation.drag.is_none());
        assert_ne!(unsafe { GetCapture() }, grip);
        pointer(host, WM_LBUTTONDOWN, x + px(24))?;
        resize(window, area, 390, 700)?;
        host.layout()?;
        assert!(host.navigation.drawer && host.navigation.drag.is_none());
        assert_ne!(unsafe { GetCapture() }, grip);
        assert!(visible(window, GRIP).is_none());
        resize(window, area, 1260, 720)?;
        host.layout()?;
        assert!(visible(window, GRIP).is_some());
        assert_eq!(paper(edit), before);
        Ok(())
    })
}

#[test]
fn secondary_width_handles_resize_symmetrically_and_reset() -> Result<()> {
    secondary(|host, _, _| {
        let edit = host.view.as_ref().unwrap().handle();
        let dpi = host.navigation.children.dpi;
        let px = |n: i32| (n * dpi + 48) / 96;
        let p = host.prefs.theme.palette(false);
        let initial = paper(edit);
        let y = (initial.top + initial.bottom) / 2;
        let event = |message: u32, x: i32| unsafe {
            SendMessageW(
                edit,
                message,
                None,
                Some(LPARAM(((y << 16) | (x & 65535)) as isize)),
            );
        };
        let resize_command = |host: &mut Host, expected: isize| -> Result<()> {
            let mut msg = MSG::default();
            while unsafe { PeekMessageW(&mut msg, Some(host.window), COMMAND, COMMAND, PM_REMOVE) }
                .as_bool()
            {
                if msg.hwnd == host.window && msg.lParam.0 == expected {
                    host.command(msg.wParam.0 as u16, expected)?;
                    return Ok(());
                }
            }
            panic!("no width notification for {expected}");
        };
        let paint = |dc: HDC, _: RECT| unsafe {
            SendMessageW(
                edit,
                WM_PRINTCLIENT,
                Some(WPARAM(dc.0 as usize)),
                Some(LPARAM(PRF_CLIENT as isize)),
            );
        };
        for side in [-1, 1] {
            let r = paper(edit);
            let left = r.left - px(48);
            let right = r.right + px(48) - 1;
            let (x, other) = if side < 0 {
                (left, right)
            } else {
                (right, left)
            };
            event(WM_MOUSEMOVE, x);
            let colors = pixels(edit, paint, &[(x, y), (other, y)])?;
            let line = |alpha| text::bgr(crate::toolbar::icons::mix(p.background, p.accent, alpha));
            assert_eq!(colors[0], line(77));
            assert_ne!(colors[1], line(77));
            event(WM_LBUTTONDOWN, x);
            assert_eq!(unsafe { GetCapture() }, edit);
            let colors = pixels(
                edit,
                paint,
                &[
                    (left, y),
                    (right, y),
                    (x - 1, y),
                    (x + 1, y),
                    (x, r.top - px(16)),
                    (x, r.bottom - 1),
                ],
            )?;
            assert_eq!(&colors[..2], &[line(117); 2]);
            assert!(!colors[2..].contains(&line(117)));
            assert_eq!(colors[4], colors[5]);
            // First expand from the left, then contract from the right.
            let moved = x - px(24);
            event(WM_MOUSEMOVE, moved);
            let expected = if side < 0 { 648 } else { 600 };
            resize_command(host, expected)?;
            assert_eq!(host.prefs.width, expected as u32);
            let after = paper(edit);
            assert!((after.left + after.right - initial.left - initial.right).abs() <= 1);
            assert!((after.right - after.left - px(expected as i32 - 96)).abs() <= 2);
            event(WM_LBUTTONUP, moved);
            assert_ne!(unsafe { GetCapture() }, edit);
        }
        assert_eq!(paper(edit), initial);
        event(WM_LBUTTONDBLCLK, initial.left - px(48));
        resize_command(host, -1)?;
        assert!(WIDTHS.contains(&host.prefs.width));
        Ok(())
    })
}

#[test]
fn grip_dpi_and_resolution_keep_the_original_grab_point() {
    for dpi in [96, 120, 144, 168, 192, 240] {
        let px = |n: i32| (n * dpi + 48) / 96;
        for origin in [-3840, 1920] {
            for offset in 0..px(6) {
                let x = origin + px(234) + offset;
                let grip = TreeDrag { x, width: 240, dpi };
                assert_eq!(grip.width_at(x, 460), 240);
                for delta in [-100_i32, -21, -1, 1, 21, 140, 500] {
                    let moved = x + delta.signum() * px(delta.abs());
                    assert_eq!(grip.width_at(moved, 460), (240 + delta).clamp(180, 460));
                }
            }
        }
        for client in [768, 1024, 1440, 1920, 2560] {
            let (left, right) = text::bounds(px(client), 600, dpi);
            assert!(left > 0 && right < px(client));
            assert!((right - left - px(504)).abs() <= 2);
        }
    }
}
