use super::*;

fn marker(cmd: Command) -> &'static str {
    match cmd {
        Command::Bold => "**",
        Command::Italic => "*",
        Command::Strike => "~~",
        Command::Highlight => "==",
        Command::Code => "`",
        _ => unreachable!(),
    }
}

// The parser distinguishes nested "***", intraword underscores and escapes.
// A marker must enclose the selection or itself be selected in full.
fn marked(line: &str, sel: &Range<usize>, cmd: Command) -> Option<(Range<usize>, Range<usize>)> {
    let delim = marker(cmd);
    if sel.is_empty() && line[..sel.start].ends_with(delim) && line[sel.end..].starts_with(delim) {
        let outer = sel.start - delim.len()..sel.end + delim.len();
        if !line[..outer.start].ends_with(['\\', delim.chars().next()?])
            && !line[outer.end..].starts_with(delim.chars().next()?)
        {
            return Some((outer, sel.clone()));
        }
    }
    if !line.contains(delim) && !matches!(cmd, Command::Bold | Command::Italic) {
        return None;
    }
    let mut best = None;
    for (event, r) in Parser::new_ext(line, markdown_options()).into_offset_iter() {
        if r.start > sel.start {
            break;
        }
        if r.end < sel.end {
            continue;
        }
        let raw = &line[r.clone()];
        let n = match (cmd, event) {
            (Command::Bold, Event::Start(Tag::Strong)) => 2,
            (Command::Italic, Event::Start(Tag::Emphasis)) => 1,
            (Command::Strike, Event::Start(Tag::Strikethrough)) => {
                if raw.starts_with("~~") {
                    2
                } else {
                    1
                }
            }
            (Command::Code, Event::Code(_)) => raw.len() - raw.trim_start_matches('`').len(),
            (Command::Highlight, Event::Text(_)) => {
                let mut markers = raw
                    .match_indices("==")
                    .map(|(i, _)| i + r.start)
                    .filter(|&i| !line[..i].ends_with('\\'));
                while let (Some(a), Some(b)) = (markers.next(), markers.next()) {
                    if (a + 2 <= sel.start && sel.end <= b) || (a..b + 2) == *sel {
                        return Some((a..b + 2, a + 2..b));
                    }
                }
                continue;
            }
            _ => continue,
        };
        if 2 * n > raw.len() {
            continue;
        }
        let mut inner = r.start + n..r.end - n;
        if cmd == Command::Code
            && line[inner.clone()].starts_with(' ')
            && line[inner.clone()].ends_with(' ')
            && !line[inner.clone()].trim().is_empty()
        {
            inner.start += 1;
            inner.end -= 1;
        }
        if (inner.start <= sel.start && sel.end <= inner.end) || r == *sel {
            best = Some((r, inner));
        }
    }
    best
}

pub(super) fn active(s: &str, sel: Range<usize>, cmd: Command) -> bool {
    let r = line_start(s, sel.start)..line_end(s, sel.start);
    if sel.end > r.end {
        return false;
    }
    marked(
        &s[r.clone()],
        &(sel.start - r.start..sel.end - r.start),
        cmd,
    )
    .is_some()
}

pub(super) fn ticks(body: &str, minimum: usize) -> String {
    let n = body.split(|c| c != '`').map(str::len).max().unwrap_or(0);
    "`".repeat(minimum.max(n + 1))
}

fn single(line: &str, mut sel: Range<usize>, cmd: Command) -> (Range<usize>, String, Range<usize>) {
    if !sel.is_empty() && !line[sel.clone()].trim().is_empty() {
        let body = &line[sel.clone()];
        sel.start += body.len() - body.trim_start().len();
        sel.end -= body.len() - body.trim_end().len();
    }
    if let Some((outer, inner)) = marked(line, &sel, cmd) {
        if sel == outer || sel.is_empty() || sel == inner {
            let next = if sel.is_empty() {
                let p = sel.start - inner.start;
                p..p
            } else {
                0..inner.len()
            };
            return (outer, line[inner].to_owned(), next);
        }
        // Unformat a fragment without affecting the styled text either side.
        let left = &line[inner.start..sel.start];
        let right = &line[sel.end..inner.end];
        if left == right && matches!(left, "*" | "**" | "_" | "__" | "~~" | "==" | "`") {
            let from = sel.start - inner.start;
            return (outer, line[inner].to_owned(), from..from + sel.len());
        }
        let wrap = |part: &str| {
            if part.trim().is_empty() {
                return part.to_owned();
            }
            let leading = part.len() - part.trim_start().len();
            let trailing = part.trim_end().len();
            format!(
                "{}{}{}{}{}",
                &part[..leading],
                &line[outer.start..inner.start],
                part.trim(),
                &line[inner.end..outer.end],
                &part[trailing..]
            )
        };
        let before = wrap(left);
        let selected = before.len()..before.len() + sel.len();
        let text = format!("{before}{}{}", &line[sel], wrap(right));
        return (outer, text, selected);
    }
    let body = &line[sel.clone()];
    let (left, right) = if cmd == Command::Code {
        let fence = ticks(body, 1);
        let pad = if body.starts_with('`') || body.ends_with('`') {
            " "
        } else {
            ""
        };
        (format!("{fence}{pad}"), format!("{pad}{fence}"))
    } else {
        let d = marker(cmd).to_owned();
        (d.clone(), d)
    };
    let selected = left.len()..left.len() + body.len();
    (sel, format!("{left}{body}{right}"), selected)
}

pub(super) fn format(s: &str, sel: Range<usize>, cmd: Command) -> Option<Edit> {
    let r = lines(s, &sel);
    if !s[r.clone()].contains(['\n', '\r']) && sel.end <= r.end {
        let (old, new, selected) =
            single(&s[r.clone()], sel.start - r.start..sel.end - r.start, cmd);
        return Some(change(
            s,
            r.start + old.start..r.start + old.end,
            new,
            selected,
        ));
    }
    // Never put a delimiter on a blank line or wrap a paragraph separator.
    let mut pos = r.start;
    let mut text = String::new();
    while pos < r.end {
        let end = line_end(s, pos);
        let line = &s[pos..end];
        let from = (sel.start.max(pos) - pos).max(paragraphs::body_start(line));
        let to = sel.end.min(end) - pos;
        if from < to && !line[from..to].trim().is_empty() {
            let (old, new, _) = single(line, from..to, cmd);
            text.push_str(&line[..old.start]);
            text.push_str(&new);
            text.push_str(&line[old.end..]);
        } else {
            text.push_str(line);
        }
        pos = if end < r.end {
            end + eol(s, end).len()
        } else {
            end
        };
        text.push_str(&s[end..pos]);
    }
    if text == s[r.clone()] {
        return None;
    }
    let first = sel.start - r.start;
    let last = text.len().saturating_sub(r.end.saturating_sub(sel.end));
    // Removing an enclosing pair can move the selection outside the new text.
    let selected = if first <= last && text.is_char_boundary(first) && text.is_char_boundary(last) {
        first..last
    } else {
        0..text.len()
    };
    Some(change(s, r, text, selected))
}
