use super::*;

#[derive(Clone, Copy)]
struct Prefix {
    indent: usize, // previous quote prefix, if any
    start: usize,  // first nonblank character
    body: usize,   // after heading, list and optional checkbox
    kind: Option<Command>,
    number: Option<(u32, char)>,
}

fn whitespace(s: &str) -> usize {
    s.len() - s.trim_start_matches([' ', '\t']).len()
}

fn prefix(line: &str) -> Prefix {
    let mut indent = 0;
    let mut start = whitespace(line);
    while line[start..].starts_with('>') {
        indent = start + 1 + usize::from(line[start + 1..].starts_with(' '));
        start = indent + whitespace(&line[indent..]);
    }
    let raw = &line[start..];
    let mut p = Prefix {
        indent,
        start,
        body: start,
        kind: None,
        number: None,
    };
    let n = raw.bytes().take_while(u8::is_ascii_digit).count();
    let (len, kind) = if raw.starts_with(['-', '*', '+']) {
        (1, Command::Bullet)
    } else if (1..=9).contains(&n) && raw[n..].starts_with(['.', ')']) {
        p.number = Some((raw[..n].parse().unwrap(), raw.as_bytes()[n] as char));
        (n + 1, Command::Ordered)
    } else if raw.starts_with('#') {
        let level = raw.len() - raw.trim_start_matches('#').len();
        if level > 6 {
            return p;
        }
        (level, Command::Heading(level as u8))
    } else {
        return p;
    };
    let spaces = whitespace(&raw[len..]);
    if spaces == 0 && len != raw.len() {
        return p;
    }
    p.kind = Some(kind);
    p.body = start + len + spaces;
    let content = &line[p.body..];
    if !matches!(kind, Command::Heading(_))
        && matches!(content.get(..3), Some("[x]" | "[X]" | "[ ]"))
        && (content.len() == 3 || whitespace(&content[3..]) > 0)
    {
        p.kind = Some(Command::Task);
        p.body += 3 + whitespace(&content[3..]);
    }
    p
}

pub(super) fn body_start(line: &str) -> usize {
    prefix(line).body
}

pub(super) fn active(line: &str, cmd: Command) -> bool {
    let p = prefix(line);
    if cmd == Command::Quote {
        p.indent > 0
    } else {
        p.kind == Some(cmd)
    }
}

fn is_list(p: Prefix) -> bool {
    matches!(
        p.kind,
        Some(Command::Bullet | Command::Ordered | Command::Task)
    )
}

// Intercept a native key only on an actual list line. Source-like snippets
// in front matter and fenced blocks must remain ordinary typing.
fn protected(s: &str, at: usize) -> bool {
    if at < frontmatter_end(s) {
        return true;
    }
    if !s[..at].contains("```") && !s[..at].contains("~~~") {
        return false;
    }
    let input = parser_input(s);
    Parser::new_ext(&input, markdown_options())
        .into_offset_iter()
        .take_while(|(_, r)| r.start <= at)
        .any(|(ev, r)| matches!(ev, Event::Start(Tag::CodeBlock(_))) && r.contains(&at))
}

pub(super) fn enter(s: &str, sel: Range<usize>) -> Option<Edit> {
    if !sel.is_empty() {
        return None;
    }
    let r = lines(s, &sel);
    let line = &s[r.clone()];
    let p = prefix(line);
    if !is_list(p) || sel.start < r.start + p.body || protected(s, r.start) {
        return None;
    }
    if line[p.body..].trim().is_empty() {
        return Some(change(s, r.start + p.indent..r.end, String::new(), 0..0));
    }
    let mut text = format!("{}{}", eol(s, sel.start), &line[..p.start]);
    if let Some((n, suffix)) = p.number {
        if n == 999_999_999 {
            return None;
        }
        text.push_str(&format!("{}{suffix} ", n + 1));
    } else {
        text.push(line.as_bytes()[p.start] as char);
        text.push(' ');
    }
    if p.kind == Some(Command::Task) {
        text.push_str("[ ] ");
    }
    let caret = text.len();
    Some(change(s, sel, text, caret..caret))
}

fn replacement(
    line: &str,
    cmd: Command,
    remove: bool,
    number: usize,
) -> Option<(Range<usize>, String)> {
    use Command::*;
    let p = prefix(line);
    match cmd {
        Indent | Outdent if !is_list(p) => None,
        Indent => Some((p.indent..p.indent, "  ".into())),
        Outdent => {
            let n = if line[p.indent..].starts_with("  ") {
                2
            } else {
                usize::from(p.start > p.indent)
            };
            Some((p.indent..p.indent + n, String::new()))
        }
        Quote => {
            let at = whitespace(line);
            if remove {
                let end = at + 1 + usize::from(line[at + 1..].starts_with(' '));
                Some((at..end, String::new()))
            } else if p.indent > 0 {
                None
            } else {
                Some((at..at, "> ".into()))
            }
        }
        Heading(level) => {
            let end = if matches!(p.kind, Some(Heading(_))) {
                p.body
            } else {
                p.start
            };
            Some((
                p.start..end,
                if remove {
                    String::new()
                } else {
                    format!("{} ", "#".repeat(level as usize))
                },
            ))
        }
        Bullet | Ordered | Task => {
            let token = match cmd {
                _ if remove => String::new(),
                Task if p.kind == Some(Task) => return None,
                Task => "- [ ] ".into(),
                Ordered => format!("{number}. "),
                _ => "- ".into(),
            };
            Some((p.start..if is_list(p) { p.body } else { p.start }, token))
        }
        _ => None,
    }
}

pub(super) fn apply(s: &str, sel: Range<usize>, cmd: Command) -> Option<Edit> {
    let r = lines(s, &sel);
    let mut pos = r.start;
    let mut rows = Vec::new();
    loop {
        let end = line_end(s, pos);
        let line = &s[pos..end];
        if !line.trim().is_empty() || r.start == pos && end == r.end {
            rows.push((pos, line));
        }
        if end >= r.end {
            break;
        }
        pos = end + eol(s, end).len();
    }
    if matches!(cmd, Command::Indent | Command::Outdent)
        && (rows.iter().any(|(_, l)| !is_list(prefix(l))) || protected(s, r.start))
    {
        return None;
    }
    let remove = rows.iter().all(|(_, l)| active(l, cmd));
    let mut text = String::new();
    let mut cursor = r.start;
    let mut start = None;
    let mut end = None;
    for (index, (at, line)) in rows.into_iter().enumerate() {
        let Some((old, token)) = replacement(line, cmd, remove, index + 1) else {
            continue;
        };
        let a = at + old.start;
        let b = at + old.end;
        let translate = |i: usize| {
            if i < a {
                Some(text.len() + i - cursor)
            } else if i <= b {
                Some(text.len() + a - cursor + token.len())
            } else {
                None
            }
        };
        start = start.or_else(|| translate(sel.start));
        end = end.or_else(|| translate(sel.end));
        text.push_str(&s[cursor..a]);
        text.push_str(&token);
        cursor = b;
    }
    let start = start.unwrap_or_else(|| text.len() + sel.start - cursor);
    let end = end.unwrap_or_else(|| text.len() + sel.end.min(r.end) - cursor);
    text.push_str(&s[cursor..r.end]);
    if text == s[r.clone()] {
        return None;
    }
    Some(change(s, r, text, start..end))
}
