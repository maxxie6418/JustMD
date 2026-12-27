use std::{fs, path::Path};

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum LineEnding {
    None,
    Lf,
    Crlf,
    Cr,
    Mixed,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DocumentFormat {
    pub bom: bool,
    pub line_ending: LineEnding,
    #[serde(skip)]
    preferred: LineEnding,
}

impl DocumentFormat {
    pub(crate) fn inserted_line_ending(self) -> &'static str {
        match self.preferred {
            LineEnding::Crlf => "\r\n",
            LineEnding::Cr => "\r",
            _ => "\n",
        }
    }
}

pub struct LoadedMarkdown {
    pub text: String,
    pub format: DocumentFormat,
}

pub fn supports_markdown_path(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("md") || ext.eq_ignore_ascii_case("markdown"))
}

pub fn read_markdown(path: &Path) -> Result<LoadedMarkdown, String> {
    if !supports_markdown_path(path) {
        return Err("请选择 .md 或 .markdown 文件。".into());
    }
    let bytes = fs::read(path).map_err(|error| format!("无法读取文件（{error}）。"))?;
    decode_markdown(bytes)
}

pub fn decode_markdown(bytes: Vec<u8>) -> Result<LoadedMarkdown, String> {
    let mut text = String::from_utf8(bytes).map_err(|_| "该文件不是有效的 UTF-8 文本。")?;
    let bom = text.starts_with('\u{feff}');
    if bom {
        text.drain(..'\u{feff}'.len_utf8());
    }
    Ok(markdown_from_text(text, bom))
}

/// Editors provide a separate BOM flag. A leading character typed into the
/// document is part of the text and must not shift the editor's offsets.
pub fn markdown_from_text(text: String, bom: bool) -> LoadedMarkdown {
    let mut preferred = LineEnding::None;
    let mut line_ending = LineEnding::None;
    let mut bytes = text.bytes().peekable();
    while let Some(byte) = bytes.next() {
        let ending = match byte {
            b'\r' if bytes.next_if_eq(&b'\n').is_some() => LineEnding::Crlf,
            b'\r' => LineEnding::Cr,
            b'\n' => LineEnding::Lf,
            _ => continue,
        };
        if preferred == LineEnding::None {
            preferred = ending;
        }
        if preferred != ending {
            line_ending = LineEnding::Mixed;
            break;
        }
        line_ending = ending;
    }

    LoadedMarkdown {
        text,
        format: DocumentFormat {
            bom,
            line_ending,
            preferred,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_utf8_and_preserves_original_line_separators() {
        for (input, text, bom, ending) in [
            (
                "中文\u{2028}正文\n",
                "中文\u{2028}正文\n",
                false,
                LineEnding::Lf,
            ),
            ("\u{feff}中文\r\n😀", "中文\r\n😀", true, LineEnding::Crlf),
            ("甲\r乙\n", "甲\r乙\n", false, LineEnding::Mixed),
        ] {
            let loaded = decode_markdown(input.as_bytes().to_vec()).unwrap();
            assert_eq!(loaded.text, text);
            assert_eq!(loaded.format.bom, bom);
            assert_eq!(loaded.format.line_ending, ending);
        }
        assert!(decode_markdown(vec![0xff]).is_err());
    }
}
