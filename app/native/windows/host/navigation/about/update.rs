//! A manual check for the native Windows preview only. The classic Tauri
//! application's release tags share this repository, but not this channel.
//! Build the browser target locally, then compare it byte-for-byte with
//! the published URL. This process never fetches or runs an executable.
use super::*;
use std::{
    ffi::c_void,
    sync::mpsc::{self, Receiver, TryRecvError},
    time::{Duration, Instant},
};
use windows::Win32::Networking::WinHttp::*;
use windows::core::PCWSTR;
#[cfg(test)]
mod check;

const MAX_BYTES: usize = 2 * 1024 * 1024;
const TIMER: usize = 0x5277;
type Check = std::result::Result<Option<Release>, Failure>;
type Payload = std::result::Result<Vec<u8>, Failure>;
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Failure {
    Network,
    Format,
    Http(u32),
    Limited { started: Instant, delay: Duration },
}
impl Failure {
    fn waiting(self) -> bool {
        matches!(self,Self::Limited{started,delay} if started.elapsed()<delay)
    }
    pub(super) fn reason(self) -> String {
        match self {
            Self::Network => "无法连接更新服务".into(),
            Self::Format => "版本信息无效".into(),
            Self::Http(403) => "访问被拒绝（HTTP 403）".into(),
            Self::Http(code) => format!("更新服务返回 HTTP {code}"),
            Self::Limited { started, delay } => {
                let left = delay
                    .saturating_sub(started.elapsed())
                    .as_millis()
                    .div_ceil(1000);
                if left == 0 {
                    "可重新检查更新".into()
                } else if left < 60 {
                    format!("请在 {left} 秒后重试")
                } else {
                    format!("请在约 {} 分钟后重试", left.div_ceil(60))
                }
            }
        }
    }
}
const DOWNLOAD: &str = "https://github.com/maxxie6418/JustMD/releases/download";

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Portable(String);

impl Portable {
    // Require an explicit x64 designation. Neither a Tauri portable EXE nor
    // the unqualified local cargo build name identifies this distribution.
    fn for_release(tag: &str, version: [u32; 3], assets: &[serde_json::Value]) -> Option<Self> {
        let [a, b, c] = version;
        let named = format!("justmd-native-windows-{a}.{b}.{c}-x64.exe");
        for expected in [named.as_str(), "justmd-native-windows-x64.exe"] {
            for asset in assets {
                let Some(name) = asset["name"].as_str() else {
                    continue;
                };
                if !name.eq_ignore_ascii_case(expected)
                    || asset["state"] != "uploaded"
                    || asset["size"].as_u64().unwrap_or_default() == 0
                {
                    continue;
                }
                let url = format!("{DOWNLOAD}/{tag}/{name}");
                if asset["browser_download_url"].as_str() == Some(url.as_str()) {
                    return Some(Self(url));
                }
            }
        }
        None
    }
}

#[derive(Debug, PartialEq)]
pub(super) struct Release {
    version: [u32; 3],
    portable: Portable,
    notes: String,
}

#[derive(Default)]
pub(super) enum State {
    #[default]
    Idle,
    Checking(Receiver<Check>, Instant),
    Current,
    Available {
        portable: Portable,
        version: String,
        notes: String,
    },
    Failed(Failure),
}

thread_local! {pub(super) static RESULT:RefCell<State>=const {RefCell::new(State::Idle)};}
impl State {
    pub(super) fn button(&self) -> &'static str {
        match self {
            Self::Idle => "检查更新",
            Self::Checking(..) => "检查中…",
            Self::Current => "已是最新版本",
            Self::Available { .. } => "下载更新",
            Self::Failed(reason) if reason.waiting() => "请求受限",
            Self::Failed(_) => "检查失败，重试",
        }
    }
    pub(super) fn notes(&self) -> Option<&str> {
        match self {
            Self::Available { notes, .. } if !notes.is_empty() => Some(notes.as_str()),
            _ => None,
        }
    }
    fn completed(check: Check) -> Self {
        match check {
            Ok(Some(Release {
                version: [a, b, c],
                portable,
                notes,
            })) => Self::Available {
                portable,
                version: format!("v{a}.{b}.{c}"),
                notes,
            },
            Ok(None) => Self::Current,
            Err(reason) => Self::Failed(reason),
        }
    }
    pub(super) fn disabled(&self) -> bool {
        matches!(self, Self::Checking(..))
            || matches!(self,Self::Failed(reason) if reason.waiting())
    }
    fn on_click(&self) -> Intent {
        match self {
            _ if self.disabled() => Intent::Wait,
            Self::Available { portable, .. } => Intent::Open(portable.clone()),
            _ => Intent::Check,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Intent {
    Check,
    Wait,
    Open(Portable),
}

fn version(input: &str) -> Option<[u32; 3]> {
    let mut nums = input.split('.');
    let mut out = [0; 3];
    for n in &mut out {
        let digits = nums.next()?;
        if digits.len() > 4
            || digits.len() > 1 && digits.starts_with('0')
            || !digits.bytes().all(|b| b.is_ascii_digit())
        {
            return None;
        }
        *n = digits.parse().ok()?;
    }
    nums.next().is_none().then_some(out)
}
fn latest(data: &[u8], current: &str) -> Check {
    let installed = version(current).ok_or(Failure::Format)?;
    let payload: serde_json::Value = serde_json::from_slice(data).map_err(|_| Failure::Format)?;
    Ok(payload
        .as_array()
        .ok_or(Failure::Format)?
        .iter()
        .filter_map(|item| {
            if item["draft"].as_bool()? {
                return None;
            }
            let tag = item["tag_name"].as_str()?;
            let name = tag.strip_prefix("native-").unwrap_or(tag);
            let release = version(name.strip_prefix('v').unwrap_or(name))?;
            if release <= installed {
                return None;
            }
            let portable = Portable::for_release(tag, release, item["assets"].as_array()?)?;
            let notes = item["body"]
                .as_str()
                .unwrap_or("")
                .chars()
                .filter(|c| !c.is_control() || *c == '\n')
                .take(65_536)
                .collect::<String>();
            Some(Release {
                version: release,
                portable,
                notes: notes.trim().to_owned(),
            })
        })
        .max_by_key(|r| r.version))
}

// Keep all network handles local to the worker and release in reverse order.
struct Http(*mut c_void);
impl Http {
    fn new(ptr: *mut c_void) -> Option<Self> {
        (!ptr.is_null()).then_some(Self(ptr))
    }
}
impl Drop for Http {
    fn drop(&mut self) {
        unsafe {
            let _ = WinHttpCloseHandle(self.0);
        }
    }
}
fn number(request: &Http, header: PCWSTR) -> Option<u64> {
    let mut units = [0u16; 48];
    let mut n = size_of_val(&units) as u32;
    unsafe {
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_CUSTOM,
            header,
            Some(units.as_mut_ptr().cast()),
            &mut n,
            std::ptr::null_mut(),
        )
        .ok()?;
    }
    String::from_utf16(&units[..n as usize / 2])
        .ok()?
        .trim_end_matches('\0')
        .trim()
        .parse()
        .ok()
}
struct Response {
    status: u32,
    remaining: Option<u64>,
    retry: Option<u64>,
    reset: Option<u64>,
    body: Vec<u8>,
}
impl Response {
    fn decode(self) -> Payload {
        if self.status == 200 {
            return Ok(self.body);
        }
        let message = serde_json::from_slice::<serde_json::Value>(&self.body)
            .ok()
            .and_then(|json| json["message"].as_str().map(str::to_ascii_lowercase));
        let limited = self.status == 429
            || self.status == 403
                && (self.remaining == Some(0)
                    || self.retry.is_some()
                    || message.as_deref().is_some_and(|s| s.contains("rate limit")));
        if limited {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs();
            let wait = self
                .retry
                .or_else(|| self.reset?.checked_sub(now))
                .unwrap_or(60)
                .max(1);
            return Err(Failure::Limited {
                started: Instant::now(),
                delay: Duration::from_secs(wait),
            });
        }
        Err(Failure::Http(self.status))
    }
}
fn request() -> Payload {
    let reply = response().ok_or(Failure::Network)?;
    // Only the live request may produce this diagnostic. Never log response
    // text, addresses or arbitrary server headers, including in the test log.
    #[cfg(test)]
    eprintln!(
        "LIVE GitHub releases HTTP {}: remaining={:?}, reset UTC epoch={:?}, retry seconds={:?}",
        reply.status, reply.remaining, reply.reset, reply.retry
    );
    reply.decode()
}
fn response() -> Option<Response> {
    let started = Instant::now();
    unsafe {
        let session = Http::new(WinHttpOpen(
            &HSTRING::from(concat!("JustMD-native-Windows/", env!("CARGO_PKG_VERSION"))),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            None,
            None,
            0,
        ))?;
        WinHttpSetTimeouts(session.0, 5000, 5000, 5000, 5000).ok()?;
        let connect = Http::new(WinHttpConnect(session.0, w!("api.github.com"), 443, 0))?;
        let request = Http::new(WinHttpOpenRequest(
            connect.0,
            w!("GET"),
            w!("/repos/maxxie6418/JustMD/releases?per_page=30"),
            None,
            None,
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        ))?;
        WinHttpSetOption(
            Some(request.0),
            WINHTTP_OPTION_REDIRECT_POLICY,
            Some(&WINHTTP_OPTION_REDIRECT_POLICY_NEVER.to_ne_bytes()),
        )
        .ok()?;
        WinHttpSetOption(
            Some(request.0),
            WINHTTP_OPTION_DISABLE_FEATURE,
            Some(&(WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_AUTHENTICATION).to_ne_bytes()),
        )
        .ok()?;
        let accept = "Accept: application/vnd.github+json\r\n"
            .encode_utf16()
            .collect::<Vec<_>>();
        WinHttpSendRequest(request.0, Some(&accept), None, 0, 0, 0).ok()?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut()).ok()?;
        let mut status = 0u32;
        let mut n = size_of::<u32>() as u32;
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            None,
            Some((&raw mut status).cast()),
            &mut n,
            std::ptr::null_mut(),
        )
        .ok()?;
        let mut reply = Response {
            status,
            remaining: number(&request, w!("X-RateLimit-Remaining")),
            retry: number(&request, w!("Retry-After")),
            reset: number(&request, w!("X-RateLimit-Reset")),
            body: Vec::new(),
        };
        let mut buf = [0u8; 8192];
        loop {
            if started.elapsed() > Duration::from_secs(20) {
                return None;
            }
            WinHttpReadData(request.0, buf.as_mut_ptr().cast(), buf.len() as u32, &mut n).ok()?;
            if n == 0 {
                return Some(reply);
            }
            if reply.body.len() + n as usize > MAX_BYTES {
                return None;
            }
            reply.body.extend_from_slice(&buf[..n as usize]);
            if status != 200 && reply.body.len() >= 8192 {
                return Some(reply);
            }
        }
    }
}

pub(super) fn activate(window: HWND) -> Result<()> {
    // Never hold the thread-local borrow across shell activation or painting.
    match RESULT.with_borrow(State::on_click) {
        Intent::Wait => return Ok(()),
        Intent::Open(portable) => {
            #[cfg(test)]
            return check::record(window, portable);
            #[cfg(not(test))]
            return shell_open(window, &portable.0);
        }
        Intent::Check => {}
    }
    #[cfg(test)]
    let fetch = check::provider(window)?;
    #[cfg(not(test))]
    let fetch = request;
    let (tx, rx) = mpsc::channel();
    let worker = std::thread::Builder::new()
        .name("justmd-check".into())
        .spawn(move || {
            let result = fetch().and_then(|data| latest(&data, env!("CARGO_PKG_VERSION")));
            let _ = tx.send(result);
        });
    RESULT.set(
        if worker.is_ok() && unsafe { SetTimer(Some(window), TIMER, 150, None) } != 0 {
            State::Checking(rx, Instant::now())
        } else {
            State::Failed(Failure::Network)
        },
    );
    Ok(())
}

// Polling is armed only by the user. Destroying the window discards both the
// timer and the receiver, so a reused HWND cannot receive a stale reply.
pub(in crate::host::navigation) fn tick(window: HWND, msg: &MSG) -> bool {
    if msg.hwnd != window || msg.message != WM_TIMER || msg.wParam.0 != TIMER {
        return false;
    }
    let result = RESULT.with_borrow(|state| match state {
        State::Checking(rx, start) => match rx.try_recv() {
            Ok(reply) => Some(reply),
            Err(TryRecvError::Empty) if start.elapsed() < Duration::from_secs(25) => None,
            _ => Some(Err(Failure::Network)),
        },
        // A duplicate timer notification after KillTimer is not a new check.
        _ => None,
    });
    if let Some(result) = result {
        unsafe {
            let _ = KillTimer(Some(window), TIMER);
        }
        let mut card = CARD.get();
        // Pressing an inactive "checking" button and releasing over the new
        // download button is not a second, explicit download gesture.
        if card.pressed == CHECK {
            card.pressed = 0;
        }
        let current = actions(card.page).get(card.focus).copied();
        RESULT.set(State::completed(result));
        if let Some(command) = current {
            card.focus = actions(card.page)
                .iter()
                .position(|id| *id == command)
                .unwrap_or(0);
            CARD.set(card);
        }
        if let Some(card) = visible(window, INFO_CARD) {
            unsafe {
                let _ = InvalidateRect(Some(card), None, false);
            }
        }
    }
    true
}

#[cfg(test)]
pub(super) fn sample(notes: &str) -> State {
    let [major, minor, patch] = version(env!("CARGO_PKG_VERSION")).unwrap();
    let patch = patch + 1;
    let next = format!("{major}.{minor}.{patch}");
    State::completed(Ok(Some(Release {
        version: [major, minor, patch],
        portable: Portable(format!(
            "{DOWNLOAD}/native-v{next}/justmd-native-windows-{next}-x64.exe"
        )),
        notes: notes.into(),
    })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn release(tag: &str, asset: &str) -> serde_json::Value {
        json!({
            "tag_name":tag, "draft":false, "body":"修复排版\u{0}。",
            "assets":[{"name":asset,"state":"uploaded","size":1_000_000,"browser_download_url":format!("{DOWNLOAD}/{tag}/{asset}")}]
        })
    }
    fn native(tag: &str) -> serde_json::Value {
        release(tag, "justmd-native-windows-x64.exe")
    }
    fn parse(items: &[serde_json::Value]) -> Check {
        latest(&serde_json::to_vec(items).unwrap(), "0.1.2")
    }
    #[test]
    fn github_rate_limit_cannot_be_mistaken_for_an_available_release() {
        let response = |status, remaining, retry, body: &str| {
            Response {
                status,
                remaining,
                retry,
                reset: None,
                body: body.as_bytes().to_vec(),
            }
            .decode()
            .unwrap_err()
        };
        for failure in [
            response(403, Some(0), None, ""),
            response(403, None, None, r#"{"message":"API rate limit exceeded"}"#),
            response(429, None, Some(60), ""),
        ] {
            let state = State::completed(Err(failure));
            assert_eq!(state.on_click(), Intent::Wait);
            assert_eq!(state.button(), "请求受限");
            assert!(state.notes().is_none());
        }
        let denied = response(403, None, None, "<html>Forbidden</html>");
        assert_eq!(denied, Failure::Http(403));
        assert!(denied.reason().contains("403"));
        assert_eq!(State::completed(Err(denied)).on_click(), Intent::Check);
        let expired = Failure::Limited {
            started: Instant::now(),
            delay: Duration::ZERO,
        };
        assert_eq!(State::completed(Err(expired)).on_click(), Intent::Check);
    }
    #[test]
    fn native_channel_requires_a_matching_windows_asset_and_numeric_tag() {
        let mut draft = native("native-v9.0.0");
        draft["draft"] = true.into();
        let mut payload = vec![
            release("v0.7.11", "JustMD_0.7.11_x64-setup.exe"),
            release("v0.7.11", "JustMD_0.7.11_x64-portable.exe"),
            release("native-v5.0.0", "JustMD-native-macos.dmg"),
            release("native-v0.1.3", "justmd-native-windows-arm64.exe"),
            release("native-v0.1.3", "justmd-native-windows.exe"),
            release("native-v0.1.3", "justmd-native-windows-0.1.4-x64.exe"),
            release("native-v0.1.3", "justmd-native-windows-0.1.3-x64-setup.exe"),
            native("native-v0.01.3"),
            native("native-v0.1.3-beta"),
            native("native-v0.1.3#test"),
            native("native-v0.1.2"),
            native("native-v1.0.3/../latest"),
            draft,
        ];
        assert_eq!(parse(&payload), Ok(None));
        payload.extend([native("native-v0.1.10"), native("native-v0.1.3")]);
        let found = parse(&payload).unwrap().unwrap();
        assert_eq!(found.version, [0, 1, 10]);
        assert_eq!(found.notes, "修复排版。");
        assert_eq!(
            found.portable.0,
            format!("{DOWNLOAD}/native-v0.1.10/justmd-native-windows-x64.exe")
        );
        assert!(latest(b"{}", "0.1.2").is_err());
        assert!(latest(b"not JSON", "0.1.2").is_err());
    }
    #[test]
    fn download_requires_a_second_action_and_a_matching_published_uri() {
        assert_eq!(State::Idle.on_click(), Intent::Check);
        let (_, rx) = mpsc::channel();
        let waiting = State::Checking(rx, Instant::now());
        assert_eq!(waiting.on_click(), Intent::Wait);
        let tag = "native-v0.1.3";
        let name = "JustMD-native-windows-0.1.3-x64.exe";
        let target = format!("{DOWNLOAD}/{tag}/{name}");
        let mut both = native(tag);
        both["assets"]
            .as_array_mut()
            .unwrap()
            .push(release(tag, name)["assets"][0].clone());
        let available = State::completed(parse(&[both]));
        assert_eq!(available.notes(), Some("修复排版。"));
        assert_eq!(available.button(), "下载更新");
        assert_eq!(available.on_click(), Intent::Open(Portable(target.clone())));
        for uri in [
            target.replace("https://", "http://"),
            target.replace("github.com", "github.com.invalid"),
            target.replace("github.com", "github.com@invalid.example"),
            target.replace("maxxie6418", "other"),
            target.replace("native-v0.1.3", "native-v0.1.4"),
            target.replace("x64.exe", "arm64.exe"),
            format!("{target}?from=other"),
            format!("{target}#old"),
            format!("{target}/../wrong.exe"),
        ] {
            let mut bad = release(tag, name);
            bad["assets"][0]["browser_download_url"] = uri.into();
            assert_eq!(parse(&[bad]), Ok(None));
        }
        let mut partial = release(tag, name);
        partial["assets"][0]["state"] = "starter".into();
        assert_eq!(parse(&[partial]), Ok(None));
        assert_eq!(State::completed(Ok(None)).button(), "已是最新版本");
        assert_eq!(
            State::completed(Err(Failure::Network)).button(),
            "检查失败，重试"
        );
        assert_eq!(State::Failed(Failure::Network).on_click(), Intent::Check);
    }
}
