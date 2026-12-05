use std::{
    path::{Path, PathBuf},
    sync::Mutex,
};

use justmd_core::disk::{DiskSnapshot, DiskStamp};
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use tauri::{Emitter, Window};

pub struct ExternalVersion {
    pub token: u64,
    pub ignored: bool,
    pub snapshot: DiskSnapshot,
}

pub struct DiskState {
    pub baseline: DiskStamp,
    pub saved_version: u64,
    pub sequence: u64,
    pub external: Option<ExternalVersion>,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConflictStatus {
    pub token: u64,
    pub ignored: bool,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DocumentStatus {
    pub version: u64,
    pub saved_version: u64,
    pub characters: usize,
    pub sequence: u64,
    pub conflict: Option<ConflictStatus>,
}

impl DiskState {
    pub fn new(baseline: DiskStamp) -> Self {
        Self {
            baseline,
            saved_version: 0,
            sequence: 0,
            external: None,
        }
    }

    pub fn observe(&mut self, snapshot: DiskSnapshot) {
        if let Some(external) = &mut self.external {
            if external.snapshot.stamp.matches_contents(snapshot.stamp) {
                return;
            }
        } else if self.baseline.matches_contents(snapshot.stamp) {
            self.baseline = snapshot.stamp;
            return;
        }

        self.sequence += 1;
        self.external = Some(ExternalVersion {
            token: self.sequence,
            ignored: false,
            snapshot,
        });
    }

    pub fn commit(&mut self, version: u64, baseline: DiskStamp) {
        self.baseline = baseline;
        self.saved_version = version;
        self.external = None;
        self.sequence += 1;
    }
}

#[derive(Default)]
pub struct ActiveWatch(Mutex<Option<(PathBuf, RecommendedWatcher)>>);

impl ActiveWatch {
    pub fn clear(&self) {
        if let Ok(mut slot) = self.0.lock() {
            *slot = None;
        }
    }

    pub fn bind(&self, window: Window, path: &Path) -> Result<(), String> {
        let parent = path.parent().ok_or("无法定位监听目录。")?;
        let mut slot = self.0.lock().map_err(|_| "源文件监听不可用。")?;
        if slot.as_ref().is_some_and(|(active, _)| active == path) {
            return Ok(());
        }
        let file = path.file_name().ok_or("无法定位监听文件。")?.to_owned();
        let mut watcher = notify::recommended_watcher(move |result: notify::Result<Event>| {
            let changed = match result {
                Ok(event) if matches!(event.kind, EventKind::Access(_)) => false,
                Ok(event) => {
                    event.need_rescan()
                        || event.paths.iter().any(|path| {
                            path.file_name()
                                .is_some_and(|name| name.eq_ignore_ascii_case(&file))
                        })
                }
                Err(_) => true,
            };
            if changed {
                let _ = window.emit_to(window.label(), "document-disk-changed", ());
            }
        })
        .map_err(|error| format!("无法启动源文件监听（{error}）。"))?;
        watcher
            .watch(parent, RecursiveMode::NonRecursive)
            .map_err(|error| format!("无法监听源文件目录（{error}）。"))?;
        *slot = Some((path.to_owned(), watcher));
        Ok(())
    }
}
