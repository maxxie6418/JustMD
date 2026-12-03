use std::{collections::HashMap, path::PathBuf, sync::Mutex};

use justmd_core::{
    document::{DocumentSession, PreviewLayout, TextEdit},
    storage::{DocumentFormat, read_markdown, supports_markdown_path},
};
use tauri::{AppHandle, Manager, Window, async_runtime};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;

#[derive(Default)]
pub struct DocumentsState {
    selecting: Mutex<()>,
    documents: Mutex<OpenDocuments>,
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
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenedDocument {
    id: u64,
    name: String,
    path: String,
    version: u64,
    format: DocumentFormat,
    preview: PreviewLayout,
}

impl OpenDocuments {
    fn activate(&mut self, document: ActiveDocument) {
        if let Some(previous) = self.active.replace(document)
            && previous.session.version() > 0
        {
            self.drafts.insert(previous.key.clone(), previous);
        }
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
            preview: self.session.preview_layout(),
        }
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

        let opened = open_selected(&state, path)?;
        let _ = window.set_title(&format!("{} — JustMD", opened.name));
        Ok(Some(opened))
    })
    .await
    .map_err(|_| "文件打开任务已中断。")?
}

fn open_selected(state: &DocumentsState, path: PathBuf) -> Result<OpenedDocument, String> {
    let key =
        std::fs::canonicalize(&path).map_err(|error| format!("无法访问所选文件（{error}）。"))?;
    {
        let mut documents = state.documents.lock().map_err(|_| "文档会话暂不可用。")?;
        if let Some(active) = &documents.active
            && active.key == key
            && active.session.version() > 0
        {
            return Ok(active.opened());
        }
        if let Some(draft) = documents.drafts.remove(&key) {
            let opened = draft.opened();
            documents.activate(draft);
            return Ok(opened);
        }
    }

    let file = read_markdown(&path)?;
    let session = DocumentSession::new(path, file);
    let mut documents = state.documents.lock().map_err(|_| "文档会话暂不可用。")?;
    documents.next_id += 1;
    let document = ActiveDocument {
        id: documents.next_id,
        key,
        session,
    };
    let opened = document.opened();
    documents.activate(document);
    Ok(opened)
}

#[tauri::command]
pub async fn document_source(app: AppHandle, id: u64, version: u64) -> Result<String, String> {
    with_document(app, id, version, |document| Ok(document.text())).await
}

#[tauri::command]
pub async fn document_preview(
    app: AppHandle,
    id: u64,
    version: u64,
) -> Result<PreviewLayout, String> {
    with_document(app, id, version, |document| Ok(document.preview_layout())).await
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
) -> Result<u64, String> {
    with_document(app, id, version, move |document| {
        document.apply_edits(version, edits)
    })
    .await
}

async fn with_document<T: Send + 'static>(
    app: AppHandle,
    id: u64,
    version: u64,
    operation: impl FnOnce(&mut DocumentSession) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    async_runtime::spawn_blocking(move || {
        let state = app.state::<DocumentsState>();
        let mut documents = state.documents.lock().map_err(|_| "文档会话暂不可用。")?;
        let active = documents
            .active
            .as_mut()
            .filter(|document| document.id == id)
            .ok_or("当前文件已切换。")?;
        if active.session.version() != version {
            return Err("当前文档版本已变化。".into());
        }
        operation(&mut active.session)
    })
    .await
    .map_err(|_| "文档处理任务已中断。")?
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
