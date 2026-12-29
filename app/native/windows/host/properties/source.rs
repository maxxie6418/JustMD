//! Navigate in the live RichEdit source. Its CR delimiters each occupy one
//! UTF-16 unit. Saphyr reports character offsets, including the key's quotes.
use saphyr_parser::{Event, Parser};
use std::ops::Range;

pub(super) fn selection(source: &str, key: Option<&str>) -> Range<usize> {
    let Some(first) = source.find(['\r', '\n']) else {
        return 0..0;
    };
    if source[..first].trim_end() != "---" {
        return 0..0;
    }
    let body = first
        + if source[first..].starts_with("\r\n") {
            2
        } else {
            1
        };
    let start = source[..body].encode_utf16().count();
    let Some(name) = key else { return start..start };
    // Stop at the same top-level closing marker and size bound as the
    // document's metadata reader. Never search Markdown text for a key.
    let mut end = body;
    for line in source[body..].split_inclusive(['\r', '\n']) {
        if matches!(line.trim_end(), "---" | "...") {
            if let Some(token) = key_token(&source[body..end], name) {
                return start + token.start..start + token.end;
            }
            break;
        }
        end += line.len();
        if end > 256 * 1024 {
            break;
        }
    }
    // Includes malformed or oversized YAML diagnostics.
    start..start
}

fn key_token(body: &str, name: &str) -> Option<Range<usize>> {
    let yaml = body.replace('\r', "\n");
    let mut depth = 0usize;
    let mut key = true;
    for event in Parser::new_from_str(&yaml).take(16_384) {
        let (event, span) = event.ok()?;
        match event {
            Event::MappingStart(..) if depth == 0 => depth = 1,
            Event::Scalar(found, ..) if depth == 1 && key => {
                if found == name {
                    let mut chars = yaml.chars();
                    let begin = span.start.index();
                    let start: usize = chars.by_ref().take(begin).map(char::len_utf16).sum();
                    let raw: String = chars.take(span.end.index().checked_sub(begin)?).collect();
                    return Some(start..start + raw.trim_end().encode_utf16().count());
                }
                key = false;
            }
            Event::Alias(..) | Event::Scalar(..) if depth == 1 => key = true,
            Event::MappingStart(..) | Event::SequenceStart(..) => {
                if depth == 0 || depth >= 32 {
                    return None;
                }
                depth += 1;
            }
            Event::MappingEnd | Event::SequenceEnd => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return None;
                }
                if depth == 1 {
                    key = true;
                }
            }
            _ => {}
        }
    }
    None
}
