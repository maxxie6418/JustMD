//! RichEdit owns plain text and its native undo stack. A tab tracks the last
//! disk baseline separately from the latest Markdown projection.
use justmd_native::{ReadingDocument, SaveError, save_source};
use std::path::Path;

/// RichEdit positions and text use a single CR per paragraph. Normalize only
/// separators for equality. The shared save path restores the original bytes.
pub fn same_text(raw: &str, control: &str) -> bool {
    let mut previous = 0;
    raw.bytes()
        .filter_map(|c| {
            let skip = previous == b'\r' && c == b'\n';
            previous = c;
            (!skip).then_some(if c == b'\n' { b'\r' } else { c })
        })
        .eq(control.bytes())
}

#[derive(Default)]
pub struct Draft {
    // Allocated only when the source first diverges from the disk snapshot.
    original: Option<String>,
    revision: Option<u64>,
}

impl Draft {
    pub fn dirty(&self) -> bool {
        self.original.is_some()
    }

    pub fn baseline(&self, doc: &ReadingDocument) -> u64 {
        self.revision.unwrap_or(doc.revision)
    }

    pub fn differs(&self, doc: &ReadingDocument, control: &str) -> bool {
        match &self.original {
            Some(raw) => !same_text(raw, control),
            None => !same_text(&doc.source(), control),
        }
    }

    pub fn project(
        &mut self,
        doc: &ReadingDocument,
        control: &str,
    ) -> Result<Option<ReadingDocument>, String> {
        let previous = doc.source();
        if same_text(&previous, control) {
            return Ok(None);
        }
        let baseline = self.original.as_deref().unwrap_or(&previous);
        let dirty = !same_text(baseline, control);
        let next = ReadingDocument::edited(
            doc.path(),
            baseline,
            if dirty { control } else { baseline },
            doc.bom(),
            self.baseline(doc),
        )?;
        if !same_text(&next.source(), control) {
            return Err("源码换行无法无损转换，修改已保留。".into());
        }
        if !dirty {
            self.original = None;
        } else if self.original.is_none() {
            self.original = Some(previous);
        }
        Ok(Some(next))
    }

    pub fn write(
        &mut self,
        doc: &ReadingDocument,
        accepted: u64,
        copy: Option<&Path>,
    ) -> Result<(), SaveError> {
        let edited = doc.source();
        // The projection already carries restored line endings. Persist its exact bytes.
        let revision = save_source(doc.path(), &edited, &edited, doc.bom(), accepted, copy)?;
        if copy.is_none() {
            self.revision = Some(revision);
            self.original = None;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use justmd_native::file_revision;
    use std::fs;

    #[test]
    fn projection_undo_save_and_redo_keep_the_disk_baseline() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("文档.md");
        fs::write(&path, "\u{feff}# 标题\r\n\r\n正文😀\r\n").unwrap();
        let doc = ReadingDocument::open(&path).unwrap();
        let mut draft = Draft::default();
        let original = "# 标题\r\r正文😀\r";
        assert!(!draft.differs(&doc, original));
        let content = "# 标题\r\r新正文😀\r";
        let first = draft.project(&doc, content).unwrap().unwrap();
        assert!(first.display.contains("新正文"));
        assert!(draft.dirty());
        assert!(!draft.differs(&first, original));
        let undone = draft.project(&first, original).unwrap().unwrap();
        assert!(!draft.dirty());
        assert_eq!(undone.source(), doc.source());
        let second = draft.project(&undone, content).unwrap().unwrap();
        draft.write(&second, doc.revision, None).unwrap();
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "\u{feff}# 标题\r\n\r\n新正文😀\r\n"
        );
        assert!(!draft.dirty());
        assert_eq!(draft.baseline(&second), file_revision(&path).unwrap());
        let after = draft.project(&second, original).unwrap().unwrap();
        assert!(draft.dirty());
        draft.write(&after, draft.baseline(&after), None).unwrap();
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            format!("\u{feff}{}", doc.source())
        );
    }

    #[test]
    fn ignored_or_superseded_disk_changes_cannot_be_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("current.md");
        fs::write(&path, "old\nline").unwrap();
        let mut draft = Draft::default();
        let original = ReadingDocument::open(&path).unwrap();
        let doc = draft.project(&original, "mine\rline").unwrap().unwrap();
        fs::write(&path, "theirs").unwrap();
        let stale = file_revision(&path).unwrap();
        assert!(matches!(
            draft.write(&doc, doc.revision, None),
            Err(SaveError::Conflict)
        ));
        fs::write(&path, "newer").unwrap();
        assert!(matches!(
            draft.write(&doc, stale, None),
            Err(SaveError::Conflict)
        ));
        let copy = dir.path().join("copy.md");
        draft.write(&doc, doc.revision, Some(&copy)).unwrap();
        assert!(draft.dirty());
        assert!(draft.write(&doc, doc.revision, Some(&copy)).is_err());
        assert_eq!(fs::read_to_string(&copy).unwrap(), "mine\nline");
        assert_eq!(fs::read_to_string(&path).unwrap(), "newer");
        draft
            .write(&doc, file_revision(&path).unwrap(), None)
            .unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "mine\nline");
        assert!(!draft.dirty());
    }
}
