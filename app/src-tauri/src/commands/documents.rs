use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Mutex,
};

use justmd_core::{
    comparison::{Comparison, compare},
    disk::{CheckedWrite, DiskSnapshot, write_checked, write_copy},
    document::{DocumentSession, InstantLayout, InstantPiece, PreviewLayout, TextEdit},
    storage::{DocumentFormat, supports_markdown_path},
};
use tauri::{AppHandle, DragDropEvent, Emitter, Manager, Window, WindowEvent, async_runtime};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;

use super::disk_state::{ActiveWatch, ConflictStatus, DiskState, DocumentStatus};
use super::offline_html::{canonical_html, is_html};
use super::recent_documents::{RecentDocument, RecentDocuments, RecentPath};

pub(super) fn supports_readable_path(path: &Path) -> bool {
    supports_markdown_path(path) || (cfg!(windows) && is_html(path))
}

#[derive(Default)]
pub struct DocumentsState {
    selecting: Mutex<()>,
    disk_io: Mutex<()>,
    documents: Mutex<OpenDocuments>,
    watcher: ActiveWatch,
    dropped: Mutex<DroppedDocument>,
}

#[derive(Default)]
struct DroppedDocument {
    sequence: u64,
    paths: Vec<PathBuf>,
}

impl DroppedDocument {
    fn stage(&mut self, paths: &[PathBuf]) -> Result<Option<u64>, &'static str> {
        self.sequence = self.sequence.wrapping_add(1);
        self.paths.clear();
        if paths.is_empty() {
            return Ok(None);
        }
        if !paths.iter().all(|path| supports_readable_path(path)) {
            return Err("请选择受支持的文档文件。");
        }
        self.paths.extend_from_slice(paths);
        Ok(Some(self.sequence))
    }

    fn take(&mut self, sequence: u64) -> Result<Vec<PathBuf>, &'static str> {
        if self.sequence != sequence {
            return Err("拖入的文件已变化，请重新拖入。");
        }
        if self.paths.is_empty() {
            return Err("请从文件管理器拖入文档文件。");
        }
        Ok(std::mem::take(&mut self.paths))
    }
}

#[derive(Default)]
struct OpenDocuments {
    next_id: u64,
    active: Option<ActiveDocument>,
    inactive: HashMap<PathBuf, ActiveDocument>,
    tabs: Option<Vec<PathBuf>>,
}

impl OpenDocuments {
    fn sessions(&self) -> impl Iterator<Item = &ActiveDocument> {
        self.active.iter().chain(self.inactive.values())
    }
}

#[cfg(all(windows, target_arch = "x86_64"))]
impl DocumentsState {
    pub(super) fn install_when_documents_are_safe(
        &self,
        install: impl FnOnce() -> Result<(), String>,
    ) -> Result<(), String> {
        let _disk = self.disk_io.lock().map_err(|_| "磁盘操作暂不可用。")?;
        let documents = self.documents.lock().map_err(|_| "文档会话暂不可用。")?;
        if documents.sessions().any(ActiveDocument::has_conflict) {
            return Err("仍有文档存在外部修改冲突。请先处理冲突，再安装更新。".into());
        }
        if documents.sessions().any(ActiveDocument::dirty) {
            return Err("仍有文档包含未保存的修改。请先保存文档，再安装更新。".into());
        }
        install()
    }
}

enum TabClose {
    NeedsConfirmation,
    Closed { active_changed: bool },
}

enum ActiveDocument {
    Markdown(Box<MarkdownDocument>),
    Html {
        id: u64,
        key: PathBuf,
        path: PathBuf,
    },
}

struct MarkdownDocument {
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
    #[serde(flatten)]
    content: OpenedContent,
}

#[derive(serde::Serialize)]
#[serde(
    tag = "kind",
    rename_all = "lowercase",
    rename_all_fields = "camelCase"
)]
enum OpenedContent {
    Markdown {
        version: u64,
        format: DocumentFormat,
        status: DocumentStatus,
        preview: PreviewLayout,
        watch_error: Option<String>,
    },
    Html,
}

#[derive(serde::Serialize)]
pub struct DocumentTab {
    id: u64,
    name: String,
    path: String,
    dirty: bool,
}

#[derive(serde::Serialize)]
pub struct DocumentSelection {
    document: Option<OpenedDocument>,
    tabs: Vec<DocumentTab>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    errors: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    recent: Option<Vec<RecentDocument>>,
}

impl OpenDocuments {
    fn activate(&mut self, document: ActiveDocument) {
        if let Some(tabs) = &mut self.tabs
            && !tabs.iter().any(|key| key == document.key())
        {
            tabs.push(document.key().to_owned());
        }
        if let Some(previous) = self.active.replace(document) {
            if self.tabs.is_some() || previous.dirty() || previous.has_conflict() {
                self.inactive.insert(previous.key().to_owned(), previous);
            }
        }
    }

    fn active(&mut self, id: u64) -> Result<&mut MarkdownDocument, String> {
        let document = self
            .active
            .as_mut()
            .filter(|document| document.id() == id)
            .ok_or("当前文件已切换。")?;
        match document {
            ActiveDocument::Markdown(document) => Ok(document),
            ActiveDocument::Html { .. } => Err("HTML 文件只读。".into()),
        }
    }

    fn document_at(&self, key: &Path) -> Option<&ActiveDocument> {
        self.active
            .as_ref()
            .filter(|document| document.key() == key)
            .or_else(|| self.inactive.get(key))
    }

    fn tab_keys(&self) -> &[PathBuf] {
        self.tabs.as_deref().unwrap_or_default()
    }

    fn tab_index(&self, id: u64) -> Result<usize, String> {
        self.tab_keys()
            .iter()
            .position(|key| {
                self.document_at(key)
                    .is_some_and(|document| document.id() == id)
            })
            .ok_or_else(|| "文档标签已关闭。".into())
    }

    fn tab_list(&self) -> Vec<DocumentTab> {
        self.tab_keys()
            .iter()
            .filter_map(|key| self.document_at(key))
            .map(|document| DocumentTab {
                id: document.id(),
                name: file_name(document.path()),
                path: document.path().to_string_lossy().into_owned(),
                dirty: document.dirty(),
            })
            .collect()
    }

    fn set_tab_mode(&mut self, multiple: bool) -> Result<(), String> {
        match (&self.tabs, multiple) {
            (None, true) => {
                self.tabs = Some(
                    self.active
                        .iter()
                        .map(|document| document.key().to_owned())
                        .collect(),
                );
            }
            (Some(keys), false) => {
                if keys
                    .iter()
                    .any(|key| self.inactive.get(key).is_some_and(ActiveDocument::dirty))
                {
                    return Err("请先保存或关闭其他标签中有未保存修改的文档。".into());
                }
                for key in self.tabs.take().unwrap_or_default() {
                    if self
                        .inactive
                        .get(&key)
                        .is_some_and(|document| !document.has_conflict())
                    {
                        self.inactive.remove(&key);
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn close_tab(&mut self, id: u64, discard: bool) -> Result<TabClose, String> {
        let index = self.tab_index(id)?;
        let key = self.tab_keys()[index].clone();
        if !discard && self.document_at(&key).is_some_and(ActiveDocument::dirty) {
            return Ok(TabClose::NeedsConfirmation);
        }
        let active_changed = self
            .active
            .as_ref()
            .is_some_and(|document| document.id() == id);
        if let Some(tabs) = &mut self.tabs {
            tabs.remove(index);
            if active_changed {
                let next = tabs.get(index).or_else(|| tabs.last());
                self.active = next.and_then(|key| self.inactive.remove(key));
            }
        }
        self.inactive.remove(&key);
        Ok(TabClose::Closed { active_changed })
    }
}

impl ActiveDocument {
    fn id(&self) -> u64 {
        match self {
            Self::Markdown(document) => document.id,
            Self::Html { id, .. } => *id,
        }
    }

    fn key(&self) -> &Path {
        match self {
            Self::Markdown(document) => &document.key,
            Self::Html { key, .. } => key,
        }
    }

    fn path(&self) -> &Path {
        match self {
            Self::Markdown(document) => &document.session.path,
            Self::Html { path, .. } => path,
        }
    }

    fn dirty(&self) -> bool {
        matches!(self, Self::Markdown(document) if document.session.version() != document.disk.saved_version)
    }

    fn has_conflict(&self) -> bool {
        matches!(self, Self::Markdown(document) if document.disk.external.is_some())
    }

    fn opened(&self) -> OpenedDocument {
        match self {
            Self::Markdown(document) => document.opened(),
            Self::Html { id, path, .. } => OpenedDocument {
                id: *id,
                name: file_name(path),
                path: path.to_string_lossy().into_owned(),
                content: OpenedContent::Html,
            },
        }
    }

    fn refresh_disk(&mut self) -> Result<(), String> {
        if let Self::Markdown(document) = self {
            document.refresh_disk()?;
        }
        Ok(())
    }
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

impl MarkdownDocument {
    fn opened(&self) -> OpenedDocument {
        let path = &self.session.path;
        OpenedDocument {
            id: self.id,
            name: file_name(path),
            path: path.to_string_lossy().into_owned(),
            content: OpenedContent::Markdown {
                version: self.session.version(),
                format: self.session.format,
                status: self.status(),
                preview: self.session.preview_layout(),
                watch_error: None,
            },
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

#[cfg(windows)]
pub(super) fn active_html_file(window: &Window, id: u64) -> Result<PathBuf, String> {
    let state = window.state::<DocumentsState>();
    let documents = state.documents.lock().map_err(|_| "文档会话暂不可用。")?;
    match &documents.active {
        Some(ActiveDocument::Html {
            id: current, key, ..
        }) if *current == id => Ok(key.clone()),
        _ => Err("当前 HTML 文件已切换。".into()),
    }
}

pub fn confirm_unsaved_close(window: &Window, event: &tauri::WindowEvent) {
    let tauri::WindowEvent::CloseRequested { api, .. } = event else {
        return;
    };
    let state = window.state::<DocumentsState>();
    let unsaved = state
        .documents
        .lock()
        .is_ok_and(|documents| documents.sessions().any(ActiveDocument::dirty));
    if !unsaved {
        return;
    }
    api.prevent_close();
    let _ = window.emit("document-close-review", ());
}

#[tauri::command]
pub fn discard_and_close(window: Window) -> Result<(), String> {
    window.destroy().map_err(|error| error.to_string())
}

pub fn route_document_drop(window: &Window, event: &WindowEvent) {
    if window.label() != "main" {
        return;
    }
    let WindowEvent::DragDrop(event) = event else {
        return;
    };
    match event {
        DragDropEvent::Enter { paths, .. } => {
            let supported = paths.iter().all(|path| supports_readable_path(path));
            let _ = window.emit(
                "document-drop-hover",
                if supported { paths.len() } else { 0 },
            );
        }
        DragDropEvent::Leave => {
            let _ = window.emit("document-drop-hover", 0);
        }
        DragDropEvent::Drop { paths, .. } => {
            let _ = window.emit("document-drop-hover", 0);
            let state = window.state::<DocumentsState>();
            let ready = match state.dropped.lock() {
                Ok(mut dropped) => dropped.stage(paths),
                Err(_) => return,
            };
            match ready {
                Ok(Some(sequence)) => {
                    let _ = window.emit("document-drop-ready", sequence);
                }
                Err(message) => {
                    let _ = window.emit("document-drop-rejected", message);
                }
                Ok(None) => {}
            }
        }
        _ => {}
    }
}

#[tauri::command]
pub async fn open_dropped_document(
    window: Window,
    sequence: u64,
) -> Result<DocumentSelection, String> {
    async_runtime::spawn_blocking(move || {
        let state = window.state::<DocumentsState>();
        let _selection = state
            .selecting
            .try_lock()
            .map_err(|_| "文件选择已在进行。")?;
        let paths = state
            .dropped
            .lock()
            .map_err(|_| "暂时无法打开拖入的文件。")?
            .take(sequence)?;
        if paths.len() > 1 && !tab_mode(&state)? {
            return Err("单文档模式请一次拖入一个文件。".into());
        }
        open_paths(&window, &state, paths, None)
    })
    .await
    .map_err(|_| "文件打开任务已中断。")?
}

#[cfg(test)]
mod drop_tests {
    use super::*;

    #[test]
    fn a_drop_can_only_open_its_current_document_paths_once() {
        let mut state = DroppedDocument::default();
        let markdown = PathBuf::from("字体回归.MARKDOWN");
        let ticket = state
            .stage(std::slice::from_ref(&markdown))
            .unwrap()
            .unwrap();
        assert!(state.take(ticket + 1).is_err());
        assert_eq!(state.take(ticket).unwrap(), vec![markdown.clone()]);
        assert!(state.take(ticket).is_err());

        let stale = state
            .stage(std::slice::from_ref(&markdown))
            .unwrap()
            .unwrap();
        let paths = vec![markdown, PathBuf::from("另一份.md")];
        let batch = state.stage(&paths).unwrap().unwrap();
        assert!(state.take(stale).is_err());
        assert_eq!(state.take(batch).unwrap(), paths);
        assert!(state.stage(&[PathBuf::from("图片.png")]).is_err());
        #[cfg(windows)]
        assert!(
            state
                .stage(&[PathBuf::from("页面.HTML")])
                .unwrap()
                .is_some()
        );
    }
}

#[tauri::command]
pub async fn open_document(window: Window) -> Result<Option<DocumentSelection>, String> {
    async_runtime::spawn_blocking(move || {
        let state = window.state::<DocumentsState>();
        let _selection = state
            .selecting
            .try_lock()
            .map_err(|_| "文件选择已在进行。")?;
        let multiple = tab_mode(&state)?;
        let dialog = window
            .dialog()
            .file()
            .set_parent(&window)
            .set_title("打开文档");
        let dialog = if cfg!(windows) {
            dialog.add_filter("Markdown / HTML", &["md", "markdown", "html", "htm"])
        } else {
            dialog.add_filter("Markdown", &["md", "markdown"])
        };
        let selected = if multiple {
            dialog.blocking_pick_files()
        } else {
            dialog.blocking_pick_file().map(|file| vec![file])
        };
        let Some(selected) = selected else {
            return Ok(None);
        };
        let paths = selected
            .into_iter()
            .map(|file| file.into_path().map_err(|_| "无法取得本地文件路径。"))
            .collect::<Result<Vec<_>, _>>()?;
        open_paths(&window, &state, paths, None).map(Some)
    })
    .await
    .map_err(|_| "文件打开任务已中断。")?
}

#[tauri::command]
pub async fn new_document(window: Window) -> Result<Option<DocumentSelection>, String> {
    async_runtime::spawn_blocking(move || {
        let state = window.state::<DocumentsState>();
        let _selection = state
            .selecting
            .try_lock()
            .map_err(|_| "文件选择已在进行。")?;
        let Some(file) = window
            .dialog()
            .file()
            .set_parent(&window)
            .set_title("新建 Markdown 文档")
            .set_file_name("未命名.md")
            .add_filter("Markdown", &["md", "markdown"])
            .blocking_save_file()
        else {
            return Ok(None);
        };
        let mut path = file.into_path().map_err(|_| "无法取得本地文件路径。")?;
        if path
            .extension()
            .is_none_or(|extension| extension.is_empty())
        {
            path.set_extension("md");
        }
        if !supports_markdown_path(&path) {
            return Err("请选择 .md 或 .markdown 文件名。".into());
        }
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(|error| {
                if error.kind() == std::io::ErrorKind::AlreadyExists {
                    "同名文档已存在，请换一个文件名。".into()
                } else {
                    format!("无法新建文档（{error}）。")
                }
            })?;
        open_paths(&window, &state, vec![path], None).map(Some)
    })
    .await
    .map_err(|_| "新建文档任务已中断。")?
}

#[tauri::command]
pub async fn open_recent_document(
    window: Window,
    path: String,
) -> Result<DocumentSelection, String> {
    async_runtime::spawn_blocking(move || {
        let recent = window.state::<RecentDocuments>();
        let path = recent
            .path(&window, &path)
            .ok_or("该文件已不在最近打开列表中。")?;
        if matches!(path.try_exists(), Ok(false)) {
            recent.forget(&window, &path);
            return Err("该文件已移动或删除。".into());
        }
        open_path(&window, path, None)
    })
    .await
    .map_err(|_| "打开最近文档的任务已中断。")?
}

pub(super) fn open_path(
    window: &Window,
    path: PathBuf,
    workspace_root: Option<&Path>,
) -> Result<DocumentSelection, String> {
    let state = window.state::<DocumentsState>();
    let _selection = state
        .selecting
        .try_lock()
        .map_err(|_| "文件选择已在进行。")?;
    open_paths(window, &state, vec![path], workspace_root)
}

fn tab_mode(state: &DocumentsState) -> Result<bool, String> {
    Ok(state
        .documents
        .lock()
        .map_err(|_| "文档会话暂不可用。")?
        .tabs
        .is_some())
}

fn resolve_path(path: &Path, workspace_root: Option<&Path>) -> Result<PathBuf, String> {
    let key = if is_html(path) {
        canonical_html(path)?
    } else if supports_markdown_path(path) {
        std::fs::canonicalize(path).map_err(|error| format!("无法访问所选文件（{error}）。"))?
    } else {
        return Err("请选择受支持的文档文件。".into());
    };
    if workspace_root.is_some_and(|root| !key.starts_with(root)) || !key.is_file() {
        return Err("无法打开此文件。".into());
    }
    Ok(key)
}

fn open_paths(
    window: &Window,
    state: &DocumentsState,
    paths: Vec<PathBuf>,
    workspace_root: Option<&Path>,
) -> Result<DocumentSelection, String> {
    let mut errors = Vec::new();
    let mut opened = Vec::new();
    for path in paths {
        let result = resolve_path(&path, workspace_root).and_then(|key| {
            open_selected(state, path.clone(), key.clone())?;
            Ok(key)
        });
        match result {
            Ok(key) => opened.push(RecentPath { path, key }),
            Err(error) => {
                let name = path
                    .file_name()
                    .unwrap_or(path.as_os_str())
                    .to_string_lossy();
                errors.push(format!("{name}：{error}"));
            }
        }
    }
    if opened.is_empty() {
        return Err(errors.join("\n"));
    }
    let mut selection = finish_selection(window, state, true, errors)?;
    selection.recent = Some(window.state::<RecentDocuments>().remember(window, opened));
    Ok(selection)
}

fn finish_selection(
    window: &Window,
    state: &DocumentsState,
    rebind: bool,
    errors: Vec<String>,
) -> Result<DocumentSelection, String> {
    let (active, tabs) = {
        let documents = state.documents.lock().map_err(|_| "文档会话暂不可用。")?;
        (
            documents
                .active
                .as_ref()
                .map(|document| (document.key().to_owned(), document.opened())),
            documents.tab_list(),
        )
    };
    let document = if let Some((key, mut opened)) = active {
        if rebind {
            if let OpenedContent::Markdown { watch_error, .. } = &mut opened.content {
                *watch_error = state.watcher.bind(window.app_handle().clone(), &key).err();
            } else {
                state.watcher.clear();
            }
            let _ = window.set_title(&format!("{} — JustMD", opened.name));
        }
        Some(opened)
    } else {
        state.watcher.clear();
        let _ = window.set_title("JustMD");
        None
    };
    Ok(DocumentSelection {
        document,
        tabs,
        errors,
        recent: None,
    })
}

fn open_selected(state: &DocumentsState, path: PathBuf, key: PathBuf) -> Result<(), String> {
    let _disk = state.disk_io.lock().map_err(|_| "磁盘操作暂不可用。")?;
    {
        let mut documents = state.documents.lock().map_err(|_| "文档会话暂不可用。")?;
        if let Some(active) = &mut documents.active {
            let refresh = active.refresh_disk();
            if active.key() == key {
                refresh?;
                return Ok(());
            }
        }
        if let Some(mut document) = documents.inactive.remove(&key) {
            let _ = document.refresh_disk();
            documents.activate(document);
            return Ok(());
        }
    }

    let markdown = if is_html(&path) {
        None
    } else {
        let snapshot = read_disk(&key)?;
        Some((
            DocumentSession::new(path.clone(), snapshot.markdown()?),
            snapshot.stamp,
        ))
    };
    let mut documents = state.documents.lock().map_err(|_| "文档会话暂不可用。")?;
    documents.next_id += 1;
    let id = documents.next_id;
    let document = match markdown {
        Some((session, stamp)) => ActiveDocument::Markdown(Box::new(MarkdownDocument {
            id,
            key,
            session,
            disk: DiskState::new(stamp),
        })),
        None => ActiveDocument::Html { id, key, path },
    };
    documents.activate(document);
    Ok(())
}

#[tauri::command]
pub async fn set_document_tab_mode(
    window: Window,
    multiple: bool,
) -> Result<Vec<DocumentTab>, String> {
    async_runtime::spawn_blocking(move || {
        let state = window.state::<DocumentsState>();
        let _selection = state
            .selecting
            .try_lock()
            .map_err(|_| "文件选择已在进行。")?;
        let mut documents = state.documents.lock().map_err(|_| "文档会话暂不可用。")?;
        documents.set_tab_mode(multiple)?;
        Ok(documents.tab_list())
    })
    .await
    .map_err(|_| "文档打开方式切换任务已中断。")?
}

#[tauri::command]
pub async fn activate_document_tab(window: Window, id: u64) -> Result<DocumentSelection, String> {
    async_runtime::spawn_blocking(move || {
        let state = window.state::<DocumentsState>();
        let _selection = state
            .selecting
            .try_lock()
            .map_err(|_| "文件选择已在进行。")?;
        let key = {
            let documents = state.documents.lock().map_err(|_| "文档会话暂不可用。")?;
            documents.tab_keys()[documents.tab_index(id)?].clone()
        };
        // An open tab already owns its session, even if the disk file is temporarily unavailable.
        open_selected(&state, key.clone(), key)?;
        finish_selection(&window, &state, true, Vec::new())
    })
    .await
    .map_err(|_| "文档切换任务已中断。")?
}

#[tauri::command]
pub async fn close_document_tab(
    window: Window,
    id: u64,
    discard: bool,
) -> Result<Option<DocumentSelection>, String> {
    async_runtime::spawn_blocking(move || {
        let state = window.state::<DocumentsState>();
        let _selection = state
            .selecting
            .try_lock()
            .map_err(|_| "文件选择已在进行。")?;
        let active_changed = {
            let _disk = state.disk_io.lock().map_err(|_| "磁盘操作暂不可用。")?;
            let mut documents = state.documents.lock().map_err(|_| "文档会话暂不可用。")?;
            let TabClose::Closed { active_changed } = documents.close_tab(id, discard)? else {
                return Ok(None);
            };
            if active_changed && let Some(active) = &mut documents.active {
                let _ = active.refresh_disk();
            }
            active_changed
        };
        finish_selection(&window, &state, active_changed, Vec::new()).map(Some)
    })
    .await
    .map_err(|_| "文档关闭任务已中断。")?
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
    operation: impl FnOnce(&mut MarkdownDocument) -> Result<T, String> + Send + 'static,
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
    action: impl FnOnce(&mut MarkdownDocument) -> Result<T, String> + Send + 'static,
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
