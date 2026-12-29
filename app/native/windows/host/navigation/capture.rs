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
    if let Some(area) = crate::host::test_area() {
        if frame.left < area.left
            || frame.top < area.top
            || frame.right > area.right
            || frame.bottom > area.bottom
        {
            return Err(Error::new(
                E_FAIL,
                format!("window outside secondary display {frame:?}"),
            ));
        }
        println!(
            "secondary {} {} {} {}",
            frame.left, frame.top, frame.right, frame.bottom
        );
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
            // A fragment can wrap in a workspace or at high DPI. Check
            // its glyph cells independently rather than spanning a line break.
            let mut bright = 0;
            for offset in pos..pos + raw.encode_utf16().count() {
                let (a, b) = point(offset);
                let (right, baseline) = point(offset + 1);
                let right = if baseline == b && right > a {
                    right
                } else {
                    a + 15
                };
                for row in b.max(0)..(b + 25).min(height) {
                    for col in a.max(0)..right.min(width) {
                        let start = (((height - row - 1) * width + col) * 4) as usize;
                        bright += usize::from(bytes[start..start + 3].iter().any(|&v| v > 128));
                    }
                }
            }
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

pub(in crate::host) fn capture(
    host: &mut Host,
    width: i32,
    height: i32,
    output: &Path,
) -> Result<()> {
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
        if let Some(v) = &host.view {
            v.reflow(host.prefs.size);
        }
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

// Recreate the document visible in docs/screenshots/theme-{light,dark}.png.
// Use the application command path and the same projection for every view.
#[test]
#[ignore = "creates isolated desktop comparison captures"]
fn capture_reference_page() {
    let dir = tempfile::tempdir().unwrap();
    let target = std::env::temp_dir().join(format!("JustMD-reference-{}", std::process::id()));
    fs::create_dir(&target).unwrap();
    let image = include_bytes!("../../../../../docs/screenshots/theme-warm.png");
    fs::write(dir.path().join("warm.png"), image).unwrap();
    with_window(|window, _| capture_document_states(window, &target, dir.path())).unwrap();
}

fn capture_document_states(window: HWND, target: &Path, dir: &Path) -> Result<()> {
    let mut host = Host::new(window)?;
    host.automatic = Mode::Off;
    host.prefs = Preferences {
        theme: Theme::Light,
        ..Default::default()
    };
    host.multiple = false;
    host.navigation.outline = RULER;
    host.recent = Recent::default();
    home::show(window, host.prefs, &host.recent)?;
    host.menus();
    capture(&mut host, 1000, 700, &target.join("home.bmp"))?;
    host.command(settings::ABOUT, 0)?;
    capture(&mut host, 1000, 700, &target.join("about.bmp"))?;
    host.command(settings::FONTS, 0)?;
    capture(&mut host, 1000, 700, &target.join("about-fonts.bmp"))?;
    host.command(settings::ABOUT, 0)?;
    about::sample_update(true);
    capture(&mut host, 1000, 700, &target.join("about-update.bmp"))?;
    capture(&mut host, 390, 520, &target.join("about-update-narrow.bmp"))?;
    about::sample_update(false);
    host.command(settings::ABOUT, 0)?;
    text::custom::capture(window, host.prefs, |dlg| {
        snapshot(
            dlg,
            &std::env::temp_dir().join(format!(
                "JustMD-reference-{}/custom.bmp",
                std::process::id()
            )),
        )
    })?;
    capture(&mut host, 1200, 800, &target.join("home-wide.bmp"))?;
    text::custom::capture(window, host.prefs, |dlg| {
        snapshot(
            dlg,
            &std::env::temp_dir().join(format!(
                "JustMD-reference-{}/custom-wide.bmp",
                std::process::id()
            )),
        )
    })?;
    home::hide();
    if !tables::interactive() {
        host.table_command(tables::INTERACTIVE)?;
    }
    for (slug, name, body) in [
        (
            "release",
            "项目发布计划.md",
            include_str!("../../../examples/release.md"),
        ),
        (
            "typography",
            "阅读与批注.md",
            include_str!("../../../examples/typography.md"),
        ),
        ("empty", "空白页.md", ""),
        (
            "headings",
            "标题与目录.md",
            "# 一级标题\n\n## 二级标题\n\n### 三级标题\n\n正文文字\n\n#### 四级标题\n\n##### 五级标题\n\n###### 六级标题\n\n## 二级标题\n\n[TOC]\n\n[引用式链接][a]\n\n[a]: #一级标题",
        ),
        (
            "advanced",
            "岛屿观测手册.md",
            include_str!("../../../examples/advanced.md"),
        ),
        (
            "image",
            "图片与代码.md",
            "# 图片与代码\n\n![暖纸示例](warm.png)\n\n![缺失示例](missing.png)\n\n~~~rust\nfn main() {\n    println!(\"Hello\");\n}\n~~~\n\n---\n\n文末",
        ),
    ] {
        let path = dir.join(name);
        fs::write(&path, body).unwrap();
        let doc = ReadingDocument::open(&path).unwrap();
        host.park();
        host.prefs = Preferences {
            theme: Theme::Light,
            ..Default::default()
        };
        let ticket = host.reader.begin_open();
        host.current = host.tabs.len();
        host.tabs.push(Tab {
            path: path.clone(),
            parked: None,
            notice: Notice::default(),
            editor: None,
            draft: Draft::default(),
            protection: Protection::default(),
        });
        let view = text::View::prepare(window, &doc, false, host.prefs)?;
        view.show(window, &doc);
        host.reader.accept(ticket, doc);
        host.view = Some(view);
        host.menus();
        capture(&mut host, 1000, 700, &target.join(format!("{slug}.bmp")))?;
        if slug == "release" {
            for side in [-1, 1] {
                host.view.as_ref().unwrap().sample_width_drag(side);
                capture(
                    &mut host,
                    1000,
                    700,
                    &target.join(if side == -1 {
                        "width-left.bmp"
                    } else {
                        "width-right.bmp"
                    }),
                )?;
            }
            host.view.as_ref().unwrap().sample_width_drag(0);
            host.command(dock::STATUS, 0)?;
            capture(&mut host, 1000, 700, &target.join("status.bmp"))?;
            host.command(dock::STATUS, 0)?;
            host.command(FIND, 0)?;
            capture(&mut host, 1000, 700, &target.join("find.bmp"))?;
            host.command(91, 0)?;
            host.command(text::PAPER, 0)?;
            capture(&mut host, 1000, 700, &target.join("paper.bmp"))?;
            host.command(text::PAPER, 0)?;
            host.command(FOCUS, 0)?;
            capture(&mut host, 1000, 700, &target.join("focus.bmp"))?;
            host.command(text::PAPER, 0)?;
            capture(&mut host, 1000, 700, &target.join("focus-paper.bmp"))?;
            host.command(FOCUS, 0)?;
            host.command(THEME + Theme::Warm as u16, 0)?;
            capture(&mut host, 1000, 700, &target.join("warm-paper.bmp"))?;
            host.command(text::PAPER, 0)?;
            capture(&mut host, 1000, 700, &target.join("warm.bmp"))?;
            host.navigate(SET_STYLE + 1)?;
            capture(&mut host, 1000, 700, &target.join("warm-style.bmp"))?;
            host.navigate(SET_STYLE)?;
            host.command(THEME + Theme::MistDark as u16, 0)?;
            capture(&mut host, 1000, 700, &target.join("dark.bmp"))?;
            host.command(THEME + Theme::Light as u16, 0)?;
            host.command(INSTANT, 0)?;
            capture(&mut host, 1000, 700, &target.join("instant.bmp"))?;
            host.command(crate::toolbar::EMOJI, 0)?;
            capture(&mut host, 1000, 700, &target.join("emoji.bmp"))?;
            crate::host::format::emoji::dismiss();
            for (input, name) in [("/", "slash.bmp"), ("／标题", "slash-headings.bmp")] {
                crate::host::format::slash::sample(&mut host, input, |h| {
                    capture(h, 1000, 700, &target.join(name))
                })?;
            }
            // Undo invalidates the grid's painted hit rectangles. Flush the
            // restored story before targeting the next native cell.
            capture(&mut host, 1000, 700, &target.join("after-slash.bmp"))?;
            tables::selection_sample(&mut host, false)?;
            capture(&mut host, 1000, 700, &target.join("table-selected.bmp"))?;
            tables::selection_sample(&mut host, true)?;
            capture(&mut host, 1000, 700, &target.join("table-edit.bmp"))?;
            tables::cancel_sample(&mut host)?;
            host.command(PREVIEW, 0)?;
            capture(&mut host, 390, 720, &target.join("mobile-width.bmp"))?;
        } else if slug == "advanced" {
            let doc = host.reader.current().unwrap();
            let blocks = doc
                .elements
                .code_blocks
                .iter()
                .filter(|b| b.text.contains("flowchart") || b.text.contains("sequenceDiagram"))
                .collect::<Vec<_>>();
            assert_eq!(blocks.len(), 2);
            let normalized = body.replace("\r\n", "\n");
            let expected = normalized
                .split("~~~mermaid\n")
                .skip(1)
                .map(|s| s.split_once("~~~").unwrap().0);
            for (block, want) in blocks.iter().zip(expected) {
                let got = host
                    .view
                    .as_ref()
                    .unwrap()
                    .block_content(doc, block.range.start)
                    .unwrap();
                assert_eq!(got.replace("\r\n", "\n"), want);
            }
            tables::scroll_sample(&host)?;
            capture(&mut host, 1000, 700, &target.join("advanced-right.bmp"))?;
            let view = host.view.as_ref().unwrap();
            let doc = host.reader.current().unwrap();
            view.jump(doc, doc.headings[3].offset);
            capture(&mut host, 1000, 850, &target.join("diagrams.bmp"))?;
            host.command(INSTANT, 0)?;
            capture(&mut host, 1000, 850, &target.join("diagrams-edit.bmp"))?;
            host.command(RAW, 0)?;
            let raw = host.view.as_ref().unwrap().content()?;
            assert_eq!(raw, body.replace("\r\n", "\n").replace('\n', "\r"));
            host.command(PREVIEW, 0)?;
        }
        if matches!(slug, "empty" | "headings") {
            host.navigate(SET_STYLE + 1)?;
            capture(
                &mut host,
                1000,
                560,
                &target.join(format!("{slug}-paper.bmp")),
            )?;
            host.navigate(SET_STYLE)?;
        }
        if slug == "headings" {
            capture(&mut host, 1000, 930, &target.join("headings-full.bmp"))?;
        }
        if slug == "typography" {
            capture(&mut host, 1000, 990, &target.join("typography-full.bmp"))?;
            host.command(THEME + Theme::MistDark as u16, 0)?;
            capture(&mut host, 1000, 990, &target.join("typography-dark.bmp"))?;
            host.command(THEME + Theme::Light as u16, 0)?;
            let view = host.view.as_ref().unwrap();
            view.set_selection(7..14);
            capture(&mut host, 1000, 700, &target.join("selection.bmp"))?;
            host.command(INSTANT, 0)?;
            capture(&mut host, 1000, 990, &target.join("typography-edit.bmp"))?;
            host.view.as_ref().unwrap().set_selection(9..13);
            capture(&mut host, 1000, 700, &target.join("selection-instant.bmp"))?;
            host.command(RAW, 0)?;
            capture(&mut host, 1000, 700, &target.join("selection-raw.bmp"))?;
            host.command(PREVIEW, 0)?;
        }
        if slug == "image" {
            capture(&mut host, 1000, 940, &target.join("code.bmp"))?;
            host.command(THEME + Theme::MistDark as u16, 0)?;
            capture(&mut host, 1000, 940, &target.join("code-dark.bmp"))?;
            host.command(THEME + Theme::Light as u16, 0)?;
            host.command(INSTANT, 0)?;
            capture(&mut host, 1000, 940, &target.join("image-edit.bmp"))?;
            host.command(PREVIEW, 0)?;
            dock::notice(window, dock::Level::Normal, "已复制 Markdown 源码", "");
            dock::notice(
                window,
                dock::Level::Warning,
                "此目录没有 Markdown 文件",
                "可在上级目录中继续查找",
            );
            capture(&mut host, 1000, 700, &target.join("notices.bmp"))?;
            capture(&mut host, 390, 720, &target.join("notices-narrow.bmp"))?;
            let comparison = dir.join("外部对照.md");
            fs::write(
                &comparison,
                "# 图片与代码\r\n\r\n更新后的说明\r\n\r\n保留这段文字。",
            )
            .unwrap();
            let (_, old, new) = justmd_native::compare_file(
                &comparison,
                "# 图片与代码\r\n\r\n原来的说明\r\n\r\n保留这段文字。",
                false,
            )
            .unwrap();
            host.dock.compare(&old, &new);
            host.dock.conflict = true;
            host.tabs[host.current].notice.pending = Some(Revision::File(1));
            capture(&mut host, 1000, 700, &target.join("conflict.bmp"))?;
            assert_eq!(text::reader(window)?, host.view.as_ref().unwrap().handle());
            host.command(THEME + Theme::MistDark as u16, 0)?;
            capture(&mut host, 1000, 700, &target.join("conflict-dark.bmp"))?;
            host.dock.changed();
            capture(
                &mut host,
                1000,
                700,
                &target.join("conflict-dark-changed.bmp"),
            )?;
            host.command(THEME + Theme::Light as u16, 0)?;
            capture(&mut host, 390, 720, &target.join("conflict-narrow.bmp"))?;
            host.dock.close_comparison();
        }
        assert_eq!(fs::read_to_string(path).unwrap(), body);
    }
    Ok(())
}
