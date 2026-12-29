//! Decode the first frame of a local, scoped image with Windows Imaging
//! Component only when its paragraph is about to print. Keep alt text on error.
use justmd_native::ReadingDocument;
use std::fs;
use std::io::Read;
use windows::Win32::{Foundation::*, Graphics::Gdi::*, Storage::Xps::*};
use windows::Win32::{Graphics::Imaging::*, System::Com::*};

pub(crate) struct Picture {
    pub width: i32,
    pub height: i32,
    pixels: Vec<u8>,
}

pub(crate) fn decode(doc: &ReadingDocument, href: &str, budget: &mut u64) -> Option<Picture> {
    let path = doc.image_path(href).ok()?;
    load(&path, budget, 0xffffff)
}

pub fn load(path: &std::path::Path, budget: &mut u64, background: u32) -> Option<Picture> {
    let mut data = Vec::new();
    const MAX: u64 = 20 * 1024 * 1024;
    let file = fs::File::open(path).ok()?;
    let length = file.metadata().ok()?.len();
    if length == 0 || length > MAX || length > *budget {
        return None;
    }
    file.take(length + 1).read_to_end(&mut data).ok()?;
    if data.len() as u64 != length {
        return None;
    }
    *budget -= length;
    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let stream = factory.CreateStream().ok()?;
        stream.InitializeFromMemory(&data).ok()?;
        let decoder = factory
            .CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)
            .ok()?;
        let frame = decoder.GetFrame(0).ok()?;
        let (mut w, mut h) = (0, 0);
        frame.GetSize(&mut w, &mut h).ok()?;
        let len = u64::from(w) * u64::from(h);
        if w == 0 || h == 0 || w > 32768 || h > 32768 || len > 16_777_216 || len * 4 > *budget {
            return None;
        }
        *budget -= len * 4;
        let convert = factory.CreateFormatConverter().ok()?;
        convert
            .Initialize(
                &frame,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.,
                WICBitmapPaletteTypeCustom,
            )
            .ok()?;
        let mut pixels = vec![0; (len * 4) as usize];
        convert
            .CopyPixels(std::ptr::null(), w * 4, &mut pixels)
            .ok()?;
        for pixel in pixels.as_chunks_mut::<4>().0 {
            let transparent = 255 - pixel[3];
            for (c, base) in pixel[..3].iter_mut().zip(background.to_le_bytes()) {
                *c = c.saturating_add((transparent as u32 * base as u32 / 255) as u8);
            }
            pixel[3] = 255;
        }
        Some(Picture {
            width: w as i32,
            height: h as i32,
            pixels,
        })
    }
}
impl Picture {
    pub(crate) fn draw(self, dc: HDC, paper: RECT, mut top: i32, dpi: i32) -> Option<i32> {
        let sx = (paper.right - paper.left) as f32 / self.width as f32;
        let sy = (paper.bottom - paper.top - 240) as f32 / self.height as f32;
        let scale = sx.min(sy).min(15.);
        let w = (self.width as f32 * scale).round().max(1.) as i32;
        let h = (self.height as f32 * scale).round().max(1.) as i32;
        if top + h + 240 > paper.bottom {
            if unsafe { EndPage(dc) <= 0 || StartPage(dc) <= 0 } {
                return None;
            }
            top = paper.top;
        }
        let px = |twips: i32| twips * dpi / 1440;
        self.paint(
            dc,
            px((paper.left + paper.right - w) / 2),
            px(top + 120),
            px(w).max(1),
            px(h).max(1),
        )
        .then_some(top + h + 240)
    }
    pub fn paint(&self, dc: HDC, x: i32, y: i32, width: i32, height: i32) -> bool {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: self.width,
                biHeight: -self.height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        unsafe {
            let old = SetStretchBltMode(dc, HALFTONE);
            let n = StretchDIBits(
                dc,
                x,
                y,
                width,
                height,
                0,
                0,
                self.width,
                self.height,
                Some(self.pixels.as_ptr().cast()),
                &info,
                DIB_RGB_COLORS,
                SRCCOPY,
            );
            if old != 0 {
                SetStretchBltMode(dc, STRETCH_BLT_MODE(old));
            }
            n > 0
        }
    }
}
