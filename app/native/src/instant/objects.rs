//! Reuse the reading projection's attachment spans for live source ranges.
//! Editor coordinates include every delimiter, including both fences.
use crate::{Figure, projection};
use pulldown_cmark::{Event, Parser, Tag, TagEnd};
use std::ops::Range;

/// Source positions include all Markdown syntax. Resolution is deliberately
/// deferred to the document-scoped image resolver in the native host.
#[derive(Debug)]
pub struct InstantImage {
    pub range: Range<usize>,
    pub target: String,
    pub inline: bool,
}

pub fn instant_images(raw: &str) -> Vec<InstantImage> {
    if !raw.contains("![") {
        return vec![];
    }
    let source = super::parser_input(raw);
    let base = projection::frontmatter_end(&source);
    let mut table = false;
    let mut out = Vec::new();
    let mut cursor = 0;
    let mut units = 0;
    // Match the reading projection's aggregate link budget. A long
    // reference definition may be reused by many short image labels.
    let mut budget = 8 * 1024 * 1024;
    for (event, span) in
        Parser::new_ext(&source[base..], projection::markdown_options()).into_offset_iter()
    {
        let target = match event {
            Event::Start(Tag::Table(_)) => {
                table = true;
                continue;
            }
            Event::End(TagEnd::Table) => {
                table = false;
                continue;
            }
            Event::Start(Tag::Image { dest_url, .. }) if !table => dest_url,
            _ => continue,
        };
        let bytes = span.start + base..span.end + base;
        // A nested image belongs to the outer alt text. Multiline syntax
        // keeps its editable paragraphs and their original line heights.
        if bytes.start < cursor
            || bytes.is_empty()
            || source[bytes.clone()].contains('\n')
            || target.len() > budget
        {
            continue;
        }
        budget -= target.len();
        units += source[cursor..bytes.start].encode_utf16().count();
        let end = units + source[bytes.clone()].encode_utf16().count();
        let inline = source[..bytes.start]
            .trim_end_matches([' ', '\t'])
            .chars()
            .next_back()
            .is_some_and(|c| c != '\n')
            || source[bytes.end..]
                .trim_start_matches([' ', '\t'])
                .chars()
                .next()
                .is_some_and(|c| !matches!(c, '\r' | '\n'));
        out.push(InstantImage {
            range: units..end,
            target: target.into_string(),
            inline,
        });
        units = end;
        cursor = bytes.end;
        if out.len() == 64 {
            break;
        }
    }
    out
}

#[test]
fn images_use_complete_utf16_source_ranges_and_exclude_non_body_syntax() {
    let text = "---\rtitle: '![x](metadata.png)'\r---\r\r🦊\r\r ![图🌊](图%201.png \"说明\")  \r\n\r\n行内 ![小图][id]。\r\r[id]: local.png\r\r\u{60}![代码](code.png)\u{60}\r\r~~~\r![围栏](fence.png)\r~~~\r\r| 标题 |\r|---|\r| ![单元格](cell.png) |\r\r![外 ![内](nested.png)](outer.png)";
    let images = instant_images(text);
    let units: Vec<_> = text.encode_utf16().collect();
    let parts = images
        .iter()
        .map(|i| String::from_utf16(&units[i.range.clone()]).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(
        parts,
        [
            "![图🌊](图%201.png \"说明\")",
            "![小图][id]",
            "![外 ![内](nested.png)](outer.png)"
        ]
    );
    assert!(!images[0].inline);
    assert!(images[1].inline);
    assert_eq!(images[1].target, "local.png");
    assert_eq!(images[2].target, "outer.png");
    assert_eq!(instant_images(&"![x](a.jpg)\n\n".repeat(80)).len(), 64);
}
pub fn instant_figures(source: &str) -> Vec<Figure> {
    if !(source.contains('$')
        || source
            .as_bytes()
            .windows(7)
            .any(|s| s.eq_ignore_ascii_case(b"mermaid")))
    {
        return Vec::new();
    }
    let source = super::parser_input(source);
    let (_, spans, elements) = projection::with_headings(
        &source,
        true,
        projection::frontmatter_end(&source),
        &[],
        false,
    );
    let mut cursor = 0;
    let mut units = 0;
    let mut result = Vec::new();
    for mut f in elements.figures {
        let tables = &elements.tables;
        let i = tables.partition_point(|t| t.range.end <= f.range.start);
        if tables
            .get(i)
            .is_some_and(|t| t.range.contains(&f.range.start))
        {
            continue;
        }
        let i = spans.partition_point(|s| s.start < f.range.start);
        let Some(s) = spans
            .get(i)
            .filter(|s| s.start == f.range.start && s.len == 1)
        else {
            continue;
        };
        let raw = s.source.clone();
        if raw.start < cursor || raw.is_empty() {
            continue;
        }
        units += source[cursor..raw.start].encode_utf16().count();
        f.range = units..units + source[raw.clone()].encode_utf16().count();
        cursor = raw.end;
        units = f.range.end;
        result.push(f);
    }
    result
}

#[test]
fn figures_bind_to_source_even_after_emoji_and_code() {
    let text =
        "🦊\r\r行内 $x^2$。\r\r~~~mermaid\rflowchart LR\r A --> B\r~~~\r\r|公式|\r|---|\r|$x$|\r";
    let units: Vec<_> = text.encode_utf16().collect();
    let parts: Vec<_> = instant_figures(text)
        .into_iter()
        .map(|f| String::from_utf16(&units[f.range]).unwrap())
        .collect();
    assert_eq!(parts, ["$x^2$", "~~~mermaid\rflowchart LR\r A --> B\r~~~"]);
}
