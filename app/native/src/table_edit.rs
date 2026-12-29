//! Table commands work on the editable Markdown, not the rendered text.
//! All public positions use UTF-16. One returned replacement (including any
//! schema changes) is a single native undo step. A navigation-only command
//! has empty text and an empty range and must only update the selection.
mod schema;
#[cfg(test)]
mod tests;

use crate::{
    ColumnKind,
    commands::Edit,
    projection::{frontmatter_end, markdown_options},
};
pub use pulldown_cmark::Alignment;
use pulldown_cmark::{Event, Parser, Tag};
use std::{borrow::Cow, ops::Range};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cell {
    pub table: usize,
    /// Header is row zero. The delimiter line is never a cell.
    pub row: usize,
    pub column: usize,
    pub rows: usize,
    pub columns: usize,
    /// Includes padding, unlike range. Excludes the surrounding pipes.
    pub field_range: Range<usize>,
    /// Entire Markdown row, including any leading/trailing pipe.
    pub row_range: Range<usize>,
    pub range: Range<usize>,
    pub text: String,
}

#[derive(Clone, Copy, Debug)]
pub enum Action<'a> {
    Set(&'a str),
    /// Commit a typed selector result and extend its options in one edit.
    Choose(&'a str),
    Paste(&'a str),
    Next,
    Previous,
    InsertRow,
    DeleteRow,
    MoveRow(usize),
    InsertColumn,
    DeleteColumn,
    MoveColumn(usize),
    Align(Alignment),
    Width(Option<u16>),
    Kind(ColumnKind),
    Options(&'a [String]),
    /// Commit a persistent sort. For transient sort/filter, use view().
    Sort {
        descending: bool,
    },
}

fn units(text: &str) -> usize {
    text.encode_utf16().count()
}

fn byte(text: &str, mut pos: usize) -> Option<usize> {
    for (i, ch) in text.char_indices() {
        if pos == 0 {
            return Some(i);
        }
        pos = pos.checked_sub(ch.len_utf16())?;
    }
    (pos == 0).then_some(text.len())
}

use crate::instant::parser_input as normalized;

fn eol(text: &str) -> &'static str {
    match text.find(['\r', '\n']).map(|at| &text[at..]) {
        Some(s) if s.starts_with("\r\n") => "\r\n",
        Some(s) if s.starts_with('\r') => "\r",
        _ => "\n",
    }
}

fn bounds(raw: &str) -> Range<usize> {
    let content = raw.trim_matches([' ', '\t']);
    let start = if content.is_empty() {
        raw.len() / 2
    } else {
        raw.len() - raw.trim_start_matches([' ', '\t']).len()
    };
    start..start + content.len()
}

fn escaped(value: &str) -> String {
    let mut result = String::new();
    let mut escape = false;
    for c in value.trim().replace("\r\n", " ").chars() {
        if c == '|' && !escape {
            result.push('\\');
        }
        result.push(if matches!(c, '\n' | '\r' | '\t') {
            ' '
        } else {
            c
        });
        escape = c == '\\' && !escape;
    }
    result
}

struct Row<'a> {
    start: usize,
    original: &'a str,
    changed: bool,
    prefix: &'a str,
    cells: Vec<Cow<'a, str>>,
    suffix: &'a str,
    newline: &'a str,
}

impl<'a> Row<'a> {
    fn parse(line: &'a str, start: usize, content: usize) -> Option<Self> {
        let body = line.trim_end_matches(['\r', '\n']);
        let mut begin = content;
        let mut escape = false;
        let mut cells = Vec::new();
        let mut prefix = &body[..content];
        for (offset, c) in body.get(content..)?.char_indices() {
            if c == '|' && !escape {
                let i = content + offset;
                if i == content {
                    prefix = &body[..i + 1];
                } else {
                    cells.push(Cow::Borrowed(&body[begin..i]));
                }
                begin = i + 1;
            }
            escape = c == '\\' && !escape;
        }
        let suffix = if begin > content && body[begin..].trim().is_empty() && !cells.is_empty() {
            &body[begin - 1..]
        } else {
            cells.push(Cow::Borrowed(&body[begin..]));
            ""
        };
        Some(Self {
            start,
            original: body,
            changed: false,
            prefix,
            cells,
            suffix,
            newline: &line[body.len()..],
        })
    }

    fn text(&self, column: usize) -> String {
        self.cells
            .get(column)
            .map_or(String::new(), |raw| raw[bounds(raw)].replace("\\|", "|"))
    }

    fn range(&self, column: usize) -> Range<usize> {
        let offset = self.start
            + self.prefix.len()
            + self
                .cells
                .iter()
                .take(column)
                .map(|s| s.len() + 1)
                .sum::<usize>();
        let b = bounds(&self.cells[column]);
        offset + b.start..offset + b.end
    }

    fn column_at(&self, at: usize) -> Option<usize> {
        let mut pos = self.start + self.prefix.len();
        if at < pos.saturating_sub(usize::from(self.prefix.ends_with('|'))) {
            return None;
        }
        for (column, raw) in self.cells.iter().enumerate() {
            pos += raw.len();
            if at <= pos {
                return Some(column);
            }
            pos += 1;
        }
        None
    }

    fn pad(&mut self, columns: usize) {
        if self.cells.len() < columns {
            if self.suffix.is_empty() {
                self.suffix = "|";
            }
            self.cells.resize(columns, Cow::Borrowed("  "));
        }
    }

    fn set(&mut self, column: usize, value: &str) -> Option<()> {
        if value.contains('\0') {
            return None;
        }
        let text = escaped(value);
        if column >= self.cells.len() && text.is_empty() {
            return Some(());
        }
        self.pad(column + 1);
        let raw = &mut self.cells[column];
        let b = bounds(raw);
        if raw[b.clone()] != text {
            raw.to_mut().replace_range(b, &text);
            self.changed = true;
        }
        Some(())
    }

    fn write(&self, out: &mut String) {
        if !self.changed {
            out.push_str(self.original);
            out.push_str(self.newline);
            return;
        }
        out.push_str(self.prefix);
        // A missing edge pipe can turn an empty cell into indentation or a
        // trailing delimiter. Materialize only the edges that need a pipe.
        if !self.prefix.ends_with('|')
            && (self.cells.len() == 1 && self.suffix.is_empty() || self.cells[0].trim().is_empty())
        {
            out.push('|');
        }
        for (i, raw) in self.cells.iter().enumerate() {
            if i != 0 {
                out.push('|');
            }
            out.push_str(raw);
            if (i + 1 < self.cells.len() || !self.suffix.is_empty() || self.cells.len() == 1)
                && raw.len().saturating_sub(raw.trim_end_matches('\\').len()) % 2 == 1
            {
                out.push(' ');
            }
        }
        if self.suffix.is_empty()
            && (self.cells.len() == 1 && !self.prefix.ends_with('|')
                || self.cells.last().unwrap().trim().is_empty())
        {
            out.push('|');
        }
        out.push_str(self.suffix);
        out.push_str(self.newline);
    }
}

struct Grid<'a> {
    id: usize,
    range: Range<usize>,
    columns: usize,
    lines: Vec<Row<'a>>,
}

fn physical(row: usize) -> usize {
    row + usize::from(row > 0)
}

impl<'a> Grid<'a> {
    fn find(source: &'a str, index: Option<usize>, caret: Option<usize>) -> Option<Self> {
        let base = frontmatter_end(source);
        let input = normalized(&source[base..]);
        let mut id = 0;
        for (event, range) in Parser::new_ext(&input, markdown_options()).into_offset_iter() {
            let Event::Start(Tag::Table(align)) = event else {
                continue;
            };
            let start = base + range.start;
            let end = base + range.end;
            if index.is_some_and(|num| num != id) || caret.is_some_and(|at| at < start || at > end)
            {
                id += 1;
                continue;
            }
            return Self::parse(source, &input[range], start, id, align.len());
        }
        None
    }

    fn parse(
        source: &'a str,
        input: &str,
        start: usize,
        id: usize,
        columns: usize,
    ) -> Option<Self> {
        if columns == 0 || columns > 128 {
            return None;
        }
        // Keep list/quote indentation in place. The parser supplies a
        // range that starts after the container marker on the first row.
        let mut lines = Vec::new();
        let mut offset = start;
        for line in input.split_inclusive('\n') {
            let raw = &source[offset..offset + line.len()];
            let body = raw.trim_end_matches(['\r', '\n']);
            let content = body.trim_start_matches([' ', '\t', '>']);
            let pos = body.len() - content.len();
            if content.is_empty() {
                break;
            }
            let row = Row::parse(raw, offset, pos)?;
            if row.cells.len() > columns || lines.len() < 2 && row.cells.len() != columns {
                return None;
            }
            lines.push(row);
            if (lines.len() - 1) * columns > 65536 {
                return None;
            }
            offset += line.len();
        }
        if lines.len() < 2 {
            return None;
        }
        Some(Self {
            id,
            range: start..offset,
            columns,
            lines,
        })
    }

    fn position(&self, at: usize) -> Option<(usize, usize)> {
        let line = self
            .lines
            .partition_point(|row| row.start <= at)
            .checked_sub(1)?;
        if line == 1 {
            return None;
        }
        let col = self.lines[line].column_at(at)?;
        Some((line.saturating_sub(1), col))
    }

    fn get(&self, source: &str, row: usize, column: usize) -> Option<Cell> {
        if row >= self.lines.len() - 1 || column >= self.columns {
            return None;
        }
        let line = &self.lines[physical(row)];
        let raw = line.cells.get(column)?;
        let r = line.range(column);
        let start = units(&source[..r.start]);
        let field_start = start - bounds(raw).start;
        let row_start = start - units(&source[line.start..r.start]);
        Some(Cell {
            table: self.id,
            row,
            column,
            rows: self.lines.len() - 1,
            columns: self.columns,
            field_range: field_start..field_start + units(raw),
            row_range: row_start..row_start + units(line.original),
            range: start..start + units(&raw[bounds(raw)]),
            text: line.text(column),
        })
    }
}

pub fn locate(source: &str, at: usize) -> Option<Cell> {
    let pos = byte(source, at)?;
    let grid = Grid::find(source, None, Some(pos))?;
    let (row, col) = grid.position(pos)?;
    grid.get(source, row, col)
}

/// Native editor layout in UTF-16. Each row covers a complete paragraph and
/// the header includes the GFM delimiter. Cell ranges exclude padding.
pub struct Region {
    pub rows: Vec<Range<usize>>,
    pub cells: Vec<Range<usize>>,
    pub columns: Vec<(Alignment, ColumnKind, u16)>,
}

/// Parse once per text revision. Walk forward through the file, never
/// re-count the entire prefix for each cell. Irregular tables remain source.
pub fn regions(source: &str) -> Vec<Region> {
    if !source.contains('|') {
        return Vec::new();
    }
    let base = frontmatter_end(source);
    let schema = crate::table_schema::read(&normalized(&source[..base]));
    let input = normalized(&source[base..]);
    let mut cursor = 0;
    let mut utf16 = 0;
    let mut position = |at: usize| {
        utf16 += units(&source[cursor..at]);
        cursor = at;
        utf16
    };
    let mut out = Vec::new();
    let mut index = 0;
    for (event, range) in Parser::new_ext(&input, markdown_options()).into_offset_iter() {
        let Event::Start(Tag::Table(align)) = event else {
            continue;
        };
        let id = index;
        index += 1;
        let start = base + range.start;
        let Some(grid) = Grid::parse(source, &input[range], start, id, align.len()) else {
            continue;
        };
        if grid.lines.iter().any(|row| row.cells.len() != grid.columns) {
            continue;
        }
        let columns = align
            .into_iter()
            .enumerate()
            .map(|(col, alignment)| {
                let entry = schema
                    .get(&id)
                    .and_then(|s| s.get(&grid.lines[0].text(col)));
                let (kind, width) = entry.map_or((ColumnKind::Text, 0), |c| (c.kind, c.width));
                (alignment, kind, width)
            })
            .collect();
        let mut rows = Vec::new();
        let mut cells = Vec::new();
        for (n, line) in grid.lines.iter().enumerate() {
            if n == 1 {
                continue;
            }
            let row = position(line.start);
            let mut at = line.start + line.prefix.len();
            for raw in &line.cells {
                let span = bounds(raw);
                cells.push(position(at + span.start)..position(at + span.end));
                at += raw.len() + 1;
            }
            let end = grid
                .lines
                .get(if n == 0 { 2 } else { n + 1 })
                .map_or(grid.range.end, |line| line.start);
            rows.push(row..position(end));
        }
        out.push(Region {
            rows,
            cells,
            columns,
        });
    }
    out
}

pub fn cell(source: &str, table: usize, row: usize, column: usize) -> Option<Cell> {
    Grid::find(source, Some(table), None)?.get(source, row, column)
}

pub fn copy(source: &str, from: usize, to: usize) -> Option<String> {
    let a = byte(source, from)?;
    let grid = Grid::find(source, None, Some(a))?;
    let (r1, c1) = grid.position(a)?;
    let (r2, c2) = grid.position(byte(source, to)?)?;
    let mut out = String::new();
    for row in r1.min(r2)..=r1.max(r2) {
        if row != r1.min(r2) {
            out.push('\n');
        }
        for col in c1.min(c2)..=c1.max(c2) {
            if col != c1.min(c2) {
                out.push('\t');
            }
            out.push_str(&grid.lines[physical(row)].text(col).replace('\t', " "));
        }
    }
    Some(out)
}

/// Find the minimal shared change without splitting a scalar or CRLF.
fn transaction(old: &str, next: &str, selection: Range<usize>) -> Edit {
    if old == next {
        return Edit {
            range: 0..0,
            text: String::new(),
            selection,
        };
    }
    let mut start = old
        .bytes()
        .zip(next.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    while !old.is_char_boundary(start) || !next.is_char_boundary(start) {
        start -= 1;
    }
    if old[..start].ends_with('\r')
        && (old[start..].starts_with('\n') || next[start..].starts_with('\n'))
    {
        start -= 1;
    }
    let mut tail = old[start..]
        .bytes()
        .rev()
        .zip(next[start..].bytes().rev())
        .take_while(|(a, b)| a == b)
        .count();
    while !old.is_char_boundary(old.len() - tail) || !next.is_char_boundary(next.len() - tail) {
        tail -= 1;
    }
    if old[old.len() - tail..].starts_with('\n')
        && (old[..old.len() - tail].ends_with('\r') || next[..next.len() - tail].ends_with('\r'))
    {
        tail -= 1;
    }
    let a = units(&old[..start]);
    Edit {
        range: a..a + units(&old[start..old.len() - tail]),
        text: next[start..next.len() - tail].to_owned(),
        selection,
    }
}

/// Apply exactly one newly inserted GFM table. Numbered configuration for
/// every later table follows its original table in the same undo group.
pub fn insert(source: &str, insertion: Edit) -> Option<Edit> {
    let end = frontmatter_end(source);
    let front = &source[..end];
    if !front.contains("litemark_tables") {
        return Some(insertion);
    }
    if !insertion.range.is_empty() {
        return None;
    }
    let at = byte(source, insertion.range.start)?;
    let mut next = source.to_owned();
    next.insert_str(at, &insertion.text);
    let added = locate(&next, insertion.selection.start)?;
    let updated = schema::shift(front, added.table)?;
    if updated == front {
        return Some(insertion);
    }
    let before = units(front);
    let after = units(&updated);
    let start = insertion.selection.start.checked_sub(before)? + after;
    let stop = insertion.selection.end.checked_sub(before)? + after;
    next.replace_range(..end, &updated);
    Some(transaction(source, &next, start..stop))
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Column {
    pub kind: ColumnKind,
    pub width: Option<u16>,
    pub options: Vec<String>,
}

/// Inspect a column only when a caller opens its menu.
pub fn column(source: &str, at: usize) -> Option<Column> {
    let grid = Grid::find(source, None, Some(byte(source, at)?))?;
    let (_, c) = grid.position(byte(source, at)?)?;
    let front = &source[..frontmatter_end(source)];
    let name = grid.lines[0].text(c);
    let schema = crate::table_schema::read(&normalized(front));
    let desc = schema.get(&grid.id).and_then(|fields| fields.get(&name));
    Some(Column {
        kind: desc.map_or(ColumnKind::Text, |d| d.kind),
        width: desc.and_then(|d| (d.width != 0).then_some(d.width)),
        options: schema::options(front, grid.id, &name).unwrap_or_default(),
    })
}

/// Typed controls validate their own inputs; arbitrary Markdown remains
/// editable as text when extensions are disabled.
pub fn typed(kind: ColumnKind, input: &str) -> Option<String> {
    let s = input.trim();
    if s.is_empty() {
        return Some(String::new());
    }
    if s.chars().any(char::is_control) {
        return None;
    }
    match kind {
        ColumnKind::Text => Some(s.to_owned()),
        ColumnKind::Single | ColumnKind::Multi => {
            let mut selected = Vec::new();
            for item in s.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                if !selected.contains(&item) {
                    selected.push(item);
                }
            }
            if kind == ColumnKind::Single && selected.len() > 1 {
                return None;
            }
            Some(selected.join(", "))
        }
        ColumnKind::Url => {
            let url = url::Url::parse(s).ok()?;
            (matches!(url.scheme(), "http" | "https")
                && url.has_host()
                && !s.contains(char::is_whitespace)
                && (s.starts_with("http://") || s.starts_with("https://")))
            .then(|| s.to_owned())
        }
        ColumnKind::Date => {
            if s.len() != 10
                || s.as_bytes()[4] != b'-'
                || s.as_bytes()[7] != b'-'
                || !s
                    .bytes()
                    .enumerate()
                    .all(|(i, b)| i == 4 || i == 7 || b.is_ascii_digit())
            {
                return None;
            }
            let year = s[..4].parse::<usize>().ok()?;
            let month = s[5..7].parse::<usize>().ok()?;
            let day = s[8..].parse::<usize>().ok()?;
            let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
            let days = *[
                0,
                31,
                28 + usize::from(leap),
                31,
                30,
                31,
                30,
                31,
                31,
                30,
                31,
                30,
                31,
            ]
            .get(month)?;
            (year > 0 && day > 0 && day <= days).then(|| s.to_owned())
        }
    }
}

fn compare(a: &str, b: &str) -> std::cmp::Ordering {
    // Use a total order even for a column mixing numbers and labels.
    let number = |s: &str| s.parse::<f64>().ok().filter(|n| n.is_finite());
    match (number(a), number(b)) {
        (Some(x), Some(y)) => x.total_cmp(&y),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => a.cmp(b),
    }
}

/// Row IDs for a temporary filtered/sorted view. Row zero is always the
/// header and is omitted. Source order is stable for equal sort keys.
pub fn view(
    source: &str,
    table: usize,
    filter: &str,
    sort: Option<(usize, bool)>,
) -> Option<Vec<usize>> {
    let grid = Grid::find(source, Some(table), None)?;
    visible_rows(&grid, filter, sort)
}

/// A read-only table snapshot for a transient native viewer. IDs remain
/// source row numbers regardless of the filter and sort overlay.
pub fn snapshot(
    source: &str,
    table: usize,
    filter: &str,
    sort: Option<(usize, bool)>,
) -> Option<Vec<(usize, Vec<String>)>> {
    let grid = Grid::find(source, Some(table), None)?;
    let ids = visible_rows(&grid, filter, sort)?;
    Some(
        ids.into_iter()
            .map(|id| {
                (
                    id,
                    (0..grid.columns)
                        .map(|col| grid.lines[physical(id)].text(col))
                        .collect(),
                )
            })
            .collect(),
    )
}

fn visible_rows(grid: &Grid, filter: &str, sort: Option<(usize, bool)>) -> Option<Vec<usize>> {
    let needle = filter.trim().to_lowercase();
    if sort.is_some_and(|(c, _)| c >= grid.columns) {
        return None;
    }
    let mut ids: Vec<_> = (1..grid.lines.len() - 1)
        .filter(|r| {
            let line = &grid.lines[physical(*r)];
            needle.is_empty()
                || (0..line.cells.len()).any(|c| line.text(c).to_lowercase().contains(&needle))
        })
        .collect();
    if let Some((c, descending)) = sort {
        let keys: Vec<_> = grid
            .lines
            .iter()
            .map(|line| line.text(c).to_lowercase())
            .collect();
        ids.sort_by(|a, b| {
            let ord = compare(&keys[physical(*a)], &keys[physical(*b)]);
            if descending { ord.reverse() } else { ord }
        });
    }
    Some(ids)
}

fn check_name(headers: &[String], column: usize) -> Option<&str> {
    let name = &headers[column];
    if name.is_empty() || headers.iter().filter(|s| *s == name).count() != 1 {
        return None;
    }
    Some(name)
}

/// Applies one table operation at a source caret. Invalid coordinates,
/// malformed tables and ambiguous YAML edits are declined without writing.
pub fn edit(source: &str, at: usize, action: Action<'_>) -> Option<Edit> {
    let pos = byte(source, at)?;
    let mut grid = Grid::find(source, None, Some(pos))?;
    let (mut row, mut col) = grid.position(pos)?;
    let index = physical(row);
    let rows = grid.lines.len() - 1;
    let columns = grid.columns;
    let headers: Vec<_> = (0..columns).map(|c| grid.lines[0].text(c)).collect();
    let front = &source[..frontmatter_end(source)];
    let mut updated = Cow::Borrowed(front);
    let mut rewrite = true;
    let newline = eol(&source[grid.range.clone()]);
    match action {
        Action::Choose(s) => {
            if row == 0 {
                return None;
            }
            let name = check_name(&headers, col)?;
            let cfg = column(source, at)?;
            let validated = typed(cfg.kind, s)?;
            grid.lines[index].set(col, &validated)?;
            if matches!(cfg.kind, ColumnKind::Single | ColumnKind::Multi) {
                let mut options = cfg.options;
                let old = options.len();
                for value in validated
                    .split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    if !options.iter().any(|v| v == value) {
                        options.push(value.to_owned());
                    }
                }
                if options.len() != old {
                    updated = Cow::Owned(schema::config(
                        front,
                        newline,
                        grid.id,
                        name,
                        Action::Options(&options),
                    )?);
                }
            }
        }
        Action::Next | Action::Previous => {
            // Tab stays in the body (and header Tab stays in the header).
            let first = usize::from(row > 0) * columns;
            let last = if row == 0 {
                columns - 1
            } else {
                rows * columns - 1
            };
            let step = if matches!(action, Action::Next) {
                1
            } else {
                -1
            };
            let current = row * columns + col;
            let mut i = current;
            let mut target = grid.get(source, row, col)?;
            loop {
                let next = i.saturating_add_signed(step).clamp(first, last);
                if next == i {
                    break;
                }
                i = next;
                if let Some(cell) = grid.get(source, i / columns, i % columns) {
                    target = cell;
                    break;
                }
            }
            return Some(Edit {
                range: 0..0,
                text: String::new(),
                selection: target.range,
            });
        }
        Action::Set(s) => {
            grid.lines[index].set(col, s)?;
            if row == 0 && front.contains("litemark_tables") {
                let old = check_name(&headers, col)?;
                let name = grid.lines[0].text(col);
                if name.is_empty()
                    || headers
                        .iter()
                        .enumerate()
                        .any(|(i, v)| i != col && v == &name)
                {
                    return None;
                }
                updated = Cow::Owned(schema::update(
                    front,
                    grid.id,
                    old,
                    &headers,
                    Action::Set(&name),
                )?);
            }
        }
        Action::Paste(tsv) => {
            if row == 0 {
                return None;
            }
            let input = tsv.replace("\r\n", "\n").replace('\r', "\n");
            for (line, values) in grid.lines[index..]
                .iter_mut()
                .zip(input.strip_suffix('\n').unwrap_or(&input).split('\n'))
            {
                for (c, value) in (col..columns).zip(values.split('\t')) {
                    line.set(c, value)?;
                }
            }
        }
        Action::InsertRow => {
            let after = if row == 0 { 1 } else { index };
            let prev = &mut grid.lines[after];
            let ending = prev.newline;
            if ending.is_empty() {
                prev.newline = newline;
            }
            let indent = prev.prefix.strip_suffix('|').unwrap_or(prev.prefix);
            let inserted = Row {
                start: 0,
                original: "",
                changed: true,
                prefix: indent,
                cells: vec![Cow::Borrowed("  "); columns],
                suffix: "|",
                newline: ending,
            };
            grid.lines.insert(after + 1, inserted);
            row += 1;
        }
        Action::DeleteRow => {
            if row == 0 {
                return None;
            }
            let removed = grid.lines.remove(index);
            if index == grid.lines.len() {
                grid.lines[index - 1].newline = removed.newline;
            }
            row = row.min(rows - 2);
        }
        Action::MoveRow(target) => {
            if row == 0 || target == 0 || target >= rows {
                return None;
            }
            let ends: Vec<_> = grid.lines.iter().map(|line| line.newline).collect();
            let moved = grid.lines.remove(index);
            grid.lines.insert(physical(target), moved);
            for (line, end) in grid.lines.iter_mut().zip(ends) {
                line.newline = end;
            }
            row = target;
        }
        Action::Sort { descending } => {
            let ends: Vec<_> = grid.lines.iter().map(|line| line.newline).collect();
            let id = grid.lines[index].start;
            grid.lines[2..].sort_by(|a, b| {
                let cmp = compare(&a.text(col).to_lowercase(), &b.text(col).to_lowercase());
                if descending { cmp.reverse() } else { cmp }
            });
            for (line, end) in grid.lines.iter_mut().zip(ends) {
                line.newline = end;
            }
            row = grid
                .lines
                .iter()
                .position(|line| line.start == id)?
                .saturating_sub(1);
        }
        Action::InsertColumn => {
            if columns == 128 {
                return None;
            }
            let mut name = "新列".to_string();
            let mut number = 2;
            while headers.contains(&name) {
                name = format!("新列 {number}");
                number += 1;
            }
            col += 1;
            for (i, line) in grid.lines.iter_mut().enumerate() {
                line.pad(columns);
                line.changed = true;
                line.cells.insert(
                    col,
                    match i {
                        0 => Cow::Owned(format!(" {name} ")),
                        1 => Cow::Borrowed(" --- "),
                        _ => Cow::Borrowed("  "),
                    },
                );
            }
        }
        Action::DeleteColumn | Action::MoveColumn(_) => {
            let target = match action {
                Action::MoveColumn(c) if c < columns => Some(c),
                Action::DeleteColumn if columns > 1 => None,
                _ => return None,
            };
            for line in &mut grid.lines {
                line.pad(columns);
                line.changed = true;
                let field = line.cells.remove(col);
                if let Some(c) = target {
                    line.cells.insert(c, field);
                }
            }
            if front.contains("litemark_tables") {
                let old = check_name(&headers, col)?;
                let order: Vec<_> = (0..grid.lines[0].cells.len())
                    .map(|i| grid.lines[0].text(i))
                    .collect();
                updated = Cow::Owned(schema::update(front, grid.id, old, &order, action)?);
            }
            col = target.unwrap_or_else(|| col.min(columns - 2));
        }
        Action::Align(alignment) => {
            let marker = match alignment {
                Alignment::None => "---",
                Alignment::Left => ":---",
                Alignment::Center => ":---:",
                Alignment::Right => "---:",
            };
            grid.lines[1].set(col, marker)?;
        }
        Action::Width(_) | Action::Kind(_) | Action::Options(_) => {
            let name = check_name(&headers, col)?;
            let schema = schema::config(front, newline, grid.id, name, action)?;
            if front.is_empty() && source.starts_with("---") {
                return None;
            }
            updated = Cow::Owned(schema);
            rewrite = false;
        }
    }
    let mut next = String::new();
    next.push_str(&updated);
    next.push_str(&source[front.len()..grid.range.start]);
    if rewrite {
        for line in &grid.lines {
            line.write(&mut next);
        }
    } else {
        next.push_str(&source[grid.range.clone()]);
    }
    next.push_str(&source[grid.range.end..]);
    let result = Grid::find(&next, Some(grid.id), None)?;
    // Reject a replacement that would silently change Markdown structure.
    if result.lines.len() != grid.lines.len() || result.columns != grid.lines[0].cells.len() {
        return None;
    }
    col = col.min(result.lines[physical(row)].cells.len().checked_sub(1)?);
    let selection = result.get(&next, row, col)?.range;
    Some(transaction(source, &next, selection))
}
