//! Edit one existing metadata field at a time. A modal system dialog keeps
//! the owner disabled until the original selection can safely be restored.
use super::*;
use justmd_native::{Property, commands::property};

mod source;
#[cfg(test)]
mod tests;

const INPUT: i32 = 10;
const SOURCE: usize = 1000;

fn source_only(field: &Property) -> bool {
    field.kind >= 2
        || field.key.contains('\0')
        || field.value.contains('\0')
        || field.value.encode_utf16().count() > 30000
}

struct Dialog {
    initial: HSTRING,
    result: Option<String>,
}

unsafe extern "system" fn prompt(window: HWND, msg: u32, w: WPARAM, l: LPARAM) -> isize {
    unsafe {
        match msg {
            WM_INITDIALOG => {
                SetWindowLongPtrW(window, GWLP_USERDATA, l.0);
                let dialog = &*(l.0 as *const Dialog);
                if SetDlgItemTextW(window, INPUT, &dialog.initial).is_err() {
                    let _ = EndDialog(window, -1);
                }
                1
            }
            WM_COMMAND if w.0 == IDOK.0 as usize => {
                let ptr = GetWindowLongPtrW(window, GWLP_USERDATA) as *mut Dialog;
                if ptr.is_null() {
                    return 0;
                }
                let mut text = vec![0u16; 32769];
                let n = GetDlgItemTextW(window, INPUT, &mut text) as usize;
                if n >= 32768 {
                    return 1;
                }
                (*ptr).result = String::from_utf16(&text[..n])
                    .ok()
                    .map(|s| s.replace("\r\n", "\n"));
                let _ = EndDialog(window, 1);
                1
            }
            WM_COMMAND if w.0 == IDCANCEL.0 as usize => {
                let _ = EndDialog(window, 0);
                1
            }
            _ => 0,
        }
    }
}

fn template(field: &Property) -> Vec<u32> {
    let multiline = field.kind == 1;
    let height = if multiline { 114 } else { 62 };
    let style =
        (WS_POPUP | WS_CAPTION | WS_SYSMENU).0 | (DS_MODALFRAME | DS_CENTER | DS_SETFONT) as u32;
    let mut words = vec![
        style as u16,
        (style >> 16) as u16,
        0,
        0,
        3,
        0,
        0,
        212,
        height,
        0,
        0,
    ];
    let suffix = if multiline {
        "（每行一个标签）"
    } else {
        ""
    };
    let title = format!("编辑属性 · {}{suffix}", field.key);
    words.extend(title.encode_utf16().chain([0, 9]));
    words.extend("Microsoft YaHei UI".encode_utf16().chain([0]));
    // Standard DLGTEMPLATE: each item starts on a DWORD boundary.
    let mut control = |class: u16, id: u16, rect: [u16; 4], extra: u32, label: &str| {
        if words.len() % 2 != 0 {
            words.push(0);
        }
        let style = (WS_CHILD | WS_VISIBLE | WS_TABSTOP).0 | extra;
        words.extend([style as u16, (style >> 16) as u16, 0, 0]);
        words.extend(rect);
        words.extend([id, 0xffff, class]);
        words.extend(label.encode_utf16().chain([0, 0]));
    };
    let flags = if multiline {
        WS_VSCROLL.0 | (ES_MULTILINE | ES_WANTRETURN | ES_AUTOVSCROLL) as u32
    } else {
        ES_AUTOHSCROLL as u32
    };
    control(
        0x81,
        INPUT as u16,
        [10, 10, 192, height - 44],
        WS_BORDER.0 | flags,
        "",
    );
    control(
        0x80,
        1,
        [98, height - 24, 48, 15],
        BS_DEFPUSHBUTTON as u32,
        "应用",
    );
    control(0x80, 2, [154, height - 24, 48, 15], 0, "取消");
    words
        .chunks(2)
        .map(|pair| pair[0] as u32 | ((pair.get(1).copied().unwrap_or_default() as u32) << 16))
        .collect()
}

fn ask(window: HWND, field: &Property) -> Result<Option<String>> {
    modal(window, field, Some(prompt))
}

fn modal(window: HWND, field: &Property, handler: DLGPROC) -> Result<Option<String>> {
    if source_only(field) {
        return Err(Error::new(E_FAIL, "请在源码模式中修改这个属性。"));
    }
    let mut dialog = Dialog {
        initial: HSTRING::from(field.value.replace('\n', "\r\n")),
        result: None,
    };
    let template = template(field);
    let status = unsafe {
        DialogBoxIndirectParamW(
            None,
            template.as_ptr().cast(),
            Some(window),
            handler,
            LPARAM((&raw mut dialog) as isize),
        )
    };
    if status < 0 {
        return Err(Error::new(E_FAIL, "无法打开属性编辑器。"));
    }
    Ok(dialog.result)
}

#[cfg(test)]
#[test]
fn native_property_dialog_preserves_unicode_and_cancel() -> Result<()> {
    // Complete synchronously during initialization, before the dialog shows.
    unsafe extern "system" fn check(window: HWND, msg: u32, w: WPARAM, l: LPARAM) -> isize {
        unsafe {
            let result = prompt(window, msg, w, l);
            if msg == WM_INITDIALOG {
                let mut buf = [0u16; 128];
                let n = GetDlgItemTextW(window, INPUT, &mut buf);
                let initial = String::from_utf16_lossy(&buf[..n as usize]);
                let action = match initial.as_str() {
                    "海岸 🌊" => IDCANCEL,
                    "航线\r\n观测" => IDOK,
                    _ => {
                        let _ = EndDialog(window, -1);
                        return 0;
                    }
                };
                if SetDlgItemTextW(window, INPUT, w!("日出\r\n中文 🏝")).is_err() {
                    let _ = EndDialog(window, -1);
                    return 0;
                }
                SendMessageW(window, WM_COMMAND, Some(WPARAM(action.0 as usize)), None);
            }
            result
        }
    }
    with_window(|window, _| {
        for (kind, value, expected) in [
            (0, "海岸 🌊", None),
            (1, "航线\n观测", Some("日出\n中文 🏝")),
        ] {
            let field = Property {
                key: "测试".to_owned(),
                value: value.to_owned(),
                kind,
            };
            assert_eq!(modal(window, &field, Some(check))?.as_deref(), expected);
        }
        Ok(())
    })
}

impl Host {
    pub(super) fn edit_property(&mut self) -> Result<()> {
        if !self
            .view
            .as_ref()
            .is_some_and(|v| v.editable && !v.composing())
            || self.dock.comparing
        {
            return Ok(());
        }
        self.sync()?;
        let Some(doc) = self.reader.current() else {
            return Ok(());
        };
        let mut pos = POINT::default();
        let selected = unsafe {
            let menu = CreatePopupMenu()?;
            let choice = (|| -> Result<usize> {
                GetCursorPos(&mut pos)?;
                for (i, field) in doc.properties.iter().enumerate() {
                    let mut name = field.key.replace(char::is_control, " ").replace('&', "&&");
                    if source_only(field) {
                        name.push_str("\t在源码中查看");
                    }
                    AppendMenuW(menu, MF_STRING, i + 1, &HSTRING::from(name))?;
                }
                if !doc.properties.is_empty() {
                    AppendMenuW(menu, MF_SEPARATOR, 0, None)?;
                }
                AppendMenuW(menu, MF_STRING, SOURCE, w!("编辑 YAML 源码"))?;
                Ok(TrackPopupMenu(
                    menu,
                    TPM_RETURNCMD | TPM_NONOTIFY,
                    pos.x,
                    pos.y,
                    None,
                    self.window,
                    None,
                )
                .0 as usize)
            })();
            let _ = DestroyMenu(menu);
            choice?
        };
        self.property_choice(selected, ask)
    }

    // Resolve choices against the synchronized document. Complex values never
    // enter a text field or the scalar serializer, even when opened by keyboard.
    fn property_choice(
        &mut self,
        selected: usize,
        input: impl FnOnce(HWND, &Property) -> Result<Option<String>>,
    ) -> Result<()> {
        let Some(view) = self.view.as_ref().filter(|v| v.editable && !v.composing()) else {
            return Ok(());
        };
        if self.dock.comparing || selected == 0 {
            return Ok(());
        }
        let field = self
            .reader
            .current()
            .and_then(|doc| doc.properties.get(selected - 1));
        if selected == SOURCE || field.is_some_and(source_only) {
            let range = source::selection(&view.content()?, field.map(|p| p.key.as_str()));
            self.select_mode(RAW)?;
            // A pinned property card would obscure the selected key. Preserve
            // any in-flight source comparison when switching editor modes.
            if !self.dock.busy && !self.dock.conflict {
                self.dock.reset();
                self.layout()?;
            }
            if let Some(view) = &self.view {
                view.select_match(range);
                unsafe {
                    let _ = SetFocus(Some(view.handle()));
                }
            }
            return Ok(());
        }
        let Some(field) = field else {
            return Ok(());
        };
        if let Some(value) = input(self.window, field)?
            && value != field.value
        {
            let text = view.content()?;
            let edit = property(&text, &field.key, &value).ok_or_else(|| {
                Error::new(E_FAIL, "此值无法保留原有结构或注释，请改用源码编辑。")
            })?;
            view.apply_edit(edit)?;
            self.sync()?;
            self.layout()?;
        }
        Ok(())
    }
}
