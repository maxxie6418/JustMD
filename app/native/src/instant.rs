//! Markdown styling on the editable source. Unlike the reading projection this
//! never decodes, substitutes or drops a character. AppKit and RichEdit can
//! therefore keep their own selections, undo stacks and IME composition.
use crate::{
    BLOCK_CODE, CODE, EMPHASIS, LINK, LIST_DEPTH_SHIFT, QUOTE, STRIKE, STRONG,
    projection::{frontmatter_end, markdown_options},
};
use pulldown_cmark::{CodeBlockKind, Event, Parser, Tag, TagEnd};
use std::borrow::Cow;

/// Syntax that can be folded outside the selection's paragraph. This flag
/// never includes a line break and can be combined with any reading style.
pub const MARKER: u32 = 1 << 10;
/// Visible, individually addressable checkbox and unordered list tokens.
pub const TASK_MARKER: u32 = 1 << 16;
pub const DIVIDER: u32 = 1 << 27;
pub const BULLET_MARKER: u32 = 1 << 17;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstantSpan {
    pub start: usize,
    pub length: usize,
    pub flags: u32,
}

mod incremental;
mod objects;
pub use incremental::update_instant_spans;
pub use objects::{InstantImage, instant_figures, instant_images};

// RichEdit uses bare CR. Some block scans in pulldown-cmark look for LF,
// notably the scan for a closing fence. Maintain byte and UTF-16 offsets.
pub(crate) fn parser_input(source: &str) -> Cow<'_, str> {
    let mut copy = None;
    for (i, _) in source.match_indices('\r') {
        if source.as_bytes().get(i + 1) != Some(&b'\n') {
            copy.get_or_insert_with(|| source.as_bytes().to_vec())[i] = b'\n';
        }
    }
    match copy {
        Some(raw) => Cow::Owned(String::from_utf8(raw).expect("CR to LF preserves UTF-8")),
        None => Cow::Borrowed(source),
    }
}

struct Runs<'a> {
    source: &'a str,
    byte: usize,
    utf16: usize,
    spans: Vec<InstantSpan>,
}

impl Runs<'_> {
    // Both start and end events span a whole node. Visit only the remaining
    // prefix before each child, then the suffix after its last child.
    fn through(&mut self, end: usize, flags: u32) {
        // Keep quote bars and list indentation off separator lines. Some
        // block ranges include additional blank lines after the last item.
        const BLOCK_STYLE: u32 = crate::projection::QUOTE_BITS | (15 << LIST_DEPTH_SHIFT);
        if self.byte < end && flags & BLOCK_STYLE != 0 {
            let start = self.byte;
            for (i, _) in self.source[start..end].match_indices(['\r', '\n']) {
                self.push(start + i, flags);
                self.push(start + i + 1, flags & !BLOCK_STYLE);
            }
        }
        self.push(end, flags);
    }

    fn push(&mut self, end: usize, flags: u32) {
        if self.byte >= end {
            return;
        }
        let raw = &self.source[self.byte..end];
        let length = raw.encode_utf16().count();
        if flags != 0 {
            if let Some(prev) = self.spans.last_mut()
                && prev.flags == flags
                && prev.start + prev.length == self.utf16
            {
                prev.length += length;
            } else {
                self.spans.push(InstantSpan {
                    start: self.utf16,
                    length,
                    flags,
                });
            }
        }
        self.byte = end;
        self.utf16 += length;
    }

    fn gap(&mut self, end: usize, flags: u32) {
        if self.byte >= end {
            return;
        }
        if flags & QUOTE != 0 {
            // Only the parser's skipped prefixes are eligible. Literal '>'
            // in the body (including code) belongs to a text event.
            let mut pos = self.byte;
            for line in self.source[self.byte..end].split_inclusive('\n') {
                let mut tail = line;
                while let Some(after) = tail.trim_start_matches([' ', '\t']).strip_prefix('>') {
                    let next = pos + line.len() - after.len();
                    self.through(next - 1, flags);
                    self.through(next + usize::from(after.starts_with(' ')), flags | MARKER);
                    tail = after;
                }
                pos += line.len();
            }
        }
        self.through(end, flags);
    }

    fn heading_end(&mut self, end: usize, flags: u32) {
        if self.byte >= end {
            return;
        }
        let tail = &self.source[self.byte..end];
        let token = tail.trim();
        if !token.is_empty()
            && ['#', '-', '=']
                .iter()
                .any(|&c| token.trim_matches(c).is_empty())
        {
            let start = end - tail.trim_start().len();
            self.through(start, flags);
            self.through(start + token.len(), flags | MARKER);
        }
        self.through(end, 0);
    }

    fn fence_end(&mut self, end: usize, flags: u32) {
        if self.byte >= end {
            return;
        }
        let rest = self.source[self.byte..end].rsplit('\n').next().unwrap();
        let token = rest.trim_matches([' ', '\t', '>']);
        if token.len() >= 3 && ['`', '~'].iter().any(|&c| token.trim_matches(c).is_empty()) {
            let start = end - rest.trim_start_matches([' ', '\t', '>']).len();
            self.gap(start, flags);
            self.through(start + token.len(), flags | MARKER);
        }
        self.through(end, flags);
    }
}

/// Sorted non-overlapping runs in UTF-16. Unstyled gaps use the default
/// body style. Called only for editable snapshots in instant mode.
pub fn instant_spans(source: &str) -> Vec<InstantSpan> {
    let source = parser_input(source);
    let base = frontmatter_end(&source);
    let html = crate::inline::boundaries(&source, base, markdown_options());
    let mut tags = Vec::new();
    let mut out = Runs {
        source: &source,
        byte: 0,
        utf16: 0,
        spans: Vec::new(),
    };
    out.through(base, 0);
    let mut flags = 0;
    let mut stack = Vec::new();
    for (event, range) in Parser::new_ext(&source[base..], markdown_options()).into_offset_iter() {
        let start = range.start + base;
        let end = range.end + base;
        let raw = &source[start..end];
        // Loose lists can start a paragraph at the task text before the
        // parser emits its checkbox at an earlier source offset.
        if !matches!(event, Event::Start(Tag::Paragraph)) {
            out.gap(start, flags);
        }
        match event {
            Event::Start(tag) => {
                stack.push(flags);
                let mut prefix = 0;
                match tag {
                    Tag::Heading { level, .. } => {
                        flags |= level as u32;
                        let title = raw.trim_start_matches('#');
                        if raw.starts_with('#') && title.starts_with([' ', '\t']) {
                            prefix = raw.len() - title.trim_start_matches([' ', '\t']).len();
                        }
                    }
                    Tag::Strong => {
                        flags |= STRONG;
                        prefix = 2;
                    }
                    Tag::Emphasis => {
                        flags |= EMPHASIS;
                        prefix = 1;
                    }
                    Tag::Strikethrough => {
                        flags |= STRIKE;
                        prefix = if raw.starts_with("~~") { 2 } else { 1 };
                    }
                    Tag::BlockQuote(kind) => {
                        flags = crate::projection::quote_flags(flags, kind);
                        if kind.is_some() {
                            let title = raw.lines().next().unwrap_or_default();
                            if let Some(i) = title.find("[!") {
                                out.gap(start + i, flags);
                                out.through(
                                    start + title.len(),
                                    flags | crate::ALERT_TITLE | STRONG,
                                );
                            }
                        }
                    }
                    Tag::List(_) => {
                        if ((flags >> LIST_DEPTH_SHIFT) & 15) < 15 {
                            flags += 1 << LIST_DEPTH_SHIFT;
                        }
                    }
                    Tag::Item => {
                        // A tab-indented child can include the preceding LF.
                        let item = raw.trim_start_matches([' ', '\t', '\r', '\n']);
                        if item.starts_with(['-', '*', '+']) {
                            let at = end - item.len();
                            out.gap(at, flags);
                            out.through(at + 1, flags | BULLET_MARKER);
                        }
                    }
                    Tag::Link { .. } => {
                        flags |= LINK;
                        if fold_link(raw) {
                            prefix = 1;
                        }
                    }
                    Tag::CodeBlock(kind) => {
                        flags |= BLOCK_CODE | CODE;
                        if matches!(kind, CodeBlockKind::Fenced(_)) {
                            let delimiter = raw.as_bytes()[0] as char;
                            prefix = raw.len() - raw.trim_start_matches(delimiter).len();
                        }
                    }
                    // Retain pipe separators, literal HTML and alt text
                    // verbatim. All child events lie in this same range.
                    Tag::Table(_) | Tag::HtmlBlock | Tag::Image { .. } => out.through(end, flags),
                    _ => {}
                }
                if prefix > 0 {
                    out.through(start + prefix, flags | MARKER);
                }
            }
            Event::End(tag) => {
                match tag {
                    TagEnd::Strong | TagEnd::Emphasis | TagEnd::Strikethrough => {
                        out.through(end, flags | MARKER)
                    }
                    TagEnd::Link if fold_link(raw) => out.through(end, flags | MARKER),
                    TagEnd::Heading(_) => out.heading_end(end, flags),
                    TagEnd::CodeBlock => out.fence_end(end, flags),
                    _ => out.gap(end, flags),
                }
                flags = stack.pop().unwrap_or_default();
            }
            Event::InlineHtml(_) if html.contains_key(&start) => {
                out.through(end, flags | MARKER);
                if let Some(bit) = html[&start] {
                    tags.push(flags);
                    flags |= bit;
                } else if let Some(prior) = tags.pop() {
                    flags = prior;
                }
            }
            Event::Rule => out.through(end, flags | DIVIDER),
            Event::TaskListMarker(_) if matches!(raw, "[x]" | "[X]" | "[ ]") => {
                out.through(end, flags | TASK_MARKER);
            }
            Event::Code(_) => {
                let width = raw.len() - raw.trim_start_matches('`').len();
                out.through(start + width, flags | CODE | MARKER);
                out.through(end - width, flags | CODE);
                out.through(end, flags | CODE | MARKER);
            }
            _ => out.through(end, flags),
        }
    }
    out.spans
}

fn fold_link(raw: &str) -> bool {
    // Avoid hiding an entire empty-label link or a multiline destination.
    !raw.contains(['\r', '\n', '\u{2028}', '\u{2029}'])
        && (raw.starts_with('<')
            || raw
                .strip_prefix('[')
                .is_some_and(|label| !label.trim_start().starts_with(']')))
}

#[cfg(test)]
mod tests {
    use super::*;

    // Apply only the visibility bit. Each UTF-16 range must be independently
    // decodable and disjoint, including runs immediately following emoji.
    fn folded(source: &str) -> String {
        let input: Vec<_> = source.encode_utf16().collect();
        let mut result = String::new();
        let mut prev = 0;
        for run in instant_spans(source) {
            let end = run.start + run.length;
            assert!(prev <= run.start && run.length > 0 && run.flags != 0);
            result.push_str(&String::from_utf16(&input[prev..run.start]).unwrap());
            let text = String::from_utf16(&input[run.start..end]).unwrap();
            if run.flags & MARKER == 0 {
                result.push_str(&text);
            } else {
                assert!(
                    !text.contains(['\r', '\n', '\u{2028}', '\u{2029}']),
                    "folded {text:?} in {source:?}"
                );
            }
            prev = end;
        }
        result.push_str(&String::from_utf16(&input[prev..]).unwrap());
        result
    }

    fn flags(source: &str, text: &str) -> u32 {
        let start = source[..source.find(text).unwrap()].encode_utf16().count();
        let end = start + text.encode_utf16().count();
        instant_spans(source)
            .iter()
            .find(|run| run.start <= start && run.start + run.length >= end)
            .map_or(0, |run| run.flags)
    }

    #[test]
    fn nested_inline_runs_retain_utf16_source_positions() {
        let source = "🧭 越过\r\n\r\n## **标题 👩‍💻** ##\n\n***层叠*** _i_ ~~旧~~ ~旧2~ ``x`y``";
        assert_eq!(
            folded(source),
            "🧭 越过\r\n\r\n标题 👩‍💻 \n\n层叠 i 旧 旧2 x`y"
        );
        assert_eq!(flags(source, "## "), 2 | MARKER);
        assert_eq!(flags(source, "标题 👩‍💻"), 2 | STRONG);
        assert_eq!(flags(source, "层叠"), STRONG | EMPHASIS);
        assert_eq!(flags(source, "旧"), STRIKE);
        assert_eq!(flags(source, "x`y"), CODE);
        assert_eq!(flags(source, "越过"), 0);
        let runs = instant_spans("🧭 **🍎**");
        assert_eq!(
            runs[1],
            InstantSpan {
                start: 5,
                length: 2,
                flags: STRONG
            }
        );
    }

    #[test]
    fn quote_and_list_prefixes_preserve_tasks_and_literals() {
        let source =
            "> **hello**\n> *this* > that\n> > foo\n> - [ ] task\n>   - [x] child\n\n1. ok";
        assert_eq!(
            folded(source),
            "hello\nthis > that\nfoo\n- [ ] task\n  - [x] child\n\n1. ok"
        );
        assert_eq!(flags(source, "this"), QUOTE | EMPHASIS);
        assert_eq!(
            flags(source, "[ ]"),
            QUOTE | TASK_MARKER | 1 << LIST_DEPTH_SHIFT
        );
        assert_eq!(
            flags(source, "[x]"),
            QUOTE | TASK_MARKER | 2 << LIST_DEPTH_SHIFT
        );
        assert_eq!(flags(source, "1. ok"), 1 << LIST_DEPTH_SHIFT);
    }

    #[test]
    fn list_tokens_are_independent_of_indentation_numbering_and_blank_lines() {
        let source = "🧭\r\n\r\n> quote\r\n\r\n- [x] done\r\n\r\n- [ ] next\r\n\t* [X] nested\r\n+ regular\r\n\r\n1. [ ] ordered\r\n\r\n`- [x]` literal [ ]";
        let input: Vec<_> = source.encode_utf16().collect();
        let mut tasks = vec![];
        let mut bullets = vec![];
        for run in instant_spans(source) {
            let token = String::from_utf16(&input[run.start..run.start + run.length]).unwrap();
            if run.flags & (QUOTE | 15 << LIST_DEPTH_SHIFT) != 0 {
                assert!(!token.contains(['\r', '\n']));
            }
            if run.flags & (TASK_MARKER | BULLET_MARKER) != 0 {
                assert_eq!(run.flags & MARKER, 0);
                if run.flags & TASK_MARKER != 0 {
                    tasks.push(token);
                } else {
                    bullets.push(token);
                }
            }
        }
        assert_eq!(tasks, ["[x]", "[ ]", "[X]", "[ ]"]);
        assert_eq!(bullets, ["-", "-", "*", "+"]);
    }

    #[test]
    fn links_hide_only_the_destination_of_a_nonempty_label() {
        let source =
            "[**a** \\] b](<foo bar> \"title\") [c][id] [](/u) <a@b.c> ![alt](i)\n\n[id]: /c";
        assert_eq!(
            folded(source),
            "a \\] b c [](/u) a@b.c ![alt](i)\n\n[id]: /c"
        );
        assert_eq!(flags(source, "a"), LINK | STRONG);
        assert_eq!(flags(source, "c"), LINK);
        assert_eq!(flags(source, "a@b.c"), LINK);
        for s in [
            "[ ](url)",
            "[a](\nurl\n)",
            "![x *y*](a.png)",
            "[a](url\u{2029}x)",
        ] {
            assert_eq!(folded(s), s);
        }
    }

    #[test]
    fn fenced_code_and_mixed_line_breaks_keep_literal_contents() {
        for sep in ["\n", "\r\n", "\r"] {
            let source =
                "~~~rs\n**a** > b\n~~~\n# 标题\n\n> ```md\n> _code_\n> ```".replace('\n', sep);
            assert_eq!(
                folded(&source),
                "rs\n**a** > b\n\n标题\n\nmd\n_code_\n".replace('\n', sep)
            );
            assert_eq!(flags(&source, "**a**"), BLOCK_CODE | CODE);
            assert_eq!(flags(&source, "_code_"), BLOCK_CODE | CODE | QUOTE);
            assert_eq!(flags(&source, "标题"), 1);
        }
        assert_eq!(folded("a\r# b\r\n## c\n"), "a\rb\r\nc\n");
    }

    #[test]
    fn keep_raw_regions_literal() {
        let source = "---\ntitle: '**text**'\n# note\n---\n\n|a|b|\n|---|---|\n|**c**|d|\n\n<div>**html**</div>\n\n$**math**$\n\n    # code\n\n\\*x\\* <br> &amp; \\# raw";
        assert_eq!(folded(source), source);
        assert_eq!(flags(source, "# code"), BLOCK_CODE | CODE);
        assert!(instant_spans("").is_empty());
        assert!(instant_spans("👩‍💻 无格式").is_empty());
        assert_eq!(folded("**未完成\n\n[link](url"), "**未完成\n\n[link](url");
    }
}
