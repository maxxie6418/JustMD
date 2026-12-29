//! File-only OLE destination. Query formats on enter, copy just the selected
//! pathnames on drop, and defer all file work to the host's command loop.
use super::*;
use windows::Win32::System::{
    Com::{DVASPECT_CONTENT, FORMATETC, IDataObject, TYMED_HGLOBAL},
    Ole::{
        CF_HDROP, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_NONE, IDropTarget, IDropTarget_Impl,
        RegisterDragDrop, ReleaseStgMedium, RevokeDragDrop,
    },
    SystemServices::MODIFIERKEYS_FLAGS,
};
use windows_core::{Ref, implement};

pub(in crate::host) const DROPPED: u16 = 382;
thread_local! {
    static PENDING:RefCell<std::collections::VecDeque<Vec<PathBuf>>>=const {RefCell::new(std::collections::VecDeque::new())};
}

pub(in crate::host) fn install(window: HWND) {
    let target: IDropTarget = FileTarget {
        owner: window,
        overlay: Cell::new(None),
        accept: Cell::new(false),
    }
    .into();
    unsafe {
        if RegisterDragDrop(window, &target).is_err() {
            // Remote sessions can disable OLE. Retain shell drops there.
            DragAcceptFiles(window, true);
        }
    }
}

pub(super) fn revoke(window: HWND) {
    unsafe {
        let _ = RevokeDragDrop(window);
    }
    PENDING.with_borrow_mut(|queue| queue.clear());
}

fn format() -> FORMATETC {
    FORMATETC {
        cfFormat: CF_HDROP.0,
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
        ..Default::default()
    }
}
#[implement(IDropTarget)]
struct FileTarget {
    owner: HWND,
    overlay: Cell<Option<HWND>>,
    accept: Cell<bool>,
}

impl FileTarget {
    fn leave(&self) {
        self.accept.set(false);
        if let Some(h) = self.overlay.take() {
            unsafe {
                if IsWindow(Some(h)).as_bool() {
                    let _ = DestroyWindow(h);
                }
            }
        }
    }
    fn effect(&self, value: *mut DROPEFFECT) {
        if !value.is_null() {
            unsafe {
                *value = if self.accept.get() {
                    *value & DROPEFFECT_COPY
                } else {
                    DROPEFFECT_NONE
                };
            }
        }
    }
}
impl Drop for FileTarget {
    fn drop(&mut self) {
        self.leave();
    }
}

impl IDropTarget_Impl for FileTarget_Impl {
    fn DragEnter(
        &self,
        data: Ref<'_, IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        _: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        self.leave();
        if data
            .as_ref()
            .is_some_and(|obj| unsafe { obj.QueryGetData(&format()).is_ok() })
        {
            self.accept.set(true);
            self.overlay.set(overlay(self.owner).ok());
        }
        self.effect(effect);
        Ok(())
    }
    fn DragOver(&self, _: MODIFIERKEYS_FLAGS, _: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        self.effect(effect);
        Ok(())
    }
    fn DragLeave(&self) -> Result<()> {
        self.leave();
        Ok(())
    }
    fn Drop(
        &self,
        data: Ref<'_, IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        _: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        self.effect(effect);
        self.leave();
        if effect.is_null() || unsafe { *effect } == DROPEFFECT_NONE {
            return Ok(());
        }
        let paths = unsafe {
            let mut storage = data.ok()?.GetData(&format())?;
            let paths =
                if storage.tymed == TYMED_HGLOBAL.0 as u32 && !storage.u.hGlobal.is_invalid() {
                    paths(HDROP(storage.u.hGlobal.0))
                } else {
                    Vec::new()
                };
            ReleaseStgMedium(&raw mut storage);
            if paths.is_empty() {
                *effect = DROPEFFECT_NONE;
            }
            paths
        };
        // Posting to our own GUI thread cannot dispatch before this callback
        // returns. Never put a borrowed or raw file descriptor in a message.
        unsafe {
            PostMessageW(
                Some(self.owner),
                COMMAND,
                WPARAM(DROPPED as usize),
                LPARAM(0),
            )?;
        }
        PENDING.with_borrow_mut(|queue| queue.push_back(paths));
        Ok(())
    }
}

pub(in crate::host) fn paths(files: HDROP) -> Vec<PathBuf> {
    let mut buffer = vec![0u16; 32768];
    unsafe {
        (0..DragQueryFileW(files, u32::MAX, None))
            .filter_map(|i| {
                let n = DragQueryFileW(files, i, Some(&mut buffer)) as usize;
                if n == 0 || n >= buffer.len() - 1 {
                    return None;
                }
                let path = PathBuf::from(OsString::from_wide(&buffer[..n]));
                (path.is_absolute() && supports_markdown_path(&path)).then_some(path)
            })
            .collect()
    }
}

impl Host {
    pub(in crate::host) fn accept_drop(&mut self, paths: Vec<PathBuf>) -> Result<()> {
        if paths.is_empty() {
            dock::notice(
                self.window,
                dock::Level::Warning,
                "请拖入 Markdown 文件",
                "",
            );
        } else if !self.multiple && paths.len() > 1 {
            dock::notice(
                self.window,
                dock::Level::Warning,
                "单文档模式请一次拖入一个文件",
                "",
            );
        } else if self.view.is_some() || self.first_page.is_some() {
            // A drop never switches away from an existing source buffer.
            let executable =
                std::env::current_exe().map_err(|e| Error::new(E_FAIL, e.to_string()))?;
            std::process::Command::new(executable)
                .args(paths)
                .spawn()
                .map_err(|e| Error::new(E_FAIL, e.to_string()))?;
        } else {
            for path in paths {
                self.open(path)?;
            }
        }
        Ok(())
    }
    pub(in crate::host) fn take_drop(&mut self) -> Result<()> {
        if let Some(paths) = PENDING.with_borrow_mut(|queue| queue.pop_front()) {
            self.accept_drop(paths)?;
        }
        Ok(())
    }
}

fn stripe(x: i32, y: i32, w: i32, h: i32, dpi: i32, bg: u32, ink: u32) -> u32 {
    let px = |n: i32| n * dpi / 96;
    let radius = px(10).min(w / 2).min(h / 2);
    let edge = |a: i32, len: i32| (radius - 1 - a.min(len - 1 - a)).max(0);
    let d = edge(x, w).pow(2) + edge(y, h).pow(2);
    if d > radius * radius {
        return 0;
    }
    let border = x.min(w - 1 - x).min(y.min(h - 1 - y)) < px(1) || d > (radius - px(1)).pow(2);
    let tint = if border {
        102
    } else if (x + y) % px(21) >= px(15) {
        33
    } else {
        0
    };
    let color = crate::toolbar::icons::mix(bg, ink, tint);
    // Premultiplied BGRA for UpdateLayeredWindow.
    let alpha = if border { 197 } else { 179 };
    alpha << 24 | crate::toolbar::icons::mix(0, color, alpha)
}

fn overlay(window: HWND) -> Result<HWND> {
    let palette = ROW
        .with_borrow(|r| r.colors)
        .unwrap_or_else(|| Theme::Light.palette(false));
    unsafe {
        let mut region = RECT::default();
        GetClientRect(window, &mut region)?;
        let dpi = GetDpiForWindow(window).max(96) as i32;
        let bar = navigation::bar_height(window) * dpi / 96;
        let (x, y) = (
            region.right * 184 / 1000,
            (region.bottom - bar) * 184 / 1000,
        );
        let (w, h) = (region.right - 2 * x, region.bottom - bar - 2 * y);
        if w < 32 || h < 32 || i64::from(w) * i64::from(h) > 16_777_216 {
            return Err(Error::from(E_FAIL));
        }
        let mut origin = POINT { x, y: y + bar };
        ClientToScreen(window, &mut origin).ok()?;
        let format = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let bitmap = CreateDIBSection(None, &format, DIB_RGB_COLORS, &mut bits, None, 0)?;
        let buffer = std::slice::from_raw_parts_mut(bits.cast::<u32>(), (w * h) as usize);
        for (y, row) in buffer.chunks_exact_mut(w as usize).enumerate() {
            for (x, pixel) in row.iter_mut().enumerate() {
                *pixel = stripe(
                    x as i32,
                    y as i32,
                    w,
                    h,
                    dpi,
                    palette.background,
                    palette.accent,
                );
            }
        }
        let dc = CreateCompatibleDC(None);
        let previous = SelectObject(dc, bitmap.into());
        let result = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            w!("STATIC"),
            None,
            WS_POPUP,
            0,
            0,
            w,
            h,
            Some(window),
            None,
            None,
            None,
        )
        .and_then(|hint| {
            let alpha = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
                ..Default::default()
            };
            if let Err(e) = UpdateLayeredWindow(
                hint,
                None,
                Some(&origin),
                Some(&SIZE { cx: w, cy: h }),
                Some(dc),
                Some(&POINT::default()),
                COLORREF(0),
                Some(&alpha),
                ULW_ALPHA,
            ) {
                let _ = DestroyWindow(hint);
                return Err(e);
            }
            let _ = ShowWindow(hint, SW_SHOWNOACTIVATE);
            Ok(hint)
        });
        SelectObject(dc, previous);
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(dc);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::{System::Memory::*, UI::Shell::DROPFILES};
    #[test]
    fn shell_payload_filters_non_markdown_without_clipboard_access() -> Result<()> {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path();
        let paths_expected = [folder.join("海岸 调查.md"), folder.join("🌱.markdown")];
        let mut names = Vec::new();
        for path in [
            &paths_expected[0],
            &folder.join("跳过.png"),
            &paths_expected[1],
        ] {
            names.extend(path.as_os_str().encode_wide());
            names.push(0);
        }
        names.push(0);
        unsafe {
            let offset = size_of::<DROPFILES>();
            let handle = GlobalAlloc(GMEM_MOVEABLE, offset + names.len() * 2)?;
            let start = GlobalLock(handle).cast::<u8>();
            assert!(!start.is_null());
            start.cast::<DROPFILES>().write_unaligned(DROPFILES {
                pFiles: offset as u32,
                fWide: true.into(),
                ..Default::default()
            });
            std::ptr::copy_nonoverlapping(
                names.as_ptr(),
                start.add(offset).cast::<u16>(),
                names.len(),
            );
            let _ = GlobalUnlock(handle);
            let received = paths(HDROP(handle.0));
            let _ = GlobalFree(Some(handle));
            assert_eq!(received, paths_expected);
        }
        Ok(())
    }
    #[test]
    fn stripe_is_transparent_at_round_corners_and_premultiplied() {
        let pixel = |x, y| stripe(x, y, 320, 200, 96, 0xffffff, 0x496579);
        assert_eq!(pixel(0, 0), 0);
        assert_eq!(pixel(65, 40), 0xb3b3b3b3);
        assert_ne!(pixel(60, 40), pixel(65, 40));
    }
}
