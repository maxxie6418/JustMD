//! Persist source anchors only for unmodified named documents. No text or
//! pathname is stored in this fixed-size preview preference. Revision and
//! byte offsets are never used to authorize a save.
use super::*;
use std::path::Path;
#[cfg(not(test))]
use windows::Win32::System::Registry::*;

// path fingerprint, byte revision, source byte, last instant mode
type Slots = [[u64; 4]; 32];
#[cfg(not(test))]
const VALUE: windows::core::PCWSTR = w!("ReadingPositionsV1");

fn id(path: &Path) -> u64 {
    let name = path.as_os_str().encode_wide().collect::<Vec<_>>();
    let prefix = [92u16, 92, 63, 92];
    let mut bytes = Vec::with_capacity(2 * name.len());
    for &c in name.strip_prefix(&prefix).unwrap_or(&name) {
        let unit = if (65..=90).contains(&c) { c + 32 } else { c };
        bytes.extend(unit.to_le_bytes());
    }
    justmd_core::disk::content_revision(&bytes).max(1)
}

#[cfg(not(test))]
fn read() -> Slots {
    let mut slots = Slots::default();
    let mut len = size_of::<Slots>() as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            registry::KEY,
            VALUE,
            RRF_RT_REG_BINARY,
            None,
            Some(slots.as_mut_ptr().cast()),
            Some(&mut len),
        )
    };
    if !status.is_ok() || len != size_of::<Slots>() as u32 {
        Slots::default()
    } else {
        slots
    }
}

#[cfg(not(test))]
fn write(slots: Slots) {
    unsafe {
        let _ = RegSetKeyValueW(
            HKEY_CURRENT_USER,
            registry::KEY,
            VALUE,
            REG_BINARY.0,
            Some(slots.as_ptr().cast()),
            size_of::<Slots>() as u32,
        );
    }
}

#[cfg(test)]
thread_local! { static MEMORY: Cell<Slots> = Cell::default(); }
#[cfg(test)]
fn read() -> Slots {
    MEMORY.get()
}
#[cfg(test)]
fn write(slots: Slots) {
    MEMORY.set(slots);
}

pub(super) fn clear() {
    write(Slots::default());
}
fn find(path: &Path) -> Option<[u64; 4]> {
    let key = id(path);
    read().into_iter().find(|item| item[0] == key)
}
pub(super) fn has_offset(path: &Path) -> bool {
    find(path).is_some_and(|v| v[2] != 0)
}
pub(super) fn instant(path: &Path) -> bool {
    find(path).map_or_else(|| last_editor() == INSTANT, |v| v[3] & 1 != 0)
}
pub(super) fn resume_byte(doc: &ReadingDocument) -> Option<usize> {
    let [_, revision, byte, _] = find(doc.path())?;
    if revision != doc.revision {
        return None;
    }
    usize::try_from(byte).ok()
}
pub(super) fn resume(doc: &ReadingDocument) -> Option<usize> {
    doc.local_display(resume_byte(doc)?)
}

// Old entries used bit 0 for the last editor only. A path with no explicit
// opening mode inherits the most recent manual choice.
const OPEN_EDIT: u64 = 2;
const EXPLICIT: u64 = 4;
fn last_editor() -> u16 {
    if !cfg!(test) && registry::read(registry::KEY, w!("LastEditor")) == Some(RAW.into()) {
        RAW
    } else {
        INSTANT
    }
}
pub(super) fn opening(path: &Path) -> u16 {
    if let Some([_, _, _, bits]) = find(path)
        && bits & EXPLICIT != 0
    {
        return if bits & OPEN_EDIT == 0 {
            PREVIEW
        } else if bits & 1 == 1 {
            INSTANT
        } else {
            RAW
        };
    }
    if !cfg!(test)
        && let Some(id) = registry::read(registry::KEY, w!("LastView"))
    {
        if id == u32::from(RAW) {
            return RAW;
        }
        if id == u32::from(INSTANT) {
            return INSTANT;
        }
    }
    PREVIEW
}

fn remember(doc: &ReadingDocument, revision: u64, top: usize, mode: Option<bool>) {
    let Some(byte) = doc.full_byte(top, false) else {
        return;
    };
    let key = id(doc.path());
    let mut slots = read();
    let old = slots.iter().position(|v| v[0] == key);
    let last = old.unwrap_or(slots.len() - 1);
    let previous = old.map_or(u64::from(last_editor() == INSTANT), |i| slots[i][3]);
    let instant = mode.unwrap_or(previous & 1 != 0);
    slots[..=last].rotate_right(1);
    slots[0] = [
        key,
        revision,
        if top == 0 && doc.page().is_none_or(|p| p.range().start == 0) {
            0
        } else {
            byte as u64
        },
        (previous & !1) | u64::from(instant),
    ];
    write(slots);
}

impl Host {
    pub(super) fn remember_mode(&self) {
        let (Some(view), Some(doc), Some(tab)) = (
            &self.view,
            self.reader.current(),
            self.tabs.get(self.current),
        ) else {
            return;
        };
        if tab.protection.untitled || self.composing() {
            return;
        }
        let current = if view.instant() {
            INSTANT
        } else if view.source() {
            RAW
        } else {
            PREVIEW
        };
        let editor = if current == PREVIEW {
            tab.editor
                .as_ref()
                .map_or_else(|| instant(doc.path()), text::View::instant)
        } else {
            current == INSTANT
        };
        // Do not store an anchor from a modified buffer as a disk position.
        let top = if view.dirty || tab.draft.dirty() {
            resume(doc).unwrap_or(0)
        } else {
            view.top(doc)
        };
        remember(doc, tab.draft.baseline(doc), top, Some(editor));
        let mut entries = read();
        if entries[0][0] == id(doc.path()) {
            entries[0][3] =
                EXPLICIT | if current == PREVIEW { 0 } else { OPEN_EDIT } | u64::from(editor);
            write(entries);
        }
        registry::write(w!("LastView"), current.into());
        if current != PREVIEW {
            registry::write(w!("LastEditor"), current.into());
        }
    }

    pub(super) fn remember_visible(&self) {
        if let (Some(view), Some(doc), Some(tab)) = (
            &self.view,
            self.reader.current(),
            self.tabs.get(self.current),
        ) && !view.dirty
            && !tab.draft.dirty()
            && !tab.protection.untitled
        {
            let editor = if view.source() {
                Some(view)
            } else {
                tab.editor.as_ref()
            };
            remember(
                doc,
                tab.draft.baseline(doc),
                view.top(doc),
                editor.map(text::View::instant),
            );
        }
    }
}

#[cfg(test)]
#[test]
fn revision_and_path_guard_persistent_reading_anchor() {
    clear();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.md");
    let other = dir.path().join("b.md");
    for file in [&path, &other] {
        std::fs::write(file, "# 航线\r\n\r\n😀 这里").unwrap();
    }
    let doc = ReadingDocument::open(&path).unwrap();
    let at = doc
        .display_offset(doc.source().find("这里").unwrap())
        .unwrap();
    remember(&doc, doc.revision, at, Some(true));
    assert_eq!(resume(&ReadingDocument::open(&path).unwrap()), Some(at));
    assert_eq!(resume(&ReadingDocument::open(&other).unwrap()), None);
    remember(&doc, doc.revision, at, None);
    assert!(instant(&path) && has_offset(&path));
    assert_eq!(id(&path), id(&path.canonicalize().unwrap()));
    std::fs::write(&path, "已替换").unwrap();
    assert_eq!(resume(&ReadingDocument::open(&path).unwrap()), None);
    clear();
    assert!(find(&path).is_none() && !has_offset(&path));
    assert_eq!(opening(&path), PREVIEW);
    assert!(instant(&path), "first edit defaults to instant mode");
}
