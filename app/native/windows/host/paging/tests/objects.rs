//! Windowed reader stress cases. Render only the test-owned child control.
use super::*;
use std::path::Path;
use windows::Win32::Graphics::Gdi::*;

#[link(name = "user32")]
unsafe extern "system" {
    fn GetGuiResources(process: HANDLE, flags: u32) -> u32;
}

fn handles() -> (u32, u32) {
    unsafe {
        let process = windows::Win32::System::Threading::GetCurrentProcess();
        (GetGuiResources(process, 0), GetGuiResources(process, 1))
    }
}

fn retired(hwnd: HWND) {
    assert!(
        !unsafe { IsWindow(Some(hwnd)).as_bool() },
        "old RichEdit {hwnd:?} still alive"
    );
}

fn fixture(
    name: &str,
    build: impl FnOnce(&Path) -> String,
    inspect: impl Fn(&mut Host) -> Result<()>,
) -> Result<()> {
    let Some(area) = test_area() else {
        return Err(Error::new(E_FAIL, "需副屏隔离运行"));
    };
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(name);
    fs::write(&path, build(dir.path())).unwrap();
    let small = dir.path().join("回收.md");
    fs::write(&small, "# 短文\r\n\r\n回收完成").unwrap();
    with_window(|window, _| {
        let mut frame = RECT::default();
        unsafe {
            GetWindowRect(window, &mut frame)?;
        }
        assert!(
            area.left <= frame.left
                && frame.right <= area.right
                && area.top <= frame.top
                && frame.bottom <= area.bottom,
            "{frame:?} outside {area:?}"
        );
        let mut host = Host::new(window)?;
        host.automatic = Mode::Off;
        host.multiple = false;
        host.prefs = Preferences::default();
        open(&mut host, &small)?;
        paint(host.view.as_ref().unwrap().handle(), None)?;
        let mut baseline = handles();
        // The first paint of a new script or font can initialize a process
        // cache. Repeat the entire sequence and compare identical short
        // document frames. A per-control leak will grow on the second pass.
        for pass in ["cold", "warm"] {
            memory("short before");
            open(&mut host, &path)?;
            let page = host.reader.current().unwrap().page().unwrap();
            println!(
                "{name} {} bytes, {} blocks",
                page.text().len(),
                page.blocks()
            );
            assert!(page.blocks() > 32);
            let start = Instant::now();
            inspect(&mut host)?;
            let old = host.view.as_ref().unwrap();
            let released_objects = old.object_release_probe();
            let pixels = old.preview_pixels();
            let old = old.handle();
            let active = handles();
            memory("before releasing projection");
            let elapsed = start.elapsed();
            open(&mut host, &small)?;
            retired(old);
            released_objects();
            assert!(pixels.iter().all(|(_, p)| p.upgrade().is_none()));
            assert!(host.reader.current().unwrap().page().is_none());
            paint(host.view.as_ref().unwrap().handle(), None)?;
            let released = handles();
            memory("short after");
            println!(
                "{name} {pass}: jumps and painting {elapsed:?}, (GDI, USER) before={baseline:?} active={active:?} after={released:?}"
            );
            if pass == "warm" {
                assert!(
                    released.0 <= baseline.0 && released.1 <= baseline.1,
                    "resources grew after warmup: {baseline:?} -> {released:?}"
                );
            }
            baseline = released;
        }
        let last = host.view.as_ref().unwrap();
        let released_objects = last.object_release_probe();
        let last = last.handle();
        host.close_window()?;
        retired(last);
        drop(host);
        released_objects();
        Ok(())
    })
}

// Never sample the desktop. Render the RichEdit and all its subclasses
// synchronously into a private 32-bit DIB, then release both GDI handles.
fn paint(edit: HWND, rgb: Option<[u8; 3]>) -> Result<()> {
    unsafe {
        let mut area = RECT::default();
        GetClientRect(edit, &mut area)?;
        let (width, height) = (area.right, area.bottom);
        assert!(width > 0 && height > 0);
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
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
        SendMessageW(
            edit,
            WM_PRINTCLIENT,
            Some(WPARAM(dc.0 as usize)),
            Some(LPARAM(PRF_CLIENT as isize)),
        );
        let _ = GdiFlush();
        let pixels = std::slice::from_raw_parts(bits.cast::<u32>(), (width * height) as usize);
        let matched = rgb.map(|[r, g, b]| {
            let value = u32::from_le_bytes([b, g, r, 0]);
            pixels.iter().filter(|&&c| c & 0x00ff_ffff == value).count()
        });
        SelectObject(dc, prior);
        let _ = DeleteDC(dc);
        let _ = DeleteObject(bitmap.into());
        if let Some(n) = matched {
            assert!(n > 1024, "expected image {rgb:?}, only {n} matching pixels");
        }
    }
    Ok(())
}

fn seek(host: &mut Host, marker: &str, rgb: Option<[u8; 3]>) -> Result<usize> {
    let page = host.reader.current().unwrap().page().unwrap();
    let at = page.text().find(marker).unwrap();
    let old = host.view.as_ref().unwrap().handle();
    let released_objects = host.view.as_ref().unwrap().object_release_probe();
    let shift = page.needs_shift(at);
    let start = Instant::now();
    host.seek_page(at..at, None)?;
    let view = host.view.as_ref().unwrap();
    let doc = host.reader.current().unwrap();
    let page = doc.page().unwrap();
    let edit = view.handle();
    if shift {
        assert_ne!(old, edit);
        retired(old);
        released_objects();
    } else {
        assert_eq!(old, edit);
    }
    assert!(page.contains(at) && page.range().len() <= 4 * 16 * 1024);
    let length = view.len().unwrap();
    assert!(length <= 72 * 1024 && !view.editable);
    let pos = doc.local_display(at).unwrap();
    assert_eq!(doc.full_byte(pos, false), Some(at), "{marker}");
    paint(edit, rgb)?;
    println!(
        "{marker}: {:?}, {length} UTF16, source {:?}, swapped={shift}, GUI {:?}",
        start.elapsed(),
        page.range(),
        handles()
    );
    Ok(pos)
}

#[test]
#[ignore = "isolated Windows 100,000-row GFM control"]
fn hundred_thousand_table_rows() -> Result<()> {
    fixture(
        "十万行.md",
        |_| {
            let mut source = "| 编号 | 状态 | 数量 |\r\n| :--- | :---: | ---: |\r\n".to_owned();
            for row in 1..=100_000 {
                source.push_str(&format!("| R{row:06} | 航行🌊 | 42 |\r\n"));
            }
            source
        },
        |host| {
            for row in [1, 50_000, 100_000, 25_000, 75_000, 1] {
                if matches!(row, 50_000 | 100_000) {
                    let old = host.view.as_ref().unwrap().handle();
                    let released_objects = host.view.as_ref().unwrap().object_release_probe();
                    host.shift_page(old.0 as usize, row * 10)?;
                    retired(old);
                    released_objects();
                    let page = host.reader.current().unwrap().page().unwrap();
                    let expected = page.text().find(&format!("R{row:06}")).unwrap();
                    assert!(page.contains(expected), "scroll missed R{row:06}");
                }
                let label = format!("R{row:06}");
                let pos = seek(host, &label, None)?;
                let doc = host.reader.current().unwrap();
                let page = doc.page().unwrap();
                let view = host.view.as_ref().unwrap();
                let [table] = &doc.elements.tables[..] else {
                    panic!("expected exactly one GFM table")
                };
                assert_eq!(table.alignments, [0, 1, 2]);
                assert_eq!(table.columns, 3);
                let rows = page.text()[page.range()].lines().count()
                    - if page.range().start == 0 { 2 } else { 0 };
                assert_eq!(table.cells.len(), (rows + 1) * 3);
                assert_eq!(doc.display.matches("编号").count(), 1);
                let units: Vec<_> = view.content()?.encode_utf16().collect();
                assert_eq!(
                    String::from_utf16(&units[pos..pos + label.len()]).unwrap(),
                    label
                );
                let rect =
                    text::grid::field(view.handle(), pos).expect("target cell was not rendered");
                let hit = text::grid::hit(
                    view.handle(),
                    POINT {
                        x: rect.left + 1,
                        y: (rect.top + rect.bottom) / 2,
                    },
                )
                .unwrap();
                assert_eq!(hit.field, pos..pos + label.len());
                assert_eq!(hit.column, 0);
                assert!(hit.row > 0);
                let visible = table
                    .cells
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .filter(|r| text::grid::field(view.handle(), r[0].start).is_some())
                    .count();
                assert!(
                    visible > 0 && visible < rows,
                    "visible={visible}, projected={rows}"
                );
                println!("{rows} projected rows, {visible} visible rows");
            }
            // Use the reader's in-memory extraction path, without touching the
            // system clipboard. This selection traverses several projections.
            let source = host.reader.current().unwrap().page().unwrap().text();
            let start = source.find("R049500").unwrap();
            let end = source.find("R050500").unwrap();
            host.seek_page(start..end, None)?;
            let view = host.view.as_ref().unwrap();
            assert_eq!(view.extended_range(), Some(start..end));
            let selected = view.carried_text().expect("cross-window selection");
            assert_eq!(selected.lines().count(), 1_000);
            for (i, line) in selected.lines().enumerate() {
                assert_eq!(line, format!("R{:06}\t航行🌊\t42", 49_500 + i));
            }
            Ok(())
        },
    )
}

#[test]
#[ignore = "isolated Windows long and repeated fenced code"]
fn long_fence_and_many_code_blocks() -> Result<()> {
    fixture(
        "长代码.md",
        |_| {
            let mut source = "~~~rust\r\n".to_owned();
            for i in 0..30_000 {
                source.push_str(&format!("let sample_{i:05} = \"🌊 **代码**\";\r\n"));
            }
            source.push_str("~~~\r\n\r\n回到正文\r\n\r\n");
            for i in 0..2_000 {
                source.push_str(&format!(
                    "~~~js\r\nconst flag_{i:04} = true;\r\n~~~\r\n\r\n"
                ));
            }
            source
        },
        |host| {
            for key in [
                "sample_00000",
                "sample_15000",
                "sample_29999",
                "flag_0999",
                "flag_1999",
                "sample_15000",
            ] {
                let pos = seek(host, key, None)?;
                let doc = host.reader.current().unwrap();
                let page = doc.page().unwrap();
                let blocks = &doc.elements.code_blocks;
                let code = blocks.iter().find(|c| c.range.contains(&pos)).unwrap();
                let rust = key.starts_with("sample_");
                assert_eq!(code.language, if rust { "rust" } else { "js" });
                let source = &page.text()[page.range()];
                if rust {
                    let visible = source.strip_prefix("~~~rust\r\n").unwrap_or(source);
                    assert_eq!(code.text, visible.split("~~~\r\n").next().unwrap());
                    let complete = doc.code_contents(pos).expect("complete code");
                    let expected = page
                        .text()
                        .strip_prefix("~~~rust\r\n")
                        .unwrap()
                        .split_once("~~~\r\n")
                        .unwrap()
                        .0;
                    assert_eq!(complete.len(), expected.len(), "{key}");
                    assert!(
                        complete == expected,
                        "truncated or normalized code at {key}"
                    );
                } else {
                    assert_eq!(code.text, format!("const {key} = true;\r\n"));
                    assert_eq!(doc.code_contents(pos).unwrap(), code.text);
                    assert!(blocks.len() > 8 && blocks.len() < 2_000);
                }
                let content = host.view.as_ref().unwrap().content()?;
                assert!(content.contains(key) && !content.contains("~~~"));
                if key == "sample_29999" {
                    let after = doc
                        .local_display(page.text().find("回到正文").unwrap())
                        .unwrap();
                    assert!(
                        content.contains("回到正文")
                            && !blocks.iter().any(|c| c.range.contains(&after))
                    );
                }
            }
            Ok(())
        },
    )
}

fn color(index: usize) -> [u8; 3] {
    [212, 40 + (index / 32) as u8, 24 + (index % 32) as u8 * 6]
}

fn album(dir: &Path) -> String {
    let mut source = String::new();
    let spacer = "这里是海岸航拍的拍摄参数，待整理。".repeat(36);
    for index in 0..1_000 {
        // A unique flat color lets the paint check distinguish adjacent files
        // even when several are simultaneously on screen.
        let file = format!("photo-{index:04}.png");
        let mut png = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut png, 320, 160);
            encoder.set_color(png::ColorType::Indexed);
            encoder.set_depth(png::BitDepth::One);
            encoder.set_palette(color(index).repeat(2));
            let mut image = encoder.write_header().unwrap();
            image.write_image_data(&[0; 320 * 160 / 8]).unwrap();
        }
        fs::write(dir.join(&file), png).unwrap();
        source.push_str(&format!("![照片{index:04}]({file})\r\n\r\n"));
        if (300..650).contains(&index) {
            source.push_str(&spacer);
            source.push_str("\r\n\r\n");
        }
    }
    source
}

#[test]
#[ignore = "isolated Windows 1,000 local images, dense and sparse pages"]
fn thousand_local_images_release_offscreen_pixels() -> Result<()> {
    fixture("相册.md", album, |host| {
        let mut max_cached = 0;
        let mut dense = false;
        let mut same_control = false;
        for index in [0, 24, 101, 205, 275, 501, 669, 855, 971, 999, 0] {
            let old = host.view.as_ref().unwrap();
            let previous = old.preview_pixels();
            let old = old.handle();
            let pos = seek(host, &format!("![照片{index:04}]"), Some(color(index)))?;
            let view = host.view.as_ref().unwrap();
            if index != 0 && old == view.handle() {
                same_control = true;
            }
            let target = format!("photo-{index:04}.png");
            let doc = host.reader.current().unwrap();
            let images = &doc.elements.images;
            let n = images.iter().position(|i| i.target == target).unwrap();
            assert_eq!(images[n].range.start, pos);
            dense |= n >= 64;
            let loaded = view.preview_pixels();
            let (_, image) = loaded.iter().find(|(key, _)| key == &target).unwrap();
            assert!(loaded.len() <= 16 && loaded.len() < images.len());
            max_cached = max_cached.max(loaded.len());
            if index != 0 || old != view.handle() {
                assert!(
                    previous.iter().all(|(_, p)| p.upgrade().is_none()),
                    "offscreen pixels retained at {index}"
                );
            }
            paint(view.handle(), Some(color(index)))?;
            assert!(
                image.upgrade().is_some(),
                "an unchanged viewport decoded the same image twice"
            );
            println!(
                "image {index}, ordinal {n}, {} projected, {} resident",
                images.len(),
                loaded.len()
            );
        }
        assert!(
            dense && same_control,
            "must exercise a post-64th image and intra-window eviction"
        );
        println!("peak resident images {max_cached} of 1,000");
        Ok(())
    })
}
