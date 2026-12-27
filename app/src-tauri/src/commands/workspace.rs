use std::{
    fs::{self, DirEntry},
    path::{Path, PathBuf},
    sync::Mutex,
};

use justmd_core::storage::supports_markdown_path;
use tauri::{Window, async_runtime};
use tauri_plugin_dialog::DialogExt;

use super::documents::{DocumentSelection, open_path};
use super::window_sessions::window_session;

#[derive(Default)]
pub struct WorkspaceState(Mutex<Workspace>);

impl WorkspaceState {
    pub(super) fn root_for(&self, document: &Path) -> Option<PathBuf> {
        let workspace = self.0.lock().ok()?;
        (!workspace.root.as_os_str().is_empty() && document.starts_with(&workspace.root))
            .then(|| workspace.root.clone())
    }

    pub(super) fn unique_document(&self, root: &Path, name: &std::ffi::OsStr) -> Option<PathBuf> {
        let workspace = self.0.lock().ok()?;
        if workspace.root != root {
            return None;
        }
        let mut matches = workspace.paths.iter().filter(|path| {
            path.file_name()
                .is_some_and(|file| file.eq_ignore_ascii_case(name))
        });
        let path = matches.next()?;
        matches.next().is_none().then(|| root.join(path))
    }
}

#[derive(Default)]
struct Workspace {
    generation: u64,
    root: PathBuf,
    display_root: PathBuf,
    paths: Vec<PathBuf>,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceListing {
    generation: u64,
    name: String,
    path: String,
    files: Vec<Vec<String>>,
    skipped_directories: usize,
}

#[tauri::command]
pub async fn open_workspace(window: Window) -> Result<Option<WorkspaceListing>, String> {
    async_runtime::spawn_blocking(move || {
        let session = window_session(&window)?;
        let state = &session.workspace;
        let mut workspace = state.0.try_lock().map_err(|_| "正在打开文件夹。")?;
        let selected = window
            .dialog()
            .file()
            .set_parent(&window)
            .set_title("打开工作区文件夹")
            .blocking_pick_folder();
        let Some(selected) = selected else {
            return Ok(None);
        };
        let path = selected
            .into_path()
            .map_err(|_| "无法取得本地文件夹路径。")?;
        let root =
            fs::canonicalize(&path).map_err(|error| format!("无法访问文件夹（{error}）。"))?;
        let (mut paths, skipped_directories) = scan(&root)?;
        paths.sort_unstable();
        let files = paths
            .iter()
            .map(|relative| {
                relative
                    .iter()
                    .map(|part| part.to_string_lossy().into_owned())
                    .collect()
            })
            .collect();
        let generation = workspace.generation + 1;
        *workspace = Workspace {
            generation,
            root,
            display_root: path.clone(),
            paths,
        };
        Ok(Some(WorkspaceListing {
            generation,
            name: path
                .file_name()
                .unwrap_or(path.as_os_str())
                .to_string_lossy()
                .into_owned(),
            path: path.to_string_lossy().into_owned(),
            files,
            skipped_directories,
        }))
    })
    .await
    .map_err(|_| "文件夹扫描任务已中断。")?
}

#[tauri::command]
pub async fn open_workspace_document(
    window: Window,
    generation: u64,
    index: usize,
) -> Result<DocumentSelection, String> {
    async_runtime::spawn_blocking(move || {
        let session = window_session(&window)?;
        let state = &session.workspace;
        let workspace = state.0.lock().map_err(|_| "工作区暂不可用。")?;
        let relative = workspace
            .paths
            .get(index)
            .filter(|_| generation == workspace.generation)
            .ok_or("文件列表已变化，请重新选择。")?;
        open_path(
            &window,
            workspace.display_root.join(relative),
            Some(&workspace.root),
        )
    })
    .await
    .map_err(|_| "文件打开任务已中断。")?
}

fn scan(root: &Path) -> Result<(Vec<PathBuf>, usize), String> {
    let mut directories =
        vec![fs::read_dir(root).map_err(|error| format!("无法读取文件夹（{error}）。"))?];
    let mut paths = Vec::new();
    let mut skipped = 0;
    while let Some(directory) = directories.last_mut() {
        let Some(entry) = directory.next() else {
            directories.pop();
            continue;
        };
        let Ok(entry) = entry else {
            skipped += 1;
            continue;
        };
        let Ok(kind) = entry.file_type() else {
            skipped += 1;
            continue;
        };
        let path = entry.path();
        if kind.is_dir() && !is_redirect(&entry) {
            match fs::read_dir(&path) {
                Ok(children) => directories.push(children),
                Err(_) => skipped += 1,
            }
        } else if kind.is_file()
            && supports_markdown_path(&path)
            && let Ok(relative) = path.strip_prefix(root)
        {
            paths.push(relative.to_owned());
        }
    }
    Ok((paths, skipped))
}

#[test]
fn workspace_only_lists_markdown_in_mixed_folders() {
    let root = tempfile::tempdir().unwrap();
    fs::create_dir(root.path().join("nested")).unwrap();
    for name in [
        "a.md",
        "index.HTML",
        "nested/b.Markdown",
        "nested/page.htm",
        "readme.txt",
    ] {
        fs::write(root.path().join(name), "test").unwrap();
    }
    let (mut paths, skipped) = scan(root.path()).unwrap();
    paths.sort();
    assert_eq!(
        paths,
        [PathBuf::from("a.md"), PathBuf::from("nested/b.Markdown")]
    );
    assert_eq!(skipped, 0);
}

#[cfg(windows)]
fn is_redirect(entry: &DirEntry) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    entry.metadata().map_or(true, |metadata| {
        metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    })
}

#[cfg(not(windows))]
fn is_redirect(entry: &DirEntry) -> bool {
    entry.file_type().is_ok_and(|kind| kind.is_symlink())
}
