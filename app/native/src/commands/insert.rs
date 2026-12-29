use super::*;
use percent_encoding::{AsciiSet, CONTROLS, utf8_percent_encode};
use std::path::Component;

/// An independent block goes after its containing top-level block, including
/// the last row of a table or the closing delimiter of a code block.
fn after_block(s: &str, at: usize) -> usize {
    let base = frontmatter_end(s);
    if at < base {
        return s[..base].trim_end_matches(['\n', '\r']).len();
    }
    let input = parser_input(s);
    let pos = at - base;
    let mut depth = 0;
    for (ev, r) in Parser::new_ext(&input[base..], markdown_options()).into_offset_iter() {
        if r.start > pos {
            break;
        }
        match ev {
            Event::Start(_) => {
                if depth == 0 && pos < r.end {
                    return base
                        + input[base..base + r.end]
                            .trim_end_matches(['\r', '\n'])
                            .len();
                }
                depth += 1;
            }
            Event::End(_) => depth -= 1,
            _ => {}
        }
    }
    line_end(s, at)
}

pub(super) fn block(s: &str, sel: Range<usize>, cmd: Command) -> Option<Edit> {
    let nl = eol(s, sel.start);
    let wrap = cmd == Command::Fence && !sel.is_empty();
    let selection = if wrap { &s[sel.clone()] } else { "" };
    let r = if wrap {
        sel
    } else {
        let pos = after_block(s, sel.end);
        pos..pos
    };
    let (body, focus) = match cmd {
        Command::Rule => ("---".to_owned(), 3..3),
        Command::Fence => {
            let fence = inline::ticks(selection, 3);
            let at = fence.len() + nl.len();
            let tail = if selection.ends_with(['\r', '\n']) {
                ""
            } else {
                nl
            };
            (
                format!("{fence}{nl}{selection}{tail}{fence}"),
                at..at + selection.len(),
            )
        }
        Command::Mermaid => {
            let code = "flowchart LR\n  A --> B".replace('\n', nl);
            let at = "```mermaid".len() + nl.len();
            (format!("```mermaid{nl}{code}{nl}```"), at..at + code.len())
        }
        Command::Table => (
            format!("| 列1 | 列2 |{nl}| --- | --- |{nl}| 内容 | 内容 |"),
            2..2 + "列1".len(),
        ),
        _ => return None,
    };
    let mut text = String::new();
    let before = &s[..r.start];
    if !before.is_empty() {
        if !before.ends_with(['\n', '\r']) {
            text.push_str(nl);
        }
        if !before.ends_with(&nl.repeat(2)) {
            text.push_str(nl);
        }
    }
    let next = text.len() + focus.start..text.len() + focus.end;
    text.push_str(&body);
    let after = &s[r.end..];
    if !after.is_empty() {
        if !after.starts_with(['\n', '\r']) {
            text.push_str(nl);
        }
        if !after.starts_with(&nl.repeat(2)) {
            text.push_str(nl);
        }
    }
    Some(change(s, r, text, next))
}

fn label(raw: &str) -> String {
    raw.replace('\\', "\\\\")
        .replace('[', "\\[")
        .replace(']', "\\]")
}

// Look at the parser's link node before deciding to insert a new link.
// Preserve reference definitions, titles and the original label verbatim.
pub(super) fn link(s: &str, sel: Range<usize>) -> Option<Edit> {
    if s[sel.clone()].contains(['\n', '\r']) {
        return None;
    }
    let input = parser_input(s);
    let a = frontmatter_end(&input);
    if sel.start < a {
        return None;
    }
    use pulldown_cmark::LinkType;
    let mut events = Parser::new_ext(&input[a..], markdown_options()).into_offset_iter();
    while let Some((ev, r)) = events.next() {
        if a + r.start > sel.end {
            break;
        }
        if let Event::Start(Tag::Link {
            dest_url,
            id,
            link_type,
            ..
        }) = ev
            && a + r.start <= sel.start
            // pulldown-cmark excludes the empty [] in a collapsed link.
            && (sel.end <= a + r.end || link_type == LinkType::Collapsed
                && input[a+r.end..].starts_with("[]") && sel.end <= a+r.end+2)
        {
            // A reference link's destination belongs to its definition, which
            // can appear many paragraphs before or after the visible label.
            let (span, marker) = match link_type {
                LinkType::Reference | LinkType::Collapsed | LinkType::Shortcut => {
                    (events.reference_definitions().get(&id)?.span.clone(), "]:")
                }
                LinkType::Inline => (r, "]("),
                LinkType::Autolink | LinkType::Email => (r, "<"),
                _ => return None,
            };
            let range = a + span.start..a + span.end;
            let raw = &s[range.clone()];
            let dest = raw.find(marker)? + marker.len();
            let value = raw[dest..].trim_start().trim_start_matches('<');
            // Avoid selecting an unrelated occurrence in a title when a
            // parser unescaped the URL. Leave those edits to source mode.
            if !value.starts_with(dest_url.as_ref()) {
                return None;
            }
            let start = raw.len() - value.len();
            return Some(change(
                s,
                range,
                raw.to_owned(),
                start..start + dest_url.len(),
            ));
        }
    }
    let name = if sel.is_empty() {
        "链接".into()
    } else {
        label(&s[sel.clone()])
    };
    let url = "https://";
    let at = name.len() + 3;
    Some(change(
        s,
        sel,
        format!("[{name}]({url})"),
        at..at + url.len(),
    ))
}

pub(super) fn image(s: &str, sel: Range<usize>, doc: &Path, path: &Path) -> Option<Edit> {
    if !crate::resources::image_type(path) || s[sel.clone()].contains(['\n', '\r']) {
        return None;
    }
    let root = doc.parent()?.canonicalize().ok()?;
    let target = path.canonicalize().ok()?;
    let meta = target.metadata().ok()?;
    if !crate::resources::image_type(&target) || !meta.is_file() || meta.len() > 20 * 1024 * 1024 {
        return None;
    }
    const SPECIAL: &AsciiSet = &CONTROLS
        .add(b' ')
        .add(b'(')
        .add(b')')
        .add(b'#')
        .add(b'%')
        .add(b'?')
        .add(b'<')
        .add(b'>')
        .add(b'\\')
        .add(b'"')
        .add(b'[')
        .add(b']');
    let mut parts = Vec::new();
    for part in target.strip_prefix(root).ok()?.components() {
        let Component::Normal(name) = part else {
            return None;
        };
        let name = name.to_str()?;
        if name.contains([':', '\\']) || name.chars().any(char::is_control) {
            return None;
        }
        parts.push(utf8_percent_encode(name, SPECIAL).to_string());
    }
    let href = parts.join("/");
    let alt = label(if sel.is_empty() {
        path.file_stem()?.to_str()?
    } else {
        &s[sel.clone()]
    });
    let text = format!("![{alt}]({href})");
    Some(change(s, sel, text, 2..2 + alt.len()))
}
