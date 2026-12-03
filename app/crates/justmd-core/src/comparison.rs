use std::{ops::Range, time::Duration};

use ropey::Rope;
use similar::{Algorithm, TextDiff};

use crate::{disk::DiskSnapshot, document::DocumentSession, markdown::MarkdownIndex};

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Comparison {
    pub segments: Vec<Segment>,
    pub source_issue: Option<String>,
    pub format_changed: bool,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Segment {
    pub current: Side,
    pub disk: Side,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Side {
    pub first_line: usize,
    pub last_line: usize,
    pub content: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

pub fn compare(document: &DocumentSession, external: &DiskSnapshot, readable: bool) -> Comparison {
    let current_text = normalize(&document.text());
    let (disk_text, source_issue, format_changed) = match external.markdown() {
        Ok(file) => (normalize(&file.text), None, file.format != document.format),
        Err(error) => (String::new(), Some(error), false),
    };
    let diff = TextDiff::configure()
        .algorithm(Algorithm::Patience)
        .timeout(Duration::from_millis(160))
        .diff_lines(&current_text, &disk_text);
    let segments = diff
        .grouped_ops(3)
        .into_iter()
        .filter_map(|group| {
            let (first, last) = (group.first()?, group.last()?);
            let current = first.old_range().start..last.old_range().end;
            let disk = first.new_range().start..last.new_range().end;
            Some(Segment {
                current: side(diff.old_slices(), current, readable),
                disk: side(diff.new_slices(), disk, readable),
            })
        })
        .collect();
    Comparison {
        segments,
        source_issue,
        format_changed,
    }
}

fn side(lines: &[&str], range: Range<usize>, readable: bool) -> Side {
    let text = lines[range.clone()].concat();
    let (content, source) = if readable {
        let rope = Rope::from_str(&text);
        let index = MarkdownIndex::parse(&text);
        let html = (0..index.preview_chunks(&rope).len())
            .filter_map(|i| index.render(&rope, i))
            .collect();
        (html, Some(text))
    } else {
        (text, None)
    };
    Side {
        first_line: range.start + 1,
        last_line: range.end,
        content,
        source,
    }
}

fn normalize(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}
