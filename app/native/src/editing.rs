//! Source editing is owned by the native controls. A projection reads only
//! the captured text. The on-disk revision advances only on a successful save.
use crate::{FILE_LIMIT, ReadingDocument};
use justmd_core::{
    disk::{self, CheckedWrite, SaveBuffer},
    storage::{markdown_from_text, supports_markdown_path},
};
use similar::{Algorithm, capture_diff_slices};
use std::{fs, io, path::Path, sync::Mutex};

#[derive(Debug, PartialEq, Eq)]
pub enum SaveError {
    Conflict,
    Failed(String),
}

const TOO_LARGE: &str = "文档超过 16 MiB，修改仍保留在编辑器中。";
const INVALID: &str = "请选择 .md 或 .markdown 文件。";

fn validate(path: &Path, text: &str, bom: bool) -> Result<(), String> {
    if !supports_markdown_path(path) {
        return Err(INVALID.into());
    }
    if text.len() as u64 + if bom { 3 } else { 0 } > FILE_LIMIT {
        return Err(TOO_LARGE.into());
    }
    Ok(())
}

impl ReadingDocument {
    /// RichEdit returns one control unit for every kind of line separator.
    pub fn edited(
        path: &Path,
        original: &str,
        edited: &str,
        bom: bool,
        revision: u64,
    ) -> Result<Self, String> {
        let text = restore_endings(original, edited)?;
        Self::project_edited(path, text, bom, revision, false)
    }

    pub(super) fn project_edited(
        path: &Path,
        text: String,
        bom: bool,
        revision: u64,
        attachments: bool,
    ) -> Result<Self, String> {
        validate(path, &text, bom)?;
        // Deletion of the original must not prevent previewing an unsaved edit.
        let target = path.canonicalize().unwrap_or_else(|_| path.to_owned());
        let source = markdown_from_text(text, bom);
        Self::project(path, &target, source, revision, attachments)
    }
}

/// Write the revision explicitly selected by the reader, or a create-only
/// copy. The returned value identifies the bytes written, never a later read.
pub fn save_source(
    path: &Path,
    original: &str,
    edited: &str,
    bom: bool,
    expected: u64,
    copy: Option<&Path>,
) -> Result<u64, SaveError> {
    let text = restore_endings(original, edited).map_err(SaveError::Failed)?;
    save_verbatim(path, &text, bom, expected, copy)
}

pub(super) fn save_verbatim(
    path: &Path,
    text: &str,
    bom: bool,
    expected: u64,
    copy: Option<&Path>,
) -> Result<u64, SaveError> {
    use SaveError::{Conflict, Failed};
    validate(copy.unwrap_or(path), text, bom).map_err(Failed)?;
    let buffer = SaveBuffer::from_markdown(text, bom);

    // Serialize staging, check and publication across this process's windows.
    static WRITES: Mutex<()> = Mutex::new(());
    let _guard = WRITES
        .lock()
        .map_err(|_| Failed("磁盘操作暂不可用。".into()))?;
    let written = if let Some(copy) = copy {
        if copy == path {
            return Err(Failed("请为副本选择其他文件名。".into()));
        }
        // Same create-only path as write_copy, retaining its staged stamp.
        disk::write_new(copy, &buffer).map_err(|error| {
            Failed(if error.kind() == io::ErrorKind::AlreadyExists {
                "副本文件已存在，请选择其他名称。".into()
            } else {
                format!("无法创建副本（{error}）。")
            })
        })?
    } else {
        if expected == 0 {
            return Err(Conflict);
        }
        match fs::symlink_metadata(path) {
            Ok(meta) if !meta.is_file() || meta.permissions().readonly() => {
                return Err(Failed("源文件为只读或不是普通文件，请另存副本。".into()));
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Err(Conflict),
            Err(e) => return Err(Failed(format!("无法检查源文件（{e}）。"))),
            _ => {}
        }
        let saved = disk::write_checked_revision(path, expected, &buffer, FILE_LIMIT)
            .map_err(|e| Failed(format!("保存失败（{e}）。修改仍保留在编辑器中。")))?;
        match saved {
            CheckedWrite::Written(stamp) => stamp,
            CheckedWrite::Changed(_) => return Err(Conflict),
        }
    };
    Ok(written.revision())
}

// Keep the terminator distinct from its line text. In particular, never add
// a newline after a final unterminated line.
fn lines(mut text: &str) -> impl Iterator<Item = (&str, &str)> {
    std::iter::from_fn(move || {
        if text.is_empty() {
            return None;
        }
        let (line, rest) = text.split_at(text.find(['\r', '\n']).unwrap_or(text.len()));
        let n = if rest.starts_with("\r\n") {
            2
        } else {
            usize::from(!rest.is_empty())
        };
        let (end, tail) = rest.split_at(n);
        text = tail;
        Some((line, end))
    })
}

/// Restore disk line endings before checkpointing RichEdit's normalized text.
pub fn restore_endings(original: &str, edited: &str) -> Result<String, String> {
    if original.len() as u64 > FILE_LIMIT || edited.len() as u64 > FILE_LIMIT {
        return Err(TOO_LARGE.into());
    }
    if original == edited {
        return Ok(edited.to_owned());
    }
    let mut ends = lines(original).filter_map(|(_, end)| (!end.is_empty()).then_some(end));
    let preferred = ends.next().unwrap_or("\n");
    let mut out = String::with_capacity(edited.len());
    if ends.all(|end| end == preferred) {
        for (line, end) in lines(edited) {
            out.push_str(line);
            if !end.is_empty() {
                out.push_str(preferred);
            }
        }
    } else {
        let (mut before, mut after) = (original, edited);
        // Preserve a long unchanged suffix even when a pasted block spans
        // many diff batches. A final line break is part of the match.
        while !before.is_empty() && !after.is_empty() {
            let (a, x, x_end) = last_line(before);
            let (b, y, y_end) = last_line(after);
            if x != y || x_end != y_end {
                break;
            }
            (before, after) = (a, b);
        }
        restore_mixed(before, after, preferred, &mut out);
        let suffix = &original[before.len()..];
        if out.ends_with('\r') && suffix.starts_with('\n') {
            out.push('\r');
        }
        out.push_str(suffix);
    }
    Ok(out)
}

fn last_line(text: &str) -> (&str, &str, bool) {
    let body = text
        .strip_suffix("\r\n")
        .or_else(|| text.strip_suffix(['\r', '\n']))
        .unwrap_or(text);
    let start = body.rfind(['\r', '\n']).map_or(0, |i| i + 1);
    (&text[..start], &body[start..], body.len() < text.len())
}

/// Match line contents rather than line numbers so inserted and deleted
/// paragraphs do not shift all subsequent line endings. Work in bounded
/// batches even for a file containing millions of short lines.
fn restore_mixed(mut before: &str, mut after: &str, preferred: &str, out: &mut String) {
    const BATCH: usize = 256;
    while !after.is_empty() {
        let (old, old_ends): (Vec<_>, Vec<_>) = lines(before).take(BATCH).unzip();
        let (new, new_ends): (Vec<_>, Vec<_>) = lines(after).take(BATCH).unzip();
        for op in capture_diff_slices(Algorithm::Patience, &old, &new) {
            let (a, b) = (op.old_range(), op.new_range());
            for i in a.clone() {
                before = &before[old[i].len() + old_ends[i].len()..];
            }
            for (k, j) in b.clone().enumerate() {
                let (line, end) = (new[j], new_ends[j]);
                after = &after[line.len() + end.len()..];
                out.push_str(line);
                if !end.is_empty() {
                    let saved = old_ends[a.clone()]
                        .get(k)
                        .copied()
                        .filter(|s| !s.is_empty());
                    let separator = saved.unwrap_or(preferred);
                    // A standalone CR and an empty LF line must not merge.
                    if line.is_empty() && separator == "\n" && out.ends_with('\r') {
                        out.push('\r');
                    }
                    out.push_str(separator);
                }
            }
            // Refill before a tail-only insertion/deletion caused by the
            // batch boundary can consume the next real matching line.
            if a.end >= BATCH / 2 || b.end >= BATCH / 2 {
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file_revision;
    use tempfile::tempdir;

    #[test]
    fn preview_and_save_reconcile_rich_edit_and_retain_bom() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("阅读.MARKDOWN");
        for end in ["\r\n", "\n", "\r"] {
            let old = format!("# 标题{end}原文{end}");
            fs::write(&path, format!("\u{feff}{old}")).unwrap();
            let doc = ReadingDocument::open(&path).unwrap();
            let current = "---\rtitle: 新标题\r---\r# 导航 🧭\r\r**中文**";
            let preview =
                ReadingDocument::edited(&path, &doc.source(), current, doc.bom(), doc.revision)
                    .unwrap();
            assert_eq!(preview.source(), current.replace('\r', end));
            assert!(preview.bom());
            assert_eq!(preview.revision, doc.revision);
            assert_eq!(preview.headings[0].title, "导航 🧭");
            assert_eq!(preview.properties[0].value, "新标题");
            assert!(preview.display.contains("中文"));
            assert_eq!(file_revision(&path).unwrap(), doc.revision);
            let saved = save_source(&path, &old, current, doc.bom(), doc.revision, None).unwrap();
            assert_ne!(saved, doc.revision);
            assert_eq!(file_revision(&path).unwrap(), saved);
            assert_eq!(
                fs::read_to_string(&path).unwrap(),
                format!("\u{feff}{}", preview.source())
            );
        }
    }

    #[test]
    fn mixed_endings_follow_content_and_new_lines_use_the_first_style() {
        let old = "一\r\n二\n三\r四\r\n五";
        for (edit, expected) in [
            ("一\r二\r三\r四\r五", old),
            ("一\n二二\n三\n四\n五", "一\r\n二二\n三\r四\r\n五"),
            (
                "首行\r一\r二\r插入\r三\r四\r五\r",
                "首行\r\n一\r\n二\n插入\r\n三\r四\r\n五\r\n",
            ),
            ("一\r三\r四\r五", "一\r\n三\r四\r\n五"),
            ("", ""),
        ] {
            assert_eq!(restore_endings(old, edit).unwrap(), expected);
        }
        let paste = "新增段落\r".repeat(600);
        let control = format!("{paste}一\r二\r三\r四\r五");
        assert_eq!(
            restore_endings(old, &control).unwrap(),
            format!("{}{old}", paste.replace('\r', "\r\n"))
        );
        let large = (0..1400)
            .map(|i| format!("行{i}{}", if i % 2 == 0 { "\r\n" } else { "\n" }))
            .collect::<String>();
        let edit = large
            .replace("\r\n", "\r")
            .replace('\n', "\r")
            .replace("行253\r", "新增\r行253\r");
        let expected = large.replace("行253\n", "新增\r\n行253\n");
        assert_eq!(restore_endings(&large, &edit).unwrap(), expected);
    }

    #[test]
    fn appkit_source_is_verbatim_even_if_the_file_is_gone() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("文档.md");
        let text = "\u{feff}# 🧭\r\n\r\n甲\n乙\r丙\0丁\n";
        let preview = ReadingDocument::project_edited(&path, text.into(), true, 1, true).unwrap();
        assert_eq!(preview.source(), text);
        assert_eq!(
            save_verbatim(&path, text, true, 1, None),
            Err(SaveError::Conflict)
        );
        assert!(!path.exists());
        let copy = dir.path().join("副本.md");
        let rev = save_verbatim(&path, text, true, 1, Some(&copy)).unwrap();
        assert_eq!(file_revision(&copy).unwrap(), rev);
        assert_eq!(ReadingDocument::open(&copy).unwrap().source(), text);
        assert!(!path.exists());
    }

    #[test]
    fn changed_source_and_stale_overwrite_are_rejected_even_after_ignore() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("检查.md");
        fs::write(&path, "原稿").unwrap();
        let opened = file_revision(&path).unwrap();
        fs::write(&path, "外一").unwrap();
        let compared = file_revision(&path).unwrap();
        let save = |revision| save_source(&path, "原稿", "我的", false, revision, None);
        assert_eq!(save(opened), Err(SaveError::Conflict));
        assert_eq!(fs::read_to_string(&path).unwrap(), "外一");
        fs::write(&path, "外二").unwrap();
        assert_eq!(save(compared), Err(SaveError::Conflict));
        assert_eq!(save(0), Err(SaveError::Conflict));
        assert_eq!(fs::read_to_string(&path).unwrap(), "外二");
        let ok = save(file_revision(&path).unwrap()).unwrap();
        assert_eq!(file_revision(&path).unwrap(), ok);
        assert_eq!(fs::read_to_string(&path).unwrap(), "我的");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
        fs::remove_file(&path).unwrap();
        assert_eq!(save(ok), Err(SaveError::Conflict));
        assert!(!path.exists());
    }

    #[test]
    fn competing_windows_with_one_baseline_cannot_both_publish() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("竞争.md");
        fs::write(&path, "").unwrap();
        let baseline = file_revision(&path).unwrap();
        let gate = std::sync::Barrier::new(2);
        let attempt = |text: &str| {
            gate.wait();
            save_source(&path, "", text, false, baseline, None)
        };
        let (a, b) = std::thread::scope(|s| {
            let a = s.spawn(|| attempt("甲"));
            let b = s.spawn(|| attempt("乙"));
            (a.join().unwrap(), b.join().unwrap())
        });
        let saved = file_revision(&path).unwrap();
        assert!(
            matches!((a,b),(Ok(rev), Err(SaveError::Conflict)) | (Err(SaveError::Conflict),Ok(rev)) if rev == saved)
        );
    }

    #[test]
    fn no_clobber_copy_invalid_extension_size_and_readonly() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("原文.md");
        let copy = dir.path().join("副本.md");
        fs::write(&path, "原文").unwrap();
        let rev = file_revision(&path).unwrap();
        let save =
            |text: &str, target: Option<&Path>| save_source(&path, "原文", text, true, rev, target);
        assert!(save("新稿", Some(&path)).is_err());
        assert!(save("新稿", Some(&dir.path().join("无效.txt"))).is_err());
        let copy_rev = save("新稿", Some(&copy)).unwrap();
        assert_eq!(file_revision(&copy).unwrap(), copy_rev);
        assert!(save("改写", Some(&copy)).is_err());
        assert_eq!(fs::read_to_string(&copy).unwrap(), "\u{feff}新稿");
        assert_eq!(file_revision(&path).unwrap(), rev);
        let too_big = "x".repeat(FILE_LIMIT as usize - 2);
        assert!(matches!(
            save_verbatim(&path, &too_big, true, rev, None),
            Err(SaveError::Failed(_))
        ));
        let saved_permissions = fs::metadata(&path).unwrap().permissions();
        let mut permissions = saved_permissions.clone();
        permissions.set_readonly(true);
        fs::set_permissions(&path, permissions).unwrap();
        assert!(matches!(save("改写", None), Err(SaveError::Failed(_))));
        fs::set_permissions(&path, saved_permissions).unwrap();
        assert_eq!(file_revision(&path).unwrap(), rev);
    }
}
