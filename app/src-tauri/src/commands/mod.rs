#[cfg(any(target_os = "macos", all(windows, target_arch = "x86_64")))]
mod app_update;
mod disk_state;
mod documents;
#[cfg(windows)]
mod export_pdf;
mod offline_html;
#[cfg(all(windows, target_arch = "x86_64", feature = "portable"))]
pub mod portable_update;
mod recent_documents;
mod window_sessions;
mod workspace;

#[cfg(any(target_os = "macos", all(windows, target_arch = "x86_64")))]
pub use app_update::*;
pub use documents::*;
pub use offline_html::*;
pub use recent_documents::*;
pub use window_sessions::{WindowSessions, release_window_session};
pub use workspace::*;

#[derive(serde::Serialize)]
pub struct DocumentCoreStatus {
    core: &'static str,
    version: String,
    app_updates: Option<UpdateMode>,
    windows: bool,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "lowercase")]
enum UpdateMode {
    Installer,
    Portable,
}

pub fn updates_configured(config: &tauri::Config) -> bool {
    cfg!(any(
        target_os = "macos",
        all(windows, target_arch = "x86_64")
    )) && config.plugins.0.contains_key("updater")
}

fn update_mode(config: &tauri::Config) -> Option<UpdateMode> {
    if updates_configured(config) {
        Some(UpdateMode::Installer)
    } else if cfg!(all(windows, target_arch = "x86_64", feature = "portable")) {
        Some(UpdateMode::Portable)
    } else {
        None
    }
}

#[tauri::command]
pub fn document_core_status(app: tauri::AppHandle) -> DocumentCoreStatus {
    DocumentCoreStatus {
        core: justmd_core::name(),
        version: app.package_info().version.to_string(),
        app_updates: update_mode(app.config()),
        windows: cfg!(windows),
    }
}

#[tauri::command]
pub fn open_default_apps(app: tauri::AppHandle) -> Result<(), String> {
    #[cfg(windows)]
    {
        use tauri_plugin_opener::OpenerExt;
        app.opener()
            .open_url("ms-settings:defaultapps", None::<&str>)
            .map_err(|error| error.to_string())
    }
    #[cfg(not(windows))]
    {
        let _ = app;
        Err("此入口仅在 Windows 可用。".into())
    }
}
#[cfg(windows)]
#[tauri::command]
pub fn read_clipboard_text() -> Result<String, String> {
    use windows::Win32::{
        Foundation::HGLOBAL,
        System::{
            DataExchange::{
                CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
            },
            Memory::{GlobalLock, GlobalSize, GlobalUnlock},
            Ole::CF_UNICODETEXT,
        },
    };

    struct ClipboardGuard;
    impl Drop for ClipboardGuard {
        fn drop(&mut self) {
            // This guard is only created after the current thread opens the clipboard.
            let _ = unsafe { CloseClipboard() };
        }
    }
    let format = u32::from(CF_UNICODETEXT.0);
    // The clipboard remains open while copying the borrowed buffer.
    unsafe { OpenClipboard(None) }.map_err(|error| error.to_string())?;
    let _guard = ClipboardGuard;
    if unsafe { IsClipboardFormatAvailable(format) }.is_err() {
        return Ok(String::new());
    }
    let handle = unsafe { GetClipboardData(format) }.map_err(|error| error.to_string())?;
    let memory = HGLOBAL(handle.0);
    let bytes = unsafe { GlobalSize(memory) };
    if bytes == 0 {
        return Ok(String::new());
    }
    if bytes > 16 * 1024 * 1024 {
        return Err("剪贴板文字超过大小限制。".into());
    }
    let data = unsafe { GlobalLock(memory) }.cast::<u16>();
    if data.is_null() {
        return Err("剪贴板暂不可读。".into());
    }
    let text = {
        // Windows provides a UTF-16 allocation with the byte size returned by GlobalSize.
        let buffer = unsafe { std::slice::from_raw_parts(data, bytes / size_of::<u16>()) };
        let length = buffer
            .iter()
            .position(|&code| code == 0)
            .unwrap_or(buffer.len());
        String::from_utf16_lossy(&buffer[..length])
    };
    let _ = unsafe { GlobalUnlock(memory) };
    Ok(text)
}
