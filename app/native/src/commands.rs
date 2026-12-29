//! Commands produce one replacement on the live native buffer. Offsets are
//! UTF-16 code units (including the control's own line delimiters). Neither
//! formatting nor moving the selection creates a secondary history stack.
use crate::{
    instant::parser_input,
    projection::{frontmatter_end, markdown_options},
};
use pulldown_cmark::{Event, Parser, Tag};
use std::{ops::Range, path::Path};

mod inline;
mod insert;
mod property;
pub use property::property;
mod paragraphs;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Bold,
    Italic,
    Strike,
    Highlight,
    Code,
    Heading(u8),
    Quote,
    Bullet,
    Ordered,
    Task,
    Rule,
    Fence,
    Mermaid,
    Table,
    Link,
    Enter,
    Indent,
    Outdent,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edit {
    /// Absolute UTF-16 range to replace in the original source.
    pub range: Range<usize>,
    pub text: String,
    /// Absolute UTF-16 range to select after replacing. An empty replacement
    /// at an empty range is a selection change only, never an undo step.
    pub selection: Range<usize>,
}

fn units(s: &str) -> usize {
    s.encode_utf16().count()
}

fn byte(s: &str, mut n: usize) -> Option<usize> {
    for (i, c) in s.char_indices() {
        if n == 0 {
            return Some(i);
        }
        n = n.checked_sub(c.len_utf16())?;
    }
    (n == 0).then_some(s.len())
}

fn bytes(s: &str, sel: Range<usize>) -> Option<Range<usize>> {
    let a = byte(s, sel.start)?;
    let b = a + byte(&s[a..], sel.end.checked_sub(sel.start)?)?;
    // Reject a position inside a CRLF rather than splitting the delimiter.
    for i in [a, b] {
        if s[..i].ends_with('\r') && s[i..].starts_with('\n') {
            return None;
        }
    }
    Some(a..b)
}

/// Internal ranges are bytes. Convert only at the boundary.
fn change(source: &str, range: Range<usize>, text: String, selected: Range<usize>) -> Edit {
    let at = units(&source[..range.start]);
    let start = at + units(&text[..selected.start]);
    let end = start + units(&text[selected]);
    let old = &source[range];
    if old == text {
        Edit {
            range: 0..0,
            text: String::new(),
            selection: start..end,
        }
    } else {
        Edit {
            range: at..at + units(old),
            text,
            selection: start..end,
        }
    }
}

fn line_start(s: &str, pos: usize) -> usize {
    s[..pos].rfind(['\n', '\r']).map_or(0, |i| i + 1)
}

fn line_end(s: &str, pos: usize) -> usize {
    s[pos..].find(['\n', '\r']).map_or(s.len(), |i| pos + i)
}

fn eol(s: &str, pos: usize) -> &str {
    let i = s[pos..]
        .find(['\r', '\n'])
        .map(|i| pos + i)
        .or_else(|| s.find(['\r', '\n']))
        .unwrap_or(s.len());
    if s[i..].starts_with("\r\n") {
        "\r\n"
    } else if s[i..].starts_with('\r') {
        "\r"
    } else {
        "\n"
    }
}

fn lines(s: &str, sel: &Range<usize>) -> Range<usize> {
    let mut end = line_end(s, sel.end);
    if !sel.is_empty() && s[..sel.end].ends_with(['\r', '\n']) {
        end = s[..sel.end]
            .strip_suffix("\r\n")
            .map_or(sel.end - 1, str::len);
    }
    line_start(s, sel.start)..end
}

pub fn edit(source: &str, selection: Range<usize>, command: Command) -> Option<Edit> {
    use Command::*;
    let sel = bytes(source, selection)?;
    match command {
        Bold | Italic | Strike | Highlight | Code => inline::format(source, sel, command),
        Heading(1..=6) | Quote | Bullet | Ordered | Task | Indent | Outdent => {
            paragraphs::apply(source, sel, command)
        }
        Heading(_) => None,
        Enter => paragraphs::enter(source, sel),
        Rule | Fence | Mermaid => insert::block(source, sel, command),
        Table => crate::table_edit::insert(source, insert::block(source, sel, command)?),
        Link => insert::link(source, sel),
    }
}

pub fn active(source: &str, selection: Range<usize>, command: Command) -> bool {
    let Some(sel) = bytes(source, selection) else {
        return false;
    };
    match command {
        Command::Bold | Command::Italic | Command::Strike | Command::Highlight | Command::Code => {
            inline::active(source, sel, command)
        }
        _ => paragraphs::active(
            &source[line_start(source, sel.start)..line_end(source, sel.start)],
            command,
        ),
    }
}

/// Never introduce absolute file URLs, parent traversals or implicit writes
/// to a user's document folder. An unsaved file needs a base path first.
pub fn image(
    source: &str,
    selection: Range<usize>,
    doc: Option<&Path>,
    path: &Path,
) -> Option<Edit> {
    insert::image(source, bytes(source, selection)?, doc?, path)
}

#[cfg(test)]
mod tests;
