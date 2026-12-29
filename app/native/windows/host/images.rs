//! The clipboard is opened only for an explicit paste. Respect text and table
//! paste, close it before disk I/O, and never replace an existing attachment.
use super::*;
use justmd_native::commands;
use std::{
    io::{Cursor, Write},
    path::Path,
};
use windows::Win32::{
    Graphics::Gdi::*,
    System::{
        DataExchange::*,
        Memory::*,
        Ole::{CF_BITMAP, CF_UNICODETEXT},
    },
};

pub(super) const PASTE_IMAGE: u16 = 159;
const MAX_FILE: usize = 20 * 1024 * 1024;
const MAX_BITMAP: usize = 96 * 1024 * 1024;

fn invalid() -> Error {
    Error::new(E_FAIL, "图片无效、超过 20 MiB 或解码尺寸过大。")
}
fn failed(e: impl ToString) -> Error {
    Error::new(E_FAIL, format!("无法保存粘贴的图片。{}", e.to_string()))
}

enum Image {
    Png(Vec<u8>),
    Bgra(u32, u32, Vec<u8>),
}

impl Image {
    fn png(self) -> Result<Vec<u8>> {
        match self {
            Self::Png(bytes) => {
                if bytes.len() > MAX_FILE {
                    return Err(invalid());
                }
                let mut reader = png::Decoder::new(Cursor::new(&bytes))
                    .read_info()
                    .map_err(|_| invalid())?;
                let size = reader
                    .output_buffer_size()
                    .filter(|&n| n > 0 && n <= MAX_BITMAP)
                    .ok_or_else(invalid)?;
                reader
                    .next_frame(&mut vec![0; size])
                    .map_err(|_| invalid())?;
                reader.finish().map_err(|_| invalid())?;
                drop(reader);
                Ok(bytes)
            }
            Self::Bgra(width, height, mut data) => {
                let size = (width as usize)
                    .checked_mul(height as usize)
                    .and_then(|n| n.checked_mul(4))
                    .ok_or_else(invalid)?;
                if size == 0 || size > MAX_BITMAP || size != data.len() {
                    return Err(invalid());
                }
                for pixel in data.as_chunks_mut::<4>().0 {
                    pixel.swap(0, 2);
                    // BI_RGB's high byte is reserved, not an alpha channel.
                    pixel[3] = 255;
                }
                let mut png = Vec::new();
                let mut encoder = png::Encoder::new(&mut png, width, height);
                encoder.set_color(png::ColorType::Rgba);
                encoder.set_depth(png::BitDepth::Eight);
                let mut writer = encoder.write_header().map_err(failed)?;
                writer.write_image_data(&data).map_err(failed)?;
                writer.finish().map_err(failed)?;
                if png.len() > MAX_FILE {
                    return Err(invalid());
                }
                Ok(png)
            }
        }
    }
}

// Windows synthesizes CF_BITMAP from CF_DIB / CF_DIBV5. Let GDI perform the
// pixel-format conversion rather than interpreting untrusted bitmap headers.
fn bitmap(handle: HBITMAP) -> Result<Image> {
    unsafe {
        let mut bm = BITMAP::default();
        if GetObjectW(
            handle.into(),
            size_of::<BITMAP>() as i32,
            Some((&raw mut bm).cast()),
        ) == 0
            || bm.bmWidth <= 0
            || bm.bmHeight <= 0
        {
            return Err(invalid());
        }
        let size = bm.bmWidth as i64 * bm.bmHeight as i64;
        if size > MAX_BITMAP as i64 / 4 {
            return Err(invalid());
        }
        let mut bgra = vec![0; size as usize * 4];
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: bm.bmWidth,
                biHeight: -bm.bmHeight,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let dc = CreateCompatibleDC(None);
        if dc.is_invalid() {
            return Err(Error::from_thread());
        }
        let n = GetDIBits(
            dc,
            handle,
            0,
            bm.bmHeight as u32,
            Some(bgra.as_mut_ptr().cast()),
            &mut info,
            DIB_RGB_COLORS,
        );
        let _ = DeleteDC(dc);
        if n != bm.bmHeight {
            return Err(invalid());
        }
        Ok(Image::Bgra(bm.bmWidth as u32, bm.bmHeight as u32, bgra))
    }
}

fn clipboard_image(window: HWND, explicit: bool) -> Result<Option<Image>> {
    unsafe {
        let available = |format: u32| format != 0 && IsClipboardFormatAvailable(format).is_ok();
        if !explicit && available(CF_UNICODETEXT.0.into()) {
            return Ok(None);
        }
        let png = RegisterClipboardFormatW(w!("PNG"));
        let bitmap_format = CF_BITMAP.0.into();
        if !available(png) && !available(bitmap_format) {
            return Ok(None);
        }
        OpenClipboard(Some(window))?;
        let result = (|| {
            if available(png) {
                let memory = HGLOBAL(GetClipboardData(png)?.0);
                let length = GlobalSize(memory);
                if length == 0 || length > MAX_FILE {
                    return Err(invalid());
                }
                let p = GlobalLock(memory).cast::<u8>();
                if p.is_null() {
                    return Err(Error::from_thread());
                }
                let bytes = std::slice::from_raw_parts(p, length).to_owned();
                let _ = GlobalUnlock(memory);
                return Ok(Some(Image::Png(bytes)));
            }
            bitmap(HBITMAP(GetClipboardData(bitmap_format)?.0)).map(Some)
        })();
        let _ = CloseClipboard();
        result
    }
}

fn insert(view: &text::View, document: &Path, image: Image) -> Result<PathBuf> {
    if !view.editable || view.composing() {
        return Err(Error::new(E_FAIL, "请先完成输入。"));
    }
    let source = view.content()?;
    let range = view.selection();
    let parent = document.parent().ok_or_else(invalid)?;
    let png = image.png()?;
    let mut output = tempfile::Builder::new()
        .prefix("image-")
        .suffix(".png")
        .tempfile_in(parent)
        .map_err(failed)?;
    output.write_all(&png).map_err(failed)?;
    output.as_file().sync_all().map_err(failed)?;
    let edit = commands::image(&source, range, Some(document), output.path())
        .ok_or_else(|| Error::new(E_FAIL, "无法生成相对图片路径，请将光标放在同一段落内。"))?;
    let (file, path) = output.keep().map_err(failed)?;
    drop(file);
    view.apply_edit(edit).map_err(|e| {
        Error::new(
            E_FAIL,
            format!("图片已保存至 {}，但引用插入失败。{e}", path.display()),
        )
    })?;
    Ok(path)
}

impl Host {
    pub(super) fn paste_image(&mut self, explicit: bool) -> Result<bool> {
        let Some(view) = &self.view else {
            return Ok(false);
        };
        if !view.editable || view.composing() || self.dock.comparing {
            return Ok(false);
        }
        let Some(image) = clipboard_image(self.window, explicit)? else {
            return if explicit {
                Err(Error::new(E_FAIL, "剪贴板中未找到可用图片。"))
            } else {
                Ok(false)
            };
        };
        let tab = &self.tabs[self.current];
        if tab.protection.untitled {
            return Err(Error::new(E_FAIL, "请先保存文档，再粘贴图片。"));
        }
        insert(view, &tab.path, image)?;
        Ok(true)
    }
}

#[cfg(test)]
pub(super) fn check(host: &Host) -> Result<()> {
    let view = host.view.as_ref().unwrap();
    let doc = &host.tabs[host.current].path;
    let original = std::fs::read(doc).unwrap();
    let before = view.content()?;
    view.set_selection(2..2);
    let image = unsafe {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: 2,
                biHeight: 1,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut pixels = std::ptr::null_mut();
        let handle = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut pixels, None, 0)?;
        std::slice::from_raw_parts_mut(pixels.cast::<u8>(), 8)
            .copy_from_slice(&[0, 0, 255, 0, 0, 255, 0, 0]);
        let image = bitmap(handle);
        let _ = DeleteObject(handle.into());
        image?
    };
    let first = insert(view, doc, image)?;
    let encoded = std::fs::read(&first).unwrap();
    let mut decoder = png::Decoder::new(Cursor::new(&encoded))
        .read_info()
        .unwrap();
    let mut rgba = [0; 8];
    decoder.next_frame(&mut rgba).unwrap();
    assert_eq!(rgba, [255, 0, 0, 255, 0, 255, 0, 255]);
    assert!(
        view.content()?
            .contains(first.file_name().unwrap().to_str().unwrap())
    );
    view.undo(false);
    assert_eq!(view.content()?, before);
    let second = insert(view, doc, Image::Png(encoded.clone()))?;
    assert_ne!(first, second);
    assert_eq!(std::fs::read(&first).unwrap(), encoded);
    assert_eq!(std::fs::read(&second).unwrap(), encoded);
    view.undo(false);
    assert_eq!(view.content()?, before);
    assert_eq!(std::fs::read(doc).unwrap(), original);
    assert!(Image::Png(vec![1, 2, 3]).png().is_err());
    Ok(())
}
