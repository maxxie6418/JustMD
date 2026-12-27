//! The modeless system Find dialog holds the struct and UTF-16 buffer until
//! FR_DIALOGTERM. Only the UI thread reads them, outside the window procedure.
use crate::text::View;
use std::sync::OnceLock;
use windows::{
    Win32::{
        Foundation::*,
        UI::{Controls::Dialogs::*, WindowsAndMessaging::*},
    },
    core::{Error, PWSTR, Result, w},
};

pub fn notification() -> u32 {
    static MESSAGE: OnceLock<u32> = OnceLock::new();
    *MESSAGE.get_or_init(|| unsafe { RegisterWindowMessageW(FINDMSGSTRINGW) })
}

pub struct Find {
    hwnd: Option<HWND>,
    params: Box<FINDREPLACEW>,
    buffer: Box<[u16; 1024]>,
}

impl Find {
    pub fn new(owner: HWND) -> Self {
        let mut buffer = Box::new([0; 1024]);
        let params = Box::new(FINDREPLACEW {
            lStructSize: size_of::<FINDREPLACEW>() as u32,
            hwndOwner: owner,
            lpstrFindWhat: PWSTR(buffer.as_mut_ptr()),
            wFindWhatLen: buffer.len() as u16,
            Flags: FR_DOWN,
            ..Default::default()
        });
        Self {
            hwnd: None,
            params,
            buffer,
        }
    }

    pub fn handle(&self) -> Option<HWND> {
        self.hwnd
    }

    pub fn open(&mut self) -> Result<()> {
        unsafe {
            if let Some(hwnd) = self.hwnd {
                let _ = SetForegroundWindow(hwnd);
                return Ok(());
            }
            self.params.Flags &= FR_DOWN | FR_MATCHCASE | FR_WHOLEWORD;
            let hwnd = FindTextW(&mut *self.params);
            if hwnd.is_invalid() {
                return Err(Error::new(E_FAIL, "无法打开系统查找窗口。"));
            }
            self.hwnd = Some(hwnd);
        }
        Ok(())
    }

    pub fn notified(&mut self, view: &View) -> Result<()> {
        let flags = self.params.Flags;
        if flags.contains(FR_DIALOGTERM) {
            self.hwnd = None;
        } else if flags.contains(FR_FINDNEXT) {
            self.search(view, flags.contains(FR_DOWN))?;
        }
        Ok(())
    }

    pub fn search(&mut self, view: &View, down: bool) -> Result<()> {
        if self.buffer[0] == 0 {
            return self.open();
        }
        let mut flags = self.params.Flags & (FR_MATCHCASE | FR_WHOLEWORD);
        if down {
            flags |= FR_DOWN;
        }
        if !view.find(&self.buffer[..], flags) {
            unsafe {
                MessageBoxW(
                    Some(self.hwnd.unwrap_or(self.params.hwndOwner)),
                    w!("没有找到匹配的内容。"),
                    w!("查找"),
                    MB_OK | MB_ICONINFORMATION,
                );
            }
        }
        Ok(())
    }
}

impl Drop for Find {
    fn drop(&mut self) {
        if let Some(hwnd) = self.hwnd.take() {
            unsafe {
                if IsWindow(Some(hwnd)).as_bool() {
                    let _ = DestroyWindow(hwnd);
                }
            }
        }
    }
}
