use std::{
    collections::HashMap,
    io::Write,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use justmd_core::{
    disk::{DiskSnapshot, write_copy},
    document::{DocumentSession, InstantLayout, InstantPiece, PreviewLayout, TextEdit},
    storage::{DocumentFormat, supports_markdown_path},
};
use tauri::{
    AppHandle, DragDropEvent, Emitter, EventTarget, Manager, Webview, WebviewEvent,
    WebviewWindowBuilder, Window, WindowEvent, async_runtime,
};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;

use super::disk_state::{ActiveWatch, ConflictStatus, DiskState, DocumentStatus};
use super::offline_html::{canonical_html, is_html};
use super::recent_documents::{RecentDocument, RecentDocuments, RecentPath};
use super::window_sessions::{WindowSessions, window_session};

#[path = "document_storage.rs"]
pub mod document_storage;

#[path = "document_resources.rs"]
pub mod document_resources;

pub(super) fn supports_readable_path(path: &Path) -> bool {
    supports_markdown_path(path) || (cfg!(windows) && is_html(path))
}

#[derive(Default)]
pub struct DocumentsState {
    selecting: Mutex<()>,
    disk_io: Arc<Mutex<()>>,
    documents: Mutex<OpenDocuments>,
    watcher: ActiveWatch,
    dropped: Mutex<DroppedDocument>,
}

impl DocumentsState {
    pub(super) fn with_disk_lock(disk_io: Arc<Mutex<()>>) -> Self {
        Self {
            disk_io,
            ..Self::default()
        }
    }

    pub(super) fn draft_id(&self, key: &Path) -> Result<Option<u64>, String> {
        let documents = self.documents.lock().map_err(|_| "文档会话暂不可用。")?;
        Ok(match documents.document_at(key) {
            Some(ActiveDocument::Markdown(doc)) if doc.draft => Some(doc.id),
            _ => None,
        })
    }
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

#[cfg(any(target_os = "macos", all(windows, target_arch = "x86_64")))]
impl DocumentsState {
    pub(super) fn install_when_documents_are_safe<'a>(
        states: impl Iterator<Item = &'a Self>,
        install: impl FnOnce() -> Result<(), String>,
    ) -> Result<(), String> {
        let documents = states
            .map(|state| state.documents.lock())
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| "文档会话暂不可用。")?;
        if documents
            .iter()
            .flat_map(|window| window.sessions())
            .any(ActiveDocument::has_conflict)
        {
            return Err("仍有文档存在外部修改冲突。请先处理冲突，再安装更新。".into());
        }
        if documents
            .iter()
            .flat_map(|window| window.sessions())
            .any(ActiveDocument::dirty)
        {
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
    draft: bool,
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
        draft: bool,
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
    #[serde(rename = "focusedExisting")]
    focused_existing: bool,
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
        if let Some(previous) = self.active.replace(document)
            && (self.tabs.is_some() || previous.dirty() || previous.has_conflict())
        {
            self.inactive.insert(previous.key().to_owned(), previous);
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

    fn document_for_save(
        &mut self,
        id: u64,
        background: bool,
    ) -> Result<&mut MarkdownDocument, String> {
        if !background || self.active.as_ref().is_some_and(|doc| doc.id() == id) {
            return self.active(id);
        }
        match self.inactive.values_mut().find(|doc| doc.id() == id) {
            Some(ActiveDocument::Markdown(document)) => Ok(document),
            _ => Err("原文档已关闭。".into()),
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
                name: document.display_name(),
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
        if let Some(ActiveDocument::Markdown(doc)) = self.document_at(&key)
            && doc.draft
        {
            remove_draft(&doc.key)?;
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

    fn display_name(&self) -> String {
        match self {
            Self::Markdown(doc) => doc.display_name(),
            _ => file_name(self.path()),
        }
    }

    fn dirty(&self) -> bool {
        matches!(self, Self::Markdown(document) if document.draft || document.session.version() != document.disk.saved_version)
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
    fn display_name(&self) -> String {
        if self.draft {
            if self.id == 1 {
                "未命名.md".into()
            } else {
                format!("未命名 {}.md", self.id)
            }
        } else {
            file_name(&self.session.path)
        }
    }

    fn opened(&self) -> OpenedDocument {
        let path = &self.session.path;
        OpenedDocument {
            id: self.id,
            name: self.display_name(),
            path: path.to_string_lossy().into_owned(),
            content: OpenedContent::Markdown {
                version: self.session.version(),
                draft: self.draft,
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
    let session = window_session(window)?;
    let state = &session.documents;
    let documents = state.documents.lock().map_err(|_| "文档会话暂不可用。")?;
    match &documents.active {
        Some(ActiveDocument::Html {
            id: current, key, ..
        }) if *current == id => Ok(key.clone()),
        _ => Err("当前 HTML 文件已切换。".into()),
    }
}

pub fn route_window_close(window: &Window, event: &tauri::WindowEvent) {
    let tauri::WindowEvent::CloseRequested { api, .. } = event else {
        return;
    };
    if !window.state::<WindowSessions>().contains(window.label()) {
        return;
    }
    api.prevent_close();
    let _ = window.emit_to(window.label(), "document-close-requested", ());
}

#[tauri::command]
pub async fn complete_window_close(window: Window, discard: bool) -> Result<(), String> {
    async_runtime::spawn_blocking(move || {
        let session = window_session(&window)?;
        let state = &session.documents;
        {
            let _disk = state.disk_io.lock().map_err(|_| "磁盘操作暂不可用。")?;
            let documents = state.documents.lock().map_err(|_| "文档会话暂不可用。")?;
            if discard {
                let recent = window.state::<RecentDocuments>();
                for document in documents.sessions() {
                    if let ActiveDocument::Markdown(doc) = document
                        && doc.draft
                    {
                        remove_draft(&doc.key)?;
                        recent.forget(&window, &doc.session.path);
                    }
                }
            } else if documents.sessions().any(ActiveDocument::dirty) {
                return Err("仍有未保存的内容，请重新确认关闭。".into());
            }
        }
        #[cfg(windows)]
        crate::placement::save(&window);
        window.destroy().map_err(|error| error.to_string())
    })
    .await
    .map_err(|_| "关闭窗口任务已中断。")?
}

pub fn route_document_drop(window: &Window, event: &WindowEvent) {
    if let WindowEvent::DragDrop(event) = event {
        handle_document_drop(window, event);
    }
}

pub fn route_webview_document_drop(webview: &Webview, event: &WebviewEvent) {
    if let WebviewEvent::DragDrop(event) = event {
        handle_document_drop(&webview.window(), event);
    }
}

fn handle_document_drop(window: &Window, event: &DragDropEvent) {
    let Ok(session) = window_session(window) else {
        return;
    };
    let target = EventTarget::webview(window.label());
    match event {
        DragDropEvent::Enter { paths, .. } => {
            let supported = paths.iter().all(|path| supports_readable_path(path));
            let _ = window.emit_to(
                target,
                "document-drop-hover",
                if supported { paths.len() } else { 0 },
            );
        }
        DragDropEvent::Leave => {
            let _ = window.emit_to(target.clone(), "document-drop-hover", 0);
        }
        DragDropEvent::Drop { paths, .. } => {
            let _ = window.emit_to(target.clone(), "document-drop-hover", 0);
            let ready = match session.documents.dropped.lock() {
                Ok(mut dropped) => dropped.stage(paths),
                Err(_) => return,
            };
            match ready {
                Ok(Some(sequence)) => {
                    let _ = window.emit_to(target, "document-drop-ready", sequence);
                }
                Err(message) => {
                    let _ = window.emit_to(target, "document-drop-rejected", message);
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
    new_window: bool,
) -> Result<Option<DocumentSelection>, String> {
    async_runtime::spawn_blocking(move || {
        let session = window_session(&window)?;
        let state = &session.documents;
        let paths = state
            .dropped
            .lock()
            .map_err(|_| "暂时无法打开拖入的文件。")?
            .take(sequence)?;
        if paths.len() > 1 && !tab_mode(state)? {
            return Err("单文档模式请一次拖入一个文件。".into());
        }
        if new_window {
            open_drop_window(window.app_handle(), paths)?;
            return Ok(None);
        }
        let _selection = state
            .selecting
            .try_lock()
            .map_err(|_| "文件选择已在进行。")?;
        open_paths(&window, state, paths, None).map(Some)
    })
    .await
    .map_err(|_| "文件打开任务已中断。")?
}

#[cfg(target_os = "macos")]
pub fn open_finder_files(app: &AppHandle, urls: Vec<tauri::Url>) -> Result<(), String> {
    let sessions = app.state::<WindowSessions>();
    for path in urls.into_iter().filter_map(|url| url.to_file_path().ok()) {
        if supports_readable_path(&path) && path.is_file() && !sessions.queue_startup_file(&path)? {
            open_drop_window(app, vec![path])?;
        }
    }
    Ok(())
}

fn open_drop_window(app: &AppHandle, paths: Vec<PathBuf>) -> Result<(), String> {
    let mut config = app
        .config()
        .app
        .windows
        .iter()
        .find(|config| config.label == "main")
        .cloned()
        .ok_or("找不到窗口配置。")?;
    let sessions = app.state::<WindowSessions>();
    let label = sessions.register_drop(paths)?;
    config.label.clone_from(&label);
    config.visible = false;
    match WebviewWindowBuilder::from_config(app, &config).and_then(|builder| builder.build()) {
        Ok(_) => Ok(()),
        Err(error) => {
            sessions.remove(&label);
            Err(format!("无法打开新的文档窗口（{error}）。"))
        }
    }
}

#[tauri::command]
pub async fn open_initial_drop(window: Window) -> Result<Option<DocumentSelection>, String> {
    async_runtime::spawn_blocking(move || {
        let session = window_session(&window)?;
        let paths = session
            .initial_paths
            .lock()
            .map_err(|_| "拖入文件暂不可用。")?
            .take()
            .unwrap_or_default();
        if paths.is_empty() {
            return Ok(None);
        }
        let state = &session.documents;
        let _selection = state
            .selecting
            .try_lock()
            .map_err(|_| "文件选择已在进行。")?;
        let result = open_paths(&window, state, paths, None);
        if result
            .as_ref()
            .is_ok_and(|selection| selection.focused_existing)
        {
            let _ = window.destroy();
            return Ok(None);
        }
        let _ = window.show();
        let _ = window.set_focus();
        result.map(Some)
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
        let session = window_session(&window)?;
        let state = &session.documents;
        let _selection = state
            .selecting
            .try_lock()
            .map_err(|_| "文件选择已在进行。")?;
        let multiple = tab_mode(state)?;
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
        open_paths(&window, state, paths, None).map(Some)
    })
    .await
    .map_err(|_| "文件打开任务已中断。")?
}

#[tauri::command]
pub async fn new_document(window: Window) -> Result<Option<DocumentSelection>, String> {
    async_runtime::spawn_blocking(move || {
        let session = window_session(&window)?;
        let state = &session.documents;
        let _selection = state
            .selecting
            .try_lock()
            .map_err(|_| "文件选择已在进行。")?;
        let folder = draft_folder(&window)?;
        std::fs::create_dir_all(&folder)
            .map_err(|error| format!("无法创建草稿目录（{error}）。"))?;
        let temporary = tempfile::Builder::new()
            .prefix("draft-")
            .suffix(".md")
            .tempfile_in(folder)
            .map_err(|error| format!("无法新建草稿（{error}）。"))?;
        let (file, path) = temporary
            .keep()
            .map_err(|error| format!("无法保留草稿（{error}）。"))?;
        drop(file);
        open_paths(&window, state, vec![path], None).map(Some)
    })
    .await
    .map_err(|_| "新建文档任务已中断。")?
}

fn draft_folder(window: &Window) -> Result<PathBuf, String> {
    window
        .path()
        .app_cache_dir()
        .map(|path| path.join("markdown-drafts"))
        .map_err(|error| format!("无法定位草稿目录（{error}）。"))
}

fn remove_draft(path: &Path) -> Result<(), String> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!("无法清理草稿（{error}）。")),
    }
}

#[derive(serde::Serialize)]
pub struct UnsavedDocument {
    id: u64,
    version: u64,
    draft: bool,
    name: String,
}

#[tauri::command]
pub fn unsaved_documents(window: Window) -> Result<Vec<UnsavedDocument>, String> {
    let session = window_session(&window)?;
    let state = &session.documents;
    let documents = state.documents.lock().map_err(|_| "文档会话暂不可用。")?;
    let active = documents.active.as_ref().map(ActiveDocument::id);
    let mut pending: Vec<_> = documents
        .sessions()
        .filter(|doc| doc.dirty())
        .filter_map(|item| match item {
            ActiveDocument::Markdown(doc) => Some(UnsavedDocument {
                id: doc.id,
                version: doc.session.version(),
                draft: doc.draft,
                name: doc.display_name(),
            }),
            _ => None,
        })
        .collect();
    pending.sort_by_key(|doc| (Some(doc.id) != active, doc.id));
    Ok(pending)
}

#[cfg(test)]
mod draft_tests {
    use super::{document_storage::publish_draft, *};
    use justmd_core::document::TextPoint;

    #[cfg(any(target_os = "macos", all(windows, target_arch = "x86_64")))]
    #[test]
    fn updater_checks_other_windows_before_installing() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("update-test.md");
        std::fs::write(&file, "saved").unwrap();
        let main = DocumentsState::default();
        let other = DocumentsState::default();
        let key = resolve_path(&file, None).unwrap();
        open_selected(&other, file.clone(), key.clone(), false).unwrap();
        let check = || [&main, &other].into_iter();
        DocumentsState::install_when_documents_are_safe(check(), || Ok(())).unwrap();
        std::fs::write(&file, "external edit").unwrap();
        open_selected(&other, file.clone(), key.clone(), false).unwrap();
        let conflict =
            DocumentsState::install_when_documents_are_safe(check(), || panic!("conflict"));
        assert!(conflict.unwrap_err().contains("冲突"));

        let draft = DocumentsState::default();
        open_selected(&draft, file, key, true).unwrap();
        let dirty =
            DocumentsState::install_when_documents_are_safe([&main, &draft].into_iter(), || {
                panic!("unsaved draft")
            });
        assert!(dirty.unwrap_err().contains("未保存"));
    }

    #[test]
    fn a_draft_can_be_published_without_overwriting_then_rebinds_its_tab() {
        let root = tempfile::tempdir().unwrap();
        let draft = root.path().join("draft-sample.md");
        let existing = root.path().join("existing.md");
        let destination = root.path().join("保存的草稿.md");
        std::fs::write(&draft, "\u{feff}# 草稿\r\n").unwrap();
        std::fs::write(&existing, "源文件不变").unwrap();
        let state = DocumentsState::default();
        state.documents.lock().unwrap().set_tab_mode(true).unwrap();
        let key = resolve_path(&draft, None).unwrap();
        open_selected(&state, draft.clone(), key.clone(), true).unwrap();
        {
            let mut documents = state.documents.lock().unwrap();
            assert!(documents.active.as_ref().unwrap().dirty());
            let edit = TextEdit {
                from: TextPoint { line: 1, column: 2 },
                to: TextPoint { line: 1, column: 4 },
                insert: "编辑内容".into(),
            };
            documents
                .active(1)
                .unwrap()
                .session
                .apply_edits(0, vec![edit])
                .unwrap();
        }
        assert!(publish_draft(&state, 1, 1, existing.clone(), existing.clone()).is_err());
        assert_eq!(std::fs::read(&existing).unwrap(), "源文件不变".as_bytes());
        assert!(draft.is_file());
        let (_, published_key, rebind, errors) =
            publish_draft(&state, 1, 1, destination.clone(), destination.clone()).unwrap();
        assert!(rebind);
        assert!(errors.is_empty());
        assert!(!draft.exists());
        assert_eq!(
            std::fs::read(&destination).unwrap(),
            "\u{feff}# 编辑内容\r\n".as_bytes()
        );
        let mut documents = state.documents.lock().unwrap();
        assert_eq!(documents.tab_keys(), &[published_key]);
        assert!(!documents.active.as_ref().unwrap().dirty());
        let active = documents.active(1).unwrap();
        assert!(!active.draft);
        assert_eq!(active.session.path, destination);
        assert_eq!(active.disk.saved_version, 1);
    }

    #[test]
    fn cached_drafts_require_confirmation_and_discard_only_the_cache() {
        let root = tempfile::tempdir().unwrap();
        let draft = root.path().join("draft-sample.md");
        let other = root.path().join("existing.md");
        std::fs::write(&draft, "草稿").unwrap();
        std::fs::write(&other, "现有文档").unwrap();
        let state = DocumentsState::default();
        state.documents.lock().unwrap().set_tab_mode(true).unwrap();
        open_selected(
            &state,
            draft.clone(),
            resolve_path(&draft, None).unwrap(),
            true,
        )
        .unwrap();
        let mut documents = state.documents.lock().unwrap();
        assert!(matches!(
            documents.close_tab(1, false).unwrap(),
            TabClose::NeedsConfirmation
        ));
        assert!(draft.exists());
        assert!(matches!(
            documents.close_tab(1, true).unwrap(),
            TabClose::Closed { .. }
        ));
        assert!(!draft.exists());
        assert_eq!(std::fs::read(&other).unwrap(), "现有文档".as_bytes());
    }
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
    let session = window_session(window)?;
    let state = &session.documents;
    let _selection = state
        .selecting
        .try_lock()
        .map_err(|_| "文件选择已在进行。")?;
    open_paths(window, state, vec![path], workspace_root)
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
    let mut existing_draft = None;
    let drafts = draft_folder(window)
        .ok()
        .and_then(|path| path.canonicalize().ok());
    for path in paths {
        let result = resolve_path(&path, workspace_root).and_then(|key| {
            let draft = drafts
                .as_deref()
                .is_some_and(|folder| key.parent() == Some(folder))
                && file_name(&key).starts_with("draft-");
            let _disk = state.disk_io.lock().map_err(|_| "磁盘操作暂不可用。")?;
            if draft
                && let Some(owner) = window
                    .state::<WindowSessions>()
                    .other_draft_owner(window.label(), &key)?
            {
                existing_draft.get_or_insert(owner);
                return Ok(None);
            }
            open_selected(state, path.clone(), key.clone(), draft)?;
            Ok(Some((key, draft)))
        });
        match result {
            Ok(Some((key, draft))) => opened.push(RecentPath { path, key, draft }),
            Ok(None) => (),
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
        if let Some((label, id)) = existing_draft {
            let owner = window
                .get_webview_window(&label)
                .ok_or("草稿窗口已关闭，请重新打开。")?;
            let _ = owner.unminimize();
            let _ = owner.set_focus();
            let _ = window.emit_to(label, "document-focus-draft", id);
            return Ok(DocumentSelection {
                document: None,
                tabs: Vec::new(),
                errors,
                recent: None,
                focused_existing: true,
            });
        }
        return Err(errors.join("\n"));
    }
    if existing_draft.is_some() {
        errors.push("已有草稿仍在原窗口中编辑。".into());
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
                *watch_error = state.watcher.bind(window.clone(), &key).err();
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
        focused_existing: false,
        errors,
        recent: None,
    })
}

fn open_selected(
    state: &DocumentsState,
    path: PathBuf,
    key: PathBuf,
    draft: bool,
) -> Result<(), String> {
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
            draft,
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
        let session = window_session(&window)?;
        let state = &session.documents;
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
        let session = window_session(&window)?;
        let state = &session.documents;
        let _selection = state
            .selecting
            .try_lock()
            .map_err(|_| "文件选择已在进行。")?;
        let key = {
            let documents = state.documents.lock().map_err(|_| "文档会话暂不可用。")?;
            match documents.tab_index(id) {
                Ok(index) => documents.tab_keys()[index].clone(),
                Err(error) => documents
                    .sessions()
                    .find_map(|document| match document {
                        ActiveDocument::Markdown(doc) if doc.draft && doc.id == id => {
                            Some(doc.key.clone())
                        }
                        _ => None,
                    })
                    .ok_or(error)?,
            }
        };
        // An open tab already owns its session, even if the disk file is temporarily unavailable.
        {
            let _disk = state.disk_io.lock().map_err(|_| "磁盘操作暂不可用。")?;
            open_selected(state, key.clone(), key, false)?;
        }
        finish_selection(&window, state, true, Vec::new())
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
        let session = window_session(&window)?;
        let state = &session.documents;
        let _selection = state
            .selecting
            .try_lock()
            .map_err(|_| "文件选择已在进行。")?;
        let (active_changed, forgotten) = {
            let _disk = state.disk_io.lock().map_err(|_| "磁盘操作暂不可用。")?;
            let mut documents = state.documents.lock().map_err(|_| "文档会话暂不可用。")?;
            let forgotten = documents.sessions().find_map(|doc| match doc {
                ActiveDocument::Markdown(doc) if doc.id == id && doc.draft => {
                    Some(doc.session.path.clone())
                }
                _ => None,
            });
            let TabClose::Closed { active_changed } = documents.close_tab(id, discard)? else {
                return Ok(None);
            };
            if active_changed && let Some(active) = &mut documents.active {
                let _ = active.refresh_disk();
            }
            (active_changed, forgotten)
        };
        let mut selection = finish_selection(&window, state, active_changed, Vec::new())?;
        if let Some(path) = forgotten {
            let recent = window.state::<RecentDocuments>();
            recent.forget(&window, &path);
            selection.recent = Some(recent.list(&window));
        }
        Ok(Some(selection))
    })
    .await
    .map_err(|_| "文档关闭任务已中断。")?
}

#[tauri::command]
pub async fn document_source(window: Window, id: u64, version: u64) -> Result<String, String> {
    with_document(window, id, version, |document| Ok(document.session.text())).await
}

#[tauri::command]
pub async fn document_table(
    window: Window,
    id: u64,
    version: u64,
    index: usize,
) -> Result<justmd_core::document::TableSource, String> {
    with_document(window, id, version, move |document| {
        document
            .session
            .table_source(index)
            .ok_or_else(|| "此表格已不可用。".into())
    })
    .await
}

#[tauri::command]
pub async fn document_table_insertion(
    window: Window,
    id: u64,
    version: u64,
    edit: justmd_core::document::TextEdit,
    line: usize,
) -> Result<justmd_core::document::TableInsertion, String> {
    with_document(window, id, version, move |document| {
        document.session.table_insertion(&edit, line)
    })
    .await
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ExportFormat {
    Markdown,
    Html,
    Pdf,
}

#[tauri::command]
pub async fn export_document(
    window: Window,
    id: u64,
    version: u64,
    format: ExportFormat,
) -> Result<Option<String>, String> {
    async_runtime::spawn_blocking(move || {
        let session = window_session(&window)?;
        let state = &session.documents;
        let selection = state
            .selecting
            .try_lock()
            .map_err(|_| "文件选择已在进行。")?;
        let (original, buffer) = {
            let mut documents = state.documents.lock().map_err(|_| "文档会话暂不可用。")?;
            let active = documents.active(id)?;
            if active.session.version() != version {
                return Err("文档已更新，请重新导出。".into());
            }
            (active.key.clone(), active.session.save_buffer())
        };
        let (kind, extension) = match format {
            ExportFormat::Markdown => ("Markdown", "md"),
            ExportFormat::Html => ("HTML", "html"),
            ExportFormat::Pdf if cfg!(windows) => ("PDF", "pdf"),
            ExportFormat::Pdf => return Err("当前平台尚未接通 PDF 导出。".into()),
        };
        let stem = original.file_stem().unwrap_or_default().to_string_lossy();
        let selected = window
            .dialog()
            .file()
            .set_parent(&window)
            .set_title(format!("导出 {kind}"))
            .set_file_name(format!("{stem} - 导出.{extension}"))
            .add_filter(kind, &[extension])
            .blocking_save_file();
        drop(selection);
        let Some(selected) = selected else {
            return Ok(None);
        };
        let path = selected.into_path().map_err(|_| "未能取得导出路径。")?;
        if !path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case(extension))
        {
            return Err(format!("请选择 .{extension} 扩展名。"));
        }
        let parent = path
            .parent()
            .and_then(|p| p.canonicalize().ok())
            .ok_or("无法访问导出目录。")?;
        let name = path.file_name().ok_or("导出文件名无效。")?;
        let target = parent.join(name);
        if target.canonicalize().is_ok_and(|target| target == original) {
            return Err("请选择与源文件不同的导出路径。".into());
        }
        if matches!(format, ExportFormat::Markdown) {
            write_copy(&target, &buffer)
                .map_err(|error| format!("无法写入 Markdown 副本（{error}）。"))?;
            return Ok(Some(name.to_string_lossy().into_owned()));
        }
        let root = document_resources::resource_root(&window, &original)?;
        let folder = original.parent().ok_or("文档目录无效。")?;
        let html = export_html(
            &stem,
            &buffer.render_html(|path| {
                document_resources::local_image_data(&root, folder, path)
                    .ok()
                    .flatten()
            }),
        );
        let io = |error: std::io::Error| format!("导出失败（{error}）。");
        let mut temp = tempfile::Builder::new()
            .prefix(".justmd-export-")
            .suffix(".tmp")
            .tempfile_in(&parent)
            .map_err(io)?;
        match format {
            ExportFormat::Html => {
                temp.write_all(html.as_bytes()).map_err(io)?;
            }
            #[cfg(windows)]
            ExportFormat::Pdf => {
                let staged = temp.into_temp_path();
                super::export_pdf::print(window.app_handle(), &html, &staged)?;
                staged
                    .persist_noclobber(&target)
                    .map_err(|error| io(error.error))?;
                return Ok(Some(name.to_string_lossy().into_owned()));
            }
            _ => unreachable!(),
        }
        temp.as_file().sync_all().map_err(io)?;
        temp.into_temp_path()
            .persist_noclobber(&target)
            .map_err(|error| io(error.error))?;
        Ok(Some(name.to_string_lossy().into_owned()))
    })
    .await
    .map_err(|_| "导出任务已中断。")?
}

fn export_html(title: &str, content: &str) -> String {
    let title = title
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    format!(
        "<!doctype html><html lang=\"zh-CN\"><head><meta charset=\"UTF-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"><meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; style-src 'unsafe-inline'; img-src 'self' data:\"><title>{title}</title><style>\
      body{{font:16px/1.7 system-ui,sans-serif;max-width:52rem;margin:2rem auto;padding:0 1.2rem;color:#18181b}}\
      h1,h2,h3{{line-height:1.3}} a{{color:#2457aa}} img{{max-width:100%}}\
      table{{border-collapse:collapse;max-width:100%}}th,td{{border:1px solid #d4d4d8;padding:.3rem .6rem}}\
      pre{{white-space:pre-wrap;overflow-wrap:anywhere;padding:.65rem;background:#f4f4f5}} blockquote{{margin-left:0;border-left:3px solid #2457aa;padding-left:1rem}}\
      math{{font-family:'Cambria Math',math}}.document-math-block{{display:block;text-align:center;margin:.8em 0;overflow-x:auto}}\
      .document-toc ol{{list-style:none;padding:0}}.document-toc li{{margin-inline-start:calc(var(--toc-indent,0)*.9em)}}\
      .document-footnotes{{margin-top:2em;border-top:1px solid #d4d4d8;padding-top:.75em}}\
      .document-footnotes li>p:last-of-type{{display:inline}}.document-alert-title{{font-weight:650}}\
      @media print{{body{{max-width:none;margin:0}}h1,h2,h3{{break-after:avoid}}tr{{break-inside:avoid}}}}\
      </style></head><body>{content}</body></html>"
    )
}

#[tauri::command]
pub async fn document_outline(
    window: Window,
    id: u64,
    version: u64,
) -> Result<Vec<justmd_core::document::PreviewAnchor>, String> {
    with_document(window, id, version, |document| {
        Ok(document.session.outline())
    })
    .await
}

#[tauri::command]
pub async fn document_search_html(window: Window, id: u64, version: u64) -> Result<String, String> {
    with_document(window, id, version, |document| {
        Ok(document.session.render_search_html())
    })
    .await
}

#[tauri::command]
pub async fn document_preview(
    window: Window,
    id: u64,
    version: u64,
    obsidian: bool,
) -> Result<PreviewLayout, String> {
    with_document(window, id, version, move |document| {
        document.session.set_obsidian(obsidian);
        Ok(document.session.preview_layout())
    })
    .await
}

#[tauri::command]
pub async fn instant_layout(
    window: Window,
    id: u64,
    version: u64,
    obsidian: bool,
) -> Result<InstantLayout, String> {
    with_document(window, id, version, move |document| {
        document.session.set_obsidian(obsidian);
        Ok(document.session.instant_layout())
    })
    .await
}

#[tauri::command]
pub async fn instant_page(
    window: Window,
    id: u64,
    version: u64,
    first_line: usize,
    end_line: Option<usize>,
) -> Result<Vec<InstantPiece>, String> {
    with_document(window, id, version, move |document| {
        document
            .session
            .instant_pieces(first_line, end_line)
            .ok_or_else(|| "即时编辑区块已失效。".into())
    })
    .await
}

#[tauri::command]
pub async fn preview_chunk(
    window: Window,
    id: u64,
    version: u64,
    chunk: usize,
) -> Result<String, String> {
    with_document(window, id, version, move |document| {
        document
            .session
            .render_chunk(chunk)
            .ok_or_else(|| "该预览区块已不可用。".into())
    })
    .await
}

#[tauri::command]
pub async fn apply_source_edits(
    window: Window,
    id: u64,
    version: u64,
    edits: Vec<TextEdit>,
) -> Result<DocumentStatus, String> {
    with_document(window, id, version, move |document| {
        if document.session.apply_edits(version, edits)? != version {
            document.disk.sequence += 1;
        }
        Ok(document.status())
    })
    .await
}

async fn with_document<T: Send + 'static>(
    window: Window,
    id: u64,
    version: u64,
    operation: impl FnOnce(&mut MarkdownDocument) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    async_runtime::spawn_blocking(move || {
        let session = window_session(&window)?;
        let state = &session.documents;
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
