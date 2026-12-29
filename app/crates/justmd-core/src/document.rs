use std::{ops::Range, path::PathBuf};

use ropey::Rope;

pub use crate::markdown::{
    Block, BlockKind, Heading, InstantLayout, InstantPiece, PreviewAnchor, PreviewChunk,
};
use crate::{
    markdown::MarkdownIndex,
    storage::{DocumentFormat, LoadedMarkdown},
};

#[derive(Clone, Copy, serde::Deserialize)]
pub struct TextPoint {
    pub line: usize,
    pub column: usize,
}

#[derive(serde::Deserialize)]
pub struct TextEdit {
    pub from: TextPoint,
    pub to: TextPoint,
    pub insert: String,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewLayout {
    pub chunks: Vec<PreviewChunk>,
    pub anchors: Vec<PreviewAnchor>,
    pub first_html: String,
    pub table_frontmatter: String,
    pub frontmatter: String,
    pub obsidian: bool,
}

#[derive(serde::Serialize)]
pub struct TableInsertion {
    index: usize,
    frontmatter: String,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TableSource {
    pub first_line: usize,
    pub last_line: usize,
    pub source: String,
    pub frontmatter: String,
    pub obsidian: bool,
}

pub struct DocumentSession {
    pub path: PathBuf,
    pub format: DocumentFormat,
    version: u64,
    characters: usize,
    text: Rope,
    markdown: MarkdownIndex,
}

impl DocumentSession {
    pub fn new(path: PathBuf, file: LoadedMarkdown) -> Self {
        Self::from_loaded(path, &file)
    }

    /// Keep the decoded source available for native projection without
    /// cloning it or materializing the rope a second time.
    pub fn from_loaded(path: PathBuf, file: &LoadedMarkdown) -> Self {
        Self {
            path,
            format: file.format,
            version: 0,
            characters: file.text.chars().filter(|ch| !ch.is_whitespace()).count(),
            text: Rope::from_str(&file.text),
            markdown: MarkdownIndex::parse(&file.text),
        }
    }

    pub fn version(&self) -> u64 {
        self.version
    }

    pub fn characters(&self) -> usize {
        self.characters
    }

    pub fn save_buffer(&self) -> crate::disk::SaveBuffer {
        crate::disk::SaveBuffer {
            text: self.text.clone(),
            bom: self.format.bom,
            obsidian: self.markdown.obsidian,
        }
    }

    pub fn replace_from_disk(&mut self, file: LoadedMarkdown) {
        let version = self.version + 1;
        let obsidian = self.markdown.obsidian;
        *self = Self::new(self.path.clone(), file);
        self.set_obsidian(obsidian);
        self.version = version;
    }

    pub fn set_obsidian(&mut self, enabled: bool) {
        if self.markdown.obsidian != enabled {
            self.markdown = MarkdownIndex::with_obsidian(&self.text.to_string(), enabled);
        }
    }

    pub fn text(&self) -> String {
        self.text.to_string()
    }

    /// True for UTF-8 scalar boundaries, including the end of the source.
    pub fn is_byte_boundary(&self, byte: usize) -> bool {
        byte == self.text.len_bytes() || self.text.get_byte(byte).is_some_and(|b| b & 0xc0 != 0x80)
    }

    /// Absolute UTF-16 positions used by native text views. Keep both units
    /// of CRLF and reject the interior of a UTF-8 scalar or surrogate pair.
    pub fn byte_to_utf16(&self, byte: usize) -> Option<usize> {
        self.is_byte_boundary(byte)
            .then(|| self.text.char_to_utf16_cu(self.text.byte_to_char(byte)))
    }

    pub fn utf16_to_byte(&self, offset: usize) -> Option<usize> {
        let ch = self.text.try_utf16_cu_to_char(offset).ok()?;
        (self.text.char_to_utf16_cu(ch) == offset).then(|| self.text.char_to_byte(ch))
    }

    pub fn line_byte_offset(&self, line: usize) -> Option<usize> {
        let index = line.checked_sub(1)?;
        (index < self.text.len_lines()).then(|| self.text.line_to_byte(index))
    }

    pub fn blocks(&self) -> &[Block] {
        &self.markdown.blocks
    }

    pub fn headings(&self) -> &[Heading] {
        &self.markdown.headings
    }

    pub fn outline(&self) -> Vec<PreviewAnchor> {
        self.markdown.anchors(&self.text)
    }

    pub fn preview_layout(&self) -> PreviewLayout {
        let frontmatter = self.frontmatter();
        PreviewLayout {
            chunks: self.markdown.preview_chunks(&self.text),
            anchors: self.outline(),
            first_html: self.render_chunk(0).unwrap_or_default(),
            table_frontmatter: if self.markdown.tables.is_empty() {
                String::new()
            } else {
                frontmatter.clone()
            },
            frontmatter,
            obsidian: self.markdown.obsidian,
        }
    }

    fn frontmatter(&self) -> String {
        self.markdown
            .blocks
            .first()
            .filter(|block| block.metadata)
            .map(|block| self.text.byte_slice(block.bytes.clone()).to_string())
            .unwrap_or_default()
    }

    pub fn table_insertion(&self, edit: &TextEdit, line: usize) -> Result<TableInsertion, String> {
        let start = self.point_to_char(edit.from).ok_or("表格插入起点无效。")?;
        let end = self.point_to_char(edit.to).ok_or("表格插入终点无效。")?;
        if start > end || edit.insert.contains('\r') {
            return Err("表格插入范围无效。".into());
        }
        let mut text = self.text.clone();
        text.remove(start..end);
        text.insert(
            start,
            &edit
                .insert
                .replace('\n', self.format.inserted_line_ending()),
        );
        let parsed = MarkdownIndex::with_obsidian(&text.to_string(), self.markdown.obsidian);
        let index = parsed
            .tables
            .iter()
            .position(|table| text.byte_to_line(table.start) + 1 == line)
            .filter(|_| parsed.tables.len() == self.markdown.tables.len() + 1)
            .ok_or("无法在这里插入独立表格，请在正文或空行中重试。")?;
        for (old, new) in self.markdown.tables.iter().zip(
            parsed
                .tables
                .iter()
                .enumerate()
                .filter_map(|(position, table)| (position != index).then_some(table)),
        ) {
            if self.text.byte_slice(old.clone()).to_string().trim_end()
                != text.byte_slice(new.clone()).to_string().trim_end()
            {
                return Err("插入表格会改变现有表格，请在正文或空行中重试。".into());
            }
        }
        Ok(TableInsertion {
            index,
            frontmatter: self.frontmatter(),
        })
    }

    pub fn table_source(&self, index: usize) -> Option<TableSource> {
        let bytes = self.markdown.tables.get(index)?;
        let first = self.text.byte_to_line(bytes.start);
        let last = self.text.byte_to_line(bytes.end.saturating_sub(1));
        let start = self.text.line_to_byte(first);
        let end = self.text.line_to_byte(last + 1);
        Some(TableSource {
            first_line: first + 1,
            last_line: last + 1,
            source: self.text.byte_slice(start..end).to_string(),
            frontmatter: self.frontmatter(),
            obsidian: self.markdown.obsidian,
        })
    }

    pub fn render_search_html(&self) -> String {
        self.markdown.render_entire(&self.text, true, &mut |_| None)
    }

    pub fn render_chunk(&self, chunk: usize) -> Option<String> {
        self.markdown.render(&self.text, chunk)
    }

    pub fn chunk_count(&self) -> usize {
        self.markdown.chunk_count()
    }

    pub fn instant_layout(&self) -> InstantLayout {
        let mut layout = self.markdown.instant_layout(&self.text);
        layout.frontmatter = self.frontmatter();
        layout
    }

    pub fn instant_pieces(
        &self,
        first_line: usize,
        end_line: Option<usize>,
    ) -> Option<Vec<InstantPiece>> {
        let from = self.line_byte_offset(first_line)?;
        let to = match end_line {
            Some(line) => self.line_byte_offset(line)?,
            None => self.text.len_bytes(),
        };
        (from <= to).then(|| self.markdown.instant_pieces(&self.text, from..to))
    }

    pub fn apply_edits(&mut self, version: u64, edits: Vec<TextEdit>) -> Result<u64, String> {
        if self.version != version {
            return Err("文档版本已更新，无法提交当前修改。".into());
        }

        let mut prepared = Vec::with_capacity(edits.len());
        let mut previous_end = 0;
        for edit in edits {
            if edit.insert.contains('\r') {
                return Err("编辑补丁须使用 LF 分行。".into());
            }
            let start = self.point_to_char(edit.from).ok_or("修改起点无效。")?;
            let end = self.point_to_char(edit.to).ok_or("修改终点无效。")?;
            if start > end || start < previous_end {
                return Err("修改范围重叠或顺序无效。".into());
            }
            previous_end = end;
            if start != end || !edit.insert.is_empty() {
                let insert = edit
                    .insert
                    .replace('\n', self.format.inserted_line_ending());
                prepared.push(PreparedEdit {
                    chars: start..end,
                    insert,
                    single_line: edit.from.line == edit.to.line,
                });
            }
        }
        let (Some(first), Some(last)) = (prepared.first(), prepared.last()) else {
            return Ok(version);
        };

        let span =
            self.text.char_to_byte(first.chars.start)..self.text.char_to_byte(last.chars.end);
        let can_update_locally = prepared
            .iter()
            .all(|edit| edit.single_line && !edit.insert.contains(['\r', '\n']));
        let local_edit = if can_update_locally {
            let delta = prepared
                .iter()
                .map(|edit| {
                    let removed = self.text.char_to_byte(edit.chars.end)
                        - self.text.char_to_byte(edit.chars.start);
                    edit.insert.len() as isize - removed as isize
                })
                .sum();
            self.markdown.local_edit(span, delta, self.text.len_bytes())
        } else {
            None
        };

        let mut adjusted_boundary = false;
        for mut edit in prepared.into_iter().rev() {
            let start = edit.chars.start;
            let left_cr = start
                .checked_sub(1)
                .and_then(|index| self.text.get_char(index))
                == Some('\r');
            let right_lf = self.text.get_char(edit.chars.end) == Some('\n');
            // At a splice, an existing standalone CR and a new adjacent LF were two logical lines.
            if edit.insert.is_empty() && left_cr && right_lf {
                edit.insert.push('\r');
                adjusted_boundary = true;
            } else {
                if left_cr && edit.insert.starts_with('\n') {
                    edit.insert.insert(0, '\r');
                    adjusted_boundary = true;
                }
                if right_lf && edit.insert.ends_with('\r') {
                    edit.insert.push('\r');
                    adjusted_boundary = true;
                }
            }
            self.characters -= self
                .text
                .slice(edit.chars.clone())
                .chars()
                .filter(|ch| !ch.is_whitespace())
                .count();
            self.characters += edit.insert.chars().filter(|ch| !ch.is_whitespace()).count();
            self.text.remove(edit.chars);
            self.text.insert(start, &edit.insert);
        }
        if adjusted_boundary
            || !local_edit.is_some_and(|edit| self.markdown.update_block(&self.text, edit))
        {
            self.markdown =
                MarkdownIndex::with_obsidian(&self.text.to_string(), self.markdown.obsidian);
        }
        self.version += 1;
        Ok(self.version)
    }

    fn point_to_char(&self, point: TextPoint) -> Option<usize> {
        let index = point.line.checked_sub(1)?;
        let line = self.text.get_line(index)?;
        let length = line.len_chars();
        let content_length = match line.get_char(length.saturating_sub(1)) {
            Some('\n') if length > 1 && line.get_char(length - 2) == Some('\r') => length - 2,
            Some('\r' | '\n') => length - 1,
            _ => length,
        };
        let content = line.slice(..content_length);
        let ch = content.try_utf16_cu_to_char(point.column).ok()?;
        (content.char_to_utf16_cu(ch) == point.column).then(|| self.text.line_to_char(index) + ch)
    }
}

struct PreparedEdit {
    chars: Range<usize>,
    insert: String,
    single_line: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::decode_markdown;

    fn open(text: &str) -> DocumentSession {
        DocumentSession::new(
            "sample.markdown".into(),
            decode_markdown(text.as_bytes().to_vec()).unwrap(),
        )
    }

    #[test]
    fn native_offsets_roundtrip_across_utf8_utf16_crlf_and_edits() {
        let mut doc = open("中🧭\r\nCafe\u{301}\n");
        for version in 0..2 {
            let source = doc.text();
            for i in 0..=source.len() {
                assert_eq!(doc.is_byte_boundary(i), source.is_char_boundary(i));
                if let Some(prefix) = source.get(..i) {
                    let pos = prefix.encode_utf16().count();
                    assert_eq!(doc.byte_to_utf16(i), Some(pos));
                    assert_eq!(doc.utf16_to_byte(pos), Some(i));
                } else {
                    assert_eq!(doc.byte_to_utf16(i), None);
                }
            }
            assert_eq!(doc.utf16_to_byte(2), None);
            assert_eq!(doc.utf16_to_byte(source.encode_utf16().count() + 1), None);
            assert_eq!(doc.byte_to_utf16(source.len() + 1), None);
            if version == 0 {
                doc.apply_edits(0, vec![edit(2, 0, 4, "茶🌱")]).unwrap();
            }
        }
    }

    fn edit(line: usize, from: usize, to: usize, insert: &str) -> TextEdit {
        TextEdit {
            from: TextPoint { line, column: from },
            to: TextPoint { line, column: to },
            insert: insert.into(),
        }
    }

    #[test]
    fn utf16_patches_preserve_crlf_and_update_indexes() {
        let mut document = open("\u{feff}# 甲😀乙\r\n\r\n段落。\r\n\r\n## 后续\r\n");
        let suffix = document.headings()[1].byte;
        assert_eq!(document.line_byte_offset(3), Some("# 甲😀乙\r\n\r\n".len()));
        assert_eq!(document.blocks()[0].kind, BlockKind::Heading);
        assert!(
            document
                .apply_edits(0, vec![edit(1, 4, 5, "无效")])
                .is_err()
        );
        assert!(
            document
                .apply_edits(0, vec![edit(1, 3, 5, "ok"), edit(20, 0, 0, "无效")])
                .is_err()
        );
        assert_eq!(document.version(), 0);
        assert_eq!(
            document.apply_edits(0, vec![edit(1, 3, 5, "ok")]).unwrap(),
            1
        );
        assert_eq!(document.headings()[0].text, "甲ok乙");
        assert_eq!(document.headings()[1].byte, suffix - 2);
        assert!(
            document
                .apply_edits(0, vec![edit(3, 0, 0, "旧补丁")])
                .is_err()
        );
        document
            .apply_edits(1, vec![edit(3, 2, 2, "\n下一行")])
            .unwrap();
        assert_eq!(
            document.text(),
            "# 甲ok乙\r\n\r\n段落\r\n下一行。\r\n\r\n## 后续\r\n"
        );
        assert!(document.format.bom);
        assert!(document.render_chunk(0).unwrap().contains("甲ok乙"));
    }

    #[test]
    fn mixed_separators_remain_distinct_at_an_edit_boundary() {
        let mut document = open("一\n二\r删除\n三");
        document.apply_edits(0, vec![edit(3, 0, 2, "")]).unwrap();
        assert_eq!(document.text(), "一\n二\r\r\n三");
        assert_eq!(document.line_byte_offset(4), Some("一\n二\r\r\n".len()));
    }

    #[test]
    fn editing_at_an_adjacent_block_reclassifies_both_blocks() {
        let mut document = open("paragraph\n# heading\n");
        document.apply_edits(0, vec![edit(2, 0, 0, "x")]).unwrap();
        assert!(document.headings().is_empty());
        assert_eq!(document.blocks().len(), 1);
        assert!(document.render_chunk(0).unwrap().contains("x# heading"));
    }

    #[test]
    fn preview_keeps_link_references_and_escapes_raw_html() {
        let text = format!(
            "# 标题\n\n[外链][REF]\n\n<script>alert(1)</script>\n\n[无效](javascript:alert)\n\n{}\n\n[ref]: https://example.org/path\n",
            "长段落\n\n".repeat(1_500)
        );
        let document = open(&text);
        let preview = document.preview_layout();
        assert!(preview.chunks.len() > 1);
        assert!(
            preview
                .first_html
                .contains("href=\"https://example.org/path\"")
        );
        assert!(preview.first_html.contains("id=\"标题\""));
        assert!(preview.first_html.contains("&lt;script&gt;"));
        assert!(!preview.first_html.contains("href=\"javascript:"));
    }

    #[test]
    fn math_directory_and_alerts_render_without_changing_markdown() {
        let input = "# 同名\r\n\r\n[TOC]\r\n\r\n中😀 $E = mc^2$。\r\n\r\n$$\r\n\\int_0^1 x^2\\,\\mathrm{d}x = \\frac{1}{3}\r\n$$\r\n\r\n`$literal$`\r\n\r\n> [!TIP]\r\n> 保留正文\r\n\r\n## 同名\r\n";
        let document = open(input);
        let html = document.render_chunk(0).unwrap();
        assert!(html.contains("class=\"document-toc\""));
        assert!(html.contains("href=\"#同名-1\""));
        assert!(html.contains("data-md-edit=\"5:4:5:14\""), "{html}");
        assert_eq!(html.matches("<math ").count(), 2);
        assert!(html.contains("<mfrac>"));
        assert!(html.contains("<code>$literal$</code>"));
        assert!(html.contains("markdown-alert-tip"));
        let pieces = document.instant_pieces(1, None).unwrap();
        assert!(pieces.iter().any(|piece| {
            piece.raw.contains("中😀")
                && piece.kind == crate::markdown::InstantKind::Editable
                && piece
                    .html
                    .as_deref()
                    .is_some_and(|html| html.contains("<math "))
        }));
        assert!(
            document
                .save_buffer()
                .render_html(|_| None)
                .contains("<mfrac>")
        );
        assert_eq!(document.text(), input);
    }

    #[test]
    fn wiki_table_aliases_are_gated_and_keep_original_source_ranges() {
        let input = "| [[Link|别名]] | 值 |\r\n| --- | --- |\r\n| [[Link|显示]] | $a^2$ |\r\n\r\n# Later\r\n";
        let mut doc = open(input);
        assert!(doc.table_source(0).is_none());
        doc.set_obsidian(true);
        let table = doc.table_source(0).unwrap();
        assert_eq!(table.first_line, 1);
        assert_eq!(table.last_line, 3);
        assert!(table.source.contains("[[Link|显示]]"));
        let preview = doc.preview_layout();
        assert!(preview.first_html.contains("<th>[[Link|别名]]</th>"));
        assert!(preview.first_html.contains("<td>[[Link|显示]]</td>"));
        assert!(preview.first_html.contains("data-md-edit=\"3:16:3:21\""));
        assert_eq!(preview.anchors[0].line, 5);
        assert!(
            doc.save_buffer()
                .render_html(|_| None)
                .contains("<td>[[Link|显示]]</td>")
        );
        doc.set_obsidian(false);
        assert!(doc.table_source(0).is_none());
        assert_eq!(doc.text(), input);
    }

    #[test]
    fn footnotes_keep_the_same_numbers_and_round_trip_links_across_chunks() {
        let definition_first = open("[^one]: 第一条定义。\n\n正文引用[^one]。\n");
        assert!(definition_first.preview_layout().frontmatter.is_empty());
        assert!(definition_first.instant_layout().frontmatter.is_empty());
        let input = format!(
            "# 标题\n\n首个引用[^two]，另一次[^two]，然后[^one]。\n\n{}\n\n[^one]: 第一条定义。\n\n[^two]: 第二条**定义**。\n",
            "间隔段落\n\n".repeat(700)
        );
        let document = open(&input);
        let layout = document.preview_layout();
        assert!(layout.chunks.len() > 1);
        assert!(layout.first_html.contains("id=\"justmd:ref:1:2\""));
        assert!(layout.first_html.contains("href=\"#justmd:note:2\""));
        let last = document.render_chunk(layout.chunks.len() - 1).unwrap();
        assert_eq!(last.matches("class=\"document-footnotes\"").count(), 1);
        assert!(last.find("第二条").unwrap() < last.find("第一条").unwrap());
        assert!(last.contains("href=\"#justmd:ref:1:2\""));
        assert_eq!(document.text(), input);
    }

    #[test]
    fn a_table_inside_a_list_does_not_protect_the_list_text() {
        let source = "1. 第一项\n\n2. 第二项\n\n   | 表头 | 值 |\n   | :--- | ---: |\n   | ~~甲~~ | 乙 |\n\n   表后说明\n\n3. 第三项\n";
        let document = open(source);
        let pieces = document.instant_pieces(1, None).unwrap();
        assert_eq!(pieces[0].kind, crate::markdown::InstantKind::Editable);
        assert_eq!(pieces[0].nested_tables, 1);
        assert_eq!(pieces[0].raw, source);
        let html = pieces[0].html.as_deref().unwrap();
        assert!(html.contains("<table data-md-table=\"0\">"));
        assert!(html.contains("<p>表后说明</p>"));
    }

    #[test]
    fn table_insertion_finds_the_new_ordinal_and_rejects_replacing_an_old_table() {
        let document =
            open("---\r\ntitle: Keep\r\n---\r\n\r\nIntro\r\n\r\n| A |\r\n| --- |\r\n| kept |\r\n");
        let patch = edit(6, 0, 0, "| A |\n| --- |\n| new |\n\n");
        let planned = document.table_insertion(&patch, 6).unwrap();
        assert_eq!(planned.index, 0);
        assert_eq!(planned.frontmatter, "---\r\ntitle: Keep\r\n---");
        assert_eq!(document.version(), 0);
        assert!(document.table_source(0).unwrap().source.contains("kept"));
        assert!(
            document
                .table_insertion(&edit(7, 0, 5, "| B |"), 7)
                .is_err()
        );
    }

    #[test]
    fn table_ordinals_survive_local_edits_and_joint_schema_patches() {
        let mut document = open(
            "\u{feff}---\r\ntitle: 保留\r\n---\r\n\r\n# 标题\r\n\r\n| 状态 |\r\n| --- |\r\n| 待办 |\r\n\r\n> | B |\r\n> | --- |\r\n> | C |\r\n",
        );
        assert!(
            document
                .preview_layout()
                .first_html
                .contains("data-md-table=\"1\"")
        );
        assert!(
            document
                .preview_layout()
                .table_frontmatter
                .contains("title: 保留")
        );
        assert_eq!(
            document.table_source(1).unwrap().source,
            "> | B |\r\n> | --- |\r\n> | C |\r\n"
        );
        document
            .apply_edits(0, vec![edit(5, 2, 4, "更长的标题")])
            .unwrap();
        assert_eq!(document.table_source(0).unwrap().first_line, 7);
        document
            .apply_edits(
                1,
                vec![
                    edit(
                        3,
                        0,
                        0,
                        "litemark_tables:\n  0:\n    columns: { 状态: { type: single_select } }\n",
                    ),
                    edit(9, 2, 4, "完成"),
                ],
            )
            .unwrap();
        let raw = document.text();
        assert!(raw.contains("title: 保留\r\nlitemark_tables:\r\n"));
        assert!(raw.contains("| 完成 |\r\n\r\n> | B |"));
        assert_eq!(document.table_source(1).unwrap().first_line, 14);
        assert!(document.format.bom);
    }

    #[test]
    fn task_lists_are_editable_in_instant_view() {
        let raw = "- [ ] **待办**，emoji 😀\r\n  1. [X] 嵌套\r\n- 普通项\r\n";
        let mut document = open(raw);
        let pieces = document.instant_pieces(1, None).unwrap();
        assert_eq!(pieces[0].kind, crate::markdown::InstantKind::Editable);
        assert_eq!(pieces[0].raw, raw.replace("\r\n", "\n"));
        let preview = document.preview_layout().first_html;
        assert!(preview.contains("type=\"checkbox\""));
        assert!(preview.contains("disabled"));
        document
            .apply_edits(
                0,
                vec![TextEdit {
                    from: TextPoint { line: 1, column: 3 },
                    to: TextPoint { line: 1, column: 4 },
                    insert: "x".into(),
                }],
            )
            .unwrap();
        assert_eq!(document.text(), raw.replacen("[ ]", "[x]", 1));
    }

    #[test]
    fn instant_pages_keep_metadata_tables_reference_definitions_and_exact_ranges() {
        let text = format!(
            "\u{feff}---\r\ntitle: 私有 😀\r\n---\r\n\r\n# 标题\r\n\r\n| A | B |\r\n| --- | --- |\r\n| 甲 | 乙 |\r\n\r\n{}\r\n[ref]: https://example.org\r\n",
            "长段落\r\n\r\n".repeat(700)
        );
        let mut document = open(&text);
        let layout = document.instant_layout();
        assert!(layout.pages.len() > 1);
        assert_eq!(layout.references[0].label, "ref");
        let pieces: Vec<_> = layout
            .pages
            .iter()
            .flat_map(|page| {
                document
                    .instant_pieces(page.first_line, page.end_line)
                    .unwrap()
            })
            .collect();
        let raw: String = pieces.iter().map(|piece| piece.raw.as_str()).collect();
        assert_eq!(
            raw,
            text.trim_start_matches('\u{feff}').replace("\r\n", "\n")
        );
        assert!(
            pieces
                .iter()
                .any(|piece| piece.kind == crate::markdown::InstantKind::Readonly
                    && piece.raw.contains("| 甲 | 乙 |"))
        );
        assert!(
            pieces
                .iter()
                .filter(|piece| piece.kind == crate::markdown::InstantKind::Hidden)
                .count()
                >= 2
        );
        document
            .apply_edits(0, vec![edit(5, 2, 4, "新标题")])
            .unwrap();
        let anchors = document.preview_layout().anchors;
        assert_eq!(
            (&*anchors[0].title, anchors[0].level, anchors[0].line),
            ("新标题", 1, 5)
        );
    }
}
