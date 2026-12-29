//! Exercise the About card, manual click, worker, timer and second-click
//! handoff. The test binary has no path from this module to ShellExecute.
use super::*;

type Fetch = fn() -> Payload;
struct Probe {
    window: HWND,
    fetch: Fetch,
    starts: usize,
    opened: Vec<String>,
}
thread_local! { static PROBE: RefCell<Option<Probe>> = const {RefCell::new(None)}; }

fn inactive() -> Error {
    Error::new(E_FAIL, "测试窗口未启用更新验证。")
}
pub(super) fn provider(window: HWND) -> Result<Fetch> {
    PROBE.with_borrow_mut(|probe| {
        let probe = probe
            .as_mut()
            .filter(|p| p.window == window)
            .ok_or_else(inactive)?;
        probe.starts += 1;
        Ok(probe.fetch)
    })
}
pub(super) fn record(window: HWND, portable: Portable) -> Result<()> {
    PROBE.with_borrow_mut(|probe| {
        let probe = probe
            .as_mut()
            .filter(|p| p.window == window)
            .ok_or_else(inactive)?;
        probe.opened.push(portable.0);
        Ok(())
    })
}

const EXPECTED: &str = "https://github.com/maxxie6418/JustMD/releases/download/native-v9999.0.0/justmd-native-windows-9999.0.0-x64.exe";

fn fixture() -> Payload {
    serde_json::to_vec(&serde_json::json!([
        {"draft":false,"tag_name":"native-v9999.0.0","body":"隔离验证的模拟发行说明","assets":[
            {"name":"justmd-native-windows-9999.0.0-x64.exe","state":"uploaded","size":100,"browser_download_url":EXPECTED}
        ]},
        {"draft":false,"tag_name":"v0.7.11","assets":[
            {"name":"JustMD_0.7.11_x64-portable.exe","state":"uploaded","size":100,
            "browser_download_url":"https://github.com/maxxie6418/JustMD/releases/download/v0.7.11/JustMD_0.7.11_x64-portable.exe"}
        ]}
    ])).map_err(|_|Failure::Format)
}

fn no_update() -> Payload {
    let current = env!("CARGO_PKG_VERSION");
    let link = format!("{DOWNLOAD}/native-v{current}/justmd-native-windows-x64.exe");
    serde_json::to_vec(&serde_json::json!([
        {"draft":false,"tag_name":format!("native-v{current}"),"assets":[
            {"name":"justmd-native-windows-x64.exe","state":"uploaded","size":100,"browser_download_url":link}
        ]},
        {"draft":false,"tag_name":"v0.7.11","assets":[
            {"name":"JustMD_0.7.11_x64-portable.exe","state":"uploaded","size":100,
            "browser_download_url":"https://github.com/maxxie6418/JustMD/releases/download/v0.7.11/JustMD_0.7.11_x64-portable.exe"}
        ]}
    ])).map_err(|_|Failure::Format)
}

fn exhausted() -> Payload {
    Response {
        status: 403,
        remaining: Some(0),
        retry: Some(60),
        reset: None,
        body: Vec::new(),
    }
    .decode()
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Case {
    Official,
    Limited,
    NoUpdate,
    Available,
    Handoff,
}

fn click(host: &mut Host, kind: u32) -> Result<()> {
    let card = visible(host.window, INFO_CARD).expect("about card should be present");
    let mut bounds = RECT::default();
    let dpi = unsafe {
        GetWindowRect(card, &mut bounds)?;
        GetDpiForWindow(card).max(96) as i32
    };
    let target = zone(CHECK, (bounds.right - bounds.left) * 96 / dpi);
    let pt = POINT {
        x: bounds.left + (target.left + target.right) * dpi / 192,
        y: bounds.top + (target.top + target.bottom) * dpi / 192,
    };
    assert!(host.navigation_message(&MSG {
        hwnd: card,
        message: kind,
        pt,
        ..Default::default()
    })?);
    Ok(())
}

fn exercise(case: Case) -> Result<()> {
    let fetch: Fetch = match case {
        Case::Official => {
            // A normal --include-ignored sweep stays offline even when a
            // previous developer shell still has the opt-in variable set.
            if std::env::args_os().any(|arg| arg == "--include-ignored")
                || chrome::isolated_area("JUSTMD_TEST_RELEASES").is_none()
            {
                eprintln!(
                    "Live metadata check skipped. Explicitly run official_release_metadata_by_manual_action with --ignored."
                );
                return Ok(());
            }
            request
        }
        Case::Limited => exhausted,
        Case::NoUpdate => no_update,
        Case::Available | Case::Handoff => fixture,
    };
    if case != Case::Official {
        let _ = chrome::verification_area();
        eprintln!("Offline update fixture {case:?}. No network request or browser.");
    }
    with_window(|window, _| {
        let mut host = Host::new(window)?;
        host.prefs = Preferences::default();
        host.recent = Recent::default();
        PROBE.set(Some(Probe {
            window,
            fetch,
            starts: 0,
            opened: Vec::new(),
        }));
        RESULT.set(State::Idle);
        host.command(ABOUT, 0)?;
        assert_eq!(RESULT.with_borrow(State::button), "检查更新");
        PROBE.with_borrow(|p| assert_eq!(p.as_ref().unwrap().starts, 0));

        click(&mut host, WM_LBUTTONDOWN)?;
        click(&mut host, WM_LBUTTONUP)?;
        assert_eq!(RESULT.with_borrow(State::button), "检查中…");
        // Hold over the old disabled button across the result transition.
        click(&mut host, WM_LBUTTONDOWN)?;
        let started = Instant::now();
        while RESULT.with_borrow(|s| matches!(s, State::Checking(..))) {
            assert!(
                started.elapsed() < Duration::from_secs(27),
                "update timer stalled"
            );
            std::thread::sleep(Duration::from_millis(20));
            assert!(host.navigation_message(&MSG {
                hwnd: window,
                message: WM_TIMER,
                wParam: WPARAM(TIMER),
                ..Default::default()
            })?);
        }
        click(&mut host, WM_LBUTTONUP)?;
        PROBE.with_borrow(|p| {
            let p = p.as_ref().unwrap();
            assert_eq!(p.starts, 1);
            assert!(
                p.opened.is_empty(),
                "checking alone must not fetch an executable"
            );
        });
        match case {
            Case::Official => RESULT.with_borrow(|s| match s {
                State::Current => {
                    eprintln!("Official check completed, no newer native Windows x64 release")
                }
                State::Available { version, .. } => eprintln!(
                    "Official check completed, native Windows x64 release {version} available"
                ),
                State::Failed(reason @ Failure::Limited { .. }) => panic!(
                    "LIVE RATE LIMITED. No version determination. No retry or download. {}",
                    reason.reason()
                ),
                State::Failed(reason) => panic!(
                    "Official release metadata check failed: {}",
                    reason.reason()
                ),
                _ => panic!("Official release metadata check failed: {}", s.button()),
            }),
            Case::Limited => {
                RESULT.with_borrow(|s| {
                    assert!(s.disabled());
                    assert_eq!(s.on_click(), Intent::Wait);
                    assert_eq!(s.button(), "请求受限");
                });
                click(&mut host, WM_LBUTTONDOWN)?;
                click(&mut host, WM_LBUTTONUP)?;
                PROBE.with_borrow(|p| {
                    let p = p.as_ref().unwrap();
                    assert_eq!(p.starts, 1);
                    assert!(p.opened.is_empty());
                });
            }
            Case::NoUpdate => {
                assert!(RESULT.with_borrow(|s| matches!(s, State::Current)));
                assert_eq!(RESULT.with_borrow(State::button), "已是最新版本");
                assert!(!actions(ABOUT).contains(&NOTES));
            }
            Case::Available | Case::Handoff => {
                assert_eq!(RESULT.with_borrow(State::button), "下载更新");
                assert!(actions(ABOUT).contains(&NOTES));
                assert!(RESULT.with_borrow(
                    |s| matches!(s,State::Available{version,..} if version=="v9999.0.0")
                ));
                if case == Case::Handoff {
                    click(&mut host, WM_LBUTTONDOWN)?;
                    click(&mut host, WM_LBUTTONUP)?;
                    PROBE.with_borrow(|p| {
                        let p = p.as_ref().unwrap();
                        assert_eq!(p.starts, 1);
                        assert_eq!(p.opened.as_slice(), [EXPECTED]);
                    });
                }
            }
        }
        host.command(ABOUT, 0)?;
        assert!(!open());
        PROBE.set(None);
        RESULT.set(State::Idle);
        Ok(())
    })
}

#[test]
#[ignore = "explicit JUSTMD_TEST_RELEASES=1 on verify_secondary.py; public metadata only"]
fn official_release_metadata_by_manual_action() -> Result<()> {
    exercise(Case::Official)
}

#[test]
#[ignore = "verify_secondary.py; offline, recorded API rate limit"]
fn manual_update_offline_rate_limited_does_not_retry() -> Result<()> {
    exercise(Case::Limited)
}

#[test]
#[ignore = "verify_secondary.py; offline, current native preview and classic Tauri portable"]
fn manual_update_offline_no_newer_native_asset() -> Result<()> {
    exercise(Case::NoUpdate)
}

#[test]
#[ignore = "verify_secondary.py; offline, available release does not open a URL"]
fn manual_update_offline_native_available_without_download() -> Result<()> {
    exercise(Case::Available)
}

#[test]
#[ignore = "verify_secondary.py; all metadata and browser handoff stay local"]
fn manual_update_download_is_recorded_only_on_second_click() -> Result<()> {
    exercise(Case::Handoff)
}
