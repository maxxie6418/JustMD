//! Directory enumeration runs only after an explicit folder choice. A new
//! request cancels the old traversal and drops its result channel.
use super::*;
use std::{
    collections::HashSet,
    fs,
    os::windows::fs::MetadataExt,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use windows::Win32::{
    System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree},
    UI::Shell::{
        FOS_FORCEFILESYSTEM, FOS_NOCHANGEDIR, FOS_PICKFOLDERS, FileOpenDialog, IFileOpenDialog,
        SIGDN_FILESYSPATH,
    },
};

pub(super) fn choose(window: HWND) -> Result<Option<PathBuf>> {
    unsafe {
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        dialog.SetOptions(
            dialog.GetOptions()? | FOS_FORCEFILESYSTEM | FOS_PICKFOLDERS | FOS_NOCHANGEDIR,
        )?;
        dialog.SetTitle(w!("打开 Markdown 文档目录"))?;
        if let Err(e) = dialog.Show(Some(window)) {
            return if e.code() == ERROR_CANCELLED.to_hresult() {
                Ok(None)
            } else {
                Err(e)
            };
        }
        let name = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
        let path = PathBuf::from(OsString::from_wide(name.as_wide()));
        CoTaskMemFree(Some(name.0.cast()));
        Ok(Some(path))
    }
}

struct Item {
    path: PathBuf,
    depth: usize,
    folder: bool,
}
#[derive(Default)]
struct Listing {
    items: Vec<Item>,
    visited: usize,
    documents: usize,
    partial: bool,
}
impl Listing {
    fn scan(&mut self, path: &Path, depth: usize, cancel: &AtomicBool) -> std::io::Result<()> {
        let mut children = Vec::new();
        for entry in fs::read_dir(path)? {
            if cancel.load(Ordering::Relaxed) {
                return Ok(());
            }
            self.visited += 1;
            if self.visited > 50_000 {
                self.partial = true;
                break;
            }
            let Ok(entry) = entry else {
                self.partial = true;
                continue;
            };
            let Ok(metadata) = entry.metadata() else {
                self.partial = true;
                continue;
            };
            // Skip hidden/system entries and reparse points (including directory junctions).
            if metadata.file_attributes() & (0x2 | 0x4 | 0x400) != 0
                || entry.file_name().to_string_lossy().starts_with('.')
            {
                continue;
            }
            let child = entry.path();
            if metadata.is_dir() || metadata.is_file() && supports_markdown_path(&child) {
                children.push((!metadata.is_dir(), child));
            }
        }
        children.sort_by_cached_key(|(file, path)| {
            (
                *file,
                path.file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_lowercase(),
            )
        });
        for (file, child) in children {
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            if self.documents >= 5000 {
                self.partial = true;
                break;
            }
            if file {
                self.items.push(Item {
                    path: child,
                    depth,
                    folder: false,
                });
                self.documents += 1;
            } else if depth >= 24 || self.visited > 50_000 {
                self.partial = true;
            } else {
                let before = self.items.len();
                self.items.push(Item {
                    path: child.clone(),
                    depth,
                    folder: true,
                });
                if self.scan(&child, depth + 1, cancel).is_err() {
                    self.partial = true;
                }
                if self.items.len() == before + 1 {
                    self.items.pop();
                }
            }
        }
        Ok(())
    }
}

struct Request {
    cancelled: Arc<AtomicBool>,
    receiver: Receiver<std::io::Result<Listing>>,
}
impl Drop for Request {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

#[derive(Default)]
pub(super) struct Tree {
    pub open: bool,
    root: PathBuf,
    task: Option<Request>,
    listing: Listing,
    collapsed: HashSet<usize>,
    rows: Vec<usize>,
    pub changed: bool,
    pub width: i32,
}

impl Tree {
    pub fn empty(&self) -> bool {
        self.listing.documents == 0
    }
    pub fn loaded(&self) -> bool {
        !self.root.as_os_str().is_empty()
    }

    pub fn index(&self, path: &Path) -> Option<usize> {
        self.rows
            .iter()
            .position(|&i| self.listing.items[i].path == path)
    }
    pub fn start(&mut self, window: HWND, path: PathBuf) -> Result<()> {
        let cancelled = Arc::new(AtomicBool::new(false));
        let stop = cancelled.clone();
        let (sender, receiver) = mpsc::channel();
        let root = path.clone();
        let handle = window.0 as usize;
        std::thread::Builder::new()
            .name("JustMD folder".into())
            .spawn(move || {
                let mut found = Listing::default();
                let result = found.scan(&root, 0, &stop).map(|()| found);
                if !stop.load(Ordering::Relaxed) && sender.send(result).is_ok() {
                    unsafe {
                        let _ = PostMessageW(Some(HWND(handle as _)), LOADED, WPARAM(0), LPARAM(0));
                    }
                }
            })
            .map_err(|e| Error::new(E_FAIL, e.to_string()))?;
        self.task = Some(Request {
            cancelled,
            receiver,
        });
        self.root = path;
        self.open = true;
        self.changed = true;
        self.listing = Listing::default();
        self.collapsed.clear();
        self.rows.clear();
        Ok(())
    }
    pub fn receive(&mut self) -> Result<bool> {
        let Some(task) = &self.task else {
            return Ok(false);
        };
        let result = match task.receiver.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return Ok(false),
            Err(mpsc::TryRecvError::Disconnected) => {
                Err(std::io::Error::other("目录读取线程已退出。"))
            }
        };
        self.task = None;
        self.changed = true;
        self.listing = result.map_err(|e| Error::new(E_FAIL, format!("无法读取文档目录。{e}")))?;
        Ok(true)
    }
    pub fn title(&self) -> String {
        if self.task.is_some() {
            return "正在读取文档目录…".into();
        }
        if self.root.as_os_str().is_empty() {
            return "文档树".into();
        }
        let root = self
            .root
            .file_name()
            .unwrap_or(self.root.as_os_str())
            .to_string_lossy();
        let note = if self.listing.partial {
            " · 部分目录已跳过"
        } else {
            ""
        };
        format!("{root} · {} md{note}", self.listing.documents)
    }
    pub fn filter(&mut self, query: &str) -> Vec<String> {
        self.changed = false;
        self.rows.clear();
        let query = query.trim().to_lowercase();
        let mut labels = Vec::new();
        let mut skip = usize::MAX;
        for (i, item) in self.listing.items.iter().enumerate() {
            let name = item.path.file_name().unwrap_or_default().to_string_lossy();
            let closed = self.collapsed.contains(&i);
            if !query.is_empty() {
                if item.folder || !name.to_lowercase().contains(&query) {
                    continue;
                }
                let path = item.path.strip_prefix(&self.root).unwrap_or(&item.path);
                labels.push(path.to_string_lossy().into_owned());
            } else {
                if item.depth > skip {
                    continue;
                }
                skip = if closed { item.depth } else { usize::MAX };
                labels.push(name.into_owned());
            }
            self.rows.push(i);
        }
        if labels.is_empty() && self.task.is_none() && self.loaded() {
            labels.push(
                if query.is_empty() {
                    "此目录没有 Markdown 文件"
                } else {
                    "未找到匹配文档"
                }
                .to_owned(),
            );
        }
        labels
    }

    pub fn rows(&self, query: bool) -> impl Iterator<Item = isize> + '_ {
        self.rows.iter().map(move |&index| {
            let item = &self.listing.items[index];
            let depth = if query { 0 } else { item.depth };
            ((depth << 2)
                | if item.folder {
                    2 + usize::from(self.collapsed.contains(&index))
                } else {
                    1
                }) as isize
        })
    }

    pub fn click(&mut self, index: usize) -> Option<PathBuf> {
        let &i = self.rows.get(index)?;
        let item = self.listing.items.get(i)?;
        if item.folder {
            if !self.collapsed.insert(i) {
                self.collapsed.remove(&i);
            }
            self.changed = true;
            return None;
        }
        Some(item.path.clone())
    }
}

#[test]
fn filtered_rows_keep_paths_and_exclude_html() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("子目录/同名.md");
    fs::create_dir(file.parent().unwrap()).unwrap();
    for name in [
        "同名.md",
        "子目录/同名.md",
        "第二份.markdown",
        "旧页面.html",
        ".hidden.md",
    ] {
        fs::write(dir.path().join(name), "# 标题").unwrap();
    }
    let mut tree = Tree {
        root: dir.path().to_owned(),
        ..Default::default()
    };
    tree.listing
        .scan(&tree.root, 0, &AtomicBool::new(false))
        .unwrap();
    assert_eq!(tree.filter("").len(), 4);
    assert_eq!(tree.click(1), Some(file.clone()));
    assert!(tree.click(0).is_none());
    assert_eq!(tree.filter("").len(), 3);
    assert_eq!(tree.filter("同名").len(), 2);
    assert_eq!(tree.click(0), Some(file));
    assert_eq!(tree.click(1), Some(dir.path().join("同名.md")));
    assert!(tree.click(2).is_none());
}
