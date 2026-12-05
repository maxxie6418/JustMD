use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

use tauri::{Manager, Window, WindowEvent};

use super::{DocumentsState, WorkspaceState};

#[derive(Default)]
pub struct WindowSessions {
    sessions: Mutex<HashMap<String, Arc<WindowSession>>>,
    next_label: AtomicU64,
    disk_io: Arc<Mutex<()>>,
}

pub(super) struct WindowSession {
    pub(super) documents: DocumentsState,
    pub(super) workspace: WorkspaceState,
    pub(super) initial_paths: Mutex<Vec<PathBuf>>,
    #[cfg(windows)]
    pub(super) offline_html: super::OfflineHtmlState,
}

impl WindowSessions {
    pub fn register_main(&self) -> Result<(), String> {
        let paths = std::env::args_os()
            .skip(1)
            .map(PathBuf::from)
            .filter(|path| super::documents::supports_readable_path(path) && path.is_file())
            .collect();
        self.register("main", paths)
    }

    pub(super) fn register_drop(&self, paths: Vec<PathBuf>) -> Result<String, String> {
        let number = self.next_label.fetch_add(1, Ordering::Relaxed);
        let label = format!("document-{number}");
        self.register(&label, paths)?;
        Ok(label)
    }

    fn register(&self, label: &str, paths: Vec<PathBuf>) -> Result<(), String> {
        let session = WindowSession {
            documents: DocumentsState::with_disk_lock(self.disk_io.clone()),
            workspace: WorkspaceState::default(),
            initial_paths: Mutex::new(paths),
            #[cfg(windows)]
            offline_html: super::OfflineHtmlState::default(),
        };
        self.sessions
            .lock()
            .map_err(|_| "窗口会话暂不可用。")?
            .insert(label.to_owned(), Arc::new(session));
        Ok(())
    }

    pub fn contains(&self, label: &str) -> bool {
        self.sessions
            .lock()
            .is_ok_and(|sessions| sessions.contains_key(label))
    }

    pub(super) fn remove(&self, label: &str) {
        if let Ok(mut sessions) = self.sessions.lock() {
            sessions.remove(label);
        }
    }

    // The caller holds the shared disk lock until opening or rejecting this draft.
    pub(super) fn other_draft_owner(
        &self,
        requester: &str,
        key: &Path,
    ) -> Result<Option<(String, u64)>, String> {
        let sessions = self.sessions.lock().map_err(|_| "窗口会话暂不可用。")?;
        for (label, session) in sessions
            .iter()
            .filter(|(label, _)| label.as_str() != requester)
        {
            if let Some(id) = session.documents.draft_id(key)? {
                return Ok(Some((label.clone(), id)));
            }
        }
        Ok(None)
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    pub(super) fn install_when_documents_are_safe(
        &self,
        install: impl FnOnce() -> Result<(), String>,
    ) -> Result<(), String> {
        let _disk = self.disk_io.lock().map_err(|_| "磁盘操作暂不可用。")?;
        let sessions = self.sessions.lock().map_err(|_| "窗口会话暂不可用。")?;
        DocumentsState::install_when_documents_are_safe(
            sessions.values().map(|session| &session.documents),
            install,
        )
    }
}

pub(super) fn window_session(window: &Window) -> Result<Arc<WindowSession>, String> {
    let state = window.state::<WindowSessions>();
    state
        .sessions
        .lock()
        .map_err(|_| "窗口会话暂不可用。")?
        .get(window.label())
        .cloned()
        .ok_or_else(|| "此窗口没有文档会话。".into())
}

pub fn release_window_session(window: &Window, event: &WindowEvent) {
    if matches!(event, WindowEvent::Destroyed) {
        window.state::<WindowSessions>().remove(window.label());
    }
}
