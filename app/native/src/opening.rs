//! A progressive open reads one immutable disk snapshot. A short projection
//! can be painted before construction of the full document; it has no valid
//! write baseline. The host must never attach this preview to an editable tab.
use super::*;

fn stable_prefix(text: &str) -> Option<&str> {
    if text.len() < 96 * 1024 {
        return None;
    }
    let scan = text.get(..text.floor_char_boundary(16 * 1024))?;
    let (i, n) = [("\n\n", 2), ("\r\n\r\n", 4), ("\r\r", 2)]
        .into_iter()
        .filter_map(|(s, n)| scan.rfind(s).map(|i| (i, n)))
        .max()?;
    if i < 4096 {
        return None;
    }
    let fragment = &text[..i + n];
    // A trailing definition can turn earlier literal brackets into a link.
    // Tables with external schemas, global anchors and opaque syntax need
    // the full projection. Avoid treating a partial front matter as prose.
    if fragment.contains(['[', '<', '|', '`', '$', '~'])
        || fragment.starts_with("---") && projection::frontmatter_end(fragment) == 0
        || fragment.lines().any(|s| {
            s.trim_start().starts_with(['>', '-', '+', '*'])
                || s.starts_with("    ")
                || s.starts_with('\t')
        })
    {
        return None;
    }
    Some(fragment)
}

impl ReadingDocument {
    pub fn open_progressive(
        path: &Path,
        first: impl FnOnce(ReadingDocument),
    ) -> Result<Self, String> {
        let (target, bytes, revision) = read_snapshot(path)?;
        let file = decode_markdown(bytes)?;
        if let Some(prefix) = stable_prefix(&file.text)
            && let Ok(preview) = Self::project(
                path,
                &target,
                LoadedMarkdown {
                    text: prefix.to_owned(),
                    format: file.format,
                },
                0,
                false,
            )
        {
            first(preview);
        }
        Self::project(path, &target, file, revision, false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn early_view_is_read_only_from_the_same_snapshot() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("分块.md");
        let s = format!("# 海岸\r\n\r\n{}", "日出 🌊 **观测**\r\n\r\n".repeat(6000));
        std::fs::write(&path, &s).unwrap();
        let mut early = None;
        let doc = ReadingDocument::open_progressive(&path, |first| {
            assert_eq!(first.revision, 0);
            assert_eq!(
                save_source(&path, &s, &first.source(), false, first.revision, None),
                Err(SaveError::Conflict)
            );
            early = Some(first.display);
            std::fs::write(&path, "外部新版本").unwrap();
        })
        .unwrap();
        let prefix = early.unwrap();
        assert!(doc.display.starts_with(&prefix) && doc.display.len() > prefix.len());
        assert_eq!(doc.source(), s);
        assert_eq!(
            save_source(&path, &s, &s, false, doc.revision, None),
            Err(SaveError::Conflict)
        );
        assert_eq!(std::fs::read_to_string(path).unwrap(), "外部新版本");
    }

    #[test]
    fn reference_fence_and_oversized_blocks_never_show_incomplete_context() {
        let tail = "普通正文\n\n".repeat(12000);
        for lead in [
            "[标签][ref]\n\n",
            "```rs\n",
            "[TOC]\n\n",
            "<pre>\n\n",
            "---\nkey: 1\n",
        ] {
            assert!(stable_prefix(&format!("{lead}{tail}")).is_none());
        }
        assert!(stable_prefix(&"长".repeat(50000)).is_none());
    }
}
