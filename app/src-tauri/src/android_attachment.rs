use std::path::Path;

use justmd_core::mobile::MobileDocument;
use serde::Serialize;
use std::{collections::VecDeque, sync::Arc};

/// The system picker and an incoming share may complete in either order.
/// Releasing an obsolete request must not evict the active attachment.
#[derive(Default)]
pub struct Sessions {
    next: u32,
    snapshots: VecDeque<(u32, Arc<MobileDocument>)>,
}

impl Sessions {
    pub fn open(&mut self, doc: MobileDocument) -> u32 {
        if doc.count() == 1 {
            return 0;
        }
        self.next = self.next.wrapping_add(1).max(1);
        self.snapshots.push_front((self.next, Arc::new(doc)));
        self.snapshots.truncate(2);
        self.next
    }

    pub fn get(&self, id: u32) -> Option<Arc<MobileDocument>> {
        self.snapshots
            .iter()
            .find(|(n, _)| *n == id)
            .map(|(_, doc)| Arc::clone(doc))
    }

    pub fn release(&mut self, id: u32) {
        self.snapshots.retain(|(n, _)| *n != id);
    }
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    Markdown,
    Text,
}

fn format_for_name(name: &str) -> Option<Format> {
    match Path::new(name)
        .extension()?
        .to_str()?
        .to_ascii_lowercase()
        .as_str()
    {
        "md" | "markdown" => Some(Format::Markdown),
        "txt" => Some(Format::Text),
        _ => None,
    }
}

pub fn supported_position(key: &str) -> bool {
    key.rsplit_once(':')
        .is_some_and(|(name, _)| format_for_name(name).is_some())
}

// Android may send several URIs to the single-document viewer. Check metadata
// lazily so an unsupported first URI never hides a subsequent readable one.
pub fn first_supported<T>(
    files: impl IntoIterator<Item = (T, Option<String>, Option<String>)>,
) -> Option<(T, String, Format)> {
    files.into_iter().find_map(|(file, name, mime)| {
        let mime = mime
            .as_deref()
            .unwrap_or_default()
            .split(';')
            .next()?
            .trim()
            .to_ascii_lowercase();
        if matches!(mime.as_str(), "text/html" | "application/xhtml+xml") {
            return None;
        }
        if let Some(name) = name
            && Path::new(&name).extension().is_some()
        {
            // Do not let generic text/plain override an unsupported extension.
            let format = format_for_name(&name)?;
            return Some((file, name, format));
        }
        match mime.as_str() {
            "text/markdown" | "text/x-markdown" => Some((file, "附件.md".into(), Format::Markdown)),
            "text/plain" => Some((file, "附件.txt".into(), Format::Text)),
            _ => None,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attachment_replacement_does_not_reuse_or_leak_previous_snapshot() {
        let sample = |c: &str| {
            MobileDocument::open("相同.txt", c.repeat(40000).into_bytes(), false).unwrap()
        };
        let mut sessions = Sessions::default();
        let a = sessions.open(sample("A"));
        let b = sessions.open(sample("B"));
        let old = sessions.get(a).unwrap();
        sessions.release(a);
        assert!(sessions.get(a).is_none());
        assert!(old.chunk(1).unwrap().starts_with('A'));
        assert!(sessions.get(b).unwrap().chunk(1).unwrap().starts_with('B'));
        sessions.release(b);
        assert!(sessions.snapshots.is_empty());
    }

    #[test]
    fn skip_unsupported_uris_in_mixed_input() {
        let files = [
            (0, Some("a.HTM".into()), Some("text/plain".into())),
            (1, None, Some("text/html".into())),
            (2, Some("b.html".into()), Some("text/markdown".into())),
            (3, Some("c.MARKDOWN".into()), Some("text/plain".into())),
            (4, Some("d.txt".into()), None),
        ];
        assert_eq!(
            first_supported(files),
            Some((3, "c.MARKDOWN".into(), Format::Markdown))
        );
    }

    #[test]
    fn use_plain_text_and_markdown_mime_only_for_untyped_names() {
        for (name, mime) in [
            (None, "text/html"),
            (Some("page.md"), "TEXT/HTML; charset=utf-8"),
            (Some("page.html"), "text/plain"),
            (Some("a.htm"), "text/x-markdown"),
        ] {
            assert_eq!(
                first_supported([((), name.map(str::to_owned), Some(mime.into()))]),
                None
            );
        }
        assert_eq!(
            first_supported([((), Some("file".into()), Some("text/x-markdown".into()))]),
            Some(((), "附件.md".into(), Format::Markdown))
        );
        assert_eq!(
            first_supported([((), None, Some("text/plain; charset=utf-8".into()))]),
            Some(((), "附件.txt".into(), Format::Text))
        );
        assert_eq!(
            first_supported([((), Some("笔记.TXT".into()), None)]),
            Some(((), "笔记.TXT".into(), Format::Text))
        );
    }
}
