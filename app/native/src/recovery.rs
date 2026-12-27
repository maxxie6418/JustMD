//! Private, crash-safe edit checkpoints. A separate, stable lock file stays
//! open across replacements of the data file. Kernel locks survive neither
//! process exit nor a crash, so another instance can then claim the record.
use crate::FILE_LIMIT;
use justmd_core::{disk::content_revision, storage::supports_markdown_path};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Component, Path, PathBuf},
};
use tempfile::Builder;

const RANDOM_LEN: usize = 24;
const RECORDS: &str = "records-v1";
const MAGIC: &[u8; 8] = b"JMDREC\0\x01";
const MAX_PATH: usize = 128 * 1024;
const MAX_RECORD: u64 = 2 * FILE_LIMIT + MAX_PATH as u64 + 64;
const INVALID: &str = "恢复记录无效或不完整，已保留原记录。";
const BUSY: &str = "该恢复记录已由其他窗口或进程使用。";

#[derive(Debug)]
pub struct Recovery {
    id: String,
    directory: PathBuf,
    _lease: File,
}

#[derive(Debug)]
pub struct RecoveryEntry {
    pub id: String,
    pub path: Option<PathBuf>,
}

#[derive(Debug)]
pub struct RecoveryData {
    pub path: Option<PathBuf>,
    pub original: String,
    pub edited: String,
    pub bom: bool,
    pub revision: u64,
}

fn io_error(e: io::Error) -> String {
    format!("无法访问恢复记录（{e}）。")
}

fn valid_id(id: &str) -> bool {
    id.split_once('-').is_some_and(|(time, key)| {
        time.len() == 13
            && time.bytes().all(|b| b.is_ascii_digit())
            && key.len() == RANDOM_LEN
            && key.bytes().all(|b| b.is_ascii_alphanumeric())
    })
}

/// Remaining delay (milliseconds) since the first edit in the dirty period
/// or the last keystroke, matching the existing desktop editor preferences.
pub fn autosave_delay(mode: u8, first_ms: u64, last_ms: u64) -> u64 {
    match mode {
        1 => 300u64.saturating_sub(last_ms),
        2 => 180_000u64.saturating_sub(first_ms),
        3 => 300_000u64.saturating_sub(first_ms),
        _ => u64::MAX,
    }
}

fn check_type(path: &Path, directory: bool) -> Result<fs::Metadata, String> {
    let meta = fs::symlink_metadata(path).map_err(io_error)?;
    if (directory && !meta.is_dir()) || (!directory && !meta.is_file()) {
        return Err(INVALID.into());
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            // FILE_ATTRIBUTE_REPARSE_POINT
            return Err(INVALID.into());
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if !directory && meta.nlink() != 1 {
            return Err(INVALID.into());
        }
    }
    Ok(meta)
}

fn check_store(path: &Path) -> Result<(), String> {
    let _meta = check_type(path, true)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if _meta.mode() & 0o077 != 0 {
            return Err("恢复目录并非私有目录，请检查访问权限。".into());
        }
    }
    Ok(())
}

fn store(parent: &Path) -> Result<PathBuf, String> {
    if !parent.is_absolute() {
        return Err("请选择独立的本地恢复目录。".into());
    }
    let mut dirs = fs::DirBuilder::new();
    dirs.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        dirs.mode(0o700);
    }
    dirs.create(parent).map_err(io_error)?;
    check_type(parent, true)?;
    let directory = parent.join(RECORDS);
    dirs.create(&directory).map_err(io_error)?;
    check_store(&directory)?;
    Ok(directory)
}

// Recorded paths are data, never destinations for checkpoint writes. Do not
// resolve, read or modify any source during enumeration or recovery.
fn validate(
    path: Option<&Path>,
    original: &str,
    edited: &str,
    bom: bool,
    revision: u64,
) -> Result<(), String> {
    if original.len().max(edited.len()) as u64 + if bom { 3 } else { 0 } > FILE_LIMIT {
        return Err("文档超过 16 MiB，未替换上次的恢复记录。".into());
    }
    let Some(path) = path else {
        return if original.is_empty() && revision == 0 {
            Ok(())
        } else {
            Err(INVALID.into())
        };
    };
    let raw = path.to_str().ok_or(INVALID)?;
    if raw.len() > MAX_PATH
        || raw.chars().any(char::is_control)
        || !path.is_absolute()
        || !supports_markdown_path(path)
        || path
            .components()
            .any(|c| matches!(c, Component::ParentDir | Component::CurDir))
    {
        return Err(INVALID.into());
    }
    #[cfg(windows)]
    {
        use std::path::Prefix;
        if !matches!(path.components().next(),Some(Component::Prefix(p)) if matches!(p.kind(),Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
            || path.components().any(
                |c| matches!(c,Component::Normal(name) if name.to_string_lossy().contains(':')),
            )
        {
            return Err(INVALID.into());
        }
    }
    let expected = if bom {
        let mut bytes = Vec::with_capacity(original.len() + 3);
        bytes.extend_from_slice(b"\xef\xbb\xbf");
        bytes.extend_from_slice(original.as_bytes());
        content_revision(&bytes)
    } else {
        content_revision(original.as_bytes())
    };
    if expected != revision {
        return Err(INVALID.into());
    }
    Ok(())
}

fn decode(bytes: &[u8]) -> Result<RecoveryData, String> {
    let (body, tag) = bytes.split_last_chunk::<8>().ok_or(INVALID)?;
    if content_revision(body) != u64::from_le_bytes(*tag) {
        return Err(INVALID.into());
    }
    let rest = body.strip_prefix(MAGIC).ok_or(INVALID)?;
    let (flag, rest) = rest.split_first().ok_or(INVALID)?;
    if *flag > 1 {
        return Err(INVALID.into());
    }
    let bom = *flag == 1;
    let (revision, rest) = rest.split_first_chunk::<8>().ok_or(INVALID)?;
    let revision = u64::from_le_bytes(*revision);
    let (n, rest) = rest.split_first_chunk::<4>().ok_or(INVALID)?;
    let (m, rest) = rest.split_first_chunk::<4>().ok_or(INVALID)?;
    let (path, text) = rest
        .split_at_checked(u32::from_le_bytes(*n) as usize)
        .ok_or(INVALID)?;
    let (original, edited) = text
        .split_at_checked(u32::from_le_bytes(*m) as usize)
        .ok_or(INVALID)?;
    let path = std::str::from_utf8(path).map_err(|_| INVALID)?;
    let path = (!path.is_empty()).then(|| Path::new(path));
    let original = std::str::from_utf8(original).map_err(|_| INVALID)?;
    let edited = std::str::from_utf8(edited).map_err(|_| INVALID)?;
    validate(path, original, edited, bom, revision)?;
    Ok(RecoveryData {
        path: path.map(Path::to_owned),
        original: original.to_owned(),
        edited: edited.to_owned(),
        bom,
        revision,
    })
}

impl Recovery {
    /// Acquire one existing record or allocate a fresh id. A name alone never
    /// grants permission to remove a record. Hold the lease until the tab closes.
    pub fn claim(directory: &Path, id: Option<&str>) -> Result<Self, String> {
        let directory = store(directory)?;
        if let Some(id) = id {
            return Self::existing(&directory, id).map(|(claim, _)| claim);
        }
        let created = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        let temp = Builder::new()
            .prefix(&format!("{created:013}-"))
            .rand_bytes(RANDOM_LEN)
            .suffix(".lock")
            .tempfile_in(&directory)
            .map_err(io_error)?;
        temp.as_file().try_lock().map_err(|_| BUSY)?;
        let id = temp
            .path()
            .file_stem()
            .and_then(|s| s.to_str())
            .ok_or(INVALID)?
            .to_owned();
        if !valid_id(&id)
            || directory
                .join(format!("{id}.jmdr"))
                .try_exists()
                .map_err(io_error)?
        {
            return Err(INVALID.into());
        }
        let (file, _) = temp.keep().map_err(|e| io_error(e.error))?;
        Ok(Self {
            id,
            directory,
            _lease: file,
        })
    }

    fn existing(directory: &Path, id: &str) -> Result<(Self, RecoveryData), String> {
        if !valid_id(id) {
            return Err(INVALID.into());
        }
        let lock = directory.join(format!("{id}.lock"));
        if check_type(&lock, false)?.len() != 0 {
            return Err(INVALID.into());
        }
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .open(lock)
            .map_err(io_error)?;
        file.try_lock().map_err(|_| BUSY)?;
        let claim = Self {
            id: id.to_owned(),
            directory: directory.to_owned(),
            _lease: file,
        };
        let data = claim.read()?;
        Ok((claim, data))
    }

    pub fn id(&self) -> &str {
        &self.id
    }
    fn record(&self) -> PathBuf {
        self.directory.join(format!("{}.jmdr", self.id))
    }

    /// A lock may be obtained by another process immediately after listing.
    /// The UI must claim the id and use read() again before restoring.
    pub fn list(directory: &Path) -> Result<Vec<RecoveryEntry>, String> {
        let directory = store(directory)?;
        let mut entries = Vec::new();
        for item in fs::read_dir(&directory).map_err(io_error)? {
            let item = item.map_err(io_error)?;
            let path = item.path();
            if path.extension().and_then(|e| e.to_str()) != Some("jmdr") {
                continue;
            }
            let Some(id) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            let Ok((_lease, data)) = Self::existing(&directory, id) else {
                continue;
            };
            let modified = item.metadata().and_then(|m| m.modified()).ok();
            entries.push((
                modified,
                RecoveryEntry {
                    id: id.to_owned(),
                    path: data.path,
                },
            ));
        }
        entries.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.id.cmp(&a.1.id)));
        Ok(entries.into_iter().map(|(_, entry)| entry).collect())
    }

    pub fn put(
        &self,
        path: Option<&Path>,
        original: &str,
        edited: &str,
        bom: bool,
        revision: u64,
    ) -> Result<(), String> {
        validate(path, original, edited, bom, revision)?;
        let name = path.and_then(Path::to_str).unwrap_or_default().as_bytes();
        let mut body = Vec::with_capacity(33 + name.len() + original.len() + edited.len());
        body.extend_from_slice(MAGIC);
        body.push(u8::from(bom));
        body.extend_from_slice(&revision.to_le_bytes());
        body.extend_from_slice(&(name.len() as u32).to_le_bytes());
        body.extend_from_slice(&(original.len() as u32).to_le_bytes());
        body.extend_from_slice(name);
        body.extend_from_slice(original.as_bytes());
        body.extend_from_slice(edited.as_bytes());
        let tag = content_revision(&body);
        body.extend_from_slice(&tag.to_le_bytes());
        check_store(&self.directory)?;
        let mut temp = Builder::new()
            .prefix(".checkpoint-")
            .tempfile_in(&self.directory)
            .map_err(io_error)?;
        temp.write_all(&body).map_err(io_error)?;
        temp.as_file().sync_all().map_err(io_error)?;
        temp.into_temp_path()
            .persist(self.record())
            .map_err(|e| io_error(e.error))?;
        self.sync_directory()
    }

    pub fn read(&self) -> Result<RecoveryData, String> {
        check_store(&self.directory)?;
        let record = self.record();
        let meta = check_type(&record, false)?;
        if meta.len() > MAX_RECORD {
            return Err(INVALID.into());
        }
        let mut bytes = Vec::with_capacity(meta.len() as usize);
        File::open(record)
            .map_err(io_error)?
            .take(MAX_RECORD + 1)
            .read_to_end(&mut bytes)
            .map_err(io_error)?;
        if bytes.len() as u64 > MAX_RECORD {
            return Err(INVALID.into());
        }
        decode(&bytes)
    }

    pub fn clear(&self) -> Result<(), String> {
        check_store(&self.directory)?;
        let record = self.record();
        if record.try_exists().map_err(io_error)? {
            check_type(&record, false)?;
            fs::remove_file(record).map_err(io_error)?;
            self.sync_directory()?;
        }
        Ok(())
    }

    fn sync_directory(&self) -> Result<(), String> {
        #[cfg(unix)]
        File::open(&self.directory)
            .and_then(|f| f.sync_all())
            .map_err(io_error)?;
        Ok(())
    }
}

impl Drop for Recovery {
    fn drop(&mut self) {
        // The lock for a surviving record must never be unlinked. Another
        // process can claim that same file only after our handle is closed.
        if check_store(&self.directory).is_ok()
            && matches!(fs::symlink_metadata(self.record()),Err(e) if e.kind()==io::ErrorKind::NotFound)
        {
            let _ = fs::remove_file(self.directory.join(format!("{}.lock", self.id)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ReadingDocument, save_source};
    use tempfile::tempdir;

    #[test]
    fn debounce_uses_last_edit_and_timer_uses_first_edit() {
        assert_eq!(autosave_delay(0, u64::MAX, u64::MAX), u64::MAX);
        assert_eq!(autosave_delay(4, 0, 0), u64::MAX);
        assert_eq!(autosave_delay(1, 999_999, 17), 283);
        assert_eq!(autosave_delay(1, 400, 300), 0);
        assert_eq!(autosave_delay(2, 179_999, 0), 1);
        assert_eq!(autosave_delay(2, u64::MAX, 0), 0);
        assert_eq!(autosave_delay(3, 240_000, 0), 60_000);
        assert_eq!(autosave_delay(3, 300_000, 0), 0);
    }

    #[test]
    fn newest_checkpoint_is_first_and_can_be_discarded_individually() {
        let dir = tempdir().unwrap();
        let folder = dir.path();
        let a = Recovery::claim(folder, None).unwrap();
        let b = Recovery::claim(folder, None).unwrap();
        a.put(None, "", "甲", false, 0).unwrap();
        b.put(None, "", "乙", false, 0).unwrap();
        File::options()
            .write(true)
            .open(b.record())
            .unwrap()
            .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000))
            .unwrap();
        let first = a.id().to_owned();
        let second = b.id().to_owned();
        drop((a, b));
        let entries = Recovery::list(folder).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].id, first);
        assert_eq!(entries[1].id, second);
        Recovery::claim(folder, Some(&first))
            .unwrap()
            .clear()
            .unwrap();
        let retained = Recovery::claim(folder, Some(&second)).unwrap();
        assert_eq!(retained.read().unwrap().edited, "乙");
    }

    #[test]
    fn draft_lifetime_claim_clear_reuse_and_publish_without_clobber() {
        let dir = tempdir().unwrap();
        let folder = dir.path().join("私有缓存");
        let owner = Recovery::claim(&folder, None).unwrap();
        let id = owner.id().to_owned();
        let virtual_path = folder.join("未命名.md");
        let draft = ReadingDocument::edited(&virtual_path, "", "", false, 0).unwrap();
        assert_eq!(draft.revision, 0);
        assert_eq!(draft.source(), "");
        assert!(!virtual_path.exists());
        owner.put(None, "", "第一版", false, 0).unwrap();
        assert!(Recovery::list(&folder).unwrap().is_empty());
        assert!(Recovery::claim(&folder, Some(&id)).is_err());
        owner.clear().unwrap();
        owner.clear().unwrap();
        assert!(owner.read().is_err());
        owner.put(None, "", "第二版\0🧭\r\n", false, 0).unwrap();
        drop(owner);
        let entries = Recovery::list(&folder).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].id, id);
        assert_eq!(entries[0].path, None);
        let recovered = Recovery::claim(&folder, Some(&id)).unwrap();
        let data = recovered.read().unwrap();
        assert_eq!(data.edited, "第二版\0🧭\r\n");
        let dest = dir.path().join("正式.md");
        assert!(!dest.exists());
        let rev = save_source(
            &virtual_path,
            &data.edited,
            &data.edited,
            false,
            0,
            Some(&dest),
        )
        .unwrap();
        assert_eq!(rev, crate::file_revision(&dest).unwrap());
        assert!(save_source(&virtual_path, "", "覆盖", false, 0, Some(&dest)).is_err());
        assert_eq!(fs::read_to_string(dest).unwrap(), data.edited);
        recovered.clear().unwrap();
        drop(recovered);
        assert!(Recovery::list(&folder).unwrap().is_empty());
        assert!(Recovery::claim(&folder, Some(&id)).is_err());
        assert_eq!(fs::read_dir(store(&folder).unwrap()).unwrap().count(), 0);
    }

    #[test]
    fn restore_is_non_destructive_and_still_checks_the_original_revision() {
        let dir = tempdir().unwrap();
        let folder = dir.path().join("recovery");
        let path = dir.path().join("原稿.markdown");
        let old = "# 初稿\r\n甲\n乙\r丙";
        let edit = "# 本地 🌱\r\n甲\n乙\r丙";
        fs::write(&path, format!("\u{feff}{old}")).unwrap();
        let rev = crate::file_revision(&path).unwrap();
        let lease = Recovery::claim(&folder, None).unwrap();
        lease.put(Some(&path), old, edit, true, rev).unwrap();
        let id = lease.id().to_owned();
        drop(lease);
        fs::write(&path, "外部").unwrap();
        let entries = Recovery::list(&folder).unwrap();
        assert_eq!(entries[0].path.as_deref(), Some(path.as_path()));
        let lease = Recovery::claim(&folder, Some(&id)).unwrap();
        let data = lease.read().unwrap();
        assert!(data.bom);
        assert_eq!(
            (data.original.as_str(), data.edited.as_str(), data.revision),
            (old, edit, rev)
        );
        assert!(matches!(
            save_source(&path, old, edit, true, data.revision, None),
            Err(crate::SaveError::Conflict)
        ));
        assert_eq!(fs::read_to_string(&path).unwrap(), "外部");
        fs::remove_file(&path).unwrap();
        assert_eq!(lease.read().unwrap().edited, edit);
        assert!(!path.exists());
    }

    #[test]
    fn invalid_input_and_corruption_never_replace_the_last_good_copy() {
        let dir = tempdir().unwrap();
        let folder = dir.path();
        let lease = Recovery::claim(folder, None).unwrap();
        let id = lease.id().to_owned();
        let file = lease.record();
        lease.put(None, "", "安全", false, 0).unwrap();
        let good = fs::read(&file).unwrap();
        assert!(lease.put(None, "", "内容", false, 1).is_err());
        assert!(
            lease
                .put(
                    Some(&folder.join("无效.txt")),
                    "",
                    "",
                    false,
                    content_revision(b"")
                )
                .is_err()
        );
        assert!(
            lease
                .put(
                    Some(&folder.join("../越界.md")),
                    "",
                    "",
                    false,
                    content_revision(b"")
                )
                .is_err()
        );
        assert!(
            lease
                .put(
                    Some(Path::new("relative.md")),
                    "",
                    "",
                    false,
                    content_revision(b"")
                )
                .is_err()
        );
        assert!(
            lease
                .put(Some(&folder.join("a.md")), "", "", false, 1)
                .is_err()
        );
        assert!(
            lease
                .put(None, "", &"a".repeat(FILE_LIMIT as usize), true, 0)
                .is_err()
        );
        assert_eq!(fs::read(&file).unwrap(), good);
        drop(lease);
        assert!(Recovery::claim(folder, Some("../wrong")).is_err());
        for end in 0..good.len() {
            assert!(decode(&good[..end]).is_err());
        }
        let mut broken = good.clone();
        broken[20] ^= 1;
        fs::write(&file, &broken).unwrap();
        assert!(Recovery::claim(folder, Some(&id)).is_err());
        let other = Recovery::claim(folder, None).unwrap();
        other.put(None, "", "另一个草稿", false, 0).unwrap();
        let other_id = other.id().to_owned();
        drop(other);
        let valid = Recovery::list(folder).unwrap();
        assert_eq!(valid.len(), 1);
        assert_eq!(valid[0].id, other_id);
        assert_eq!(fs::read(&file).unwrap(), broken);
        File::create(&file)
            .unwrap()
            .set_len(MAX_RECORD + 1)
            .unwrap();
        assert!(Recovery::claim(folder, Some(&id)).is_err());
        assert_eq!(fs::metadata(&file).unwrap().len(), MAX_RECORD + 1);
    }

    #[cfg(unix)]
    #[test]
    fn private_files_reject_symlink_replacements() {
        use std::os::unix::fs::{MetadataExt, symlink};
        let dir = tempdir().unwrap();
        let folder = dir.path().join("private");
        let lease = Recovery::claim(&folder, None).unwrap();
        let id = lease.id().to_owned();
        lease.put(None, "", "私有", false, 0).unwrap();
        let record = lease.record();
        assert_eq!(fs::metadata(&record).unwrap().mode() & 0o077, 0);
        assert_eq!(fs::metadata(&lease.directory).unwrap().mode() & 0o077, 0);
        drop(lease);
        let real = dir.path().join("target");
        fs::rename(&record, &real).unwrap();
        symlink(&real, &record).unwrap();
        assert!(Recovery::claim(&folder, Some(&id)).is_err());
        assert!(Recovery::list(&folder).unwrap().is_empty());
        assert!(real.exists());
        let alias = dir.path().join("alias");
        symlink(&folder, &alias).unwrap();
        assert!(Recovery::claim(&alias, None).is_err());
    }
}
