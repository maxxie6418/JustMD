use std::path::PathBuf;

use justmd_core::{
    comparison::{Comparison, compare},
    disk::{CheckedWrite, write_checked, write_copy, write_new},
    storage::supports_markdown_path,
};
use tauri::{Manager, Window, async_runtime};
use tauri_plugin_dialog::DialogExt;

use super::{
    DocumentSelection, DocumentStatus, DocumentsState, MarkdownDocument, OpenedDocument,
    RecentDocuments, RecentPath, draft_folder, finish_selection, remove_draft, resolve_path,
    window_session,
};

#[tauri::command]
pub async fn save_draft(
    window: Window,
    id: u64,
    version: u64,
) -> Result<Option<DocumentSelection>, String> {
    async_runtime::spawn_blocking(move || {
        let session = window_session(&window)?;
        let state = &session.documents;
        let _selection = state
            .selecting
            .try_lock()
            .map_err(|_| "文件选择已在进行。")?;
        let name = {
            let mut documents = state.documents.lock().map_err(|_| "文档会话暂不可用。")?;
            let doc = documents.document_for_save(id, true)?;
            if !doc.draft {
                return Err("此文档已指定保存位置。".into());
            }
            doc.display_name()
        };
        let selected = window
            .dialog()
            .file()
            .set_parent(&window)
            .set_title("保存 Markdown 草稿")
            .set_file_name(name)
            .add_filter("Markdown", &["md", "markdown"])
            .blocking_save_file();
        let Some(selected) = selected else {
            return Ok(None);
        };
        let mut path = selected.into_path().map_err(|_| "无法取得正式保存路径。")?;
        if path.extension().is_none() {
            path.set_extension("md");
        }
        if !supports_markdown_path(&path) {
            return Err("请选择 .md 或 .markdown 文件名。".into());
        }
        let parent = path
            .parent()
            .and_then(|dir| dir.canonicalize().ok())
            .ok_or("无法访问保存目录。")?;
        if draft_folder(&window)?
            .canonicalize()
            .is_ok_and(|folder| parent.starts_with(folder))
        {
            return Err("请选择应用缓存目录之外的位置。".into());
        }
        let target = parent.join(path.file_name().ok_or("文件名无效。")?);
        let (old_path, key, rebind, errors) =
            publish_draft(state, id, version, path.clone(), target)?;
        let recent = window.state::<RecentDocuments>();
        recent.forget(&window, &old_path);
        let mut selection = finish_selection(&window, state, rebind, errors)?;
        selection.recent = Some(recent.remember(
            &window,
            vec![RecentPath {
                path,
                key,
                draft: false,
            }],
        ));
        Ok(Some(selection))
    })
    .await
    .map_err(|_| "保存草稿任务已中断。")?
}

type PublishedDraft = (PathBuf, PathBuf, bool, Vec<String>);

pub(super) fn publish_draft(
    state: &DocumentsState,
    id: u64,
    version: u64,
    path: PathBuf,
    target: PathBuf,
) -> Result<PublishedDraft, String> {
    let _disk = state.disk_io.lock().map_err(|_| "磁盘操作暂不可用。")?;
    let (old, old_path, buffer) = {
        let mut documents = state.documents.lock().map_err(|_| "文档会话暂不可用。")?;
        let doc = documents.document_for_save(id, true)?;
        if !doc.draft || doc.session.version() != version {
            return Err("草稿已变化，请保存当前版本。".into());
        }
        (
            doc.key.clone(),
            doc.session.path.clone(),
            doc.session.save_buffer(),
        )
    };
    let baseline = write_new(&target, &buffer).map_err(|error| {
        if error.kind() == std::io::ErrorKind::AlreadyExists {
            "同名文档已存在，请换一个文件名。".into()
        } else {
            format!("无法保存草稿（{error}）。")
        }
    })?;
    let key = resolve_path(&target, None)?;
    let rebind = {
        let mut documents = state.documents.lock().map_err(|_| "文档会话暂不可用。")?;
        let is_active = documents.active.as_ref().is_some_and(|doc| doc.id() == id);
        let doc = documents.document_for_save(id, true)?;
        doc.key = key.clone();
        doc.session.path = path;
        doc.draft = false;
        doc.disk.commit(version, baseline);
        if !is_active && let Some(doc) = documents.inactive.remove(&old) {
            documents.inactive.insert(key.clone(), doc);
        }
        if let Some(tabs) = &mut documents.tabs {
            for tab in tabs {
                if *tab == old {
                    *tab = key.clone();
                }
            }
        }
        is_active
    };
    let errors = remove_draft(&old).err().into_iter().collect();
    Ok((old_path, key, rebind, errors))
}

#[tauri::command]
pub async fn document_disk_status(window: Window, id: u64) -> Result<DocumentStatus, String> {
    with_disk(window, id, |document| Ok(document.status())).await
}

#[tauri::command]
pub async fn ignore_external_change(
    window: Window,
    id: u64,
    token: u64,
) -> Result<DocumentStatus, String> {
    with_disk(window, id, move |document| {
        if let Some(external) = &mut document.disk.external
            && external.token == token
            && !external.ignored
        {
            external.ignored = true;
            document.disk.sequence += 1;
        }
        Ok(document.status())
    })
    .await
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConflictView {
    status: DocumentStatus,
    comparison: Option<Comparison>,
}

#[tauri::command]
pub async fn compare_external_change(
    window: Window,
    id: u64,
    readable: bool,
) -> Result<ConflictView, String> {
    with_disk(window, id, move |document| {
        Ok(ConflictView {
            status: document.status(),
            comparison: document
                .disk
                .external
                .as_ref()
                .map(|external| compare(&document.session, &external.snapshot, readable)),
        })
    })
    .await
}

#[derive(serde::Serialize)]
pub struct ReloadResult {
    status: DocumentStatus,
    document: Option<OpenedDocument>,
}

#[tauri::command]
pub async fn reload_external_change(
    window: Window,
    id: u64,
    version: u64,
    token: u64,
) -> Result<ReloadResult, String> {
    with_disk(window, id, move |document| {
        let external = document
            .disk
            .external
            .as_ref()
            .filter(|external| external.token == token);
        if let Some(external) = external
            && document.session.version() == version
        {
            let file = external.snapshot.markdown()?;
            let baseline = external.snapshot.stamp;
            document.session.replace_from_disk(file);
            document.disk.commit(document.session.version(), baseline);
            Ok(ReloadResult {
                status: document.status(),
                document: Some(document.opened()),
            })
        } else {
            Ok(ReloadResult {
                status: document.status(),
                document: None,
            })
        }
    })
    .await
}

#[derive(serde::Serialize)]
pub struct SaveResult {
    status: DocumentStatus,
    outcome: SaveOutcome,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
enum SaveOutcome {
    Saved,
    Unchanged,
    Conflict,
    VersionChanged,
    StaleComparison,
}

#[tauri::command]
pub async fn save_document(
    window: Window,
    id: u64,
    version: u64,
    overwrite: Option<u64>,
    background: Option<bool>,
) -> Result<SaveResult, String> {
    async_runtime::spawn_blocking(move || {
        let background = background.unwrap_or(false) && overwrite.is_none();
        let session = window_session(&window)?;
        let state = &session.documents;
        let _disk = state.disk_io.lock().map_err(|_| "磁盘操作暂不可用。")?;
        let (path, expected, buffer) = {
            let mut documents = state.documents.lock().map_err(|_| "文档会话暂不可用。")?;
            let document = documents.document_for_save(id, background)?;
            if overwrite.is_some()
                || document.disk.external.is_some()
                || document.disk.saved_version == version
            {
                document.refresh_disk()?;
            }
            let expected = match (overwrite, &document.disk.external) {
                (Some(token), Some(external)) if external.token == token => external.snapshot.stamp,
                (Some(_), _) => {
                    return Ok(SaveResult {
                        status: document.status(),
                        outcome: SaveOutcome::StaleComparison,
                    });
                }
                (None, Some(_)) => {
                    return Ok(SaveResult {
                        status: document.status(),
                        outcome: SaveOutcome::Conflict,
                    });
                }
                (None, None) => document.disk.baseline,
            };
            if document.session.version() != version {
                return Ok(SaveResult {
                    status: document.status(),
                    outcome: SaveOutcome::VersionChanged,
                });
            }
            if overwrite.is_none() && document.disk.saved_version == version {
                return Ok(SaveResult {
                    status: document.status(),
                    outcome: SaveOutcome::Unchanged,
                });
            }
            (
                document.key.clone(),
                expected,
                document.session.save_buffer(),
            )
        };

        let result = write_checked(&path, expected, &buffer)
            .map_err(|error| format!("保存失败（{error}）。编辑仍保留在当前文档。"))?;
        let mut documents = state.documents.lock().map_err(|_| "文档会话暂不可用。")?;
        let document = documents.document_for_save(id, background)?;
        let outcome = match result {
            CheckedWrite::Written(baseline) => {
                document.disk.commit(version, baseline);
                SaveOutcome::Saved
            }
            CheckedWrite::Changed(snapshot) => {
                document.disk.observe(snapshot);
                if overwrite.is_some() {
                    SaveOutcome::StaleComparison
                } else {
                    SaveOutcome::Conflict
                }
            }
        };
        Ok(SaveResult {
            status: document.status(),
            outcome,
        })
    })
    .await
    .map_err(|_| "保存任务已中断。")?
}

#[tauri::command]
pub async fn save_conflict_copy(
    window: Window,
    id: u64,
    version: u64,
) -> Result<Option<String>, String> {
    async_runtime::spawn_blocking(move || {
        let session = window_session(&window)?;
        let state = &session.documents;
        let _selection = state
            .selecting
            .try_lock()
            .map_err(|_| "文件选择已在进行。")?;
        let default_name = {
            let mut documents = state.documents.lock().map_err(|_| "文档会话暂不可用。")?;
            let document = documents.active(id)?;
            let path = &document.session.path;
            format!(
                "{} - 副本.{}",
                path.file_stem().unwrap_or_default().to_string_lossy(),
                path.extension().unwrap_or_default().to_string_lossy()
            )
        };
        let selected = window
            .dialog()
            .file()
            .set_parent(&window)
            .set_title("另存 Markdown 副本")
            .set_file_name(default_name)
            .add_filter("Markdown", &["md", "markdown"])
            .blocking_save_file();
        let Some(selected) = selected else {
            return Ok(None);
        };
        let path = selected.into_path().map_err(|_| "无法取得副本路径。")?;
        if !supports_markdown_path(&path) {
            return Err("副本须使用 .md 或 .markdown 扩展名。".into());
        }

        let _disk = state.disk_io.lock().map_err(|_| "磁盘操作暂不可用。")?;
        let (original, buffer) = {
            let mut documents = state.documents.lock().map_err(|_| "文档会话暂不可用。")?;
            let document = documents.active(id)?;
            if document.session.version() != version || document.disk.external.is_none() {
                return Err("文档状态已变化，请重新确认另存。".into());
            }
            (document.key.clone(), document.session.save_buffer())
        };
        let parent = path
            .parent()
            .and_then(|parent| std::fs::canonicalize(parent).ok())
            .ok_or("无法访问副本所在目录。")?;
        let name = path.file_name().ok_or("副本文件名无效。")?;
        if original.parent() == Some(&parent)
            && original
                .file_name()
                .is_some_and(|original| original.eq_ignore_ascii_case(name))
        {
            return Err("请选择与源文件不同的副本路径。".into());
        }
        write_copy(&parent.join(name), &buffer)
            .map_err(|error| format!("副本保存失败（{error}）。"))?;
        Ok(Some(name.to_string_lossy().into_owned()))
    })
    .await
    .map_err(|_| "副本保存任务已中断。")?
}

async fn with_disk<T: Send + 'static>(
    window: Window,
    id: u64,
    action: impl FnOnce(&mut MarkdownDocument) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    async_runtime::spawn_blocking(move || {
        let session = window_session(&window)?;
        let state = &session.documents;
        let _disk = state.disk_io.lock().map_err(|_| "磁盘操作暂不可用。")?;
        let mut documents = state.documents.lock().map_err(|_| "文档会话暂不可用。")?;
        let active = documents.active(id)?;
        active.refresh_disk()?;
        action(active)
    })
    .await
    .map_err(|_| "磁盘任务已中断。")?
}
