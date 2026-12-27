#[cfg(target_os = "macos")]
mod macos;

use std::{fs::File, io::Read, path::Path};

use justmd_core::{
    document::DocumentSession,
    storage::{decode_markdown, supports_markdown_path},
};
use pulldown_cmark::{Event, Parser, Tag, TagEnd};

const FILE_LIMIT: u64 = 16 * 1024 * 1024;
const STRONG: u32 = 8;
const EMPHASIS: u32 = 16;
const CODE: u32 = 32;
const QUOTE: u32 = 64;
const LINK: u32 = 128;

/// Open one local UTF-8 Markdown file and emit display text in document order.
/// The low three bits hold a heading level (0 for body text), then strong (8),
/// emphasis (16), code (32), quote (64) and link (128). The callback must copy
/// any text it keeps. Display offsets are not offsets into the source session.
pub fn read(path: &Path, emit: impl FnMut(&str, u32)) -> Result<DocumentSession, String> {
    let invalid = "请选择 .md 或 .markdown 文件。";
    let too_large = "原生预览暂时支持最多 16 MiB 的文档。";
    let io = |error| format!("无法读取文件（{error}）。");
    if !supports_markdown_path(path) {
        return Err(invalid.into());
    }
    let target = path.canonicalize().map_err(io)?;
    if !supports_markdown_path(&target) || !target.is_file() {
        return Err(invalid.into());
    }

    // Check the opened handle and bound the read even if the file grows.
    let file = File::open(target).map_err(io)?;
    let metadata = file.metadata().map_err(io)?;
    if !metadata.is_file() {
        return Err(invalid.into());
    }
    if metadata.len() > FILE_LIMIT {
        return Err(too_large.into());
    }
    let mut bytes = Vec::with_capacity(metadata.len() as usize + 1);
    file.take(FILE_LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(io)?;
    if bytes.len() as u64 > FILE_LIMIT {
        return Err(too_large.into());
    }

    let source = decode_markdown(bytes)?;
    runs(&source.text, emit);
    Ok(DocumentSession::new(path.to_owned(), source))
}

fn runs(source: &str, mut emit: impl FnMut(&str, u32)) {
    let mut style = 0;
    let mut stack = Vec::new();
    let mut lists = Vec::new();
    let mut line_open = false;

    // CommonMark keeps pipe tables as text. Preserve soft breaks so their
    // rows stay separate. Image alt text and link labels arrive as text events.
    for event in Parser::new(source) {
        match event {
            Event::Start(tag) => {
                stack.push(style);
                match tag {
                    Tag::Heading { level, .. } => style |= level as u32,
                    Tag::Strong => style |= STRONG,
                    Tag::Emphasis => style |= EMPHASIS,
                    Tag::CodeBlock(_) => style |= CODE,
                    Tag::BlockQuote(_) => style |= QUOTE,
                    Tag::Link { .. } => style |= LINK,
                    Tag::List(start) => lists.push(start),
                    Tag::Item => {
                        if line_open {
                            emit("\n", style);
                        }
                        if let Some(Some(n)) = lists.last_mut() {
                            emit(&format!("{n}.  "), style);
                            *n = n.saturating_add(1);
                        } else {
                            emit("•  ", style);
                        }
                        line_open = true;
                    }
                    _ => {}
                }
            }
            Event::End(tag) => {
                if matches!(tag, TagEnd::List(_)) {
                    lists.pop();
                }
                if line_open
                    && matches!(
                        tag,
                        TagEnd::Paragraph
                            | TagEnd::Heading(_)
                            | TagEnd::Item
                            | TagEnd::CodeBlock
                            | TagEnd::HtmlBlock
                    )
                {
                    emit("\n", style);
                    line_open = false;
                }
                style = stack.pop().unwrap_or_default();
            }
            Event::Text(text) | Event::Html(text) | Event::InlineHtml(text) => {
                emit(&text, style);
                line_open = !text.ends_with('\n');
            }
            Event::Code(text) => {
                emit(&text, style | CODE);
                line_open = true;
            }
            Event::SoftBreak | Event::HardBreak => {
                emit("\n", style);
                line_open = false;
            }
            Event::Rule => {
                emit("────────\n", style);
                line_open = false;
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use justmd_core::storage::LineEnding;
    use std::fs;

    #[test]
    fn session_retains_source_format_and_heading_while_rendering_styles() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("中文.MARKDOWN");
        let raw = concat!(
            "\u{feff}## 标题 🧭\r\n\r\n",
            "> **强调** *斜体* `代码`\r\n\r\n",
            "[链接][ref] ![替代文字](image.png)\r\n\r\n",
            "[ref]: https://example.org\r\n"
        );
        fs::write(&path, raw).unwrap();
        let mut spans = Vec::new();
        let session = read(&path, |s, style| spans.push((s.to_owned(), style))).unwrap();
        assert_eq!(session.path, path);
        assert_eq!(session.version(), 0);
        assert!(session.format.bom);
        assert_eq!(session.format.line_ending, LineEnding::Crlf);
        assert_eq!(session.text(), raw.trim_start_matches('\u{feff}'));
        assert_eq!(session.headings()[0].text, "标题 🧭");
        assert_eq!(session.headings()[0].level, 2);
        for (label, flags) in [
            ("标题 🧭", 2),
            ("强调", 64 | 8),
            ("斜体", 64 | 16),
            ("代码", 64 | 32),
            ("链接", 128),
            ("替代文字", 0),
        ] {
            assert!(spans.contains(&(label.to_owned(), flags)), "{spans:?}");
        }
        let display: String = spans.into_iter().map(|(s, _)| s).collect();
        assert_eq!(display, "标题 🧭\n强调 斜体 代码\n链接 替代文字\n");
        assert_eq!(fs::read(path).unwrap(), raw.as_bytes());
    }

    #[test]
    fn lists_code_and_table_rows_stay_separate() {
        let mut display = String::new();
        runs(
            "3. one\n4. two\n\n- item\n\n~~~rust\nlet x = 1;\n~~~\n\n| A | B |\n|---|---|\n| 左 | 右 |",
            |s, flags| {
                if s.contains("let x") {
                    assert_eq!(flags, CODE);
                }
                display.push_str(s);
            },
        );
        assert_eq!(
            display,
            "3.  one\n4.  two\n•  item\nlet x = 1;\n| A | B |\n|---|---|\n| 左 | 右 |\n"
        );
    }

    #[test]
    fn unsupported_files_emit_nothing() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["index.HTML", "old.htm", "note.txt"] {
            let path = dir.path().join(name);
            fs::write(&path, "<p>original</p>").unwrap();
            assert!(read(&path, |_, _| panic!("unexpected output")).is_err());
            assert_eq!(fs::read_to_string(&path).unwrap(), "<p>original</p>");
        }
        let path = dir.path().join("note.md");
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(dir.path().join("index.HTML"), &path).unwrap();
            assert!(read(&path, |_, _| panic!("unexpected output")).is_err());
            fs::remove_file(&path).unwrap();
        }
        fs::write(&path, [0xff]).unwrap();
        assert!(read(&path, |_, _| panic!("unexpected output")).is_err());
        File::create(&path)
            .unwrap()
            .set_len(FILE_LIMIT + 1)
            .unwrap();
        assert!(read(&path, |_, _| panic!("unexpected output")).is_err());
        assert!(read(dir.path(), |_, _| panic!("unexpected output")).is_err());
    }
}
