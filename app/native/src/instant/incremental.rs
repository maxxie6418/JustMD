//! Isolated prose paragraphs have no cross-block consumers. Reparse them
//! locally, and keep full Markdown parsing as the authority for structural edits.
use super::{InstantSpan, instant_spans};
use std::ops::Range;

pub fn update_instant_spans(before: &str, runs: &[InstantSpan], after: &str) -> Vec<InstantSpan> {
    if before == after {
        return runs.to_vec();
    }
    patch(before, runs, after).unwrap_or_else(|| instant_spans(after))
}

fn block(source: &str, at: usize) -> Range<usize> {
    let start = source[..at].rfind(['\r', '\n']).map_or(0, |i| i + 1);
    let end = source[at..]
        .find(['\r', '\n'])
        .map_or(source.len(), |i| at + i);
    start..end
}

fn paragraph(line: &str) -> bool {
    // Single-line prose only. No indentation, heading, thematic break, HTML,
    // reference definition, table, link, math or list-container ambiguity.
    line.starts_with(char::is_alphabetic)
        && !line.contains(['[', ']', '<', '>', '|', '`', '$', '\0'])
        && !line.ends_with([' ', '\\'])
}

fn patch(before: &str, runs: &[InstantSpan], after: &str) -> Option<Vec<InstantSpan>> {
    let mut at = before
        .bytes()
        .zip(after.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    while !before.is_char_boundary(at) || !after.is_char_boundary(at) {
        at -= 1;
    }
    let old = block(before, at);
    let new = block(after, at);
    let prefix = &before[..old.start];
    let suffix = &before[old.end..];
    if old.start != new.start
        || suffix != &after[new.end..]
        || !paragraph(&before[old.clone()])
        || !paragraph(&after[new.clone()])
    {
        return None;
    }
    // Verify the neighbouring lines are empty. CRLF counts as one break.
    let left = prefix
        .strip_suffix("\r\n")
        .or_else(|| prefix.strip_suffix(['\n', '\r']));
    let right = suffix
        .strip_prefix("\r\n")
        .or_else(|| suffix.strip_prefix(['\n', '\r']));
    if left.is_some_and(|s| !s.is_empty() && !s.ends_with(['\r', '\n']))
        || right.is_some_and(|s| !s.is_empty() && !s.starts_with(['\r', '\n']))
    {
        return None;
    }
    // Opaque blocks can span blank lines without producing any style runs.
    // At present fall back conservatively even for already closed blocks.
    if prefix.contains('<')
        || prefix.contains("```")
        || prefix.contains("~~~")
        || prefix.contains("$$")
        || prefix.contains("]:")
        || old.start < crate::projection::frontmatter_end(before)
    {
        return None;
    }
    let from = prefix.encode_utf16().count();
    let to = from + before[old].encode_utf16().count();
    let next = from + after[new.clone()].encode_utf16().count();
    let first = runs.partition_point(|s| s.start + s.length <= from);
    let last = runs.partition_point(|s| s.start < to);
    if runs[first..last]
        .iter()
        .any(|s| s.start < from || s.start + s.length > to)
    {
        return None;
    }
    let here = instant_spans(&after[new]);
    let mut out = Vec::with_capacity(first + here.len() + runs.len() - last);
    out.extend_from_slice(&runs[..first]);
    out.extend(here.into_iter().map(|mut run| {
        run.start += from;
        run
    }));
    out.extend(runs[last..].iter().map(|run| InstantSpan {
        start: run.start - to + next,
        ..*run
    }));
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_edits_match_the_full_parser_at_every_step() {
        for sep in ["\n", "\r", "\r\n"] {
            let mut old = "# 标题🛶\n\n起点 **岸边**\n\n## 小节\n\n- [ ] 后文".replace('\n', sep);
            let mut runs = instant_spans(&old);
            let mut local = 0;
            for sentence in [
                "起点 **岸边**",
                "海边 *日出*",
                "海岸 🧑‍💻",
                "海岸 🧑‍🚀",
                "新**段落**内 ~~标记~~",
                "终点",
            ] {
                let pieces: Vec<_> = old.split(&sep.repeat(2)).collect();
                let new = old.replacen(pieces[1], sentence, 1);
                if old != new && patch(&old, &runs, &new).is_some() {
                    local += 1;
                }
                runs = update_instant_spans(&old, &runs, &new);
                assert_eq!(runs, instant_spans(&new));
                old = new;
            }
            assert_eq!(local, 5);
        }
    }

    #[test]
    fn structural_edits_take_the_full_path() {
        for (old, new) in [
            ("甲\n\n乙", "甲\n乙"),
            ("甲", "- 甲"),
            ("甲", "## 甲"),
            ("甲", "| 甲 | 乙 |"),
            ("甲", "[甲]: foo"),
            ("```\n\n甲\n\n```", "```\n\n乙\n\n```"),
            ("<pre>\n\n甲\n\n</pre>", "<pre>\n\n乙\n\n</pre>"),
            ("---\n\nk: a\n\n---", "---\n\nk: b\n\n---"),
        ] {
            let runs = instant_spans(old);
            assert!(patch(old, &runs, new).is_none());
            assert_eq!(update_instant_spans(old, &runs, new), instant_spans(new));
        }
    }
}
