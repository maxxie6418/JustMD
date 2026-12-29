//! Edit individual YAML tokens. The rest of the frontmatter is opaque.
//! Never reserialize a user's document from the (partial) column schema.
use super::{Action, ColumnKind, eol, normalized};
use saphyr_parser::{Event, Parser, ScalarStyle};
use std::{collections::HashSet, ops::Range};

#[derive(Default)]
struct Node {
    span: Range<usize>,
    value: Option<String>,
    fields: Option<Vec<Field>>,
    items: Option<Vec<Node>>,
}
struct Field {
    name: String,
    key: Range<usize>,
    node: Node,
}

impl Node {
    fn get(&self, name: &str) -> Option<&Field> {
        self.fields.as_ref()?.iter().find(|p| p.name == name)
    }

    fn path(&self, keys: &[&str]) -> Option<&Node> {
        keys.iter()
            .try_fold(self, |map, key| Some(&map.get(key)?.node))
    }
}

fn parse(text: &str) -> Option<Node> {
    if text.len() > 256 * 1024 {
        return None;
    }
    let source = normalized(text);
    let offsets: Vec<_> = source
        .char_indices()
        .map(|p| p.0)
        .chain([text.len()])
        .collect();
    let mut events = Vec::new();
    for (i, item) in Parser::new_from_str(&source).enumerate() {
        if i >= 16384 {
            return None;
        }
        let (event, span) = item.ok()?;
        if matches!(event, Event::DocumentEnd) {
            break;
        }
        if matches!(event, Event::StreamStart | Event::DocumentStart(_)) {
            continue;
        }
        let start = *offsets.get(span.start.index())?;
        let mut end = *offsets.get(span.end.index())?;
        // A scanner span can extend through the comment following a quoted
        // scalar. Edit the token only. Embedded doubled or escaped quotes
        // must not terminate the token.
        if let Event::Scalar(value, style, ..) = &event {
            let raw = text.get(start..end)?;
            match style {
                ScalarStyle::SingleQuoted | ScalarStyle::DoubleQuoted => {
                    let quote = raw.chars().next()?;
                    let mut iter = raw.char_indices().skip(1).peekable();
                    loop {
                        let (i, c) = iter.next()?;
                        if quote == '"' && c == '\\'
                            || quote == '\''
                                && c == '\''
                                && iter.peek().is_some_and(|p| p.1 == '\'')
                        {
                            iter.next()?;
                        } else if c == quote {
                            end = start + i + 1;
                            break;
                        }
                    }
                }
                ScalarStyle::Plain if raw.starts_with(value.as_ref()) && !value.is_empty() => {
                    end = start + value.len()
                }
                _ => {}
            }
        } else if matches!(event, Event::MappingEnd | Event::SequenceEnd) && end > start {
            // A flow collection includes a single closing brace/bracket.
            if text.get(start..end)?.starts_with(['}', ']']) {
                end = start + 1;
            }
        }
        events.push((event, start..end));
    }
    fn node<'a>(
        events: &mut std::iter::Peekable<impl Iterator<Item = (Event<'a>, Range<usize>)>>,
        depth: usize,
    ) -> Option<Node> {
        if depth > 32 {
            return None;
        }
        let (event, span) = events.next()?;
        let mut out = Node {
            span,
            ..Default::default()
        };
        match event {
            Event::Scalar(text, _, 0, None) => out.value = Some(text.into_owned()),
            Event::MappingStart(0, None) => {
                let mut fields = vec![];
                let mut names = HashSet::new();
                loop {
                    let (key, at) = events.next()?;
                    if matches!(key, Event::MappingEnd) {
                        out.span.end = if at.is_empty() {
                            fields.last().map_or(at.start, |p: &Field| p.node.span.end)
                        } else {
                            at.end
                        };
                        break;
                    }
                    let Event::Scalar(name, _, 0, None) = key else {
                        return None;
                    };
                    if !names.insert(name.clone()) {
                        return None;
                    }
                    fields.push(Field {
                        name: name.into_owned(),
                        key: at,
                        node: node(events, depth + 1)?,
                    });
                }
                out.fields = Some(fields);
            }
            Event::SequenceStart(0, None) => {
                let mut items = vec![];
                loop {
                    if matches!(events.peek()?.0, Event::SequenceEnd) {
                        let (_, at) = events.next()?;
                        out.span.end = if at.is_empty() {
                            items.last().map_or(at.start, |p: &Node| p.span.end)
                        } else {
                            at.end
                        };
                        break;
                    }
                    items.push(node(events, depth + 1)?);
                }
                out.items = Some(items);
            }
            _ => return None,
        }
        Some(out)
    }
    let mut events = events.into_iter().peekable();
    let out = node(&mut events, 0)?;
    (events.next().is_none() && out.fields.is_some()).then_some(out)
}

fn quoted(s: &str) -> Option<String> {
    if s.is_empty() || s.chars().any(char::is_control) || s.len() > 512 {
        return None;
    }
    Some(format!("'{}'", s.replace('\'', "''")))
}

fn one(text: &str, span: Range<usize>, value: &str) -> Option<String> {
    text.get(span.clone())?;
    let mut out = text.to_owned();
    out.replace_range(span, value);
    parse(&out)?;
    Some(out)
}

fn set(text: &str, map: &Node, keys: &[&str], value: Option<&str>) -> Option<String> {
    let (&name, rest) = keys.split_first()?;
    let fields = map.fields.as_ref()?;
    let flow = text[map.span.clone()].starts_with('{');
    if let Some(field) = map.get(name) {
        if !rest.is_empty() {
            return set(text, &field.node, rest, value);
        }
        if let Some(new) = value {
            let raw = text.get(field.node.span.clone())?;
            // Replacing a nested structure or an annotated multi-line value
            // would lose unknown keys or comments. Leave it to source mode.
            if raw.contains(['\r', '\n'])
                || field.node.fields.is_some()
                || field
                    .node
                    .items
                    .as_ref()
                    .is_some_and(|v| v.iter().any(|n| n.value.is_none()))
            {
                return None;
            }
            return one(text, field.node.span.clone(), new);
        }
        let mut span = field.key.start..field.node.span.end;
        if flow {
            let i = fields.iter().position(|entry| entry.name == name)?;
            if let Some(next) = fields.get(i + 1) {
                if text[span.end..next.key.start].contains('#') {
                    return None;
                }
                span.end = next.key.start;
            } else if i > 0 {
                let prev = fields[i - 1].node.span.end;
                if text[prev..span.start].contains('#') {
                    return None;
                }
                span.start = prev;
            } else {
                let tail = &text[span.end..map.span.end];
                if let Some(comma) = tail.find(',') {
                    span.end += comma + 1;
                }
            }
        } else if fields.len() == 1 {
            return one(text, span, "{}");
        } else {
            let line = text[..span.start].rfind(['\r', '\n']).map_or(0, |p| p + 1);
            let tail = &text[span.end..];
            let n = tail.find(['\r', '\n']).unwrap_or(tail.len());
            if tail[..n].trim().is_empty() {
                span.start = line;
                span.end += n + if n < tail.len() {
                    eol(&tail[n..]).len()
                } else {
                    0
                };
            }
        }
        return one(text, span, "");
    }
    let Some(mut val) = value.map(str::to_owned) else {
        return Some(text.to_owned());
    };
    for key in rest.iter().rev() {
        val = format!("{{{}: {val}}}", quoted(key)?);
    }
    let pair = format!("{}: {val}", quoted(name)?);
    if flow {
        let at = map.span.start + 1;
        let separator = if fields.is_empty() { "" } else { ", " };
        one(text, at..at, &format!("{pair}{separator}"))
    } else {
        let at = fields.first()?.key.start;
        let line = text[..at].rfind(['\r', '\n']).map_or(0, |p| p + 1);
        let indent = &text[line..at];
        if !indent.trim().is_empty() {
            return None;
        }
        one(text, at..at, &format!("{pair}{}{indent}", eol(text)))
    }
}

const ROOT: &str = "litemark_tables";

pub(super) fn options(front: &str, table: usize, name: &str) -> Option<Vec<String>> {
    let map = parse(front)?;
    let seq = map.path(&[ROOT, &table.to_string(), "columns", name, "options"])?;
    seq.items
        .as_ref()?
        .iter()
        .map(|n| n.value.clone())
        .collect()
}

pub(super) fn config(
    front: &str,
    newline: &str,
    table: usize,
    name: &str,
    action: Action<'_>,
) -> Option<String> {
    let (key, value) = match action {
        Action::Width(size) => ("width", size.map(|n| n.clamp(72, 560).to_string())),
        Action::Kind(kind) => (
            "type",
            Some(
                match kind {
                    ColumnKind::Text => "text",
                    ColumnKind::Single => "single_select",
                    ColumnKind::Multi => "multi_select",
                    ColumnKind::Date => "date",
                    ColumnKind::Url => "url",
                }
                .to_owned(),
            ),
        ),
        Action::Options(items) => {
            let mut seen = HashSet::new();
            let mut values = Vec::new();
            for s in items.iter().map(|s| s.trim()) {
                if s.contains(',') {
                    return None;
                }
                if !s.is_empty() && seen.insert(s) {
                    values.push(quoted(s)?);
                }
            }
            ("options", Some(format!("[{}]", values.join(", "))))
        }
        _ => return None,
    };
    if front.is_empty() {
        let Some(value) = value else {
            return Some(String::new());
        };
        let name = quoted(name)?;
        return Some(format!(
            "---{newline}{ROOT}:{newline}  {table}:{newline}    columns:{newline}      {name}: {{{key}: {value}}}{newline}---{newline}{newline}"
        ));
    }
    let map = parse(front)?;
    let table = table.to_string();
    let path = [ROOT, table.as_str(), "columns", name, key];
    let out = set(front, &map, &path, value.as_deref())?;
    let check = parse(&out)?;
    if check.path(&path).is_some() != value.is_some() {
        return None;
    }
    Some(out)
}

pub(super) fn update(
    front: &str,
    table: usize,
    old: &str,
    headers: &[String],
    action: Action<'_>,
) -> Option<String> {
    if !front.contains(ROOT) {
        return Some(front.to_owned());
    }
    let root = parse(front)?;
    let table = table.to_string();
    let Some(map) = root.path(&[ROOT, &table, "columns"]) else {
        return Some(front.to_owned());
    };
    let fields = map.fields.as_ref()?;
    match action {
        Action::DeleteColumn => set(front, map, &[old], None),
        Action::Set(new) => {
            let new = new.trim();
            if new == old {
                return Some(front.to_owned());
            }
            if map.get(new).is_some() {
                return None;
            }
            let Some(field) = map.get(old) else {
                return Some(front.to_owned());
            };
            one(front, field.key.clone(), &quoted(new)?)
        }
        Action::MoveColumn(_) => {
            let mut known: Vec<_> = fields
                .iter()
                .filter(|p| headers.contains(&p.name))
                .collect();
            // Keep an end-of-line comment attached to the field it describes.
            let field_range = |p: &Field| {
                let mut end = p.node.span.end;
                let tail = front[end..].split(['\r', '\n']).next().unwrap_or("");
                if tail.trim_start().starts_with('#') {
                    end += tail.len();
                }
                p.key.start..end
            };
            let spans: Vec<_> = known.iter().map(|p| field_range(p)).collect();
            known.sort_by_key(|p| headers.iter().position(|name| name == &p.name));
            let mut out = front.to_owned();
            for (span, pair) in spans.into_iter().zip(known).rev() {
                out.replace_range(span, &front[field_range(pair)]);
            }
            parse(&out)?;
            Some(out)
        }
        _ => Some(front.to_owned()),
    }
}

pub(super) fn shift(front: &str, index: usize) -> Option<String> {
    let root = parse(front)?;
    let Some(tables) = root.get(ROOT) else {
        return Some(front.to_owned());
    };
    let mut out = front.to_owned();
    for pair in tables.node.fields.as_ref()?.iter().rev() {
        if let Ok(id) = pair.name.parse::<usize>()
            && id >= index
        {
            let number = id.checked_add(1)?.to_string();
            let key = &front[pair.key.clone()];
            let rendered = if key.starts_with(['\'', '"']) {
                format!("{}{number}{}", &key[..1], &key[..1])
            } else {
                number
            };
            out.replace_range(pair.key.clone(), &rendered);
        }
    }
    parse(&out)?;
    Some(out)
}
