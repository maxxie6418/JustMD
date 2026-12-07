use std::{collections::HashMap, fmt::Write, ops::Range};

use pulldown_cmark::{Event, Tag};
use pulldown_latex::{Parser, RenderConfig, Storage, config::DisplayMode, push_mathml};
use ropey::Rope;

use crate::markdown::Heading;

pub(crate) fn escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\r', "&#13;")
        .replace('\n', "&#10;")
}

pub(crate) fn location(text: &Rope, range: Range<usize>) -> String {
    let point = |byte| {
        let line = text.byte_to_line(byte);
        let column = text
            .byte_slice(text.line_to_byte(line)..byte)
            .chars()
            .map(char::len_utf16)
            .sum::<usize>();
        (line + 1, column)
    };
    let (line, column) = point(range.start);
    let (end_line, end_column) = point(range.end);
    format!("{line}:{column}:{end_line}:{end_column}")
}

pub(crate) fn math(tex: &str, raw: &str, display: bool, location: &str) -> String {
    let raw = escape(raw);
    let class = if display {
        "document-math document-math-block"
    } else {
        "document-math"
    };
    let mut output =
        format!("<span class=\"{class}\" data-md-source=\"{raw}\" data-md-edit=\"{location}\">");
    let storage = Storage::new();
    let parsed = (tex.len() <= 16 * 1024)
        .then(|| {
            Parser::new(tex, &storage)
                .collect::<Result<Vec<_>, _>>()
                .ok()
        })
        .flatten();
    let mut markup = String::new();
    if let Some(events) = parsed
        && push_mathml(
            &mut markup,
            events.into_iter().map(Ok::<_, std::io::Error>),
            RenderConfig {
                display_mode: if display {
                    DisplayMode::Block
                } else {
                    DisplayMode::Inline
                },
                xml: true,
                ..RenderConfig::default()
            },
        )
        .is_ok()
    {
        output.push_str(&markup);
    } else {
        let _ = write!(
            output,
            "<code class=\"document-math-error\" title=\"无法渲染此公式\">{raw}</code>"
        );
    }
    output.push_str("</span>");
    output
}

pub(crate) fn toc(headings: &[Heading], text: &Rope) -> String {
    let mut html = String::from("<nav class=\"document-toc\" aria-label=\"文档目录\"><ol>");
    let start = headings
        .iter()
        .map(|heading| heading.level)
        .min()
        .unwrap_or(1);
    for heading in headings {
        let _ = write!(
            html,
            "<li style=\"--toc-indent:{}\"><a href=\"#{}\" data-md-jump=\"{}\">{}</a></li>",
            heading.level - start,
            escape(&heading.id),
            text.byte_to_line(heading.byte) + 1,
            escape(&heading.text)
        );
    }
    html.push_str("</ol></nav>");
    html
}

#[derive(Default)]
pub(crate) struct Footnotes {
    links: HashMap<usize, (usize, usize)>,
    notes: Vec<Footnote>,
}

struct Footnote {
    body: Range<usize>,
    references: Vec<usize>,
}

impl Footnotes {
    pub(crate) fn scan<'a>(events: impl Iterator<Item = (Event<'a>, Range<usize>)>) -> Self {
        let mut definitions = HashMap::new();
        let mut references = Vec::new();
        for (event, range) in events {
            match event {
                Event::Start(Tag::FootnoteDefinition(label)) => {
                    definitions.entry(label.to_lowercase()).or_insert(range);
                }
                Event::FootnoteReference(label) => {
                    references.push((label.to_lowercase(), range.start))
                }
                _ => (),
            }
        }
        let mut result = Self::default();
        let mut numbers = HashMap::new();
        for (label, byte) in references {
            let Some(body) = definitions.get(&label) else {
                continue;
            };
            let number = *numbers.entry(label).or_insert_with(|| {
                result.notes.push(Footnote {
                    body: body.clone(),
                    references: Vec::new(),
                });
                result.notes.len()
            });
            let note = &mut result.notes[number - 1];
            note.references.push(byte);
            result.links.insert(byte, (number, note.references.len()));
        }
        result
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.notes.is_empty()
    }

    pub(crate) fn reference(&self, byte: usize, raw: &str, last_line: usize) -> Option<String> {
        let (number, occurrence) = self.links.get(&byte)?;
        Some(format!(
            "<sup class=\"document-footnote-reference\" data-md-source=\"{}\"><a id=\"justmd:ref:{number}:{occurrence}\" href=\"#justmd:note:{number}\" data-md-jump=\"{last_line}\" aria-label=\"查看脚注 {number}\">{number}</a></sup>",
            escape(raw)
        ))
    }

    pub(crate) fn section(
        &self,
        text: &Rope,
        mut render: impl FnMut(Range<usize>) -> String,
    ) -> String {
        if self.notes.is_empty() {
            return String::new();
        }
        let mut html = String::from(
            "<section class=\"document-footnotes\" aria-label=\"脚注\"><h2>脚注</h2><ol>",
        );
        for (index, note) in self.notes.iter().enumerate() {
            let number = index + 1;
            let _ = write!(
                html,
                "<li id=\"justmd:note:{number}\">{}",
                render(note.body.clone())
            );
            for (i, byte) in note.references.iter().enumerate() {
                let occurrence = i + 1;
                let line = text.byte_to_line(*byte) + 1;
                let _ = write!(
                    html,
                    " <a class=\"document-footnote-back\" href=\"#justmd:ref:{number}:{occurrence}\" data-md-jump=\"{line}\" aria-label=\"返回脚注 {number} 的第 {occurrence} 处引用\">↩</a>"
                );
            }
            html.push_str("</li>");
        }
        html.push_str("</ol></section>");
        html
    }
}
/// Shadow source for the GFM table parser. Byte ranges are translated back to
/// the original Markdown before they are used for indexing or writing.
pub(crate) struct TableMarkdown<'a> {
    pub text: std::borrow::Cow<'a, str>,
    escapes: Vec<usize>,
}

impl<'a> TableMarkdown<'a> {
    pub fn new(source: &'a str, origin: usize, pipes: &[usize]) -> Self {
        let start = pipes.partition_point(|pipe| *pipe < origin);
        let end = pipes.partition_point(|pipe| *pipe < origin + source.len());
        let pipes = &pipes[start..end];
        if pipes.is_empty() {
            return Self {
                text: source.into(),
                escapes: Vec::new(),
            };
        }
        let mut text = String::with_capacity(source.len() + pipes.len());
        let mut escapes = Vec::with_capacity(pipes.len());
        let mut from = 0;
        for pipe in pipes {
            let to = pipe - origin;
            text.push_str(&source[from..to]);
            escapes.push(text.len());
            text.push('\\');
            from = to;
        }
        text.push_str(&source[from..]);
        Self {
            text: text.into(),
            escapes,
        }
    }

    pub fn original(&self, range: Range<usize>) -> Range<usize> {
        let point = |at| at - self.escapes.partition_point(|escape| *escape < at);
        point(range.start)..point(range.end)
    }
}

pub(crate) fn wiki_pipes(source: &str) -> Vec<usize> {
    let bytes = source.as_bytes();
    let mut result = Vec::new();
    let mut start = 0;
    while let Some(offset) = source[start..].find("[[") {
        let opening = start + offset;
        start = opening + 2;
        let backslashes = bytes[..opening]
            .iter()
            .rev()
            .take_while(|&&byte| byte == b'\\')
            .count();
        if backslashes % 2 != 0 {
            continue;
        }
        let previous_len = result.len();
        let mut end = start;
        while let Some(&byte) = bytes.get(end) {
            match byte {
                b'\r' | b'\n' | b']' => break,
                b'\\'
                    if bytes
                        .get(end + 1)
                        .is_some_and(|next| !matches!(next, b'\r' | b'\n')) =>
                {
                    end += 1
                }
                b'|' => result.push(end),
                _ => (),
            }
            end += 1;
        }
        if bytes.get(end..end + 2) == Some(b"]]") {
            start = end + 2;
        } else {
            result.truncate(previous_len);
            // Skip the rejected token up to its terminator, including any
            // opening brackets already inspected.
            start = end;
        }
    }
    result
}
