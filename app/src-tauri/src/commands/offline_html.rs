use std::path::{Path, PathBuf};

use tauri::Window;

pub(super) fn is_html(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            extension.eq_ignore_ascii_case("html") || extension.eq_ignore_ascii_case("htm")
        })
}

#[cfg(windows)]
#[path = "offline_html_windows.rs"]
mod windows_reader;

pub(super) fn canonical_html(path: &Path) -> Result<PathBuf, String> {
    #[cfg(windows)]
    return windows_reader::local_file(path)
        .ok_or_else(|| "HTML 阅读仅支持本机已落地的文件。".into());
    #[cfg(not(windows))]
    {
        let _ = path;
        Err("当前平台尚未启用离线 HTML 阅读。".into())
    }
}

#[cfg_attr(not(windows), allow(dead_code))]
#[derive(serde::Deserialize)]
pub struct ReaderBounds {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

#[tauri::command]
pub async fn show_offline_html(
    window: Window,
    id: u64,
    bounds: ReaderBounds,
) -> Result<(), String> {
    #[cfg(windows)]
    return tauri::async_runtime::spawn_blocking(move || windows_reader::show(window, id, bounds))
        .await
        .map_err(|_| "离线阅读窗口启动任务已中断。")?;
    #[cfg(not(windows))]
    {
        let _ = (window, id, bounds);
        Err("当前平台尚未启用离线 HTML 阅读。".into())
    }
}

#[tauri::command]
pub async fn position_offline_html(
    window: Window,
    id: u64,
    bounds: Option<ReaderBounds>,
) -> Result<(), String> {
    #[cfg(windows)]
    return windows_reader::position(&window, id, bounds);
    #[cfg(not(windows))]
    {
        let _ = (window, id, bounds);
        Ok(())
    }
}

#[tauri::command]
pub async fn hide_offline_html(window: Window) -> Result<(), String> {
    #[cfg(windows)]
    return windows_reader::hide(&window);
    #[cfg(not(windows))]
    {
        let _ = window;
        Ok(())
    }
}

#[cfg(windows)]
pub use windows_reader::OfflineHtmlState;
