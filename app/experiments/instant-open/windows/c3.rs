use super::*;
use std::sync::mpsc::{self, Receiver};

type Append = extern "C" fn(*const u8, usize, u32);
thread_local! {
    // Dropping the receiver on a subsequent open discards its predecessor.
    static BUILD: RefCell<Option<Receiver<DocumentSession>>> = const { RefCell::new(None) };
    static WATCH: RefCell<Option<notify::RecommendedWatcher>> = const { RefCell::new(None) };
}

fn render(text: &str, append: Append) {
    runs::runs(text, |s, f| append(s.as_ptr(), s.len(), f));
}

// Same lifetime contract as load_doc. Status 1 uses C2 rendering for
// dependent blocks, 2 exposes a stable prefix while constructing the session.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn start_lab(
    name: *const u16,
    len: usize,
    append: Append,
    changed: extern "C" fn(),
    ready: extern "C" fn(),
) -> u32 {
    let path = PathBuf::from(OsString::from_wide(unsafe {
        std::slice::from_raw_parts(name, len)
    }));
    if !supports_markdown_path(&path) || !path.is_file() {
        return 0;
    }
    let Ok(mut watcher) =
        notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
            if event.is_ok() {
                changed();
            }
        })
    else {
        return 0;
    };
    if watcher.watch(&path, RecursiveMode::NonRecursive).is_err() {
        return 0;
    }
    let Ok(snapshot) = DiskSnapshot::read(&path) else {
        return 0;
    };
    let Ok(file) = snapshot.into_lab_markdown() else {
        return 0;
    };
    if remember(&path).is_none() {
        return 0;
    }
    BUILD.with(|slot| slot.take());
    WATCH.with(|slot| slot.take());
    ACTIVE.with(|slot| slot.take());
    match DocumentSession::lab_plan(file) {
        Err(file) => {
            render(&file.text, append);
            let session = DocumentSession::new(path, file);
            std::hint::black_box(session.preview_layout());
            ACTIVE.with(|slot| slot.replace(Some((session, watcher))));
            1
        }
        Ok(plan) => {
            render(plan.prefix(), append);
            let (tx, rx) = mpsc::channel();
            WATCH.with(|slot| slot.replace(Some(watcher)));
            BUILD.with(|slot| slot.replace(Some(rx)));
            std::thread::spawn(move || {
                let session = plan.finish(path);
                std::hint::black_box(session.preview_layout());
                if tx.send(session).is_ok() {
                    ready();
                }
            });
            2
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn accept_lab() -> usize {
    let Some(session) = BUILD.with(|s| s.borrow().as_ref()?.try_recv().ok()) else {
        return 0;
    };
    let n = session.blocks().len();
    BUILD.with(|s| s.take());
    let watcher = WATCH.with(|s| s.take()).unwrap();
    ACTIVE.with(|s| s.replace(Some((session, watcher))));
    n + 1
}

#[unsafe(no_mangle)]
pub extern "C" fn lab_row(id: usize, append: Append) {
    ACTIVE.with(|slot| {
        if let Some((session, _)) = slot.borrow().as_ref() {
            if let Some(raw) = session.lab_block(id) {
                render(&raw, append);
            }
        }
    })
}
