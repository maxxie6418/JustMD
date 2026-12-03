use std::{collections::HashMap, path::PathBuf, sync::Mutex};

use justmd_core::{
    comparison::{Comparison, compare},
    disk::{CheckedWrite, DiskSnapshot, write_checked, write_copy},
    document::{DocumentSession, InstantLayout, InstantPiece, PreviewLayout, TextEdit},
    storage::{DocumentFormat, supports_markdown_path},
};
use tauri::{AppHandle, Manager, Window, async_runtime};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;

use super::disk_state::{ActiveWatch, ConflictStatus, DiskState, DocumentStatus};

#[derive(Default)]
pub struct DocumentsState {
    selecting: Mutex<()>,
    disk_io: Mutex<()>,
    documents: Mutex<OpenDocuments>,
    watcher: ActiveWatch,
}

#[derive(Default)]
struct OpenDocuments {
    next_id: u64,
    active: Option<ActiveDocument>,
    drafts: HashMap<PathBuf, ActiveDocument>,
}

struct ActiveDocument {
    id: u64,
    key: PathBuf,
    session: DocumentSession,
    disk: DiskState,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenedDocument {
    id: u64,
    name: String,
    path: String,
    version: u64,
    format: DocumentFormat,
    status: DocumentStatus,
    preview: PreviewLayout,
    watch_error: Option<String>,
}

impl OpenDocuments {
    fn activate(&mut self, document: ActiveDocument) {
        if let Some(previous) = self.active.replace(document)
            && (previous.session.version() != previous.disk.saved_version
                || previous.disk.external.is_some())
        {
            self.drafts.insert(previous.key.clone(), previous);
        }
    }

    fn active(&mut self, id: u64) -> Result<&mut ActiveDocument, String> {
        self.active
            .as_mut()
            .filter(|document| document.id == id)
            .ok_or_else(|| "当前文件已切换。".into())
    }
}

impl ActiveDocument {
    fn opened(&self) -> OpenedDocument {
        let path = &self.session.path;
        OpenedDocument {
            id: self.id,
            name: path
                .file_name()
                .unwrap_or(path.as_os_str())
                .to_string_lossy()
                .into_owned(),
            path: path.to_string_lossy().into_owned(),
            version: self.session.version(),
            format: self.session.format,
            status: self.status(),
            preview: self.session.preview_layout(),
            watch_error: None,
        }
    }

    fn status(&self) -> DocumentStatus {
        DocumentStatus {
            version: self.session.version(),
            saved_version: self.disk.saved_version,
            characters: self.session.characters(),
            sequence: self.disk.sequence,
            conflict: self.disk.external.as_ref().map(|conflict| ConflictStatus {
                token: conflict.token,
                ignored: conflict.ignored,
            }),
        }
    }

    fn refresh_disk(&mut self) -> Result<(), String> {
        let snapshot = read_disk(&self.key)?;
        self.disk.observe(snapshot);
        Ok(())
    }
}

#[tauri::command]
pub async fn open_markdown(window: Window) -> Result<Option<OpenedDocument>, String> {
    async_runtime::spawn_blocking(move || {
        let state = window.state::<DocumentsState>();
        let _selection = state
            .selecting
            .try_lock()
            .map_err(|_| "文件选择已在进行。")?;
        let selected = window
            .dialog()
            .file()
            .set_parent(&window)
            .set_title("打开 Markdown 文件")
            .add_filter("Markdown", &["md", "markdown"])
            .blocking_pick_file();
        let Some(selected) = selected else {
            return Ok(None);
        };
        let path = selected.into_path().map_err(|_| "无法取得本地文件路径。")?;
        if !supports_markdown_path(&path) {
            return Err("请选择 .md 或 .markdown 文件。".into());
        }

        let key = std::fs::canonicalize(&path)
            .map_err(|error| format!("无法访问所选文件（{error}）。"))?;
        let mut opened = open_selected(&state, path, key.clone())?;
        opened.watch_error = state.watcher.bind(window.app_handle().clone(), &key).err();
        let _ = window.set_title(&format!("{} — JustMD", opened.name));
        Ok(Some(opened))
    })
    .await
    .map_err(|_| "文件打开任务已中断。")?
}

fn open_selected(
    state: &DocumentsState,
    path: PathBuf,
    key: PathBuf,
) -> Result<OpenedDocument, String> {
    let _disk = state.disk_io.lock().map_err(|_| "磁盘操作暂不可用。")?;
    {
        let mut documents = state.documents.lock().map_err(|_| "文档会话暂不可用。")?;
        if let Some(active) = &mut documents.active {
            let refresh = active.refresh_disk();
            if active.key == key {
                refresh?;
                return Ok(active.opened());
            }
        }
        if let Some(mut draft) = documents.drafts.remove(&key) {
            let _ = draft.refresh_disk();
            let opened = draft.opened();
            documents.activate(draft);
            return Ok(opened);
        }
    }

    let snapshot = read_disk(&key)?;
    let session = DocumentSession::new(path, snapshot.markdown()?);
    let mut documents = state.documents.lock().map_err(|_| "文档会话暂不可用。")?;
    documents.next_id += 1;
    let document = ActiveDocument {
        id: documents.next_id,
        key,
        session,
        disk: DiskState::new(snapshot.stamp),
    };
    let opened = document.opened();
    documents.activate(document);
    Ok(opened)
}

#[tauri::command]
pub async fn document_source(app: AppHandle, id: u64, version: u64) -> Result<String, String> {
    with_document(app, id, version, |document| Ok(document.session.text())).await
}

#[tauri::command]
pub async fn document_preview(
    app: AppHandle,
    id: u64,
    version: u64,
) -> Result<PreviewLayout, String> {
    with_document(app, id, version, |document| {
        Ok(document.session.preview_layout())
    })
    .await
}

#[tauri::command]
pub async fn instant_layout(
    app: AppHandle,
    id: u64,
    version: u64,
) -> Result<InstantLayout, String> {
    with_document(app, id, version, |document| {
        Ok(document.session.instant_layout())
    })
    .await
}

#[tauri::command]
pub async fn instant_page(
    app: AppHandle,
    id: u64,
    version: u64,
    first_line: usize,
    end_line: Option<usize>,
) -> Result<Vec<InstantPiece>, String> {
    with_document(app, id, version, move |document| {
        document
            .session
            .instant_pieces(first_line, end_line)
            .ok_or_else(|| "即时编辑区块已失效。".into())
    })
    .await
}

#[tauri::command]
pub async fn preview_chunk(
    app: AppHandle,
    id: u64,
    version: u64,
    chunk: usize,
) -> Result<String, String> {
    with_document(app, id, version, move |document| {
        document
            .session
            .render_chunk(chunk)
            .ok_or_else(|| "该预览区块已不可用。".into())
    })
    .await
}

#[tauri::command]
pub async fn apply_source_edits(
    app: AppHandle,
    id: u64,
    version: u64,
    edits: Vec<TextEdit>,
) -> Result<DocumentStatus, String> {
    with_document(app, id, version, move |document| {
        if document.session.apply_edits(version, edits)? != version {
            document.disk.sequence += 1;
        }
        Ok(document.status())
    })
    .await
}

async fn with_document<T: Send + 'static>(
    app: AppHandle,
    id: u64,
    version: u64,
    operation: impl FnOnce(&mut ActiveDocument) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    async_runtime::spawn_blocking(move || {
        let state = app.state::<DocumentsState>();
        let mut documents = state.documents.lock().map_err(|_| "文档会话暂不可用。")?;
        let active = documents.active(id)?;
        if active.session.version() != version {
            return Err("当前文档版本已变化。".into());
        }
        operation(active)
    })
    .await
    .map_err(|_| "文档处理任务已中断。")?
}

#[tauri::command]
pub async fn document_disk_status(app: AppHandle, id: u64) -> Result<DocumentStatus, String> {
    with_disk(app, id, |document| Ok(document.status())).await
}

#[tauri::command]
pub async fn ignore_external_change(
    app: AppHandle,
    id: u64,
    token: u64,
) -> Result<DocumentStatus, String> {
    with_disk(app, id, move |document| {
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
    app: AppHandle,
    id: u64,
    readable: bool,
) -> Result<ConflictView, String> {
    with_disk(app, id, move |document| {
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
    app: AppHandle,
    id: u64,
    version: u64,
    token: u64,
) -> Result<ReloadResult, String> {
    with_disk(app, id, move |document| {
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
    app: AppHandle,
    id: u64,
    version: u64,
    overwrite: Option<u64>,
) -> Result<SaveResult, String> {
    async_runtime::spawn_blocking(move || {
        let state = app.state::<DocumentsState>();
        let _disk = state.disk_io.lock().map_err(|_| "磁盘操作暂不可用。")?;
        let (path, expected, buffer) = {
            let mut documents = state.documents.lock().map_err(|_| "文档会话暂不可用。")?;
            let document = documents.active(id)?;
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
        let document = documents.active(id)?;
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
        let state = window.state::<DocumentsState>();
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
    app: AppHandle,
    id: u64,
    action: impl FnOnce(&mut ActiveDocument) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    async_runtime::spawn_blocking(move || {
        let state = app.state::<DocumentsState>();
        let _disk = state.disk_io.lock().map_err(|_| "磁盘操作暂不可用。")?;
        let mut documents = state.documents.lock().map_err(|_| "文档会话暂不可用。")?;
        let active = documents.active(id)?;
        active.refresh_disk()?;
        action(active)
    })
    .await
    .map_err(|_| "磁盘任务已中断。")?
}

fn read_disk(path: &std::path::Path) -> Result<DiskSnapshot, String> {
    DiskSnapshot::read(path).map_err(|error| format!("无法读取源文件（{error}）。"))
}

#[tauri::command]
pub fn open_preview_link(app: AppHandle, url: String) -> Result<(), String> {
    let url = tauri::Url::parse(&url).map_err(|_| "链接地址无效。")?;
    if !matches!(url.scheme(), "http" | "https" | "mailto") {
        return Err("此链接类型无法打开。".into());
    }
    app.opener()
        .open_url(url.as_str(), None::<&str>)
        .map_err(|error| error.to_string())
}
