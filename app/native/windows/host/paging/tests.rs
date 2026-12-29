use super::*;
use crate::find::Find;
use std::{
    fs,
    io::Write,
    time::{Duration, Instant},
};
use windows::Win32::UI::Controls::{Dialogs::FR_WHOLEWORD, EM_LINESCROLL};

fn open(host: &mut Host, path: &std::path::Path) -> Result<()> {
    host.open(path.to_owned())?;
    let start = Instant::now();
    let mut first = None;
    while !host.pending.is_empty() {
        host.receive();
        if host.first_page.is_some() && first.is_none() {
            first = Some(start.elapsed());
        }
        assert!(start.elapsed() < Duration::from_secs(60));
        std::thread::yield_now();
    }
    host.layout()?;
    assert_eq!(host.reader.current().unwrap().path(), path);
    println!(
        "reading {:?} first {:?}, indexed {:?}, control {} UTF16",
        path.file_name().unwrap(),
        first,
        start.elapsed(),
        host.view.as_ref().unwrap().len().unwrap()
    );
    Ok(())
}

fn file(path: &std::path::Path, size: usize) {
    let mut out = std::io::BufWriter::new(fs::File::create_new(path).unwrap());
    let mut written = 0;
    let head = "\u{feff}# 北岛航行日志\r\n\r\n";
    out.write_all(head.as_bytes()).unwrap();
    written += head.len();
    let tail = "\r\n\r\n## 返航\r\n\r\n唯一终点 🔭 记录完成\r\n";
    let line =
        "海岸观察，今天风向稳定。远处浪花翻涌，船尾的海鸟缓缓飞回岛上。".repeat(8) + "\r\n\r\n";
    for i in 0..100 {
        let section = format!("## 观测区 {i:02}\r\n\r\n第 {i:02} 号记录 · Beacon\r\n\r\n");
        out.write_all(section.as_bytes()).unwrap();
        written += section.len();
        while written + line.len() <= size * (i + 1) / 100 - tail.len() {
            out.write_all(line.as_bytes()).unwrap();
            written += line.len();
        }
    }
    out.write_all(&vec![b' '; size - written - tail.len()])
        .unwrap();
    out.write_all(tail.as_bytes()).unwrap();
    out.flush().unwrap();
    assert_eq!(fs::metadata(path).unwrap().len(), size as u64);
}

fn memory(label: &str) -> usize {
    #[repr(C)]
    #[derive(Default)]
    struct Counters {
        size: u32,
        faults: u32,
        peak: usize,
        working: usize,
        quota: [usize; 6],
        private: usize,
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn K32GetProcessMemoryInfo(handle: isize, counters: *mut Counters, size: u32) -> i32;
    }
    let mut c = Counters {
        size: size_of::<Counters>() as u32,
        ..Default::default()
    };
    assert_ne!(
        unsafe { K32GetProcessMemoryInfo(-1, &raw mut c, c.size) },
        0
    );
    println!(
        "{label}: working={} KiB private={} KiB peak working={} KiB",
        c.working / 1024,
        c.private / 1024,
        c.peak / 1024
    );
    c.private
}

fn top(host: &Host) -> usize {
    let view = host.view.as_ref().unwrap();
    let doc = host.reader.current().unwrap();
    doc.full_byte(view.top(doc), false).unwrap()
}

fn scan(host: &mut Host, find: &mut Find, term: &str, label: &str) -> Result<()> {
    let start = Instant::now();
    let view = host.view.as_ref().unwrap();
    view.search_origin.set(Some(
        view.absolute_selection(host.reader.current().unwrap()),
    ));
    find.open(view, term.encode_utf16().chain([0]).collect());
    loop {
        let view = host.view.as_ref().unwrap();
        let pending = find.scan(view);
        if let Some(range) = view.pending_hit.take() {
            host.seek_page(range, None)?;
        }
        if !pending {
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(20));
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(find.label(), label);
    println!("full search {term} {} {:?}", find.label(), start.elapsed());
    Ok(())
}

#[test]
fn window_moves_keep_the_top_line_and_full_edit_buffer() -> Result<()> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("1MiB.md");
    file(&path, 1024 * 1024);
    let disk = fs::read(&path).unwrap();
    with_window(|window, _| {
        let mut host = Host::new(window)?;
        host.automatic = Mode::Off;
        open(&mut host, &path)?;
        host.seek_heading(51)?;
        let doc = host.reader.current().unwrap();
        assert_eq!(doc.headings.len(), 102);
        assert!(doc.display.contains("第 50 号记录"));
        let view = host.view.as_ref().unwrap();
        let hwnd = view.handle();
        for _ in 0..80 {
            unsafe {
                SendMessageW(hwnd, EM_LINESCROLL, None, Some(LPARAM(12)));
            }
            if doc.page().unwrap().needs_shift(top(&host)) {
                break;
            }
        }
        let before = top(&host);
        println!(
            "boundary before={} local_top={} y={} range={:?} needs_shift={}",
            before,
            view.top(doc),
            view.anchor_y(),
            doc.page().unwrap().range(),
            doc.page().unwrap().needs_shift(before)
        );
        let y = view.anchor_y();
        host.shift_page(hwnd.0 as usize, -1)?;
        let moved = host.view.as_ref().unwrap();
        assert_ne!(hwnd, moved.handle());
        assert_eq!(top(&host), before);
        assert!((moved.anchor_y() - y).abs() <= 1);
        let src = host.reader.current().unwrap().page().unwrap().text();
        let at = src.find("唯一终点").unwrap();
        host.seek_page(at..at + 12, None)?;
        assert_eq!(
            host.view.as_ref().unwrap().selected_query().unwrap(),
            "唯一终点"
        );
        host.command(RAW, 0)?;
        let view = host.view.as_ref().unwrap();
        assert!(view.editable && view.source());
        assert_eq!(view.selected_query().unwrap(), "唯一终点");
        assert!(view.content()?.starts_with("# 北岛航行日志"));
        assert!(view.content()?.contains("记录完成"));
        assert_eq!(
            host.reader.current().unwrap().source().as_bytes(),
            &disk[3..]
        );
        let editor = view.handle();
        host.command(PREVIEW, 0)?;
        assert!(host.reader.current().unwrap().page().is_some());
        assert_eq!(
            host.view.as_ref().unwrap().selected_query().unwrap(),
            "唯一终点"
        );
        host.command(RAW, 0)?;
        assert_eq!(host.view.as_ref().unwrap().handle(), editor);
        assert_eq!(
            host.view.as_ref().unwrap().selected_query().unwrap(),
            "唯一终点"
        );
        host.close_window()
    })?;
    assert_eq!(fs::read(path).unwrap(), disk);
    Ok(())
}

#[test]
#[ignore = "100 MiB Windows viewport endurance and private PrintWindow samples"]
fn windowed_hundred_mib() -> Result<()> {
    if test_area().is_none() {
        return Err(Error::new(E_FAIL, "需副屏隔离运行"));
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("北岛航行日志.md");
    let output = std::env::temp_dir().join(format!("JustMD-pages-{}", std::process::id()));
    fs::create_dir(&output).unwrap();
    let size = 100 * 1024 * 1024;
    file(&path, size);
    positions::clear();
    with_window(|window, _| {
        let mut host = Host::new(window)?;
        host.automatic = Mode::Off;
        host.multiple = false;
        memory("baseline");
        open(&mut host, &path)?;
        let capture = |host: &mut Host, name: &str| {
            navigation::capture::capture(host, 1000, 700, &output.join(name))
        };
        let doc = host.reader.current().unwrap();
        let revision = doc.revision;
        let page = doc.page().unwrap().clone();
        assert_eq!(page.text().len(), size - 3);
        assert!(!page.can_edit());
        assert_eq!(doc.headings.len(), 102);
        println!(
            "{} bytes, {} blocks, {} headings",
            page.text().len(),
            page.blocks(),
            doc.headings.len()
        );
        capture(&mut host, "start.bmp")?;
        memory("first window");
        let mut peak = 0;
        let mut durations = Vec::new();
        for i in (1..=100).chain((1..=100).rev()) {
            let start = Instant::now();
            host.seek_heading(i)?;
            durations.push(start.elapsed().as_micros());
            let view = host.view.as_ref().unwrap();
            peak = peak.max(view.len().unwrap());
            assert!(view.content()?.contains(&format!("第 {:02} 号记录", i - 1)));
            if i == 51 && durations.len() == 51 {
                capture(&mut host, "middle.bmp")?;
            }
        }
        durations.sort();
        println!(
            "200 jumps, median {} us, p95 {} us, peak {} UTF16",
            durations[99], durations[189], peak
        );
        assert!(peak < 72 * 1024);
        memory("200 jumps");
        let mut find = Find::default();
        find.flags = FR_WHOLEWORD;
        scan(&mut host, &mut find, "beacon", "1 / 100")?;
        let view = host.view.as_ref().unwrap();
        find.advance(view, false);
        host.seek_page(view.pending_hit.take().unwrap(), None)?;
        assert!(
            host.view
                .as_ref()
                .unwrap()
                .content()?
                .contains("第 99 号记录")
        );
        let mut unique = Find::default();
        scan(&mut host, &mut unique, "唯一终点", "1 / 1")?;
        assert_eq!(
            host.view.as_ref().unwrap().selected_query().unwrap(),
            "唯一终点"
        );
        capture(&mut host, "end.bmp")?;
        let start = page.text().find("第 48 号记录").unwrap();
        let end = page.text().find("第 51 号记录").unwrap();
        host.seek_page(start..end, None)?;
        let copied = host.view.as_ref().unwrap().carried_text().unwrap();
        assert!(copied.starts_with("第 48 号记录"));
        assert_eq!(copied.matches("Beacon").count(), 3);
        assert!(!copied.contains("第 51 号记录"));
        drop(copied);
        let view = host.view.as_ref().unwrap();
        view.set_selection(0..0);
        assert!(view.carried_text().is_none());
        drop(unique);
        drop(find);
        host.command(SAVE, 0)?;
        host.command(RAW, 0)?;
        assert!(!host.view.as_ref().unwrap().editable);
        host.seek_heading(73)?;
        let at = top(&host);
        assert!(at > size * 70 / 100);
        host.remember_visible();
        assert_eq!(
            positions::resume_byte(host.reader.current().unwrap()),
            Some(at)
        );
        let other = dir.path().join("短文.md");
        fs::write(&other, "# 换文档").unwrap();
        drop(page);
        let active = memory("before replacing");
        open(&mut host, &other)?;
        let released = memory("after replacing");
        assert!(
            released + size * 3 / 4 < active,
            "snapshot retained after close"
        );
        open(&mut host, &path)?;
        assert_eq!(top(&host), at);
        assert_eq!(host.reader.current().unwrap().revision, revision);
        assert_eq!(file_revision(&path).unwrap(), revision);
        host.close_window()
    })
}

#[test]
fn wheel_and_endpoints_move_across_windows() -> Result<()> {
    if test_area().is_none() {
        return Err(Error::new(E_FAIL, "需副屏隔离运行"));
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("连续阅读.md");
    file(&path, 1024 * 1024);
    with_window(|window, _| {
        let mut host = Host::new(window)?;
        host.automatic = Mode::Off;
        open(&mut host, &path)?;
        host.seek_heading(51)?;
        let anchor = host
            .view
            .as_ref()
            .unwrap()
            .absolute_selection(host.reader.current().unwrap())
            .start;
        for down in [true, false] {
            let mut swaps = 0;
            let mut bytes = top(&host);
            for _ in 0..160 {
                let edit = host.view.as_ref().unwrap().handle();
                let wheel = if down { -120i16 } else { 120i16 };
                unsafe {
                    SendMessageW(
                        edit,
                        WM_MOUSEWHEEL,
                        Some(WPARAM((wheel as u16 as usize) << 16)),
                        None,
                    );
                }
                let mut msg = MSG::default();
                assert!(
                    unsafe {
                        PeekMessageW(&mut msg, Some(window), PAGE_SCROLL, PAGE_SCROLL, PM_REMOVE)
                    }
                    .as_bool()
                );
                let before = top(&host);
                host.shift_page(msg.wParam.0, msg.lParam.0)?;
                let now = top(&host);
                assert_eq!(before, now);
                assert!(
                    if down { now >= bytes } else { now <= bytes },
                    "{bytes} -> {now}"
                );
                if edit != host.view.as_ref().unwrap().handle() {
                    swaps += 1;
                }
                bytes = now;
                if swaps >= 3 {
                    break;
                }
            }
            println!("wheel down={down}, window changes {swaps}, byte {bytes}");
            assert!(swaps >= 3);
            if down {
                let edit = host.view.as_ref().unwrap().handle();
                unsafe {
                    SendMessageW(
                        edit,
                        WM_LBUTTONDOWN,
                        Some(WPARAM(4)),
                        Some(LPARAM((155 << 16) | 240)),
                    );
                }
                let mut msg = MSG::default();
                assert!(
                    unsafe {
                        PeekMessageW(&mut msg, Some(window), PAGE_SELECT, PAGE_SELECT, PM_REMOVE)
                    }
                    .as_bool()
                );
                host.extend_page_selection(msg.wParam.0, msg.lParam.0 as usize)?;
                let view = host.view.as_ref().unwrap();
                let all = view.extended_range().unwrap();
                assert_eq!(all.start, anchor);
                assert!(all.len() > 24000);
                assert!(view.carried_text().unwrap().contains("第 51 号记录"));
                view.select_all();
                let page = host.reader.current().unwrap().page().unwrap();
                assert_eq!(
                    page.selected_characters(view.extended_range().unwrap()),
                    page.characters()
                );
                view.set_selection(0..0);
            }
        }
        for key in [0x23, 0x24] {
            let edit = host.view.as_ref().unwrap().handle();
            unsafe {
                SendMessageW(edit, WM_KEYDOWN, Some(WPARAM(key)), None);
            }
            let mut msg = MSG::default();
            assert!(
                unsafe {
                    PeekMessageW(&mut msg, Some(window), PAGE_SCROLL, PAGE_SCROLL, PM_REMOVE)
                }
                .as_bool()
            );
            host.shift_page(msg.wParam.0, msg.lParam.0)?;
            assert!(
                if key == 0x23 {
                    top(&host) > 900_000
                } else {
                    top(&host) < 64
                },
                "top={}",
                top(&host)
            );
        }
        host.close_window()
    })
}

mod objects;

#[test]
#[ignore = "20 isolated native windows per size, warm file cache"]
fn warm_sizes() -> Result<()> {
    use windows::Win32::Graphics::Gdi::{
        GdiFlush, RDW_ALLCHILDREN, RDW_INVALIDATE, RDW_UPDATENOW, RedrawWindow,
    };
    let area = test_area().ok_or_else(|| Error::new(E_FAIL, "需副屏隔离运行"))?;
    let dir = tempfile::tempdir().unwrap();
    for mib in [1, 10, 100] {
        let path = dir.path().join(format!("{mib}MiB.md"));
        file(&path, mib * 1024 * 1024);
        let mut samples = vec![];
        for _ in 0..20 {
            positions::clear();
            with_window(|window, _| {
                let mut host = Host::new(window)?;
                host.automatic = Mode::Off;
                unsafe {
                    SetWindowPos(
                        window,
                        None,
                        area.left + 8,
                        area.top + 8,
                        1000,
                        700,
                        SWP_NOZORDER | SWP_NOACTIVATE,
                    )?;
                }
                let paint = || unsafe {
                    SetWindowPos(
                        window,
                        None,
                        0,
                        0,
                        0,
                        0,
                        SWP_NOSIZE | SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                    )?;
                    let _ = RedrawWindow(
                        Some(window),
                        None,
                        None,
                        RDW_INVALIDATE | RDW_ALLCHILDREN | RDW_UPDATENOW,
                    );
                    let _ = GdiFlush();
                    Ok::<_, Error>(())
                };
                let start = Instant::now();
                host.open(path.clone())?;
                let mut first = None;
                while !host.pending.is_empty() {
                    host.receive();
                    if first.is_none()
                        && let Some(part) = host.first_page.as_ref()
                    {
                        paint()?;
                        first = Some(start.elapsed());
                        assert!(part.content()?.contains("北岛航行日志"));
                    }
                    assert!(start.elapsed() < Duration::from_secs(30));
                    std::thread::sleep(Duration::from_millis(1));
                }
                host.layout()?;
                paint()?;
                let full = start.elapsed();
                let view = host.view.as_ref().unwrap();
                assert!(view.content()?.contains("北岛航行日志"));
                assert!(view.len().unwrap() < 72 * 1024);
                samples.push((first.unwrap_or(full).as_micros(), full.as_micros()));
                host.close_window()
            })?;
        }
        println!("{mib} MiB warm (first, full) us {samples:?}");
        samples.sort_unstable();
        let (p50, p95) = (samples[9].0, samples[18].0);
        samples.sort_unstable_by_key(|s| s.1);
        println!(
            "{mib} MiB first p50 {p50} p95 {p95} us, full p50 {} p95 {} us",
            samples[9].1, samples[18].1
        );
    }
    Ok(())
}
