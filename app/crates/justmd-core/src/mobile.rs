//! Read-only attachment snapshots. No file handles or source URI permissions
//! survive the initial read. Only the requested Markdown fragment is rendered.
use crate::{document::DocumentSession, storage::decode_markdown};
use std::{ops::Range, path::Path};

pub const MAX_ATTACHMENT_BYTES: u64 = 32 * 1024 * 1024;
pub struct MobileDocument {
    id: String,
    content: Content,
}

enum Content {
    Markdown(Box<DocumentSession>),
    Text(String, Vec<Range<usize>>),
}

impl MobileDocument {
    pub fn open(name: &str, bytes: Vec<u8>, markdown: bool) -> Result<Self, String> {
        if bytes.len() as u64 > MAX_ATTACHMENT_BYTES {
            return Err("附件超过 32 MB。".into());
        }
        let ext = Path::new(name)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or_default();
        if ext.eq_ignore_ascii_case("html") || ext.eq_ignore_ascii_case("htm") {
            return Err("请选择 Markdown 或 TXT 附件。".into());
        }
        let id = blake3::hash(&bytes).to_hex().to_string();
        let content = if markdown {
            Content::Markdown(Box::new(DocumentSession::new(
                name.into(),
                decode_markdown(bytes)?,
            )))
        } else {
            let text = decode_attachment_text(&bytes)?;
            let mut chunks = vec![];
            let mut at = 0;
            while at < text.len() {
                let mut end = (at + 32 * 1024).min(text.len());
                while !text.is_char_boundary(end) {
                    end -= 1;
                }
                if end < text.len() {
                    // Prefer a line boundary without letting a single long
                    // paragraph force an unbounded allocation in the host.
                    if let Some(i) = text[at..end].rfind('\n').filter(|&i| i >= 16 * 1024) {
                        end = at + i + 1;
                    } else if text[..end].ends_with('\r') && text[end..].starts_with('\n') {
                        end -= 1;
                    }
                }
                chunks.push(at..end);
                at = end;
            }
            Content::Text(text, chunks)
        };
        Ok(Self { id, content })
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn outline(&self) -> Vec<crate::document::PreviewAnchor> {
        match &self.content {
            Content::Markdown(doc) => doc.outline(),
            Content::Text(..) => Vec::new(),
        }
    }

    pub fn count(&self) -> usize {
        match &self.content {
            Content::Markdown(doc) => doc.chunk_count(),
            Content::Text(_, chunks) => chunks.len(),
        }
        .max(1)
    }

    pub fn chunk(&self, index: usize) -> Option<String> {
        match &self.content {
            Content::Markdown(doc) => doc.render_chunk(index),
            Content::Text(text, chunks) => chunks.get(index).map(|r| text[r.clone()].to_owned()),
        }
        .or_else(|| (index == 0).then(String::new))
    }
}

fn decode_attachment_text(bytes: &[u8]) -> Result<String, String> {
    let invalid = || "无法识别编码，请使用 UTF-8 或带 BOM 的 UTF-16 文本。".to_owned();
    if let [first, second, rest @ ..] = bytes
        && matches!((*first, *second), (0xfe, 0xff) | (0xff, 0xfe))
    {
        let (pairs, tail) = rest.as_chunks::<2>();
        if !tail.is_empty() {
            return Err(invalid());
        }
        let big_endian = *first == 0xfe;
        return char::decode_utf16(pairs.iter().map(|&pair| {
            if big_endian {
                u16::from_be_bytes(pair)
            } else {
                u16::from_le_bytes(pair)
            }
        }))
        .collect::<Result<String, _>>()
        .map_err(|_| invalid());
    }
    let raw = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes);
    if raw.contains(&0) {
        return Err(invalid());
    }
    std::str::from_utf8(raw)
        .map(str::to_owned)
        .map_err(|_| invalid())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn chunks_are_bounded_and_rebuild_text_without_splitting_unicode() {
        let text = "附件中文🌊".repeat(10000) + "\r\n末尾";
        let bytes = text.as_bytes().to_owned();
        let doc = MobileDocument::open("同名.txt", bytes.clone(), false).unwrap();
        assert!(doc.count() > 2);
        let mut rebuilt = String::new();
        for i in 0..doc.count() {
            let part = doc.chunk(i).unwrap();
            assert!(part.len() <= 32768);
            rebuilt.push_str(&part);
        }
        assert_eq!(rebuilt, text);
        assert_eq!(doc.id(), blake3::hash(&bytes).to_hex().as_str());
        assert_ne!(
            doc.id(),
            MobileDocument::open("同名.txt", vec![], false)
                .unwrap()
                .id()
        );
        assert_eq!(doc.chunk(doc.count()), None);
        assert!(MobileDocument::open("index.HTML", vec![], false).is_err());
        assert!(MobileDocument::open("index.txt", vec![0xff, 0xfe, 0], false).is_err());
        assert_eq!(
            decode_attachment_text(&[0xfe, 0xff, 0x4e, 0x2d]).unwrap(),
            "中"
        );
    }
    #[test]
    fn markdown_preserves_global_heading_ids_and_reference_definitions() {
        let s = format!(
            "# 海\n\n[前往][dest]\n\n{}# 海\n\n[dest]: https://example.com\n",
            "内容\n\n".repeat(4000)
        );
        let doc = MobileDocument::open("附件.md", s.into_bytes(), true).unwrap();
        assert!(doc.count() > 1);
        assert!(doc.chunk(0).unwrap().contains("https://example.com"));
        assert!(doc.chunk(doc.count() - 1).unwrap().contains("id=\"海-1\""));
        assert!(doc.chunk(usize::MAX).is_none());
    }
}
