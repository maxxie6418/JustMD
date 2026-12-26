//! Experimental bounded parser for independent headings and prose.
//! Keep the eligibility check and construction together: arbitrary Markdown
//! must never be split at a byte boundary.
use super::*;
pub struct Plan {
    file: LoadedMarkdown,
    ends: Vec<usize>,
}

impl Plan {
    pub fn prefix(&self) -> &str {
        &self.file.text[..self.ends[0]]
    }

    pub fn finish(self, path: PathBuf) -> DocumentSession {
        let file = self.file;
        DocumentSession {
            path,
            format: file.format,
            version: 0,
            characters: file.text.chars().filter(|c| !c.is_whitespace()).count(),
            text: Rope::from_str(&file.text),
            markdown: MarkdownIndex::parse_lab(&file.text, &self.ends),
        }
    }
}

impl DocumentSession {
    pub fn lab_plan(file: LoadedMarkdown) -> Result<Plan, LoadedMarkdown> {
        let mut ends = vec![];
        let mut offset = 0;
        let mut last = 0;
        let mut paragraph = false;
        for line in file.text.split_inclusive('\n') {
            let raw = line.strip_suffix('\n').unwrap_or(line);
            let body = raw.strip_suffix('\r').unwrap_or(raw);
            if body.is_empty() {
                paragraph = false;
                if offset - last >= 128 * 1024 {
                    last = offset + line.len();
                    ends.push(last);
                }
            } else {
                // Exclude lists, indents, code fences, HTML, link definitions,
                // multi-line paragraphs, front matter, tables and footnotes.
                let title = body.trim_start_matches('#');
                let heading = title.len() < body.len()
                    && body.len() - title.len() <= 6
                    && title.starts_with(' ')
                    && !title
                        .trim_matches(|ch: char| ch == '#' || ch.is_whitespace())
                        .is_empty();
                let plain = body.chars().next().is_some_and(char::is_alphabetic);
                if paragraph
                    || !(plain || heading)
                    || body.contains(['\r', '[', '<', '|', '\\', '&'])
                {
                    return Err(file);
                }
                paragraph = true;
            }
            offset += line.len();
        }
        if offset == 0 {
            return Err(file);
        }
        if last != offset {
            ends.push(offset)
        }
        Ok(Plan { file, ends })
    }

    pub fn lab_block(&self, index: usize) -> Option<String> {
        Some(
            self.text
                .byte_slice(self.blocks().get(index)?.bytes.clone())
                .to_string(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::decode_markdown;
    fn load(s: &str) -> LoadedMarkdown {
        decode_markdown(s.as_bytes().to_vec()).unwrap()
    }
    #[test]
    fn segmented_index_matches_whole() {
        let src = "## 同名 🧭\r\n\r\nLorem **bold** 中文 *text*。\r\n\r\n".repeat(6500);
        let plan = DocumentSession::lab_plan(load(&src)).ok().unwrap();
        assert!(plan.ends.len() > 1);
        let a = plan.finish("a.md".into());
        let b = DocumentSession::new("a.md".into(), load(&src));
        assert_eq!(a.characters(), b.characters());
        assert_eq!(a.blocks().len(), b.blocks().len());
        for (i, block) in b.blocks().iter().enumerate() {
            assert_eq!(a.blocks()[i].bytes, block.bytes);
            assert_eq!(a.blocks()[i].kind, block.kind);
        }
        for (x, y) in a.headings().iter().zip(b.headings()) {
            assert_eq!(x.id, y.id);
            assert_eq!(x.byte, y.byte);
        }
        assert_eq!(
            a.preview_layout().chunks.len(),
            b.preview_layout().chunks.len()
        );
        for i in 0..b.preview_layout().chunks.len() {
            assert_eq!(a.render_chunk(i), b.render_chunk(i));
        }
    }
    #[test]
    fn unsafe_boundaries_fall_back() {
        for src in [
            "[link][x]\n\n[x]: /test",
            "正文[^a]\n\n[^a]: abc",
            "- item",
            "a\nb",
            "~~~\nx\n~~~",
            "标题\n===",
            "<div>",
            "a|b",
            "1. item",
            "##  ###",
            "a&NewLine;b",
            "# ",
        ] {
            assert!(DocumentSession::lab_plan(load(src)).is_err(), "{src}");
        }
    }
}
