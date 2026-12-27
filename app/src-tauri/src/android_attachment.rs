use std::path::Path;

use serde::Serialize;

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    Markdown,
    Text,
}

fn format_for_name(name: &str) -> Option<Format> {
    match Path::new(name)
        .extension()?
        .to_str()?
        .to_ascii_lowercase()
        .as_str()
    {
        "md" | "markdown" => Some(Format::Markdown),
        "txt" => Some(Format::Text),
        _ => None,
    }
}

pub fn supported_position(key: &str) -> bool {
    key.rsplit_once(':')
        .is_some_and(|(name, _)| format_for_name(name).is_some())
}

// Android may send several URIs to the single-document viewer. Check metadata
// lazily so an unsupported first URI never hides a subsequent readable one.
pub fn first_supported<T>(
    files: impl IntoIterator<Item = (T, Option<String>, Option<String>)>,
) -> Option<(T, String, Format)> {
    files.into_iter().find_map(|(file, name, mime)| {
        let mime = mime
            .as_deref()
            .unwrap_or_default()
            .split(';')
            .next()?
            .trim()
            .to_ascii_lowercase();
        if matches!(mime.as_str(), "text/html" | "application/xhtml+xml") {
            return None;
        }
        if let Some(name) = name
            && Path::new(&name).extension().is_some()
        {
            // Do not let generic text/plain override an unsupported extension.
            let format = format_for_name(&name)?;
            return Some((file, name, format));
        }
        match mime.as_str() {
            "text/markdown" | "text/x-markdown" => Some((file, "附件.md".into(), Format::Markdown)),
            "text/plain" => Some((file, "附件.txt".into(), Format::Text)),
            _ => None,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skip_unsupported_uris_in_mixed_input() {
        let files = [
            (0, Some("a.HTM".into()), Some("text/plain".into())),
            (1, None, Some("text/html".into())),
            (2, Some("b.html".into()), Some("text/markdown".into())),
            (3, Some("c.MARKDOWN".into()), Some("text/plain".into())),
            (4, Some("d.txt".into()), None),
        ];
        assert_eq!(
            first_supported(files),
            Some((3, "c.MARKDOWN".into(), Format::Markdown))
        );
    }

    #[test]
    fn use_plain_text_and_markdown_mime_only_for_untyped_names() {
        for (name, mime) in [
            (None, "text/html"),
            (Some("page.md"), "TEXT/HTML; charset=utf-8"),
            (Some("page.html"), "text/plain"),
            (Some("a.htm"), "text/x-markdown"),
        ] {
            assert_eq!(
                first_supported([((), name.map(str::to_owned), Some(mime.into()))]),
                None
            );
        }
        assert_eq!(
            first_supported([((), Some("file".into()), Some("text/x-markdown".into()))]),
            Some(((), "附件.md".into(), Format::Markdown))
        );
        assert_eq!(
            first_supported([((), None, Some("text/plain; charset=utf-8".into()))]),
            Some(((), "附件.txt".into(), Format::Text))
        );
        assert_eq!(
            first_supported([((), Some("笔记.TXT".into()), None)]),
            Some(((), "笔记.TXT".into(), Format::Text))
        );
    }
}
