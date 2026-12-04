#[cfg(all(windows, target_arch = "x86_64"))]
mod app_update;
mod disk_state;
mod documents;
#[cfg(windows)]
mod export_pdf;
mod offline_html;
mod recent_documents;
mod window_sessions;
mod workspace;

#[cfg(all(windows, target_arch = "x86_64"))]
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
    app_updates: bool,
}

pub fn updates_configured(config: &tauri::Config) -> bool {
    cfg!(all(windows, target_arch = "x86_64")) && config.plugins.0.contains_key("updater")
}

#[tauri::command]
pub fn document_core_status(app: tauri::AppHandle) -> DocumentCoreStatus {
    DocumentCoreStatus {
        core: justmd_core::name(),
        version: app.package_info().version.to_string(),
        app_updates: updates_configured(app.config()),
    }
}
