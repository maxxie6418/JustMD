//! Opt-in display projection. Never mutate the editor text or disk baseline.
use crate::{ReadingDocument, projection};

pub(super) fn destination(raw: &str) -> String {
    let target = raw.trim();
    if target.starts_with('#') || target.contains(':') {
        return target.into();
    }
    let (name, fragment) = target.split_once('#').unwrap_or((target, ""));
    let mut path = name.trim().to_owned();
    if std::path::Path::new(&path).extension().is_none() {
        path.push_str(".md");
    }
    if !fragment.is_empty() {
        path.push('#');
        path.push_str(fragment);
    }
    path
}

impl ReadingDocument {
    pub fn obsidian(&self) -> bool {
        self.obsidian
    }
    pub fn set_obsidian(&mut self, enabled: bool) {
        if self.obsidian == enabled {
            return;
        }
        self.obsidian = enabled;
        let source = self.session.text();
        if !source.contains("[[") && !source.contains("==") {
            return;
        }
        let base = projection::frontmatter_end(&source);
        (self.display, self.spans, self.elements) = match self.page() {
            Some(page) => projection::with_page(&source, base, page, enabled),
            None => {
                projection::with_headings(&source, self.attachments, base, &self.headings, enabled)
            }
        };
        self.index_source();
        if self.page.is_some() {
            return;
        }
        for i in 0..self.headings.len() {
            let offset = self
                .display_offset(self.headings[i].source_byte)
                .unwrap_or_default();
            self.headings[i].offset = offset;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::LinkTarget;
    use std::fs;
    #[test]
    fn opt_in_roundtrip_preserves_source_identity_and_scope() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("index.md");
        let other = dir.path().join("北岛.md");
        fs::write(&other, "# 日出").unwrap();
        let raw = "[[北岛|航线]] 与 ==标记==\r\n\r\n[[#日出|跳转]]\r\n\r\n## 日出\r\n\r\n`[[北岛]]`\r\n\r\n```\r\n==raw==\r\n```";
        fs::write(&path, raw).unwrap();
        let mut doc = ReadingDocument::open(&path).unwrap();
        let before = doc.display.clone();
        let revision = doc.revision;
        assert!(before.contains("[[北岛|航线]]") && before.contains("==标记=="));
        doc.set_obsidian(true);
        assert!(doc.display.starts_with("航线 与 标记"), "{:?}", doc.display);
        assert!(
            doc.spans
                .iter()
                .any(|span| span.flags & crate::HIGHLIGHT != 0)
        );
        assert!(doc.display.contains("[[北岛]]") && doc.display.contains("==raw=="));
        assert_eq!(doc.elements.links.len(), 2);
        assert_eq!(
            doc.resolve_link(&doc.elements.links[0].target),
            Ok(LinkTarget::Document(other.canonicalize().unwrap()))
        );
        assert_eq!(
            doc.resolve_link(&doc.elements.links[1].target),
            Ok(LinkTarget::Heading(0))
        );
        assert!(doc.resolve_link(&destination("../outside")).is_err());
        let p = raw.find("标记").unwrap();
        assert_eq!(doc.source_offset(doc.display_offset(p).unwrap()), Some(p));
        for pair in doc.spans.windows(2) {
            assert!(pair[0].source.end <= pair[1].source.start);
        }
        doc.set_obsidian(false);
        assert_eq!(doc.source(), raw);
        assert_eq!(doc.display, before);
        assert_eq!(doc.revision, revision);
        assert_eq!(fs::read_to_string(path).unwrap(), raw);
    }
}
