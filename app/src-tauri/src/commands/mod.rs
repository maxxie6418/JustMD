mod disk_state;
mod documents;

pub use documents::*;

#[derive(serde::Serialize)]
pub struct DocumentCoreStatus {
    core: &'static str,
    version: String,
}

#[tauri::command]
pub fn document_core_status(app: tauri::AppHandle) -> DocumentCoreStatus {
    DocumentCoreStatus {
        core: justmd_core::name(),
        version: app.package_info().version.to_string(),
    }
}
