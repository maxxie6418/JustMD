use std::{
    fs,
    io::Read,
    os::windows::fs::{MetadataExt, OpenOptionsExt},
    path::{Component, Path, PathBuf, Prefix},
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::Duration,
};

use percent_encoding::percent_decode_str;
use tauri::{
    LogicalPosition, LogicalSize, Manager, Rect, Url, Webview, WebviewUrl, Window,
    webview::{NewWindowResponse, PermissionResponse, PlatformWebview, WebviewBuilder},
};
use webview2_com::{
    DownloadStartingEventHandler, LaunchingExternalUriSchemeEventHandler,
    Microsoft::Web::WebView2::Win32::*, NavigationStartingEventHandler,
    WebResourceRequestedEventHandler, take_pwstr,
};
use windows::{
    Win32::{
        Storage::FileSystem::{
            FILE_FLAG_OPEN_NO_RECALL, FILE_FLAG_OPEN_REPARSE_POINT, GetDriveTypeW,
        },
        UI::Shell::SHCreateMemStream,
    },
    core::{HSTRING, Interface, PCWSTR, PWSTR, w},
};

use super::ReaderBounds;
use crate::commands::documents::active_html_file;
use crate::commands::window_sessions::{WindowSession, window_session};

const HOST: &str = "justmd-reader.invalid";
const ORIGIN: &str = "https://justmd-reader.invalid";
const OFFLINE_ARGS: &str = concat!(
    "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection ",
    "--disable-background-networking --disable-quic --no-pings ",
    "--proxy-server=http://justmd-no-proxy.invalid:1 --proxy-bypass-list=\"<-loopback>\" ",
    "--host-resolver-rules=\"MAP * ~NOTFOUND\" ",
    "--force-webrtc-ip-handling-policy=disable_non_proxied_udp"
);
const POLICY: &str = concat!(
    "default-src 'none'; script-src https://justmd-reader.invalid 'unsafe-inline'; ",
    "style-src https://justmd-reader.invalid 'unsafe-inline'; ",
    "img-src https://justmd-reader.invalid data: blob:; ",
    "font-src https://justmd-reader.invalid data:; ",
    "media-src https://justmd-reader.invalid data: blob:; ",
    "connect-src 'none'; object-src 'none'; frame-src 'none'; worker-src 'none'; ",
    "form-action 'none'; base-uri 'none'; sandbox allow-scripts"
);
const MEDIA_SCRIPT: &str = r#"
  for (const name of ["RTCPeerConnection", "webkitRTCPeerConnection", "WebTransport", "WebSocket",
    "SpeechRecognition", "webkitSpeechRecognition", "speechSynthesis"]) {
    if (name in globalThis) Object.defineProperty(globalThis, name, { value: undefined, writable: false, configurable: false });
  }
  addEventListener("error", ({target}) => {
    if (!(target instanceof HTMLImageElement || target instanceof HTMLMediaElement)) return;
    const previousDisplay = target.style.getPropertyValue("display");
    const priority = target.style.getPropertyPriority("display");
    target.style.setProperty("display", "none", "important");
    const restore = () => target.style.setProperty("display", previousDisplay, priority);
    target.addEventListener(target instanceof HTMLImageElement ? "load" : "loadeddata", restore, {once: true});
  }, true);
"#;
const UNSAFE_ATTRIBUTES: u32 = 0x0400 | 0x1000 | 0x40000 | 0x400000;

#[derive(Default)]
pub struct OfflineHtmlState {
    operation: Mutex<()>,
    configured: AtomicBool,
    reading: Mutex<Option<Reading>>,
}

fn reader_label(window: &Window) -> String {
    format!("offline-html-{}", window.label())
}

#[derive(Clone)]
struct Reading {
    id: u64,
    file: PathBuf,
    url: Url,
}

impl Reading {
    fn new(id: u64, file: PathBuf) -> Option<Self> {
        let name = file.file_name()?.to_str()?;
        let mut url = Url::parse(ORIGIN).ok()?;
        url.path_segments_mut()
            .ok()?
            .push(&id.to_string())
            .push(name);
        Some(Self { id, file, url })
    }

    fn entry(&self, url: &Url) -> bool {
        same_origin(url) && url.path() == self.url.path() && url.query().is_none()
    }

    fn resource(&self, url: &Url) -> Option<(PathBuf, &'static str)> {
        if !same_origin(url) {
            return None;
        }
        if self.entry(url) {
            return Some((self.file.clone(), "text/html"));
        }
        let mut parts = url.path_segments()?;
        if parts.next()? != self.id.to_string() {
            return None;
        }
        let mut path = self.file.parent()?.to_owned();
        for part in parts {
            let part = percent_decode_str(part).decode_utf8().ok()?;
            if !portable_segment(&part) {
                return None;
            }
            path.push(part.as_ref());
        }
        let media_type = asset_type(&path)?;
        Some((path, media_type))
    }
}

fn same_origin(url: &Url) -> bool {
    url.scheme() == "https"
        && url.host_str() == Some(HOST)
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
}

fn portable_segment(part: &str) -> bool {
    if part.is_empty()
        || part.ends_with(['.', ' '])
        || part.chars().any(|ch| {
            ch.is_control() || matches!(ch, '/' | '\\' | ':' | '<' | '>' | '"' | '|' | '?' | '*')
        })
    {
        return false;
    }
    let stem = part
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_ascii_uppercase();
    !matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$" | "CLOCK$"
    ) && !["COM", "LPT"].iter().any(|prefix| {
        stem.strip_prefix(prefix).is_some_and(|suffix| {
            matches!(
                suffix,
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
    })
}

pub(super) fn local_file(path: &Path) -> Option<PathBuf> {
    let mut parts = path.components();
    let Component::Prefix(prefix) = parts.next()? else {
        return None;
    };
    let drive = match prefix.kind() {
        Prefix::Disk(drive) | Prefix::VerbatimDisk(drive) => drive,
        _ => return None,
    };
    if parts.next()? != Component::RootDir {
        return None;
    }
    let root = format!("{}:\\", char::from(drive));
    // Reject mapped network drives before attempting any filesystem lookup.
    if !matches!(unsafe { GetDriveTypeW(&HSTRING::from(&root)) }, 2..=3 | 5..=6) {
        return None;
    }
    let mut checked = PathBuf::from(root);
    for part in parts {
        let Component::Normal(part) = part else {
            return None;
        };
        if !portable_segment(part.to_str()?) {
            return None;
        }
        checked.push(part);
        let metadata = fs::symlink_metadata(&checked).ok()?;
        // Reparse points, offline files and files that require cloud recall are not local assets.
        if metadata.file_attributes() & UNSAFE_ATTRIBUTES != 0 {
            return None;
        }
    }
    let checked = fs::canonicalize(checked).ok()?;
    checked.is_file().then_some(checked)
}

fn read_local_asset(path: &Path, root: &Path) -> Option<Vec<u8>> {
    let path = local_file(path)?;
    if !path.starts_with(root) {
        return None;
    }
    let mut file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_OPEN_NO_RECALL.0 | FILE_FLAG_OPEN_REPARSE_POINT.0)
        .open(path)
        .ok()?;
    let metadata = file.metadata().ok()?;
    if !metadata.is_file() || metadata.file_attributes() & UNSAFE_ATTRIBUTES != 0 {
        return None;
    }
    let mut content = Vec::new();
    file.read_to_end(&mut content).ok()?;
    Some(content)
}

fn asset_type(path: &Path) -> Option<&'static str> {
    Some(
        match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
            "js" | "mjs" => "text/javascript",
            "css" => "text/css",
            "png" => "image/png",
            "jpeg" | "jpg" => "image/jpeg",
            "gif" => "image/gif",
            "svg" => "image/svg+xml",
            "webp" => "image/webp",
            "avif" => "image/avif",
            "ico" => "image/x-icon",
            "woff" => "font/woff",
            "woff2" => "font/woff2",
            "ttf" => "font/ttf",
            "otf" => "font/otf",
            "mp3" => "audio/mpeg",
            "wav" => "audio/wav",
            "ogg" => "audio/ogg",
            "mp4" => "video/mp4",
            "webm" => "video/webm",
            _ => return None,
        },
    )
}

fn web_error(error: tauri::Error) -> String {
    format!("无法开启离线 HTML 阅读器（{error}）。")
}

fn rect(bounds: ReaderBounds) -> Rect {
    Rect {
        position: LogicalPosition::new(bounds.x.max(0.0), bounds.y.max(0.0)).into(),
        size: LogicalSize::new(bounds.width.max(1.0), bounds.height.max(1.0)).into(),
    }
}

pub(super) fn show(window: Window, id: u64, bounds: ReaderBounds) -> Result<(), String> {
    let session = window_session(&window)?;
    let state = &session.offline_html;
    let _operation = state
        .operation
        .lock()
        .map_err(|_| "离线 HTML 阅读器不可用。")?;
    let file = active_html_file(&window, id)?;
    let reading = Reading::new(id, file).ok_or("无法定位离线 HTML 文件。")?;
    let reader = ensure(&window)?;
    *state
        .reading
        .lock()
        .map_err(|_| "离线 HTML 阅读器不可用。")? = Some(reading.clone());
    let result = reader
        .set_bounds(rect(bounds))
        .and_then(|_| reader.navigate(reading.url))
        .and_then(|_| reader.show());
    if let Err(error) = result {
        let _ = clear(&window);
        return Err(web_error(error));
    }
    Ok(())
}

pub(super) fn position(
    window: &Window,
    id: u64,
    bounds: Option<ReaderBounds>,
) -> Result<(), String> {
    let session = window_session(window)?;
    let state = &session.offline_html;
    if !state
        .reading
        .lock()
        .map_err(|_| "离线 HTML 阅读器不可用。")?
        .as_ref()
        .is_some_and(|reading| reading.id == id)
    {
        return Ok(());
    }
    if let Some(reader) = window.get_webview(&reader_label(window)) {
        if let Some(bounds) = bounds {
            reader
                .set_bounds(rect(bounds))
                .and_then(|_| reader.show())
                .map_err(web_error)?;
        } else {
            reader.hide().map_err(web_error)?;
        }
    }
    Ok(())
}

pub(super) fn hide(window: &Window) -> Result<(), String> {
    clear(window)
}

fn clear(window: &Window) -> Result<(), String> {
    let session = window_session(window)?;
    let state = &session.offline_html;
    *state
        .reading
        .lock()
        .map_err(|_| "离线 HTML 阅读器不可用。")? = None;
    if let Some(reader) = window.get_webview(&reader_label(window)) {
        reader.hide().map_err(web_error)?;
        reader
            .navigate(Url::parse("about:blank").unwrap())
            .map_err(web_error)?;
    }
    Ok(())
}

fn ensure(window: &Window) -> Result<Webview, String> {
    let session = window_session(window)?;
    let state = &session.offline_html;
    let label = reader_label(window);
    if let Some(reader) = window.get_webview(&label) {
        if state.configured.load(Ordering::Relaxed) {
            return Ok(reader);
        }
        let _ = reader.close();
        return Err("离线拦截尚未建立，HTML 未加载。".into());
    }
    state.configured.store(false, Ordering::Relaxed);
    let app = window.app_handle().clone();
    let profile = app
        .path()
        .app_local_data_dir()
        .map_err(web_error)?
        .join("offline-html");
    let nav_session = session.clone();
    let builder = WebviewBuilder::new(
        label,
        WebviewUrl::External(Url::parse("about:blank").unwrap()),
    )
    .data_directory(profile.clone())
    .additional_browser_args(OFFLINE_ARGS)
    .incognito(true)
    .devtools(false)
    .initialization_script_for_all_frames(MEDIA_SCRIPT)
    .on_new_window(|_, _| NewWindowResponse::Deny)
    .on_permission_request(|_, _| PermissionResponse::Deny)
    .on_navigation(move |url| {
        url.as_str() == "about:blank"
            || nav_session
                .offline_html
                .reading
                .lock()
                .is_ok_and(|reading| reading.as_ref().is_some_and(|reading| reading.entry(url)))
    });
    let reader = window
        .add_child(builder, LogicalPosition::new(0, 0), LogicalSize::new(1, 1))
        .map_err(web_error)?;
    let (sender, receiver) = mpsc::sync_channel(1);
    let request_session = session.clone();
    let configured = reader
        .with_webview(move |webview| {
            let result =
                install(webview, request_session, &profile).map_err(|error| error.to_string());
            let _ = sender.send(result);
        })
        .map_err(web_error)
        .and_then(|_| {
            receiver
                .recv_timeout(Duration::from_secs(8))
                .map_err(|error| error.to_string())
        })
        .and_then(|result| result);
    if let Err(error) = configured {
        let _ = reader.close();
        return Err(format!("离线拦截初始化失败，HTML 未加载（{error}）。"));
    }
    state.configured.store(true, Ordering::Relaxed);
    Ok(reader)
}

fn install(
    webview: PlatformWebview,
    session: std::sync::Arc<WindowSession>,
    profile: &Path,
) -> windows::core::Result<()> {
    let environment = webview.environment();
    unsafe {
        let mut folder = PWSTR::null();
        environment
            .cast::<ICoreWebView2Environment7>()?
            .UserDataFolder(&mut folder)?;
        let actual = fs::canonicalize(take_pwstr(folder)).ok();
        if actual.is_none() || actual != fs::canonicalize(profile).ok() {
            return Err(windows::core::Error::new(
                windows::core::HRESULT(0x80004005_u32 as i32),
                "WebView2 profile is not isolated",
            ));
        }

        let controller = webview.controller();
        controller
            .cast::<ICoreWebView2Controller4>()?
            .SetAllowExternalDrop(false)?;
        let core = controller.CoreWebView2()?;
        let settings = core.Settings()?;
        settings.SetAreDefaultContextMenusEnabled(false)?;
        settings
            .cast::<ICoreWebView2Settings3>()?
            .SetAreBrowserAcceleratorKeysEnabled(false)?;
        let mut token = 0;
        core.cast::<ICoreWebView2_22>()?
            .AddWebResourceRequestedFilterWithRequestSourceKinds(
                w!("*"),
                COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
                COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
            )?;
        core.add_WebResourceRequested(
            &WebResourceRequestedEventHandler::create(Box::new(move |_, event| {
                if let Some(event) = event {
                    respond(&event, &environment, &session.offline_html)?;
                }
                Ok(())
            })),
            &mut token,
        )?;
        core.add_FrameNavigationStarting(
            &NavigationStartingEventHandler::create(Box::new(|_, event| {
                if let Some(event) = event {
                    event.SetCancel(true)?;
                }
                Ok(())
            })),
            &mut token,
        )?;
        core.cast::<ICoreWebView2_4>()?.add_DownloadStarting(
            &DownloadStartingEventHandler::create(Box::new(|_, event| {
                if let Some(event) = event {
                    event.SetCancel(true)?;
                    event.SetHandled(true)?;
                }
                Ok(())
            })),
            &mut token,
        )?;
        core.cast::<ICoreWebView2_18>()?
            .add_LaunchingExternalUriScheme(
                &LaunchingExternalUriSchemeEventHandler::create(Box::new(|_, event| {
                    if let Some(event) = event {
                        event.SetCancel(true)?;
                    }
                    Ok(())
                })),
                &mut token,
            )?;
    }
    Ok(())
}

fn respond(
    event: &ICoreWebView2WebResourceRequestedEventArgs,
    environment: &ICoreWebView2Environment,
    state: &OfflineHtmlState,
) -> windows::core::Result<()> {
    unsafe {
        let request = event.Request()?;
        let mut raw_url = PWSTR::null();
        let mut method = PWSTR::null();
        request.Uri(&mut raw_url)?;
        let url = Url::parse(&take_pwstr(raw_url)).ok();
        request.Method(&mut method)?;
        let method = take_pwstr(method);
        let reading = state
            .reading
            .lock()
            .ok()
            .and_then(|reading| reading.clone());
        let resource = if matches!(method.as_str(), "GET" | "HEAD") {
            url.as_ref()
                .zip(reading.as_ref())
                .and_then(|(url, reading)| {
                    let (path, kind) = reading.resource(url)?;
                    Some((read_local_asset(&path, reading.file.parent()?)?, kind))
                })
        } else {
            None
        };
        let (status, reason, media_type, body) = match resource {
            Some((bytes, "text/html")) => {
                let media_type = if std::str::from_utf8(&bytes).is_ok() {
                    "text/html; charset=utf-8"
                } else {
                    "text/html"
                };
                (200, w!("OK"), media_type, bytes)
            }
            Some((bytes, kind)) => (200, w!("OK"), kind, bytes),
            None => (404, w!("Not Found"), "text/plain", Vec::new()),
        };
        let response_headers = HSTRING::from(format!(
            "Content-Type: {media_type}\r\nContent-Length: {}\r\nContent-Security-Policy: {POLICY}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nX-DNS-Prefetch-Control: off\r\nAccess-Control-Allow-Origin: null\r\n",
            body.len()
        ));
        let stream = if method == "HEAD" || body.is_empty() {
            None
        } else {
            SHCreateMemStream(Some(&body))
        };
        let response = environment.CreateWebResourceResponse(
            stream.as_ref(),
            status,
            reason,
            PCWSTR(response_headers.as_ptr()),
        )?;
        event.SetResponse(&response)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_are_scoped_to_the_document_and_local_asset_types() {
        let reading = Reading::new(7, PathBuf::from(r"C:\docs\说明.html")).unwrap();
        assert!(reading.entry(&reading.url));
        let asset = reading
            .url
            .join("styles/%E6%A0%B7%E5%BC%8F.css?v=1")
            .unwrap();
        assert_eq!(
            reading.resource(&asset),
            Some((PathBuf::from(r"C:\docs\styles\样式.css"), "text/css"))
        );
        for forbidden in [
            "../outside.js",
            "%2e%2e/outside.js",
            "%2foutside.js",
            "%5c%5cserver/assets.js",
            "C%3a/assets.js",
            "NUL.js",
            "another.html",
            "secrets.txt",
            "http://127.0.0.1/assets.js",
            "https://external.invalid/assets.js",
        ] {
            assert!(
                reading
                    .resource(&reading.url.join(forbidden).unwrap())
                    .is_none(),
                "{forbidden}"
            );
        }
    }
}
