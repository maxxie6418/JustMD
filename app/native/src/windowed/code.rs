//! A copy command belongs to the complete fenced block. The continuation
//! opener generated for a later viewport is never part of the result.
use super::*;
use std::borrow::Cow;

impl ReadingDocument {
    pub fn code_contents(&self, pos: usize) -> Option<Cow<'_, str>> {
        let code = self
            .elements
            .code_blocks
            .iter()
            .find(|b| b.range.contains(&pos))?;
        if let Some(page) = self.page()
            && let Some(at) = self.full_byte(code.range.start, false)
            && let Some(text) = page.continued_code(at)
        {
            return Some(text);
        }
        Some(Cow::Borrowed(&code.text))
    }
}

impl Page {
    fn continued_code(&self, at: usize) -> Option<Cow<'_, str>> {
        let text = self.text();
        let index = &self.book.index;
        let i = index.at(at);
        // The first line of this code block is either in a continued
        // fence, or in the block just before the first continuation.
        for block in &index.blocks[i..=i + 1] {
            let lead = &block.lead;
            if lead.is_empty() || lead.end > at || block.byte < at && lead.end != at {
                continue;
            }
            let line = &text[lead.clone()];
            let trimmed = line.trim_start_matches(' ');
            let indent = line.len() - trimmed.len();
            let marker = trimmed.chars().next()?;
            if !matches!(marker, '`' | '~') {
                continue;
            }
            let n = trimmed.chars().take_while(|&c| c == marker).count();
            if n < 3 {
                continue;
            }
            let mut cursor = lead.end;
            while cursor < text.len() {
                let rest = &text[cursor..];
                let end = rest.find(['\r', '\n']).unwrap_or(rest.len());
                let raw = &rest[..end];
                let body = raw.trim_start_matches(' ');
                let suffix = body.trim_start_matches(marker);
                if raw.len() - body.len() <= 3
                    && body.len() - suffix.len() >= n
                    && suffix.trim().is_empty()
                {
                    break;
                }
                cursor += end;
                if text.as_bytes().get(cursor) == Some(&b'\r') {
                    cursor += 1;
                }
                if text.as_bytes().get(cursor) == Some(&b'\n') {
                    cursor += 1;
                }
            }
            if at > cursor {
                continue;
            }
            let body = &text[lead.end..cursor];
            if indent == 0 {
                return Some(Cow::Borrowed(body));
            }
            let mut unindented = String::with_capacity(body.len());
            for row in body.split_inclusive(['\r', '\n']) {
                let spaces = row.bytes().take(indent).take_while(|&b| b == b' ').count();
                unindented.push_str(&row[spaces..]);
            }
            return Some(Cow::Owned(unindented));
        }
        None
    }
}

#[test]
fn copying_a_continued_fence_includes_both_ends_and_preserves_crlf() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("航行.md");
    let body = "第一行\r\n".to_owned() + &"println!(\"潮汐\");\r\n".repeat(36000) + "末行\r\n";
    let source = format!("# 起点\r\n\r\n```rust\r\n{body}```\r\n\r\n```\r\n另一段\r\n```");
    std::fs::write(&path, &source).unwrap();
    let doc = ReadingDocument::open_windowed(&path, false, |_| {}).unwrap();
    for at in [0, body.len() / 2, source.len()] {
        let part = doc.page().unwrap().project(at, false).unwrap();
        let block = &part.elements.code_blocks[0];
        let copied = part.code_contents(block.range.start).unwrap();
        assert_eq!(copied.len(), body.len(), "near {at}");
        assert!(copied == body);
    }
    let tail = doc.page().unwrap().project(source.len(), false).unwrap();
    assert_eq!(
        tail.code_contents(tail.elements.code_blocks[1].range.start)
            .unwrap(),
        "另一段\r\n"
    );
}
