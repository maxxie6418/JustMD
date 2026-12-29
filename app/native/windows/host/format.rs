//! All editing entry points use the same Markdown operation. Keep the Win32
//! message stack free of Host borrows while a popup or file picker is active.
mod context;
pub(super) mod emoji;
pub(super) mod slash;
#[cfg(test)]
mod station;
use super::*;
use crate::toolbar::*;
use justmd_native::commands::{self, Command, Edit};
use windows::Win32::Graphics::Gdi::ClientToScreen;

fn choose_image(owner: HWND, doc: &std::path::Path) -> Result<Option<PathBuf>> {
    let mut path = vec![0u16; 32768];
    let folder = HSTRING::from(doc.parent().unwrap_or(doc).as_os_str());
    let mut dialog = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        lpstrTitle: w!("选择文档所在文件夹或子目录中的图片"),
        lpstrFilter: w!("图片\0*.png;*.jpg;*.jpeg;*.gif;*.bmp;*.webp;*.avif\0"),
        lpstrFile: PWSTR(path.as_mut_ptr()),
        lpstrInitialDir: windows::core::PCWSTR(folder.as_ptr()),
        nMaxFile: path.len() as u32,
        Flags: OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_HIDEREADONLY | OFN_NOCHANGEDIR,
        ..Default::default()
    };
    #[cfg(test)]
    station::image::prepare(&mut dialog, &mut path)?;
    unsafe {
        if !GetOpenFileNameW(&mut dialog).as_bool() {
            if CommDlgExtendedError().0 != 0 {
                return Err(Error::new(E_FAIL, "无法打开图片选择器。"));
            }
            return Ok(None);
        }
    }
    let n = path.iter().position(|&c| c == 0).unwrap_or(path.len());
    Ok(Some(PathBuf::from(OsString::from_wide(&path[..n]))))
}

fn caret(view: &text::View) -> Result<POINT> {
    let mut point = POINT::default();
    unsafe {
        GetCaretPos(&mut point)?;
        ClientToScreen(view.handle(), &mut point).ok()?;
        point.y += 20 * GetDpiForWindow(view.handle()) as i32 / 96;
    }
    Ok(point)
}

fn pick(window: HWND, menu: HMENU, point: POINT) -> u16 {
    unsafe {
        TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON,
            point.x,
            point.y,
            None,
            window,
            None,
        )
        .0 as u16
    }
}

fn command(view: &text::View, cmd: Command) -> Result<bool> {
    let Some(edit) = commands::edit(&view.content()?, view.selection(), cmd) else {
        return Ok(false);
    };
    view.apply_edit(edit)?;
    Ok(true)
}

impl Host {
    pub(super) fn format(&mut self, id: u16) -> Result<()> {
        if matches!(id, HIDDEN..=FLOATING) {
            self.dock.toolbar.position(id);
            self.dock
                .toolbar
                .checks(self.menu, self.view.as_ref().is_some_and(|v| v.editable));
            self.layout()?;
            if let Some(view) = &self.view {
                unsafe {
                    let _ = SetFocus(Some(view.handle()));
                }
            }
            return Ok(());
        }
        let Some(view) = &self.view else {
            return Ok(());
        };
        if !view.editable || view.composing() || self.dock.comparing {
            return Ok(());
        }
        unsafe {
            let _ = SetFocus(Some(view.handle()));
        }
        if (LANGUAGE..=LAST_LANGUAGE).contains(&id) {
            let name = text::syntax::LANGUAGES[(id - LANGUAGE) as usize];
            let edit = text::syntax::language(&view.content()?, view.selection(), name)
                .ok_or_else(|| Error::new(E_FAIL, "请先将光标放到围栏代码块中。"))?;
            view.apply_edit(edit)?;
        } else if let Some(cmd) = operation(id) {
            command(view, cmd)?;
        } else if id == IMAGE {
            self.insert_image(choose_image)?;
        } else {
            let point = self
                .dock
                .toolbar
                .anchor(id)
                .or_else(|| caret(view).ok())
                .unwrap_or_default();
            match id {
                MORE => {
                    let menu = unsafe { GetSubMenu(self.menu, FORMAT_INDEX) };
                    let choice = pick(self.window, menu, point);
                    if choice != 0 {
                        return self.format(choice);
                    }
                }
                SIZE => return self.show_typography(),
                PALETTE => {
                    return self.navigate(navigation::PAINT);
                }
                EMOJI => emoji::open(self, point)?,
                _ => {}
            }
        }
        Ok(())
    }

    fn insert_image(
        &self,
        picker: impl FnOnce(HWND, &std::path::Path) -> Result<Option<PathBuf>>,
    ) -> Result<()> {
        let Some(view) = &self.view else {
            return Ok(());
        };
        let tab = &self.tabs[self.current];
        if tab.protection.untitled {
            return Err(Error::new(E_FAIL, "请先保存文档，再选择相对路径图片。"));
        }
        if let Some(path) = picker(self.window, &tab.path)? {
            let edit = commands::image(&view.content()?, view.selection(), Some(&tab.path), &path)
                .ok_or_else(|| Error::new(E_FAIL, "请选择文档所在文件夹或子目录中的有效图片。"))?;
            view.apply_edit(edit)?;
        }
        Ok(())
    }

    pub(super) fn format_message(&mut self, msg: &MSG) -> Result<bool> {
        if !matches!(msg.message, WM_KEYDOWN | WM_RBUTTONUP) {
            return Ok(false);
        }
        let down = |key: VIRTUAL_KEY| unsafe { GetKeyState(key.0 as i32) < 0 };
        self.format_input(msg, down(VK_CONTROL), down(VK_SHIFT), down(VK_MENU))
    }

    fn format_input(&mut self, msg: &MSG, ctrl: bool, shift: bool, alt: bool) -> Result<bool> {
        let Some(view) = &self.view else {
            return Ok(false);
        };
        if msg.hwnd != view.handle() || view.composing() || self.dock.comparing {
            return Ok(false);
        }
        let key = VIRTUAL_KEY(msg.wParam.0 as u16);
        if alt {
            return Ok(false);
        } // AltGr is text input.
        if msg.message == WM_RBUTTONUP
            || (msg.message == WM_KEYDOWN && !ctrl && (key == VK_APPS || shift && key == VK_F10))
        {
            self.document_menu(msg)?;
            return Ok(true);
        }
        if !view.editable {
            return Ok(false);
        }
        if msg.message != WM_KEYDOWN {
            return Ok(false);
        }
        let id = match (ctrl, shift, key) {
            (true, false, VK_B) => BOLD,
            (true, false, VK_I) => ITALIC,
            (true, false, VK_K) => LINK,
            (true, true, VK_X) => STRIKE,
            (true, false, VK_OEM_3) => CODE,
            (true, true, VK_7) => ORDERED,
            (true, true, VK_8) => BULLET,
            (false, false, VK_RETURN) => return command(view, Command::Enter),
            (false, _, VK_TAB) => {
                if !command(
                    view,
                    if shift {
                        Command::Outdent
                    } else {
                        Command::Indent
                    },
                )? && !shift
                {
                    view.insert_tab();
                }
                return Ok(true);
            }
            _ => return Ok(false),
        };
        if id != 0 {
            self.format(id)?;
        }
        Ok(true)
    }
}

#[cfg(test)]
pub(crate) fn check_format(window: HWND, path: &std::path::Path) -> Result<()> {
    use std::fs;
    let path = path.with_file_name("北岛观测笔记.md");
    let sample = include_str!("../../examples/instant.md").replace("\r\n", "\n");
    let original = format!("\u{feff}{}", sample.replace('\n', "\r\n"));
    fs::write(&path, &original).unwrap();
    let at = sample[..sample.find("旧码头").unwrap()]
        .encode_utf16()
        .count();
    let doc = ReadingDocument::open(&path).unwrap();
    let mut host = Host::new(window)?;
    host.automatic = Mode::Off;
    super::settings::check_home(&mut host)?;
    let ticket = host.reader.begin_open();
    let view = text::View::prepare(window, &doc, true, host.prefs)?;
    view.show(window, &doc);
    let handle = view.handle();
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
    host.command(INSTANT, 0)?;
    host.view.as_ref().unwrap().set_selection(at..at + 3);
    for id in [HIDDEN, TOP, FLOATING] {
        host.command(id, 0)?;
        assert_eq!(host.dock.toolbar.anchor(BOLD).is_some(), id != HIDDEN);
        assert_eq!(host.view.as_ref().unwrap().selection(), at..at + 3);
    }
    host.check_navigation()?;
    let key = MSG {
        hwnd: handle,
        message: WM_KEYDOWN,
        wParam: WPARAM(VK_B.0 as usize),
        ..Default::default()
    };
    assert!(
        !host.format_input(&key, true, false, true)?,
        "AltGr must remain text input"
    );
    assert!(!host.format_input(
        &MSG {
            hwnd: window,
            ..key
        },
        true,
        false,
        false
    )?);
    // Exercise the native button's WM_COMMAND route, including document tag.
    unsafe {
        let button = GetDlgItem(Some(window), BOLD as i32)?;
        SendMessageW(button, BM_CLICK, None, None);
        let mut posted = MSG::default();
        loop {
            assert!(PeekMessageW(&mut posted, Some(window), COMMAND, COMMAND, PM_REMOVE).as_bool());
            if posted.wParam.0 == BOLD as usize {
                host.command(BOLD, posted.lParam.0)?;
                break;
            }
        }
    }
    let raw = sample.replace('\n', "\r");
    let bold = raw.replace("旧码头", "**旧码头**");
    assert_eq!(host.view.as_ref().unwrap().content()?, bold);
    assert_eq!(host.view.as_ref().unwrap().selection(), at + 2..at + 5);
    for (row, index) in [2, 6, 3, 5, 2].into_iter().enumerate() {
        host.command(super::settings::choice(row, index), 0)?;
        let editor = host.view.as_ref().unwrap();
        assert_eq!(editor.selection(), at + 2..at + 5);
        assert_eq!(editor.content()?, bold);
    }
    host.command(RAW, 0)?;
    host.command(UNDO, 0)?;
    assert_eq!(host.view.as_ref().unwrap().content()?, raw);
    host.command(super::settings::RESET, 0)?;
    host.command(INSTANT, 0)?;
    host.command(REDO, 0)?;
    assert_eq!(host.view.as_ref().unwrap().content()?, bold);
    assert!(host.save(SAVE)?);
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        original.replace("旧码头", "**旧码头**")
    );
    assert_eq!(
        ReadingDocument::open(&path).unwrap().source(),
        bold.replace('\r', "\r\n")
    );
    host.view.as_ref().unwrap().set_selection(at + 2..at + 2);
    unsafe {
        SendMessageW(handle, WM_IME_STARTCOMPOSITION, None, None);
    }
    assert!(!host.format_input(&key, true, false, false)?);
    host.command(BOLD, 0)?;
    assert_eq!(host.view.as_ref().unwrap().content()?, bold);
    unsafe {
        SendMessageW(handle, WM_IME_ENDCOMPOSITION, None, None);
    }
    host.view.as_ref().unwrap().set_selection(at + 2..at + 5);
    assert!(host.format_input(&key, true, false, false)?);
    assert_eq!(host.view.as_ref().unwrap().content()?, raw);
    let view = host.view.as_ref().unwrap();
    view.select_all();
    let list = "1. 🧭旧码头";
    let end = list.encode_utf16().count();
    view.apply_edit(Edit {
        range: view.selection(),
        text: list.into(),
        selection: end..end,
    })?;
    super::continuation::check(&mut host)?;
    let view = host.view.as_ref().unwrap();
    view.set_selection(end..end);
    for (cmd, expected) in [
        (Command::Enter, "1. 🧭旧码头\r2. "),
        (Command::Indent, "1. 🧭旧码头\r  2. "),
        (Command::Outdent, "1. 🧭旧码头\r2. "),
        (Command::Enter, "1. 🧭旧码头\r"),
    ] {
        assert!(command(view, cmd)?);
        assert_eq!(view.content()?, expected);
    }
    for _ in 0..5 {
        view.undo(false);
    }
    assert_eq!(view.content()?, raw);
    super::images::check(&host)?;
    let code = "~~~text keep\rlet name = \"旧码头\"; // 🧭\r~~~";
    view.select_all();
    view.apply_edit(Edit {
        range: view.selection(),
        text: code.to_owned(),
        selection: 13..16,
    })?;
    let rust = text::syntax::LANGUAGES
        .iter()
        .position(|s| *s == "rust")
        .unwrap();
    host.command(LANGUAGE + rust as u16, 0)?;
    host.edited(None)?;
    let view = host.view.as_ref().unwrap();
    assert_eq!(view.content()?, code.replace("~~~text", "~~~rust"));
    assert_eq!(view.selection(), 13..16);
    host.command(UNDO, 0)?;
    assert_eq!(host.view.as_ref().unwrap().content()?, code);
    host.command(UNDO, 0)?;
    assert_eq!(host.view.as_ref().unwrap().content()?, raw);
    emoji::check(&mut host)?;
    slash::check(&mut host)?;
    check_block_buttons(&mut host)?;
    context::check(&mut host, at)?;
    let file = path.with_file_name("海 面(1).png");
    fs::write(&file, include_bytes!("../../assets/icons.png")).unwrap();
    host.view.as_ref().unwrap().set_selection(at..at + 3);
    host.insert_image(|_, _| Ok(None))?;
    assert_eq!(host.view.as_ref().unwrap().content()?, raw);
    host.insert_image(|_, current| {
        assert_eq!(current, path);
        Ok(Some(file.clone()))
    })?;
    host.edited(None)?;
    assert_eq!(
        host.view.as_ref().unwrap().content()?,
        raw.replace("旧码头", "![旧码头](%E6%B5%B7%20%E9%9D%A2%281%29.png)")
    );
    let doc = host.reader.current().unwrap();
    assert_eq!(
        doc.image_path("%E6%B5%B7%20%E9%9D%A2%281%29.png").unwrap(),
        file.canonicalize().unwrap()
    );
    host.command(UNDO, 0)?;
    host.edited(None)?;
    assert_eq!(host.view.as_ref().unwrap().content()?, raw);
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        original.replace("旧码头", "**旧码头**")
    );
    drop(host);
    super::tables::check(window, &path)?;
    Ok(())
}

#[cfg(test)]
fn check_block_buttons(host: &mut Host) -> Result<()> {
    // Keep both toolbar placements on the same character and undo path.
    let source = host.view.as_ref().unwrap().content()?;
    let start = source[..source.find("旧码头").unwrap()]
        .encode_utf16()
        .count();
    for (mode, toolbar) in [(RAW, TOP), (INSTANT, FLOATING)] {
        host.command(mode, 0)?;
        host.command(toolbar, 0)?;
        for (cmd, selection) in [
            (119, start..start + 3),
            (119, start..start),
            (120, start..start + 3),
            (121, start..start + 3),
            (114, start..start),
            (BOLD, start..start),
        ] {
            let view = host.view.as_ref().unwrap();
            view.set_selection(selection.clone());
            let op = operation(cmd).unwrap();
            let edit = commands::edit(&source, selection, op).unwrap();
            let target = edit.selection.clone();
            host.command(cmd, 0)?;
            host.edited(None)?;
            let view = host.view.as_ref().unwrap();
            let text = view.content()?;
            assert_ne!(text, source, "{op:?}");
            assert!(text.contains("旧码头"));
            assert_eq!(view.selection(), target, "{op:?}");
            if cmd == 120 {
                assert!(text.contains("flowchart LR\r  A --> B"));
                if mode == INSTANT {
                    let code = view
                        .block_content(host.reader.current().unwrap(), target.start)
                        .unwrap();
                    assert_eq!(code, "flowchart LR\n  A --> B\n");
                }
            }
            host.command(UNDO, 0)?;
            host.edited(None)?;
            assert_eq!(host.view.as_ref().unwrap().content()?, source);
        }
    }
    Ok(())
}
