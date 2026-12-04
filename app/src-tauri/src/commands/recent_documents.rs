use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard},
};

use tauri::{Manager, Window, async_runtime};
use tempfile::NamedTempFile;

const LIMIT: usize = 5;

#[derive(Default)]
pub struct RecentDocuments(Mutex<Option<Vec<RecentPath>>>);

#[derive(serde::Deserialize, serde::Serialize)]
pub(super) struct RecentPath {
    pub path: PathBuf,
    pub key: PathBuf,
    #[serde(default)]
    pub draft: bool,
}

#[derive(serde::Serialize)]
pub struct RecentDocument {
    name: String,
    path: String,
}

impl RecentDocuments {
    fn load(&self, window: &Window) -> MutexGuard<'_, Option<Vec<RecentPath>>> {
        let mut entries = self.0.lock().unwrap_or_else(|error| error.into_inner());
        entries.get_or_insert_with(|| {
            let mut documents: Vec<RecentPath> = storage_path(window)
                .and_then(|path| fs::read(path).ok())
                .and_then(|data| serde_json::from_slice(&data).ok())
                .unwrap_or_default();
            documents.truncate(LIMIT);
            documents
        });
        entries
    }

    pub(super) fn list(&self, window: &Window) -> Vec<RecentDocument> {
        describe(self.load(window).as_deref().unwrap_or_default())
    }

    pub(super) fn remember(&self, window: &Window, opened: Vec<RecentPath>) -> Vec<RecentDocument> {
        let mut state = self.load(window);
        let entries = state.as_mut().expect("recent documents have loaded");
        for file in opened {
            entries.retain(|entry| entry.key != file.key && entry.path != file.path);
            entries.insert(0, file);
            entries.truncate(LIMIT);
        }
        persist(window, entries);
        describe(entries)
    }

    pub(super) fn path(&self, window: &Window, requested: &str) -> Option<PathBuf> {
        self.load(window)
            .as_deref()?
            .iter()
            .find(|entry| entry.path.to_string_lossy() == requested)
            .map(|entry| entry.path.clone())
    }

    pub(super) fn forget(&self, window: &Window, path: &Path) {
        let mut state = self.load(window);
        let entries = state.as_mut().expect("recent documents have loaded");
        entries.retain(|entry| entry.path != path);
        persist(window, entries);
    }
}

fn storage_path(window: &Window) -> Option<PathBuf> {
    Some(
        window
            .path()
            .app_local_data_dir()
            .ok()?
            .join("recent-documents.json"),
    )
}

fn persist(window: &Window, entries: &[RecentPath]) {
    let Some(path) = storage_path(window) else {
        return;
    };
    let Some(parent) = path.parent() else { return };
    let result = (|| -> std::io::Result<()> {
        fs::create_dir_all(parent)?;
        let mut temporary = NamedTempFile::new_in(parent)?;
        serde_json::to_writer(&mut temporary, entries)?;
        temporary.as_file().sync_all()?;
        temporary.persist(&path)?;
        Ok(())
    })();
    if let Err(error) = result {
        eprintln!("无法保存最近打开的文档（{error}）。");
    }
}

fn describe(entries: &[RecentPath]) -> Vec<RecentDocument> {
    entries
        .iter()
        .map(|entry| RecentDocument {
            name: if entry.draft {
                "未命名草稿".into()
            } else {
                entry
                    .path
                    .file_name()
                    .unwrap_or(entry.path.as_os_str())
                    .to_string_lossy()
                    .into_owned()
            },
            path: entry.path.to_string_lossy().into_owned(),
        })
        .collect()
}

#[tauri::command]
pub async fn list_recent_documents(window: Window) -> Result<Vec<RecentDocument>, String> {
    async_runtime::spawn_blocking(move || window.state::<RecentDocuments>().list(&window))
        .await
        .map_err(|_| "读取最近文档的任务已中断。".into())
}
