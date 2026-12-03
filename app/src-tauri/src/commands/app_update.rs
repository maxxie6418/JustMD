use std::time::Duration;

use tauri::{AppHandle, State, async_runtime::Mutex, ipc::Channel};
use tauri_plugin_updater::{Update, UpdaterExt};

use super::DocumentsState;

#[derive(Default)]
pub struct AppUpdates(Mutex<Option<PendingUpdate>>);

struct PendingUpdate {
    update: Update,
    installer: Option<Vec<u8>>,
}

#[derive(serde::Serialize)]
pub struct AppUpdate {
    version: String,
    notes: Option<String>,
}

#[derive(Clone, serde::Serialize)]
pub struct UpdateProgress {
    downloaded: usize,
    total: Option<u64>,
}

#[tauri::command]
pub async fn check_app_update(
    app: AppHandle,
    updates: State<'_, AppUpdates>,
) -> Result<Option<AppUpdate>, String> {
    let mut pending = updates.0.try_lock().map_err(|_| "应用更新操作正在进行。")?;
    let updater = app
        .updater_builder()
        .timeout(Duration::from_secs(45))
        .build()
        .map_err(|error| format!("无法准备更新检查（{error}）。"))?;
    *pending = updater
        .check()
        .await
        .map_err(|error| format!("检查更新失败（{error}）。"))?
        .map(|update| PendingUpdate {
            update,
            installer: None,
        });
    Ok(pending.as_ref().map(|candidate| AppUpdate {
        version: candidate.update.version.clone(),
        notes: candidate.update.body.clone(),
    }))
}

#[tauri::command]
pub async fn download_app_update(
    updates: State<'_, AppUpdates>,
    on_progress: Channel<UpdateProgress>,
) -> Result<(), String> {
    let mut pending = updates.0.try_lock().map_err(|_| "应用更新操作正在进行。")?;
    let candidate = pending.as_mut().ok_or("请先检查应用更新。")?;
    let mut downloaded = 0;
    let installer = candidate
        .update
        .download(
            |amount, total| {
                downloaded += amount;
                let _ = on_progress.send(UpdateProgress { downloaded, total });
            },
            || {},
        )
        .await
        .map_err(|error| format!("下载或验证安装包失败（{error}）。"))?;
    candidate.installer = Some(installer);
    Ok(())
}

#[tauri::command]
pub async fn install_app_update(
    updates: State<'_, AppUpdates>,
    documents: State<'_, DocumentsState>,
) -> Result<(), String> {
    let pending = updates.0.try_lock().map_err(|_| "应用更新操作正在进行。")?;
    let candidate = pending.as_ref().ok_or("请先检查应用更新。")?;
    let installer = candidate.installer.as_deref().ok_or("请先下载安装包。")?;
    documents.install_when_documents_are_safe(|| {
        candidate
            .update
            .install(installer)
            .map_err(|error| format!("无法启动更新安装程序（{error}）。"))
    })
}
