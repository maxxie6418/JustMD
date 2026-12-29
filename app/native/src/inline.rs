//! Inline HTML supported by the native text projection. Only balanced,
//! attribute-free formatting tags participate. No HTML runtime or resources.
use crate::{CODE, EMPHASIS, HIGHLIGHT, STRIKE, STRONG, UNDERLINE};
use pulldown_cmark::{Event, Options, Parser};
use std::collections::BTreeMap;

/// Return paired boundaries keyed by original byte position. Require both
/// tokens to be inline HTML in the same Markdown container. In particular,
/// a close tag in a code span cannot hide the rest of a paragraph.
pub(crate) fn boundaries(
    source: &str,
    base: usize,
    options: Options,
) -> BTreeMap<usize, Option<u32>> {
    let mut out = BTreeMap::new();
    if !source[base..].contains("</") {
        return out;
    }
    let mut pending = Vec::new();
    let mut depth = 0usize;
    for (ev, range) in Parser::new_ext(&source[base..], options).into_offset_iter() {
        match ev {
            Event::Start(_) => depth += 1,
            Event::End(_) => {
                while pending.last().is_some_and(|&(_, d, _)| d >= depth) {
                    pending.pop();
                }
                depth = depth.saturating_sub(1);
            }
            Event::InlineHtml(tag) if tag.len() <= 9 => {
                let token = tag.trim_start_matches('<').trim_end_matches('>');
                let name = token.trim_start_matches('/').to_ascii_lowercase();
                let flag = match name.as_str() {
                    "u" => UNDERLINE,
                    "mark" => HIGHLIGHT,
                    "b" | "strong" => STRONG,
                    "i" | "em" => EMPHASIS,
                    "del" | "s" => STRIKE,
                    "code" | "kbd" => CODE,
                    _ => continue,
                };
                let at = range.start + base;
                if token.starts_with('/') {
                    if let Some((open, d, label)) = pending.pop()
                        && d == depth
                        && label == name
                    {
                        out.insert(open, Some(flag));
                        out.insert(at, None);
                    }
                } else if pending.len() < 128 {
                    pending.push((at, depth, name));
                }
            }
            _ => {}
        }
    }
    out
}

#[test]
fn only_paired_inline_formatting_is_folded() {
    let source = "🚀 <u>读 **正文**</u> <mark>批注</mark> <b>加粗</b> <s>过期</s> <i>斜体</i>\n\n代码 `<u>原文</u>` <u>未闭合\n\n<u title='x'>属性</u>";
    let (text, spans, _) = crate::projection::project(source, false, 0);
    assert!(text.starts_with("🚀 读 正文 批注 加粗 过期 斜体"));
    assert!(text.contains("<u>原文</u> <u>未闭合"));
    assert!(text.contains("<u title='x'>属性</u>"));
    let flags = |word: &str| {
        spans
            .iter()
            .find(|s| source[s.source.clone()] == *word)
            .unwrap()
            .flags
    };
    assert_eq!(flags("正文"), STRONG | UNDERLINE);
    assert_eq!(flags("批注"), HIGHLIGHT);
    let runs = crate::instant_spans(source);
    let at = source[..source.find("正文").unwrap()]
        .encode_utf16()
        .count();
    assert!(
        runs.iter()
            .any(|s| s.start == at && s.flags == STRONG | UNDERLINE)
    );
}
