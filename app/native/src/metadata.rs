//! Extract top-level YAML fields without constructing trees or resolving aliases.
use saphyr_parser::{Event, Parser, ScalarStyle, Span};
use std::collections::HashSet;

#[derive(Debug, PartialEq, Eq, Clone)]
pub struct Property {
    pub key: String,
    pub value: String,
    /// 0 scalar, 1 newline-separated tags, 2 complex field or diagnostic.
    pub kind: u8,
}

pub(super) fn read(frontmatter: &str) -> Vec<Property> {
    if frontmatter.is_empty() {
        return vec![];
    }
    let header = frontmatter.trim_end();
    let data = header.strip_suffix("---").unwrap_or(header);
    parse(data).unwrap_or_else(|message| {
        vec![Property {
            key: "YAML".into(),
            value: message.into(),
            kind: 2,
        }]
    })
}

const INVALID: &str = "格式有误";
const TOO_LARGE: &str = "属性过多或过大";

fn parse(data: &str) -> Result<Vec<Property>, &'static str> {
    if data.len() > 256 * 1024 {
        return Err(TOO_LARGE);
    }
    let mut fields = vec![];
    let mut seen = HashSet::new();
    let mut key = None;
    let mut depth = 0;
    let mut value = vec![];
    for (index, result) in Parser::new_from_str(data).enumerate() {
        if index >= 16384 || depth > 32 {
            return Err(TOO_LARGE);
        }
        let (event, span) = result.map_err(|_| INVALID)?;
        match event {
            Event::MappingStart(..) if depth == 0 => {
                depth = 1;
                continue;
            }
            Event::MappingEnd if depth == 1 && key.is_none() => {
                depth = 0;
                continue;
            }
            Event::StreamStart
            | Event::StreamEnd
            | Event::DocumentStart(_)
            | Event::DocumentEnd => continue,
            Event::Scalar(name, ..) if depth == 1 && key.is_none() => {
                if !seen.insert(name.clone()) {
                    return Err(INVALID);
                }
                if name.len() > 512 {
                    return Err(TOO_LARGE);
                }
                key = Some(name);
                continue;
            }
            _ if key.is_none() => return Err(INVALID),
            Event::MappingStart(..) | Event::SequenceStart(..) => depth += 1,
            Event::MappingEnd | Event::SequenceEnd => depth -= 1,
            _ => {}
        }
        value.push((event, span));
        if depth == 1 {
            let key = key.take().ok_or(INVALID)?;
            if key != "litemark_tables" {
                if fields.len() >= 128 {
                    return Err(TOO_LARGE);
                }
                let (kind, text) = field(&key, &value).unwrap_or((2, "复杂属性".into()));
                fields.push(Property {
                    key: key.into_owned(),
                    value: text,
                    kind,
                });
            }
            value.clear();
        }
    }
    Ok(fields)
}

fn scalar<'a>((event, span): &'a (Event<'_>, Span), string_only: bool) -> Option<&'a str> {
    let Event::Scalar(text, style, 0, None) = event else {
        return None;
    };
    if text.len() > 4096
        || text.contains(['\r', '\n'])
        || span.start.line() != span.end.line()
        || matches!(style, ScalarStyle::Literal | ScalarStyle::Folded)
    {
        return None;
    }
    if *style == ScalarStyle::Plain {
        let lower = text.to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            "" | "~" | "null" | ".nan" | ".inf" | "+.inf" | "-.inf"
        ) || (string_only
            && (matches!(lower.as_str(), "true" | "false") || text.parse::<f64>().is_ok()))
        {
            return None;
        }
    }
    Some(text)
}

fn field(key: &str, events: &[(Event<'_>, Span)]) -> Option<(u8, String)> {
    match events {
        [node] => Some((0, scalar(node, false)?.to_string())),
        [
            (Event::SequenceStart(0, None), start),
            items @ ..,
            (Event::SequenceEnd, end),
        ] if key == "tags"
            && items.len() <= 128
            && (start.is_empty() || start.start.line() == end.start.line()) =>
        {
            let tags = items
                .iter()
                .map(|item| scalar(item, true))
                .collect::<Option<Vec<_>>>()?;
            Some((1, tags.join("\n")))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(source: &str) -> Vec<Property> {
        super::read(&source[..crate::projection::frontmatter_end(source)])
    }

    #[test]
    fn private_schema_never_counts_toward_property_limit() {
        let fields = (0..128)
            .map(|i| format!("key{i}: {i}\n"))
            .collect::<String>();
        let schema = "litemark_tables: {}\n";
        let before = read(&format!("---\n{schema}{fields}---"));
        let after = read(&format!("---\n{fields}{schema}---"));
        assert_eq!(before.len(), 128);
        assert_eq!(after.len(), 128);
        assert_eq!(before, after);
        assert_eq!(
            read(&format!("---\n{fields}{schema}extra: 1\n---"))[0].value,
            TOO_LARGE
        );
    }

    #[test]
    fn quoted_keys_and_alternative_ending() {
        assert_eq!(
            read("---\n  # 说明\ntitle: 示例\n---\n正文")[0].value,
            "示例"
        );
        assert_eq!(read("---\n'key: name': 名称\n...\n正文")[0].value, "名称");
        assert_eq!(read("---\n{a: 1, b: 2}\n---\n正文").len(), 2);
        assert_eq!(read("---\na: 1\nbad\n---\n正文")[0].value, INVALID);
    }

    #[test]
    fn ordered_properties_exclude_private_schema_and_never_expand_aliases() {
        let fields = read(
            "---\r\ntitle: '中文: 📝'\r\ntags: [文档, 'a,b']\r\nlitemark_tables: {0: {}}\r\nx: &a [1,2]\r\ny: *a\r\nz: |\r\n  multiline\r\nn: 0\r\nb: false\r\n---\r\ntext",
        );
        assert_eq!(
            fields
                .iter()
                .map(|p| (p.key.as_str(), p.value.as_str(), p.kind))
                .collect::<Vec<_>>(),
            [
                ("title", "中文: 📝", 0),
                ("tags", "文档\na,b", 1),
                ("x", "复杂属性", 2),
                ("y", "复杂属性", 2),
                ("z", "复杂属性", 2),
                ("n", "0", 0),
                ("b", "false", 0)
            ]
        );
    }
    #[test]
    fn tags_and_malformed_headers() {
        assert_eq!(
            read("---\ntags:\n- alpha\n- '42'\n---")[0].value,
            "alpha\n42"
        );
        assert_eq!(read("---\ntags: [true, 42]\n---")[0].kind, 2);
        assert_eq!(read("---\ntags: [one,\n  two]\n---")[0].kind, 2);
        assert_eq!(read("---\ntags:\n  - one\n  - two\n---")[0].kind, 1);
        for invalid in ["a: [", "a: 1\na: 2"] {
            assert_eq!(
                read(&format!("---\n{invalid}\n---\n正文"))[0].value,
                INVALID
            );
        }
        assert!(read("正文\n---\nfoo: x\n---").is_empty());
    }
}
