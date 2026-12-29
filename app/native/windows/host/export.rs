//! Export is a snapshot operation. Do not send output to an arbitrary
//! default printer or let a system print dialog overwrite a source file.
use super::*;
mod grid;
mod inline;
mod pictures;
use std::{fs, path::Path};
use windows::{
    Win32::{Graphics::Gdi::*, Storage::Xps::*, System::Registry::*, UI::Controls::RichEdit::*},
    core::PCWSTR,
};

pub(super) const HTML: u16 = 200;
pub(super) const PDF: u16 = 201;
pub(super) const MARKDOWN: u16 = 202;

fn choose(owner: HWND, path: &Path, pdf: bool) -> Result<Option<PathBuf>> {
    let mut name = path.file_stem().unwrap_or_default().to_os_string();
    name.push(if pdf {
        " - 导出.pdf"
    } else {
        " - 导出.html"
    });
    let mut buf = vec![0u16; 32768];
    for (p, c) in buf.iter_mut().zip(name.encode_wide()) {
        *p = c;
    }
    let mut dlg = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        lpstrFile: PWSTR(buf.as_mut_ptr()),
        nMaxFile: buf.len() as u32,
        lpstrTitle: w!("导出为新文件"),
        lpstrFilter: if pdf {
            w!("PDF\0*.pdf\0")
        } else {
            w!("HTML\0*.html\0")
        },
        lpstrDefExt: if pdf { w!("pdf") } else { w!("html") },
        Flags: OFN_EXPLORER | OFN_PATHMUSTEXIST | OFN_HIDEREADONLY | OFN_NOCHANGEDIR,
        ..Default::default()
    };
    unsafe {
        if !GetSaveFileNameW(&mut dlg).as_bool() {
            if CommDlgExtendedError().0 != 0 {
                return Err(Error::new(E_FAIL, "无法打开导出对话框。"));
            }
            return Ok(None);
        }
    }
    let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    let dest = PathBuf::from(OsString::from_wide(&buf[..n]));
    if dest.exists() {
        return Err(Error::new(E_FAIL, "文件已存在，请使用新文件名。"));
    }
    Ok(Some(dest))
}

impl Host {
    pub(super) fn export(&mut self, cmd: u16) -> Result<()> {
        if self.view.is_none() || self.composing() {
            return Ok(());
        }
        self.sync()?;
        let Some(doc) = self.reader.current() else {
            return Ok(());
        };
        let Some(target) = choose(self.window, doc.path(), cmd == PDF)? else {
            return Ok(());
        };
        if cmd == HTML {
            justmd_native::export_html(doc.path(), &doc.source(), &target)
                .map_err(|reason| Error::new(E_FAIL, reason))
        } else {
            pdf(self.window, doc, &target)
        }
    }
}

fn virtual_printer() -> bool {
    let mut buf = [0u16; 128];
    let mut size = size_of_val(&buf) as u32;
    let ok = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!("SYSTEM\\CurrentControlSet\\Control\\Print\\Printers\\Microsoft Print to PDF"),
            w!("Printer Driver"),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    ok.is_ok()
        && String::from_utf16_lossy(&buf[..buf.iter().position(|&n| n == 0).unwrap_or(buf.len())])
            .eq_ignore_ascii_case("Microsoft Print To PDF")
}

fn pdf(window: HWND, doc: &ReadingDocument, target: &Path) -> Result<()> {
    if !target
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
        || target.exists()
    {
        return Err(Error::new(E_FAIL, "请选择未使用的 .pdf 文件名。"));
    }
    if !virtual_printer() {
        return Err(Error::new(
            E_FAIL,
            "未找到系统的 Microsoft Print to PDF 虚拟打印机。",
        ));
    }
    let io = |e: std::io::Error| Error::new(E_FAIL, format!("PDF 导出失败（{e}）。"));
    let dir = tempfile::Builder::new()
        .prefix(".justmd-pdf-")
        .tempdir_in(
            target
                .parent()
                .ok_or_else(|| Error::new(E_FAIL, "无效的导出目录。"))?,
        )
        .map_err(io)?;
    let path = dir.path().join("document.pdf");
    // Keep printing independent of scroll position, dark mode, zoom and selection.
    let prefs = Preferences {
        theme: Theme::Light,
        ..Default::default()
    };
    let view = text::View::prepare(window, doc, false, prefs)?;
    let handle = view.handle();
    let text: Vec<_> = view.content()?.encode_utf16().collect();
    let dest = HSTRING::from(path.as_os_str());
    let info = DOCINFOW {
        cbSize: size_of::<DOCINFOW>() as i32,
        lpszDocName: w!("JustMD"),
        lpszOutput: PCWSTR(dest.as_ptr()),
        ..Default::default()
    };
    unsafe {
        let dc = CreateDCW(w!("WINSPOOL"), w!("Microsoft Print to PDF"), None, None);
        if dc.is_invalid() {
            return Err(Error::new(E_FAIL, "系统 PDF 虚拟打印机不可用。"));
        }
        let started = StartDocW(dc, &info) > 0;
        let done = started && pages(handle, dc, &text, doc) && EndDoc(dc) > 0;
        if started && !done {
            AbortDoc(dc);
        }
        SendMessageW(handle, EM_FORMATRANGE, None, None);
        let _ = DeleteDC(dc);
        if !done {
            return Err(Error::new(E_FAIL, "系统未完成 PDF 排版。"));
        }
    }
    // The spooler can finish writing after EndDoc. Only publish a closed,
    // complete file, never an incomplete PDF on a failed print or timeout.
    use std::io::{Read, Seek, SeekFrom};
    for _ in 0..100 {
        if let Ok(mut file) = fs::File::open(&path) {
            let mut magic = [0u8; 5];
            let mut tail = [0u8; 32];
            if file.read_exact(&mut magic).is_ok()
                && &magic == b"%PDF-"
                && file.seek(SeekFrom::End(-32)).is_ok()
                && file.read_exact(&mut tail).is_ok()
                && tail.windows(5).any(|b| b == b"%%EOF")
            {
                drop(file);
                let staged = tempfile::TempPath::try_from_path(&path).map_err(io)?;
                return staged.persist_noclobber(target).map_err(|e| io(e.error));
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(30));
    }
    Err(Error::new(E_FAIL, "没有收到完整的 PDF 文件。"))
}

fn pages(view: HWND, dc: HDC, text: &[u16], doc: &ReadingDocument) -> bool {
    // Replace only complete, independent block figures. Inline math and
    // tables have separate layout paths. Unknown syntax stays legible.
    let mut figures = doc
        .elements
        .figures
        .iter()
        .filter_map(|f| {
            let mut r = f.range.clone();
            if f.kind == justmd_native::FigureKind::Inline
                || r.is_empty()
                || r.end > text.len()
                || (r.start > 0 && text[r.start - 1] != 13)
            {
                return None;
            }
            if text[r.end - 1] != 13 && r.end < text.len() {
                if text[r.end] != 13 {
                    return None;
                }
                r.end += 1;
            }
            Some((r, &f.scene))
        })
        .peekable();
    let mut tables = doc
        .elements
        .tables
        .iter()
        .filter(|t| !t.range.is_empty())
        .peekable();
    let mut prose = inline::paragraphs(doc, text).into_iter().peekable();
    let mut image_budget = 128 * 1024 * 1024;
    let mut images = doc
        .elements
        .images
        .iter()
        .filter(|img| {
            let r = &img.range;
            r.end <= text.len()
                && !r.is_empty()
                && (r.start == 0 || text[r.start - 1] == 13)
                && (r.end == text.len() || text[r.end] == 13)
        })
        .take(1024)
        .peekable();
    let length = text.len() as i32;
    unsafe {
        let caps = |i| GetDeviceCaps(Some(dc), i);
        let (dx, dy) = (caps(LOGPIXELSX), caps(LOGPIXELSY));
        if dx <= 0 || dy <= 0 {
            return false;
        }
        let right = caps(HORZRES) * 1440 / dx;
        let bottom = caps(VERTRES) * 1440 / dy;
        let margin = 960;
        if right <= 2 * margin || bottom <= 2 * margin {
            return false;
        }
        let mut at = 0;
        loop {
            if StartPage(dc) <= 0 {
                return false;
            }
            let mut top = margin;
            while at < length && top < bottom - margin {
                let paper = RECT {
                    left: margin,
                    top: margin,
                    right: right - margin,
                    bottom: bottom - margin,
                };
                while images.peek().is_some_and(|i| i.range.start < at as usize) {
                    images.next();
                }
                if let Some(img) = images.next_if(|i| i.range.start == at as usize)
                    && let Some(picture) = pictures::decode(doc, &img.target, &mut image_budget)
                {
                    let Some(after) = picture.draw(dc, paper, top, dy) else {
                        return false;
                    };
                    top = after;
                    at = (img.range.end + 1).min(text.len()) as i32;
                    continue;
                }
                if let Some(p) = prose.peek()
                    && p.range.start as i32 == at
                {
                    let Some(after) = inline::draw(dc, p, text, paper, top, dy) else {
                        return false;
                    };
                    top = after;
                    at = p.range.end as i32;
                    prose.next();
                    continue;
                }
                if let Some(t) = tables.peek()
                    && t.range.start as i32 == at
                {
                    let Some(after) =
                        grid::draw(dc, t, &doc.elements.figures, text, paper, top, dy)
                    else {
                        return false;
                    };
                    top = after;
                    at = t.range.end as i32;
                    while figures.peek().is_some_and(|(r, _)| r.start < t.range.end) {
                        figures.next();
                    }
                    tables.next();
                    continue;
                }
                if let Some((r, scene)) = figures.peek()
                    && r.start as i32 <= at
                {
                    if (r.start as i32) < at {
                        return false;
                    }
                    let scale = ((right - 2 * margin) as f32 / scene.width)
                        .min((bottom - 2 * margin - 240) as f32 / scene.height)
                        .min(20.0);
                    let height = (scale * scene.height).ceil() as i32;
                    if top + height + 240 > bottom - margin {
                        if top == margin {
                            return false;
                        }
                        break;
                    }
                    let x = (right as f32 - scale * scene.width) * 0.5 * dx as f32 / 1440.;
                    let y = (top + 120) as f32 * dy as f32 / 1440.;
                    let clip = RECT {
                        left: margin * dx / 1440,
                        top: top * dy / 1440,
                        right: (right - margin) * dx / 1440,
                        bottom: (top + height + 240) * dy / 1440,
                    };
                    viewer::render_print(
                        dc,
                        clip,
                        scene,
                        Theme::Light.palette(false),
                        (x, y),
                        scale * dy as f32 / 1440.,
                    );
                    top += height + 240;
                    at = r.end as i32;
                    figures.next();
                    continue;
                }
                let limit = figures
                    .peek()
                    .map_or(length, |(r, _)| r.start as i32)
                    .min(images.peek().map_or(length, |i| i.range.start as i32))
                    .min(prose.peek().map_or(length, |p| p.range.start as i32))
                    .min(tables.peek().map_or(length, |t| t.range.start as i32));
                let mut range = FORMATRANGE {
                    hdc: dc,
                    hdcTarget: dc,
                    rcPage: RECT {
                        left: 0,
                        top: 0,
                        right,
                        bottom,
                    },
                    rc: RECT {
                        left: margin,
                        top,
                        right: right - margin,
                        bottom: bottom - margin,
                    },
                    chrg: CHARRANGE {
                        cpMin: at,
                        cpMax: limit,
                    },
                };
                let next = SendMessageW(
                    view,
                    EM_FORMATRANGE,
                    Some(WPARAM(1)),
                    Some(LPARAM((&raw mut range) as isize)),
                )
                .0 as i32;
                if next <= at {
                    if top == margin {
                        return false;
                    }
                    break;
                }
                at = next.min(limit);
                if at < limit || range.rc.bottom <= top {
                    break;
                }
                top = range.rc.bottom;
            }
            if EndPage(dc) <= 0 {
                return false;
            }
            if at >= length {
                return true;
            }
        }
    }
}

#[test]
#[ignore = "requires the Windows Microsoft Print to PDF virtual printer"]
fn print_sample() -> Result<()> {
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("北岛观测.md");
    let sample = include_str!("../../examples/instant.md").repeat(4);
    fs::write(&source, &sample).unwrap();
    let doc = ReadingDocument::open(&source).unwrap();
    let path = std::env::var_os("JUSTMD_EXPORT_TEST_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| temp.path().to_owned())
        .join("北岛观测.pdf");
    with_window(|owner, _| {
        pdf(owner, &doc, &path)?;
        assert!(fs::read(&path).unwrap().starts_with(b"%PDF-"));
        assert!(pdf(owner, &doc, &path).is_err());
        assert!(pdf(owner, &doc, &source).is_err());
        assert_eq!(fs::read_to_string(&source).unwrap(), sample);
        let advanced = include_str!("../../examples/advanced.md");
        let file = temp.path().join("岛屿手册.md");
        fs::write(&file, advanced).unwrap();
        let book = ReadingDocument::open(&file).unwrap();
        pdf(owner, &book, &path.with_file_name("岛屿手册.pdf"))?;
        justmd_native::export_html(&file, advanced, &path.with_file_name("岛屿手册.html")).unwrap();
        assert_eq!(fs::read_to_string(file).unwrap(), advanced);
        let file = temp.path().join("长表.md");
        let mut long = String::from("# 海岸记录\n\n| 记录编号 | 观察 | 日期 |\n|---|---|---|\n");
        for row in 1..=100 {
            long.push_str(&format!(
                "| R{row:03} | 天气晴朗 🐬，连续采集样本 | 2026-12-29 |\n"
            ));
        }
        long.push_str("\n![照片](sample.png)\n\n![保留说明](missing.png)\n\n最后一段。\n");
        let mut png = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut png, 240, 64);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut writer = enc.write_header().unwrap();
            writer
                .write_image_data(&[0x29u8, 0x72, 0x98, 0xde].repeat(240 * 64))
                .unwrap();
        }
        fs::write(temp.path().join("sample.png"), &png).unwrap();
        fs::write(&file, &long).unwrap();
        let book = ReadingDocument::open(&file).unwrap();
        assert_eq!(book.elements.images.len(), 2);
        let mut budget = 1024 * 1024;
        assert!(pictures::decode(&book, "sample.png", &mut budget).is_some());
        pdf(owner, &book, &path.with_file_name("长表.pdf"))?;
        assert_eq!(fs::read_to_string(file).unwrap(), long);
        Ok(())
    })
}
