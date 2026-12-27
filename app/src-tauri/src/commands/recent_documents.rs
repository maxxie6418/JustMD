use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard},
};

use justmd_core::storage::supports_markdown_path;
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
            storage_path(window)
                .and_then(|path| fs::read(path).ok())
                .and_then(|data| serde_json::from_slice(&data).ok())
                .unwrap_or_default()
        });
        entries
    }

    pub(super) fn list(&self, window: &Window) -> Vec<RecentDocument> {
        describe(self.load(window).as_deref().unwrap_or_default())
    }

    pub(super) fn remember(&self, window: &Window, opened: Vec<RecentPath>) -> Vec<RecentDocument> {
        let mut state = self.load(window);
        let entries = state.as_mut().expect("recent documents have loaded");
        remember_paths(entries, opened);
        persist(window, entries);
        describe(entries)
    }

    pub(super) fn path(&self, window: &Window, requested: &str) -> Option<PathBuf> {
        visible(self.load(window).as_deref()?)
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

// Keep legacy entries in the original JSON for rollback. Only visible Markdown
// documents consume the recent-file quota or authorize an IPC reopen request.
fn visible(entries: &[RecentPath]) -> impl Iterator<Item = &RecentPath> {
    entries
        .iter()
        .filter(|entry| supports_markdown_path(&entry.path))
        .take(LIMIT)
}

fn remember_paths(entries: &mut Vec<RecentPath>, opened: Vec<RecentPath>) {
    for file in opened {
        let mut count = 0;
        entries.retain(|entry| {
            if !supports_markdown_path(&entry.path) {
                return true;
            }
            if entry.key == file.key || entry.path == file.path {
                return false;
            }
            count += 1;
            count < LIMIT
        });
        entries.insert(0, file);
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
    visible(entries)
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

#[test]
fn legacy_history_stays_on_disk_without_exposing_or_displacing_markdown() {
    let original = r#"[
        {"path":"旧网页.HTML","key":"旧网页.HTML"},
        {"path":"legacy.htm","key":"legacy.htm"},
        {"path":"draft.md","key":"draft.md","draft":true},
        {"path":"note.MARKDOWN","key":"note.MARKDOWN"}
    ]"#;
    let mut entries: Vec<RecentPath> = serde_json::from_str(original).unwrap();
    let listed = describe(&entries);
    assert_eq!(listed.len(), 2);
    assert_eq!(listed[0].name, "未命名草稿");
    assert_eq!(listed[1].path, "note.MARKDOWN");
    assert!(!visible(&entries).any(|entry| entry.path == Path::new("legacy.htm")));
    let opened = (1..=6)
        .map(|n| {
            let path = PathBuf::from(format!("new-{n}.md"));
            RecentPath {
                key: path.clone(),
                path,
                draft: false,
            }
        })
        .collect();
    remember_paths(&mut entries, opened);
    let json = serde_json::to_vec(&entries).unwrap();
    let restored: Vec<RecentPath> = serde_json::from_slice(&json).unwrap();
    let listed = describe(&restored);
    assert_eq!(listed.len(), LIMIT);
    assert_eq!(listed[0].path, "new-6.md");
    assert_eq!(listed[LIMIT - 1].path, "new-2.md");
    assert_eq!(restored.len(), LIMIT + 2);
    assert_eq!(restored[LIMIT].path, Path::new("旧网页.HTML"));
    assert_eq!(restored[LIMIT + 1].path, Path::new("legacy.htm"));
}

#[tauri::command]
pub async fn list_recent_documents(window: Window) -> Result<Vec<RecentDocument>, String> {
    async_runtime::spawn_blocking(move || window.state::<RecentDocuments>().list(&window))
        .await
        .map_err(|_| "读取最近文档的任务已中断。".into())
}
