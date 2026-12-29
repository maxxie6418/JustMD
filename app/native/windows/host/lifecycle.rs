//! Isolated Windows endurance checks. The test binary never publishes recent
//! documents, registry preferences or recovery records. Run in release mode.
use super::*;
use std::{
    fs,
    path::Path,
    process::Command,
    time::{Duration, Instant},
};
use windows::core::BOOL;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentProcess() -> HANDLE;
    fn GetProcessHandleCount(process: HANDLE, count: *mut u32) -> BOOL;
}
#[link(name = "user32")]
unsafe extern "system" {
    fn GetGuiResources(process: HANDLE, flags: u32) -> u32;
}

fn resources() -> [u32; 3] {
    unsafe {
        let process = GetCurrentProcess();
        let mut handles = 0;
        assert!(GetProcessHandleCount(process, &mut handles).as_bool());
        [
            handles,
            GetGuiResources(process, 0),
            GetGuiResources(process, 1),
        ]
    }
}

fn process_time() -> Result<u64> {
    let mut times = [FILETIME::default(); 4];
    let [a, b, kernel, user] = &mut times;
    unsafe {
        windows::Win32::System::Threading::GetProcessTimes(
            GetCurrentProcess(),
            a,
            b,
            kernel,
            user,
        )?;
    }
    let ticks = |t: &FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
    Ok(ticks(kernel) + ticks(user))
}

#[test]
#[ignore = "60s Windows message queue and file watch observation"]
fn idle_minute() -> Result<()> {
    fixture(|host, _| {
        let mut paints = 0;
        let mut wakes = 0;
        let started = Instant::now();
        let cpu = process_time()?;
        let initial = resources();
        let deadline = started + Duration::from_secs(60);
        unsafe {
            while let Some(left) = deadline.checked_duration_since(Instant::now()) {
                let wait = MsgWaitForMultipleObjectsEx(
                    None,
                    left.as_millis().max(1) as u32,
                    QS_ALLINPUT,
                    MWMO_INPUTAVAILABLE,
                );
                if wait == WAIT_TIMEOUT {
                    break;
                }
                assert_ne!(wait, WAIT_FAILED);
                wakes += 1;
                let mut msg = MSG::default();
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    if msg.message == WM_PAINT {
                        paints += 1;
                    }
                    if msg.message == COMMAND {
                        host.command(msg.wParam.0 as u16, msg.lParam.0)?;
                    } else {
                        let _ = TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                }
                host.receive();
                host.poll_cache();
                while let Ok((epoch, event)) = host.worker.events.try_recv() {
                    if epoch == host.epoch {
                        host.disk_event(event)?;
                    }
                }
            }
        }
        let utilization =
            (process_time()? - cpu) as f64 / 100_000.0 / started.elapsed().as_secs_f64();
        println!(
            "Hidden idle {:?}, {utilization:.4}% of one logical CPU, wakes {wakes}, paints {paints}, {initial:?} -> {:?}",
            started.elapsed(),
            resources()
        );
        Ok(())
    })
}

fn open(host: &mut Host, path: &Path) -> Result<()> {
    host.open(path.to_owned())?;
    let start = Instant::now();
    while !host.pending.is_empty() {
        host.receive();
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "document load timeout"
        );
        std::thread::yield_now();
    }
    host.layout()?;
    assert_eq!(host.reader.current().unwrap().path(), path);
    assert!(!host.view.as_ref().unwrap().content()?.is_empty());
    // RichEdit posts layout updates and timer events. Drain these during
    // the run like the application loop instead of retaining 1000 batches.
    unsafe {
        let mut msg = MSG::default();
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            if msg.message == COMMAND {
                host.command(msg.wParam.0 as u16, msg.lParam.0)?;
            } else {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
    Ok(())
}

#[test]
fn progressive_first_page_cannot_be_saved_and_preserves_selection() -> Result<()> {
    progressive_sample(1120)
}

#[test]
#[ignore = "progressive opening and oversize guard"]
fn progressive_sizes() -> Result<()> {
    for count in [89, 908, 9071] {
        progressive_sample(count)?;
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("oversize.md");
    fs::File::create(&path)
        .unwrap()
        .set_len(justmd_native::windowed::READ_LIMIT + 1)
        .unwrap();
    let failure = ReadingDocument::open_windowed(&path, true, |_| panic!("partial oversized open"))
        .err()
        .unwrap();
    assert!(failure.contains("128 MiB"));
    Ok(())
}

fn progressive_sample(count: usize) -> Result<()> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("远航.md");
    let sample = format!(
        "# 航海日志\r\n\r\n{}完结",
        ("海岸观察，春天再次到来。".repeat(32) + "\r\n\r\n").repeat(count)
    );
    fs::write(&path, &sample).unwrap();
    with_window(|window, _| {
        let mut host = Host::new(window)?;
        let start = Instant::now();
        host.open(path.clone())?;
        while host.first_page.is_none() {
            host.receive();
            assert!(!host.pending.is_empty() && start.elapsed() < Duration::from_secs(10));
            std::thread::yield_now();
        }
        let first = start.elapsed();
        assert!(host.view.is_none() && host.reader.current().is_none() && host.tabs.is_empty());
        let page = host.first_page.as_ref().unwrap();
        assert!(!page.editable && !page.content()?.contains("完结"));
        page.set_selection(12..18);
        host.command(SAVE, 0)?;
        host.command(RAW, 0)?;
        assert!(host.view.is_none() && host.tabs.is_empty());
        while !host.pending.is_empty() {
            host.receive();
            assert!(start.elapsed() < Duration::from_secs(90));
            std::thread::yield_now();
        }
        let full = start.elapsed();
        let view = host.view.as_ref().unwrap();
        assert!(host.first_page.is_none() && !view.editable);
        assert_eq!(view.selection(), 12..18);
        if host.reader.current().unwrap().page().is_some() {
            assert!(view.len().unwrap() < 75_000);
            host.shift_page(view.handle().0 as usize, 1_000_000)?;
        }
        assert!(host.view.as_ref().unwrap().content()?.contains("完结"));
        assert_eq!(host.reader.current().unwrap().source(), sample);
        println!(
            "{} bytes, hidden RichEdit first {first:?}, full {full:?}",
            sample.len()
        );
        host.close_window()
    })?;
    assert_eq!(fs::read_to_string(&path).unwrap(), sample);
    dir.close().unwrap();
    Ok(())
}

fn fixture(body: impl FnOnce(&mut Host, &Path) -> Result<()>) -> Result<()> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("北岛.md");
    let src = include_str!("../../examples/instant.md");
    fs::write(&path, src).unwrap();
    with_window(|window, _| {
        let mut host = Host::new(window)?;
        host.multiple = true;
        host.automatic = Mode::Off;
        open(&mut host, &path)?;
        body(&mut host, &path)?;
        host.close_window()?;
        assert!(!unsafe { IsWindow(Some(window)) }.as_bool());
        Ok(())
    })?;
    assert_eq!(fs::read_to_string(&path).unwrap(), src);
    dir.close().unwrap();
    Ok(())
}

#[test]
#[ignore = "standalone child for launches_100"]
fn launch_child() -> Result<()> {
    fixture(|host, _| {
        assert!(host.view.as_ref().unwrap().content()?.contains("旧码头"));
        Ok(())
    })
}

#[test]
#[ignore = "100 fresh hidden Win32 test processes with real document open/close"]
fn launches_100() {
    use std::os::windows::process::CommandExt;
    let exe = std::env::current_exe().unwrap();
    let mut times = Vec::new();
    for _ in 0..100 {
        let start = Instant::now();
        let child = Command::new(&exe)
            .args(["--exact", "host::lifecycle::launch_child", "--ignored"])
            .creation_flags(0x08000000)
            .output()
            .unwrap();
        let log = String::from_utf8_lossy(&child.stdout);
        assert!(
            child.status.success() && log.contains("1 passed"),
            "{child:?}"
        );
        times.push(start.elapsed().as_millis());
    }
    println!("test process total milliseconds {times:?}");
    times.sort();
    println!(
        "100 hidden processes exited; median {} ms, p95 {} ms",
        times[49], times[94]
    );
}

#[test]
#[ignore = "1000 Win32 file open/close cycles, then 100 concurrent tabs"]
fn endurance() -> Result<()> {
    fixture(|host, path| {
        let dir = path.parent().unwrap();
        let file = dir.join("反复打开.md");
        let src = "# 航海日志\r\n\r\n记录 **中文** 与 📝。\r\n";
        fs::write(&file, src).unwrap();
        let start = Instant::now();
        let mut baseline = [0; 3];
        for i in 1..=1000 {
            open(host, &file)?;
            host.close_tab()?;
            assert_eq!(host.tabs.len(), 1);
            assert_eq!(host.reader.current().unwrap().path(), path);
            if i == 20 {
                baseline = resources();
            }
            if i % 100 == 0 {
                println!("cycles {i}: {:?} handles/GDI/USER", resources());
            }
        }
        println!(
            "1000 cycles in {:?}; after warmup {baseline:?}",
            start.elapsed()
        );
        assert_eq!(fs::read_to_string(&file).unwrap(), src);
        for i in 1..100 {
            let item = dir.join(format!("样本{i}.md"));
            fs::write(&item, format!("# 标题 {i}\n\n{src}")).unwrap();
            open(host, &item)?;
        }
        assert_eq!(host.tabs.len(), 100);
        println!("100 tabs: {:?}", resources());
        for i in 1..100 {
            host.switch(i)?;
            assert!(
                host.reader
                    .current()
                    .unwrap()
                    .display
                    .contains(&format!("标题 {i}"))
            );
        }
        for _ in 1..100 {
            host.close_tab()?;
        }
        assert_eq!(host.reader.current().unwrap().path(), path);
        let end = resources();
        println!("back to one tab: {end:?}");
        for i in 0..3 {
            assert!(
                end[i] <= baseline[i] + 12,
                "resource growth {baseline:?} -> {end:?}"
            );
        }
        Ok(())
    })
}

#[test]
fn reopen_retains_each_documents_last_manual_mode() -> Result<()> {
    positions::clear();
    fixture(|host, path| {
        let other = path.with_file_name("第二份.md");
        fs::write(&other, "# 第二份\n\n原样保留\n").unwrap();
        host.multiple = false;
        host.command(RAW, 0)?;
        assert_eq!(positions::opening(path), RAW);
        open(host, &other)?;
        host.command(INSTANT, 0)?;
        assert_eq!(positions::opening(&other), INSTANT);
        open(host, path)?;
        let view = host.view.as_ref().unwrap();
        assert!(view.source() && !view.instant());
        host.command(PREVIEW, 0)?;
        assert_eq!(positions::opening(path), PREVIEW);
        open(host, &other)?;
        assert!(host.view.as_ref().unwrap().instant());
        open(host, path)?;
        assert!(!host.view.as_ref().unwrap().source());
        assert!(!positions::instant(path));
        assert_eq!(fs::read_to_string(other).unwrap(), "# 第二份\n\n原样保留\n");
        Ok(())
    })
}

#[test]
#[ignore = "visible native windows, sends Page Down and checks 120 open/close cycles"]
fn visible_reader_navigation_and_release() -> Result<()> {
    fixture(|host, path| {
        let long = path.with_file_name("滚动.md");
        fs::write(
            &long,
            "# 长文\n\n".to_owned() + &"首行中文正文需要可见。\n\n".repeat(120),
        )
        .unwrap();
        unsafe {
            SetWindowPos(
                host.window,
                None,
                0,
                0,
                1000,
                700,
                SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW,
            )?;
        }
        open(host, &long)?;
        let view = host.view.as_ref().unwrap();
        let doc = host.reader.current().unwrap();
        let first = view.top(doc);
        unsafe {
            SendMessageW(host.window, WM_KEYDOWN, Some(WPARAM(0x22)), None);
        }
        assert!(view.top(doc) > first, "Page Down must navigate the reader");
        unsafe {
            SendMessageW(view.handle(), WM_MOUSEWHEEL, Some(WPARAM(120 << 16)), None);
        }
        let mut baseline = [0; 3];
        for i in 1..=120 {
            host.close_tab()?;
            open(host, &long)?;
            if i == 20 {
                baseline = resources();
            }
        }
        host.close_tab()?;
        let end = resources();
        println!("Visible 120 opens: {baseline:?} -> {end:?}");
        for i in 0..3 {
            assert!(
                end[i] <= baseline[i] + 12,
                "visible growth {baseline:?} -> {end:?}"
            );
        }
        Ok(())
    })
}
