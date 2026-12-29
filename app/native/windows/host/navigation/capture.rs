//! Run this ignored test by name. All files and window controls belong to
//! this test. No clipboard, recent history, settings or display capture APIs.
use super::*;
use std::{fs, io::Write, path::Path};

#[link(name = "user32")]
unsafe extern "system" {
    fn PrintWindow(window: HWND, dc: HDC, flags: u32) -> i32;
    fn GetGuiResources(process: HANDLE, flags: u32) -> u32;
}

fn snapshot(window: HWND, target: &Path) -> Result<()> {
    let mut frame = RECT::default();
    unsafe {
        GetWindowRect(window, &mut frame)?;
    }
    let width = frame.right - frame.left;
    let height = frame.bottom - frame.top;
    let size = (width * height * 4) as u32;
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: height,
            biPlanes: 1,
            biBitCount: 32,
            biSizeImage: size,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut pixels = std::ptr::null_mut();
    let bytes = unsafe {
        let bitmap = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut pixels, None, 0)?;
        let dc = CreateCompatibleDC(None);
        let prior = SelectObject(dc, bitmap.into());
        // Ask the window to paint synchronously. PW_RENDERFULLCONTENT may
        // splice old and new compositor frames during rapid resizes.
        let printed = PrintWindow(window, dc, 0);
        let _ = GdiFlush();
        SelectObject(dc, prior);
        let _ = DeleteDC(dc);
        let bytes = std::slice::from_raw_parts(pixels.cast::<u8>(), size as usize).to_owned();
        let _ = DeleteObject(bitmap.into());
        assert_ne!(printed, 0, "PrintWindow failed");
        bytes
    };
    assert!(bytes.as_chunks::<4>().0.iter().any(|c| c[0] > 128));
    if target
        .file_stem()
        .unwrap()
        .to_string_lossy()
        .starts_with("reading")
    {
        let view = text::reader(window)?;
        for raw in [
            "检查相机电量和备用存储卡",
            "记得带一瓶热茶",
            "第一束光穿过云层",
            "原路返回",
        ] {
            let mut all = vec![0; 4096];
            let n = unsafe { GetWindowTextW(view, &mut all) } as usize;
            let s = String::from_utf16(&all[..n]).unwrap().replace("\r\n", "\r");
            assert!(s.contains(raw), "missing task in control: {s:?}");
            let pos = s[..s.find(raw).unwrap()].encode_utf16().count();
            let point = |i: usize| unsafe {
                let mut pt = POINT::default();
                SendMessageW(
                    view,
                    WM_USER + 38,
                    Some(WPARAM((&raw mut pt) as usize)),
                    Some(LPARAM(i as isize)),
                );
                ClientToScreen(view, &mut pt).ok().unwrap();
                (pt.x - frame.left, pt.y - frame.top)
            };
            let (x, y) = point(pos);
            let (end, _) = point(pos + raw.encode_utf16().count());
            let bright = (y..y + 23)
                .flat_map(|row| (x..end).map(move |col| (row, col)))
                .filter(|&(row, col)| {
                    let start = (((height - row - 1) * width + col) * 4) as usize;
                    bytes[start..start + 3].iter().any(|&v| v > 128)
                })
                .count();
            println!("Preview {raw} at ({x},{y}) to {end}, bright pixels {bright}");
            if bright <= 80 {
                save(target, width, height, &bytes);
            }
            assert!(bright > 80, "missing text in the preview: {raw}");
        }
        if target.file_stem().unwrap() != "reading" {
            return Ok(());
        }
    }
    save(target, width, height, &bytes);
    Ok(())
}

fn save(target: &Path, width: i32, height: i32, bytes: &[u8]) {
    let size = bytes.len() as u32;
    let mut bmp = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(target)
        .unwrap();
    bmp.write_all(b"BM").unwrap();
    for field in [
        size + 54,
        0,
        54,
        40,
        width as u32,
        height as u32,
        (32 << 16) | 1,
        0,
        size,
        0,
        0,
        0,
        0,
    ] {
        bmp.write_all(&field.to_le_bytes()).unwrap();
    }
    bmp.write_all(bytes).unwrap();
    println!("Saved {}", target.display());
}

fn capture(host: &mut Host, width: i32, height: i32, output: &Path) -> Result<()> {
    let window = host.window;
    unsafe {
        let dpi = GetDpiForWindow(window).max(96) as i32;
        SetWindowPos(
            window,
            None,
            0,
            0,
            width * dpi / 96,
            height * dpi / 96,
            SWP_NOMOVE | SWP_NOACTIVATE | SWP_NOZORDER | SWP_SHOWWINDOW,
        )?;
        host.layout()?;
        let _ = RedrawWindow(
            Some(window),
            None,
            None,
            RDW_INVALIDATE | RDW_ALLCHILDREN | RDW_UPDATENOW | RDW_FRAME,
        );
        let _ = GdiFlush();
    }
    snapshot(window, output)
}

#[test]
#[ignore = "opens a dedicated preview window for PrintWindow screenshots"]
fn capture_native_window() {
    let dir = tempfile::tempdir().unwrap();
    let target = std::env::temp_dir().join(format!(
        "JustMD-{}-{}",
        env!("CARGO_PKG_VERSION"),
        std::process::id()
    ));
    fs::create_dir(&target).unwrap();
    let workspace = dir.path().join("海岸考察");
    fs::create_dir(&workspace).unwrap();
    let path = workspace.join("北岛观测笔记.md");
    let body = include_str!("../../../examples/instant.md").replace("\r\n", "\n");
    fs::write(&path, &body).unwrap();
    let alt = workspace.join("潮汐记录.md");
    fs::write(&alt, "# 潮汐记录\n\n今日天气").unwrap();
    let folder = workspace.join("航线");
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("东岸日出.md"), "# 日出").unwrap();
    with_window(|window, _| {
        let mut host = Host::new(window)?;
        host.automatic = Mode::Off;
        host.prefs = Preferences {
            theme: Theme::Light,
            ..Default::default()
        };
        host.multiple = true;
        host.navigation.outline = RULER;
        host.navigation.tree.width = 214;
        host.recent = Recent::default();
        host.menus();
        host.navigate(PAINT)?;
        host.command(THEME + Theme::Warm as u16, 0)?;
        host.command(settings::choice(2, 2), 0)?;
        host.command(settings::choice(3, 5), 0)?;
        capture(&mut host, 1280, 800, &target.join("home-style.bmp"))?;
        capture(&mut host, 390, 720, &target.join("home-narrow.bmp"))?;
        host.command(settings::RESET, 0)?;
        host.command(THEME + Theme::Light as u16, 0)?;
        host.navigate(STYLE_CLOSE)?;
        assert!(host.tabs.is_empty() && host.recent.paths.is_empty());
        home::hide();
        for file in [&alt, &path] {
            let doc = ReadingDocument::open(file).unwrap();
            let next = text::View::prepare(window, &doc, false, host.prefs)?;
            host.park();
            let ticket = host.reader.begin_open();
            host.current = host.tabs.len();
            host.tabs.push(Tab {
                path: file.clone(),
                parked: None,
                notice: Notice::default(),
                editor: None,
                draft: Draft::default(),
                protection: Protection::default(),
            });
            next.show(window, &doc);
            host.reader.accept(ticket, doc);
            host.view = Some(next);
        }
        host.navigation.tree.start(window, workspace)?;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while !host.navigation.tree.receive()? {
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        host.menus();
        host.command(INSTANT, 0)?;
        host.command(toolbar::TOP, 0)?;
        let at = body[..body.find("旧码头").unwrap()].encode_utf16().count();
        host.view.as_ref().unwrap().set_selection(at..at + 3);
        host.command(toolbar::BOLD, 0)?;
        host.edited(None)?;
        capture(&mut host, 1360, 800, &target.join("wide.bmp"))?;
        host.navigate(SIDE_CLOSE)?;
        host.command(toolbar::FLOATING, 0)?;
        host.restyle(Preferences {
            theme: Theme::Dark,
            ..host.prefs
        })?;
        host.prefs.theme = Theme::Dark;
        capture(&mut host, 390, 720, &target.join("narrow.bmp"))?;
        host.navigate(OUTLINE)?;
        host.navigate(PAINT)?;
        capture(&mut host, 1280, 800, &target.join("style.bmp"))?;
        host.command(PREVIEW, 0)?;
        host.navigate(STYLE_CLOSE)?;
        capture(&mut host, 1280, 800, &target.join("reading.bmp"))?;
        for width in [1296, 1360, 1024, 960].into_iter().cycle().take(16) {
            capture(
                &mut host,
                width,
                800,
                &target.join(format!("reading-{width}.bmp")),
            )?;
        }
        // Warm lazy controls before comparing process-owned GDI / USER handles.
        let resources = || unsafe {
            let current = HANDLE(-1isize as _);
            (GetGuiResources(current, 0), GetGuiResources(current, 1))
        };
        let cycles = |host: &mut Host, n| -> Result<()> {
            for _ in 0..n {
                host.command(INSTANT, 0)?;
                host.command(toolbar::TOP, 0)?;
                host.navigate(PAINT)?;
                host.navigate(STYLE_CLOSE)?;
                host.navigate(TREE)?;
                host.navigate(SIDE_CLOSE)?;
                host.command(toolbar::FLOATING, 0)?;
                host.command(PREVIEW, 0)?;
            }
            Ok(())
        };
        cycles(&mut host, 2)?;
        let before = resources();
        cycles(&mut host, 20)?;
        let after = resources();
        println!("GDI/USER counts before and after 20 view cycles: {before:?} -> {after:?}");
        assert!(after.0 <= before.0 + 2 && after.1 <= before.1 + 2);
        assert_eq!(fs::read_to_string(&path).unwrap(), body);
        Ok(())
    })
    .unwrap();
}
