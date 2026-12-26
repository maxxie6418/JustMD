#[path = "../native/src/runs.rs"]
mod runs;
use justmd_core::{disk::DiskSnapshot, document::DocumentSession, storage::supports_markdown_path};
use notify::{RecursiveMode, Watcher};
use std::{cell::RefCell, ffi::OsString, os::windows::ffi::OsStringExt, path::PathBuf};

thread_local! {
    static ACTIVE: RefCell<Option<(DocumentSession, notify::RecommendedWatcher)>> = const { RefCell::new(None) };
}

fn remember(path: &PathBuf) -> Option<()> {
    let dir = PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join(if cfg!(feature = "c3") {
        "app.justmd.winlab.c3"
    } else {
        "app.justmd.winlab.native"
    });
    std::fs::create_dir_all(&dir).ok()?;
    let recent = dir.join("recent.json");
    let mut list: Vec<PathBuf> = std::fs::read(&recent)
        .ok()
        .and_then(|s| serde_json::from_slice(&s).ok())
        .unwrap_or_default();
    list.retain(|p| p != path);
    list.insert(0, path.clone());
    list.truncate(5);
    std::fs::write(recent, serde_json::to_vec(&list).ok()?).ok()
}

// The caller owns the UTF-16 path and copies borrowed UTF-8 runs synchronously.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn load_doc(
    name: *const u16,
    len: usize,
    full: bool,
    append: extern "C" fn(*const u8, usize, u32),
    changed: extern "C" fn(),
) -> bool {
    let path = PathBuf::from(OsString::from_wide(unsafe {
        std::slice::from_raw_parts(name, len)
    }));
    if !supports_markdown_path(&path) || !path.is_file() {
        return false;
    }
    let Ok(snapshot) = DiskSnapshot::read(&path) else {
        return false;
    };
    let Ok(file) = snapshot.markdown() else {
        return false;
    };
    runs::runs(&file.text, |s, f| append(s.as_ptr(), s.len(), f));
    if full {
        let session = DocumentSession::new(path.clone(), file);
        std::hint::black_box(session.preview_layout());
        let Ok(mut watcher) =
            notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
                if event.is_ok() {
                    changed();
                }
            })
        else {
            return false;
        };
        if watcher.watch(&path, RecursiveMode::NonRecursive).is_err() || remember(&path).is_none() {
            return false;
        }
        ACTIVE.with(|slot| slot.replace(Some((session, watcher))));
    }
    true
}
#[cfg(feature = "c3")]
mod c3;
