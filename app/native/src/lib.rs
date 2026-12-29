pub mod appearance;
mod changes;
pub mod commands;
mod editing;
mod export;
pub use export::export_html;
mod inline;
mod instant;
mod metadata;
mod notes;
mod obsidian;
mod opening;
mod recovery;
pub mod windowed;
pub use changes::{compare_file, file_revision};
pub use editing::{SaveError, restore_endings, save_source};
pub use instant::{
    BULLET_MARKER, DIVIDER, InstantImage, InstantSpan, MARKER, TASK_MARKER, instant_figures,
    instant_images, instant_spans, update_instant_spans,
};
pub use metadata::Property;
pub use recovery::{Recovery, RecoveryData, RecoveryEntry, autosave_delay};
mod elements;
mod formula;
mod mermaid;
mod scene;
pub mod table_edit;
mod table_schema;
pub use scene::*;
#[cfg(target_os = "macos")]
mod macos;
mod projection;
mod reader;
mod resources;
pub use resources::{ImageResolver, LinkTarget};

use std::{fs::File, io::Read, path::Path};

pub use elements::*;
use justmd_core::{
    document::DocumentSession,
    storage::{LineEnding, LoadedMarkdown, decode_markdown, supports_markdown_path},
};
pub use projection::{
    ALERT_NAMES, ALERT_TITLE, BLOCK_CODE, CODE, EMPHASIS, HIGHLIGHT, LINK, LIST_DEPTH_SHIFT, QUOTE,
    REFERENCE, STRIKE, STRONG, Span, UNDERLINE, alert, quote_depth,
};
pub use reader::Reader;

const FILE_LIMIT: u64 = 16 * 1024 * 1024;

pub struct Heading {
    pub title: String,
    pub id: String,
    pub level: u8,
    /// Start in the rendered text, in UTF-16 units.
    pub offset: usize,
    /// Start of the Markdown heading, including any opening markup.
    pub source_byte: usize,
    pub source_utf16: usize,
}

/// One immutable source snapshot and its native text projection. Both AppKit
/// and Windows consume UTF-16 offsets. Source byte zero follows any UTF-8 BOM.
pub struct ReadingDocument {
    page: Option<windowed::Page>,
    obsidian: bool,
    attachments: bool,
    pub(crate) session: DocumentSession,
    pub display: String,
    pub properties: Vec<Property>,
    /// Content fingerprint of the exact bytes read, including any UTF-8 BOM.
    pub revision: u64,
    pub spans: Vec<Span>,
    source_order: Vec<usize>,
    pub headings: Vec<Heading>,
    pub elements: Elements,
    root: std::path::PathBuf,
    source_len: usize,
}

fn read_snapshot(path: &Path) -> Result<(std::path::PathBuf, Vec<u8>, u64), String> {
    read_limited(path, FILE_LIMIT, |_| {})
}

fn read_error(error: std::io::Error) -> String {
    format!("无法读取文件（{error}）。")
}

fn size_error(limit: u64) -> String {
    format!("当前操作最多支持 {} MiB 的文档。", limit / 1024 / 1024)
}

fn open_checked(
    path: &Path,
    limit: u64,
) -> Result<(std::path::PathBuf, u64, std::io::Take<File>), String> {
    let invalid = "请选择 .md 或 .markdown 文件。";
    if !supports_markdown_path(path) {
        return Err(invalid.into());
    }
    let target = path.canonicalize().map_err(read_error)?;
    if !supports_markdown_path(&target) || !target.is_file() {
        return Err(invalid.into());
    }

    // Check the opened handle and bound the read even if the file grows.
    let file = File::open(&target).map_err(read_error)?;
    let metadata = file.metadata().map_err(read_error)?;
    if !metadata.is_file() {
        return Err(invalid.into());
    }
    if metadata.len() > limit {
        return Err(size_error(limit));
    }
    Ok((target, metadata.len(), file.take(limit + 1)))
}

fn read_limited(
    path: &Path,
    limit: u64,
    preview: impl FnOnce(&[u8]),
) -> Result<(std::path::PathBuf, Vec<u8>, u64), String> {
    let (target, len, mut input) = open_checked(path, limit)?;
    let mut bytes = Vec::with_capacity(len as usize + 1);
    if len >= windowed::THRESHOLD as u64 {
        input
            .by_ref()
            .take(16 * 1024)
            .read_to_end(&mut bytes)
            .map_err(read_error)?;
        preview(&bytes);
    }
    input.read_to_end(&mut bytes).map_err(read_error)?;
    if bytes.len() as u64 > limit {
        return Err(size_error(limit));
    }

    let rev = justmd_core::disk::content_revision(&bytes);
    Ok((target, bytes, rev))
}

impl ReadingDocument {
    pub fn bom(&self) -> bool {
        self.session.format.bom
    }

    pub fn format_label(&self) -> String {
        let format = &self.session.format;
        let encoding = if format.bom { "UTF-8 BOM" } else { "UTF-8" };
        let line = match format.line_ending {
            LineEnding::None => "",
            LineEnding::Lf => " · LF",
            LineEnding::Crlf => " · CRLF",
            LineEnding::Cr => " · CR",
            LineEnding::Mixed => " · 混合换行",
        };
        format!("{encoding}{line}")
    }

    pub fn open(path: &Path) -> Result<Self, String> {
        Self::open_with_attachments(path, false)
    }

    fn open_with_attachments(path: &Path, attachments: bool) -> Result<Self, String> {
        let (target, bytes, revision) = read_snapshot(path)?;
        let source = decode_markdown(bytes)?;
        Self::project(path, &target, source, revision, attachments)
    }

    fn project(
        path: &Path,
        target: &Path,
        source: LoadedMarkdown,
        revision: u64,
        attachments: bool,
    ) -> Result<Self, String> {
        let source_len = source.text.len();
        let base = projection::frontmatter_end(&source.text);
        let properties = metadata::read(&source.text[..base]);
        let session = DocumentSession::from_loaded(path.to_owned(), &source);
        let mut headings: Vec<_> = session
            .headings()
            .iter()
            .filter(|h| h.byte >= base)
            .filter_map(|h| {
                Some(Heading {
                    title: h.text.clone(),
                    id: h.id.clone(),
                    level: h.level,
                    offset: 0,
                    source_byte: h.byte,
                    source_utf16: session.byte_to_utf16(h.byte)?,
                })
            })
            .collect();
        if session.headings().first().is_some_and(|h| h.byte < base) {
            assign_visible_heading_ids(&mut headings);
        }
        let (display, spans, elements) =
            projection::with_headings(&source.text, attachments, base, &headings, false);
        let mut doc = Self {
            page: None,
            obsidian: false,
            attachments,
            revision,
            properties,
            session,
            display,
            spans,
            source_order: Vec::new(),
            headings: Vec::new(),
            elements,
            root: target.parent().ok_or("找不到文件夹。")?.to_owned(),
            source_len,
        };
        doc.index_source();
        for h in &mut headings {
            h.offset = doc.display_offset(h.source_byte).ok_or("标题定位失败。")?;
        }
        doc.headings = headings;
        Ok(doc)
    }

    pub fn path(&self) -> &Path {
        &self.session.path
    }

    pub fn source(&self) -> String {
        self.page
            .as_ref()
            .map_or_else(|| self.session.text(), |p| p.text().to_owned())
    }

    pub fn characters(&self) -> usize {
        self.page
            .as_ref()
            .map_or_else(|| self.session.characters(), |p| p.characters())
    }

    /// Same estimate as the desktop status capsule.
    pub fn reading_minutes(&self) -> usize {
        self.characters().div_ceil(350).max(1)
    }

    pub fn version(&self) -> u64 {
        self.session.version()
    }

    pub fn span_text(&self, span: &Span) -> &str {
        &self.display[span.display_bytes.clone()]
    }

    pub fn display_len(&self) -> usize {
        self.spans.last().map_or(0, |s| s.start + s.len)
    }

    /// A caret or selection start binds to the text on the right of markup.
    pub fn source_offset(&self, display_utf16: usize) -> Option<usize> {
        self.map_display(display_utf16, false)
    }

    /// The exclusive end of a nonempty selection binds to the left. Selecting
    /// just the bold word in **word** therefore excludes both delimiters.
    pub fn source_end_offset(&self, display_utf16: usize) -> Option<usize> {
        self.map_display(display_utf16, true)
    }

    fn map_display(&self, pos: usize, end: bool) -> Option<usize> {
        let i = self.spans.partition_point(|s| {
            let next = s.start + s.len;
            next < pos || (!end && next == pos)
        });
        let Some(span) = self.spans.get(i) else {
            return (pos == self.display_len()).then_some(self.source_len);
        };
        let delta = pos - span.start;
        if delta == span.len {
            return Some(span.source.end);
        }
        if span.aligned {
            let start = self.session.byte_to_utf16(span.source.start)?;
            self.session.utf16_to_byte(start + delta)
        } else {
            // A decoded entity, bullet or substituted line break occupies one
            // source range. Reject even a synthetic character's low surrogate.
            let unit = self.span_text(span).encode_utf16().nth(delta)?;
            (!(0xdc00..=0xdfff).contains(&unit)).then_some(span.source.start)
        }
    }

    /// Hidden markup snaps to the next visible boundary. Positions inside
    /// generated or normalized text snap to the start of that replacement.
    pub fn display_offset(&self, source_byte: usize) -> Option<usize> {
        if !self.session.is_byte_boundary(source_byte) {
            return None;
        }
        let Some(span) = self.source_span(source_byte, false) else {
            return Some(self.display_len());
        };
        if !span.aligned || source_byte <= span.source.start {
            return Some(span.start);
        }
        let delta = self.session.byte_to_utf16(source_byte)?
            - self.session.byte_to_utf16(span.source.start)?;
        Some(span.start + delta)
    }
}

// The shared index assigns IDs before the native reader filters YAML comments.
// Only when one was removed, repeat justmd_core::markdown's slug and collision
// rules over the visible headings, avoiding a second parse of the document.
fn assign_visible_heading_ids(headings: &mut [Heading]) {
    use std::collections::{HashMap, HashSet};
    let mut used = HashSet::new();
    let mut suffixes = HashMap::<String, usize>::new();
    for heading in headings {
        let mut slug: String = heading
            .title
            .trim()
            .chars()
            .flat_map(char::to_lowercase)
            .filter_map(|ch| match ch {
                '-' | '_' => Some(ch),
                ch if ch.is_alphanumeric() => Some(ch),
                ch if ch.is_whitespace() => Some('-'),
                _ => None,
            })
            .collect();
        if slug.is_empty() {
            slug.push_str("heading");
        }
        let suffix = suffixes.entry(slug.clone()).or_default();
        loop {
            let id = if *suffix == 0 {
                slug.clone()
            } else {
                format!("{slug}-{suffix}")
            };
            *suffix += 1;
            if used.insert(id.clone()) {
                heading.id = id;
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::projection::CODE;
    use super::*;
    use justmd_core::storage::LineEnding;
    use std::fs;

    #[test]
    fn metadata_comments_do_not_reserve_body_anchors() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("metadata.md");
        fs::write(&path,"---\n\n# Foo Bar\ntitle: x\n---\n# Foo Bar\n[跳转](#foo-bar)\n## Foo Bar\n## Foo Bar-1\n").unwrap();
        let doc = ReadingDocument::open(&path).unwrap();
        assert_eq!(doc.resolve_link("#foo-bar"), Ok(LinkTarget::Heading(0)));
        assert_eq!(doc.resolve_link("#foo-bar-1"), Ok(LinkTarget::Heading(1)));
        assert_eq!(doc.resolve_link("#foo-bar-1-1"), Ok(LinkTarget::Heading(2)));
    }

    #[test]
    fn metadata_comments_never_enter_outline() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("metadata.md");
        fs::write(&path, "---\n\n# 注释\ntitle: x\n---\n# 正文").unwrap();
        let doc = ReadingDocument::open(&path).unwrap();
        assert_eq!(doc.properties[0].value, "x");
        assert_eq!(doc.headings.len(), 1);
        assert_eq!(doc.headings[0].title, "正文");
    }

    #[test]
    fn native_attachments_round_trip_headings_crlf_emoji_and_fenced_source() {
        let source = "🧭 $E=mc^2$ 公式\r\n\r\n$$\r\n\\frac{1}{3}\r\n$$\r\n\r\n~~~mermaid\r\nflowchart LR\r\nA-->B\r\n~~~\r\n\r\n# 尾声\r\n";
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("figures.md");
        fs::write(&path, source).unwrap();
        let rendered = ReadingDocument::open_with_attachments(&path, true).unwrap();
        assert_eq!(rendered.elements.figures.len(), 3);
        assert_eq!(rendered.display.matches('\u{fffc}').count(), 3);
        assert_eq!(rendered.headings.len(), 1);
        assert!(rendered.display.ends_with("尾声\n"));
        assert_eq!(rendered.headings[0].offset, rendered.display_len() - 3);
        for fig in &rendered.elements.figures {
            let a = rendered.source_offset(fig.range.start).unwrap();
            let b = rendered.source_end_offset(fig.range.end).unwrap();
            if fig.kind == FigureKind::Mermaid {
                assert_eq!(&source[a..b], "~~~mermaid\r\nflowchart LR\r\nA-->B\r\n~~~");
            } else {
                assert_eq!(&source[a..b], fig.source);
            }
            assert_eq!(rendered.display_offset(a), Some(fig.range.start));
            assert_eq!(rendered.display_offset(b), Some(fig.range.end));
        }
        assert!(rendered.elements.code_blocks.is_empty());
        let selectable = ReadingDocument::open(&path).unwrap();
        assert_eq!(selectable.elements.figures.len(), 3);
        assert_eq!(selectable.elements.code_blocks.len(), 1);
        assert!(selectable.display.contains("$E=mc^2$"));
        let start = selectable.display[..selectable.display.find("frac").unwrap()]
            .encode_utf16()
            .count();
        assert_eq!(selectable.source_offset(start), source.find("frac"));
        assert_eq!(
            selectable.source_end_offset(start + 4),
            source.find("frac").map(|n| n + 4)
        );
        assert_eq!(selectable.source(), source);

        let eof = "结尾 $x^2$";
        fs::write(&path, eof).unwrap();
        let doc = ReadingDocument::open_with_attachments(&path, true).unwrap();
        let fig = &doc.elements.figures[0];
        assert_eq!(
            doc.to_display_end(eof.encode_utf16().count()),
            Some(fig.range.end)
        );
        assert_eq!(
            doc.to_display_end(eof.encode_utf16().count() - 1),
            Some(fig.range.end)
        );
    }

    fn open(source: &str) -> ReadingDocument {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.md");
        fs::write(&path, source).unwrap();
        ReadingDocument::open(&path).unwrap()
    }

    #[test]
    fn native_toc_and_repeated_notes_keep_real_source_positions() {
        let src = "---\ntitle: 海\n---\n[TOC]\n\n# 海岸\n\n第一次[^a]，第二次[^a]。\n\n## 海岸\n\n[^a]: 这里是脚注\n";
        let doc = open(src);
        assert_eq!(doc.source(), src);
        assert!(doc.display.starts_with("海岸\n  海岸\n海岸\n"));
        let links = &doc.elements.links;
        assert_eq!(links.len(), 6);
        for (i, link) in links.iter().take(2).enumerate() {
            assert_eq!(doc.resolve_link(&link.target), Ok(LinkTarget::Heading(i)));
            assert_eq!(doc.source_offset(link.range.start), src.find("[TOC]"));
        }
        for i in 0..2 {
            assert_eq!(
                doc.resolve_link(&links[2 + i].target),
                Ok(LinkTarget::Position(links[4].range.start))
            );
            assert_eq!(
                doc.resolve_link(&links[4 + i].target),
                Ok(LinkTarget::Position(links[2 + i].range.start))
            );
        }
        assert_eq!(doc.display_offset(src.find("[TOC]").unwrap()), Some(0));
        assert_eq!(
            doc.display_offset(src.find("## 海岸").unwrap()),
            Some(doc.headings[1].offset)
        );
        assert!(open("```\n[TOC]\n```\n\n# 文字").display.contains("[TOC]"));
    }

    #[test]
    fn status_counts_source_characters_without_whitespace() {
        let first = open(&format!("{}\r\n  🧭", "中".repeat(349)));
        assert_eq!((first.characters(), first.reading_minutes()), (350, 1));
        let second = open(&format!("{}\n  文", first.source()));
        assert_eq!((second.characters(), second.reading_minutes()), (351, 2));
        assert_eq!(open("").reading_minutes(), 1);
    }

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
        let doc = ReadingDocument::open(&path).unwrap();
        let session = &doc.session;
        let spans = doc
            .spans
            .iter()
            .map(|s| (doc.span_text(s).to_owned(), s.flags))
            .collect::<Vec<_>>();
        assert_eq!(doc.path(), path);
        assert_eq!(doc.version(), 0);
        assert!(session.format.bom);
        assert_eq!(session.format.line_ending, LineEnding::Crlf);
        assert_eq!(doc.source(), raw.trim_start_matches('\u{feff}'));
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
        assert_eq!(display, "标题 🧭\n强调 斜体 代码\n链接 \u{fffc}替代文字\n");
        assert_eq!(fs::read(path).unwrap(), raw.as_bytes());
    }

    #[test]
    fn repeated_formatted_headings_follow_their_source_anchors() {
        let source = "## **同名**\r\n\r\n前文 🧭\r\n\r\n## *同名*\r\n";
        let doc = open(source);
        assert_eq!(doc.display, "同名\n前文 🧭\n同名\n");
        assert_eq!(doc.headings.len(), 2);
        for (h, start, offset) in [
            (&doc.headings[0], 0, 0),
            (&doc.headings[1], source.rfind("##").unwrap(), 9),
        ] {
            assert_eq!(h.title, "同名");
            assert_eq!(h.level, 2);
            assert_eq!(h.source_byte, start);
            assert_eq!(h.source_utf16, source[..start].encode_utf16().count());
            assert_eq!(h.offset, offset);
            assert_eq!(doc.display_offset(start), Some(offset));
        }
    }

    #[test]
    fn native_selection_omits_delimiters_and_rejects_partial_scalars() {
        let source = "前 **茶🧭** 后 [标签](url) `代码` &amp; &#x1F9ED;";
        let doc = open(source);
        assert_eq!(doc.display, "前 茶🧭 后 标签 代码 & 🧭\n");
        for label in ["茶🧭", "标签", "代码"] {
            let start = doc.display[..doc.display.find(label).unwrap()]
                .encode_utf16()
                .count();
            let end = start + label.encode_utf16().count();
            let bytes = doc.source_offset(start).unwrap()..doc.source_end_offset(end).unwrap();
            assert_eq!(&source[bytes.clone()], label);
            assert_eq!(doc.display_offset(bytes.start), Some(start));
            assert_eq!(doc.display_offset(bytes.end), Some(end));
        }
        assert_eq!(doc.display_offset(source.find('🧭').unwrap() + 1), None);
        assert_eq!(doc.source_offset(4), None);
        assert_eq!(doc.source_offset(doc.display_len() - 2), None);
        assert_eq!(doc.source_offset(usize::MAX), None);
        assert_eq!(doc.display_offset(usize::MAX), None);
        let code = "` 行一\n行二🧭 `";
        let doc = open(code);
        assert_eq!(doc.display, "行一 行二🧭\n");
        assert_eq!(doc.source_offset(3), code.find("行二"));
        assert_eq!(doc.source_end_offset(7), code.rfind(' '));
    }

    #[test]
    fn crlf_code_generated_markers_and_empty_documents_have_valid_anchors() {
        let source = "~~~rust\r\n文\r\n字 🧭\r\n~~~\r\n\r\n- 一\r\n  - 二\r\n\r\n---\r\n";
        let doc = open(source);
        assert_eq!(doc.display, "文\n字 🧭\n•  一\n•  二\n────────\n");
        assert_eq!(
            doc.source_offset(1),
            Some(source.find('文').unwrap() + "文".len())
        );
        assert_eq!(doc.source_offset(2), source.find('字'));
        assert_eq!(doc.source_offset(8), source.find('-'));
        for s in [
            source,
            "",
            "[ref]: https://example.org",
            "> 1. 一\n> 2. 二\n",
            "* ### \r\n\t- 嵌套",
            "   indented\rline",
        ] {
            let doc = open(s);
            assert_eq!(doc.display_len(), doc.display.encode_utf16().count());
            assert!(
                doc.spans
                    .windows(2)
                    .all(|p| p[0].source.end <= p[1].source.start)
            );
            for (byte, _) in s.char_indices() {
                let display = doc.display_offset(byte).unwrap();
                assert!(s.is_char_boundary(doc.source_offset(display).unwrap()));
            }
            assert_eq!(doc.display_offset(s.len()), Some(doc.display_len()));
            assert_eq!(doc.source_offset(doc.display_len()), Some(s.len()));
        }
    }

    #[test]
    fn lists_code_and_table_rows_stay_separate() {
        let (display, spans, _) = projection::runs(
            "3. one\n4. two\n\n- item\n\n~~~rust\nlet x = 1;\n~~~\n\n| A | B |\n|---|---|\n| 左 | 右 |",
        );
        assert!(spans.iter().any(|s| s.flags == (CODE | BLOCK_CODE)
            && display[s.display_bytes.clone()].contains("let x")));
        assert_eq!(
            display,
            "3.  one\n4.  two\n•  item\nlet x = 1;\nA\tB\n左\t右\n"
        );
    }

    #[test]
    fn unsupported_files_emit_nothing() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["index.HTML", "old.htm", "note.txt"] {
            let path = dir.path().join(name);
            fs::write(&path, "<p>original</p>").unwrap();
            assert!(ReadingDocument::open(&path).is_err());
            assert_eq!(fs::read_to_string(&path).unwrap(), "<p>original</p>");
        }
        let path = dir.path().join("note.md");
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(dir.path().join("index.HTML"), &path).unwrap();
            assert!(ReadingDocument::open(&path).is_err());
            fs::remove_file(&path).unwrap();
        }
        fs::write(&path, [0xff]).unwrap();
        assert!(ReadingDocument::open(&path).is_err());
        File::create(&path)
            .unwrap()
            .set_len(FILE_LIMIT + 1)
            .unwrap();
        assert!(ReadingDocument::open(&path).is_err());
        assert!(ReadingDocument::open(dir.path()).is_err());
    }
}
