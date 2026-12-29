//! A bounded, presentation-only lexer. All positions refer to the original
//! UTF-16 text: colour never substitutes text, marks a link or touches undo.
use super::*;
use justmd_native::commands::Edit;
use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag};

pub const LANGUAGES: &[&str] = &[
    "text",
    "javascript",
    "typescript",
    "python",
    "rust",
    "json",
    "diff",
    "bash",
    "powershell",
    "c",
    "cpp",
    "csharp",
    "java",
    "go",
    "swift",
    "kotlin",
    "sql",
    "html",
    "css",
    "yaml",
    "mermaid",
];

struct Fence {
    block: Range<usize>,
    language: Range<usize>,
    body: Range<usize>,
    name: String,
}

fn fences(source: &str, region: &Range<usize>) -> Vec<Fence> {
    if !source.contains("~~~") && !source.contains("\x60\x60\x60") {
        return Vec::new();
    }
    let normalized = source.replace('\r', "\n");
    let mut last = 0;
    let mut offset = 0;
    let mut result = Vec::new();
    let len = |s: &str| s.encode_utf16().count();
    for (event, range) in
        Parser::new_ext(&normalized, Options::ENABLE_YAML_STYLE_METADATA_BLOCKS).into_offset_iter()
    {
        let Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(_))) = event else {
            continue;
        };
        let start = offset + len(&normalized[last..range.start]);
        if start > region.end {
            break;
        }
        let raw = &normalized[range.clone()];
        offset = start + len(raw);
        last = range.end;
        if offset < region.start {
            continue;
        }
        let opening = raw.lines().next().unwrap_or_default();
        let marker = opening.chars().next().unwrap_or(' ');
        let info = opening.trim_start_matches(marker).trim_start();
        let name = info.split_whitespace().next().unwrap_or_default();
        let language = start + len(&opening[..opening.len() - info.len()]);
        let body = (start + len(opening) + 1).min(offset);
        let trimmed = raw.trim_end_matches('\n');
        let closing = trimmed.rsplit('\n').next().unwrap_or_default().trim();
        let end = if closing.len() >= 3 && closing.chars().all(|ch| ch == marker) {
            start + len(trimmed.rsplit_once('\n').map_or("", |(head, _)| head))
        } else {
            offset
        };
        result.push(Fence {
            block: start..offset,
            language: language..language + len(name),
            body: body..end.max(body),
            name: name.to_owned(),
        });
    }
    result
}

pub fn language(source: &str, selection: Range<usize>, name: &str) -> Option<Edit> {
    let block = fences(source, &selection)
        .into_iter()
        .find(|f| f.block.start <= selection.start && selection.end <= f.block.end)?;
    let range = block.language;
    let shift = |p: usize| {
        if p < range.start {
            p
        } else if p <= range.end {
            range.start + name.len()
        } else {
            p - range.len() + name.len()
        }
    };
    let selection = shift(selection.start)..shift(selection.end);
    if name == block.name {
        Some(Edit {
            range: 0..0,
            text: String::new(),
            selection,
        })
    } else {
        Some(Edit {
            range,
            text: name.to_owned(),
            selection,
        })
    }
}

fn keywords(lang: &str) -> Option<&'static str> {
    let list = match lang {
        "js" | "javascript" | "jsx" | "ts" | "typescript" | "tsx" => {
            "abstract as async await break case catch class const continue debugger declare default delete do else enum export extends finally for from function if implements import in instanceof interface keyof let new of private protected public readonly return static super switch this throw try type typeof var void while with yield"
        }
        "rs" | "rust" => {
            "as async await break const continue crate dyn else enum extern fn for if impl in let loop match mod move mut pub ref return self Self static struct super trait type unsafe use where while"
        }
        "py" | "python" => {
            "and as assert async await break class continue def del elif else except finally for from global if import in is lambda nonlocal not or pass raise return try while with yield"
        }
        "sh" | "bash" | "zsh" | "ps1" | "powershell" => {
            "alias begin break case catch continue default do done echo elif else end esac exit export fi for foreach function if in local param process read return set then throw trap try until while"
        }
        "c" | "c++" | "cpp" | "cs" | "csharp" | "java" | "go" | "swift" | "kotlin" | "kt" => {
            "abstract as async auto await bool boolean break byte case catch char class const constexpr continue default defer do double else enum export extends extern final finally float for func fun goto if implements import in inline int interface internal is let long namespace new override package private protected public range ref return self short signed sizeof static string struct super switch template this throw throws trait try type typedef typename union unsigned use using val var virtual void volatile where while yield"
        }
        "sql" => {
            "all alter and as asc begin between by case create delete desc distinct drop else end except exists from full group having if in inner insert into is join left like limit not on or order outer primary right select set table then union unique update values when where with"
        }
        "json" | "jsonc" | "yaml" | "yml" | "html" | "xml" | "css" | "diff" | "patch" => "",
        _ => return None,
    };
    Some(list)
}

const LIMIT: usize = 65536;
const MAX_RUNS: usize = 4096;
pub(super) fn tokens(units: &[u16], language: &str, p: Palette) -> Vec<(Range<usize>, u32)> {
    if units.len() > LIMIT || language.len() > 256 {
        return Vec::new();
    }
    let lang = language.to_ascii_lowercase();
    let lang = lang.as_str();
    let Some(keys) = keywords(lang) else {
        return Vec::new();
    };
    let dark = p.background < p.foreground;
    let keyword = if dark { 0xcba8f5 } else { 0x804599 };
    let literal = if dark { 0xf2b77b } else { 0x984a19 };
    let string = if dark { 0x92d2aa } else { 0x246644 };
    let removed = if dark { 0xf99b99 } else { 0xaa3535 };
    let hash = matches!(
        lang,
        "py" | "python" | "bash" | "sh" | "zsh" | "ps1" | "powershell" | "yaml" | "yml"
    );
    let rust = matches!(lang, "rs" | "rust");
    let markup = matches!(lang, "html" | "xml");
    let bytes: Vec<u8> = units
        .iter()
        .map(|&n| u8::try_from(n).unwrap_or(255))
        .collect();
    let at = |i: usize| bytes.get(i).copied().unwrap_or(0);
    let word = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'$') || b >= 128;
    let eol = |b: u8| matches!(b, 0 | b'\n' | b'\r');
    let mut spans = Vec::new();
    let mut i = 0;
    while i < bytes.len() && spans.len() < MAX_RUNS {
        let start = i;
        let ch = at(i);
        i += 1;
        let next = at(i);
        let color = if matches!(lang, "diff" | "patch") {
            while !eol(at(i)) {
                i += 1;
            }
            while matches!(at(i), b'\n' | b'\r') {
                i += 1;
            }
            match ch {
                b'@' => p.accent,
                b'+' | b'-' if ch == next && next == at(start + 2) => p.accent,
                b'+' => string,
                b'-' => removed,
                _ => continue,
            }
        } else if hash && ch == b'#'
            || !hash && ch == b'/' && next == b'/'
            || lang == "sql" && ch == b'-' && next == b'-'
        {
            while !eol(at(i)) {
                i += 1;
            }
            p.secondary
        } else if !hash && ch == b'/' && next == b'*'
            || markup && bytes[start..].starts_with(b"<!--")
        {
            let end = if markup { b"-->" as &[u8] } else { b"*/" };
            i = (i + 1).min(bytes.len());
            while i < bytes.len() && !bytes[i..].starts_with(end) {
                i += 1;
            }
            i = (i + end.len()).min(bytes.len());
            p.secondary
        } else if rust
            && ch == b'\''
            && word(next)
            && at(i + 1) != b'\''
            && !(next >= 128 && at(i + 2) == b'\'')
        {
            while word(at(i)) {
                i += 1;
            }
            keyword
        } else if matches!(ch, b'"' | b'\'' | b'\x60') {
            let triple = matches!(lang, "python" | "py") && next == ch && at(i + 1) == ch;
            if triple {
                i += 2;
            }
            while i < bytes.len() {
                let c = at(i);
                i += 1;
                if c == b'\\' {
                    i = (i + 1).min(bytes.len());
                } else if c == ch {
                    if !triple {
                        break;
                    }
                    if at(i) == ch && at(i + 1) == ch {
                        i += 2;
                        break;
                    }
                } else if eol(c) && !triple && ch != b'\x60' && !rust {
                    break;
                }
            }
            let mut j = i;
            while matches!(at(j), b' ' | b'\t') {
                j += 1;
            }
            if matches!(lang, "json" | "jsonc" | "yaml" | "yml") && at(j) == b':' {
                p.accent
            } else {
                string
            }
        } else if ch.is_ascii_digit() {
            while word(at(i))
                || at(i) == b'.' && at(i + 1).is_ascii_digit()
                || matches!(at(i), b'+' | b'-')
                    && matches!(at(i - 1), b'e' | b'E')
                    && at(i + 1).is_ascii_digit()
            {
                i += 1;
            }
            literal
        } else if word(ch) {
            while word(at(i)) {
                i += 1;
            }
            let Ok(s) = std::str::from_utf8(&bytes[start..i]) else {
                continue;
            };
            let mut j = i;
            while matches!(at(j), b' ' | b'\t') {
                j += 1;
            }
            if keys
                .split_ascii_whitespace()
                .any(|key| key == s || lang == "sql" && key.eq_ignore_ascii_case(s))
                || markup && start > 0 && matches!(at(start - 1), b'<' | b'/')
            {
                keyword
            } else if matches!(
                s,
                "true"
                    | "false"
                    | "null"
                    | "undefined"
                    | "NaN"
                    | "Infinity"
                    | "True"
                    | "False"
                    | "None"
                    | "Some"
                    | "Ok"
                    | "Err"
                    | "NULL"
            ) {
                literal
            } else if at(j) == b'('
                || rust && at(j) == b'!'
                || matches!(lang, "yaml" | "yml" | "css") && at(j) == b':'
                || markup && at(j) == b'='
            {
                p.accent
            } else {
                continue;
            }
        } else {
            continue;
        };
        spans.push((start..i, color));
    }
    spans
}

pub(super) fn instant(
    model: &crate::instant::Overlay,
    region: &mut Range<usize>,
    palette: Palette,
) -> Vec<(Range<usize>, u32)> {
    if !model
        .spans(region.clone())
        .iter()
        .any(|s| s.flags & BLOCK_CODE != 0)
    {
        return Vec::new();
    }
    let mut runs = Vec::new();
    let source = model.raw();
    let blocks = fences(source, region);
    if blocks.is_empty() {
        return runs;
    }
    let mut units = source.encode_utf16();
    let mut at = 0;
    for block in blocks {
        region.start = region.start.min(block.block.start);
        region.end = region.end.max(block.block.end);
        if block.body.len() > LIMIT || runs.len() >= MAX_RUNS {
            continue;
        }
        let body = units
            .by_ref()
            .skip(block.body.start - at)
            .take(block.body.len())
            .collect::<Vec<_>>();
        at = block.body.end;
        let start = block.body.start;
        let tokens = tokens(&body, &block.name, palette);
        runs.extend(
            tokens
                .into_iter()
                .take(MAX_RUNS - runs.len())
                .map(|(r, c)| (r.start + start..r.end + start, c)),
        );
    }
    runs
}

#[test]
fn utf16_offsets_survive_language_changes_and_coloring() {
    let code = "🦊\r~~~ts title\rconst x = \"🧭\"; // note\r~~~\r";
    let at = code[..code.find("const").unwrap()].encode_utf16().count();
    let edit = language(code, at..at + 5, "rust").unwrap();
    assert_eq!(edit.range, 6..8);
    assert_eq!(edit.selection, at + 2..at + 7);
    let p = justmd_native::appearance::Theme::Light.palette(false);
    let overlay = crate::instant::Overlay::parse(code.to_owned(), at..at);
    let mut region = at..at + 5;
    let colored = instant(&overlay, &mut region, p);
    assert_eq!(colored[0].0, at..at + 5);
    assert!(colored.iter().any(|(r, _)| *r == (at + 10..at + 14)));
    assert_eq!(colored.last().unwrap().1, p.secondary);
    assert!(tokens(&[1, 2, 3], "unknown", p).is_empty());
    assert!(language("plain text", 1..2, "ts").is_none());
}

pub(super) fn source_blocks(model: &crate::instant::Overlay) -> Vec<Range<usize>> {
    fences(model.raw(), &(0..model.len))
        .into_iter()
        .filter(|f| {
            !model.figures.iter().any(|fig| {
                fig.range.start == f.block.start
                    && (fig.range.end <= model.active.start || fig.range.start >= model.active.end)
            })
        })
        .map(|f| f.block)
        .collect()
}
impl super::View {
    pub(crate) fn block_content(
        &self,
        doc: &justmd_native::ReadingDocument,
        at: usize,
    ) -> Option<String> {
        if !self.source() {
            return crate::markdown::code_at(&doc.elements, at).map(str::to_owned);
        }
        let model = self.overlay.as_ref()?;
        if self.overlay_stale || self.composing() || !model.matches(&self.content().ok()?) {
            return None;
        }
        let block = fences(model.raw(), &(at..at))
            .into_iter()
            .find(|f| f.block.contains(&at))?;
        let mut range = block.body;
        // Keep a source line break before the closing fence, when present.
        let units: Vec<_> = model.raw().encode_utf16().collect();
        if units.get(range.end) == Some(&13) {
            range.end += 1;
        }
        String::from_utf16(units.get(range)?)
            .ok()
            .map(|s| s.replace('\r', "\n"))
    }
}
