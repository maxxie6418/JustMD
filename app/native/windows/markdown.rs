//! RichEdit keeps one UTF-16 character per table separator and image marker.
//! The resulting text positions are also the shared reader positions.
use justmd_native::{ColumnKind, Elements, Figure, Table};
use std::ops::Range;

pub enum Target<'a> {
    Link(&'a str),
    Image(&'a str),
    Figure(&'a Figure),
}

pub fn target_at(elements: &Elements, pos: usize) -> Option<Target<'_>> {
    // A linked image follows its surrounding Markdown link.
    if let Some(link) = elements.links.iter().find(|l| l.range.contains(&pos)) {
        return Some(Target::Link(&link.target));
    }
    if let Some(figure) = elements.figures.iter().find(|f| f.range.contains(&pos)) {
        return Some(Target::Figure(figure));
    }
    elements
        .images
        .iter()
        .find(|image| image.range.contains(&pos))
        .map(|image| Target::Image(&image.target))
}

pub fn code_at(elements: &Elements, pos: usize) -> Option<&str> {
    elements
        .code_blocks
        .iter()
        .find(|block| block.range.contains(&pos))
        .map(|block| block.text.as_str())
}

// The editor hashes UTF-16 code units as signed 32-bit integers. Leave the
// commas and surrounding spaces out of the paint ranges, not the text.
pub fn tags(cell: &[u16], multi: bool) -> impl Iterator<Item = (Range<usize>, usize)> + '_ {
    let mut offset = 0;
    cell.split(move |&unit| multi && unit == b',' as u16)
        .filter_map(move |part| {
            let start = offset;
            offset += part.len() + 1;
            let visible =
                |&unit: &u16| !char::from_u32(unit as u32).is_some_and(char::is_whitespace);
            let left = part.iter().position(visible)?;
            let right = part.iter().rposition(visible)? + 1;
            let hash = part[left..right].iter().fold(0_i32, |hash, &unit| {
                hash.wrapping_mul(31).wrapping_add(i32::from(unit))
            });
            Some((
                start + left..start + right,
                hash.unsigned_abs() as usize % 5,
            ))
        })
}

// Estimate the widest line in the same CSS pixels as schema widths. Bound the
// sample so one long URL cannot consume all the room in a five-column table.
fn cell_width(text: &[u16], kind: ColumnKind, enhanced: bool) -> u32 {
    let mut widest = 0;
    let mut line = 0;
    for ch in char::decode_utf16(text.iter().copied().take(256)).flatten() {
        if ch == '\u{b}' {
            widest = widest.max(line);
            line = 0;
            continue;
        }
        line += match ch {
            '\u{0300}'..='\u{036f}' | '\u{200d}' | '\u{fe0f}' => 0,
            '\u{2e80}'.. => 12,
            _ if kind == ColumnKind::Date => 7,
            ',' if kind == ColumnKind::Multi => 20,
            'i' | 'l' | '!' | ' ' | '.' | ':' | ',' | '|' => 4,
            'M' | 'W' | 'm' | 'w' => 10,
            _ => 7,
        };
    }
    let width = widest.max(line);
    // Use a little extra room for tags and URL columns as in the prototype.
    let content = match kind {
        ColumnKind::Single | ColumnKind::Multi => width + 16,
        ColumnKind::Url => (width + 8).min(176),
        _ if !enhanced => width * 14 / 12,
        _ => width,
    };
    // The two cell insets are added once during tab layout.
    content.clamp(24, 296)
}

pub struct Grid {
    pub range: Range<usize>,
    pub header: Range<usize>,
    pub enhanced: bool,
    columns: Vec<(u32, u8)>,
    separators: Vec<usize>,
}

impl Grid {
    pub fn measure(table: &Table, text: &[u16]) -> Option<Self> {
        // Windows PARAFORMAT holds at most 32 explicit stops. Wider tables
        // retain the remaining cells at the control's default tab interval.
        let columns = table.columns.min(33);
        let enhanced = table.kinds.iter().any(|&k| k != ColumnKind::Text)
            || table.widths.iter().any(|&w| w != 0);
        let mut widths = vec![24; columns];
        for row in table.cells.chunks(table.columns.max(1)).take(128) {
            for ((cell, width), &kind) in row.iter().zip(&mut widths).zip(&table.kinds) {
                let content = text.get(cell.start..cell.end.checked_sub(1)?)?;
                *width = (*width).max(cell_width(content, kind, enhanced));
            }
        }
        for (weight, &pixels) in widths.iter_mut().zip(&table.widths) {
            if pixels > 0 {
                *weight = u32::from(pixels.clamp(72, 560));
            }
        }
        let end = table.cells.get(table.columns.checked_sub(1)?)?.end;
        // A RichEdit column beyond stop 32 is entirely controlled by the
        // default tab interval. Do not guess its boundaries.
        let separators = if columns == table.columns && columns > 1 {
            table
                .cells
                .chunks_exact(columns)
                .flat_map(|row| row[..columns - 1].iter().map(|cell| cell.end - 1))
                .collect()
        } else {
            Vec::new()
        };
        Some(Self {
            range: table.range.clone(),
            header: table.range.start..end,
            enhanced,
            separators,
            columns: widths
                .into_iter()
                .zip(table.alignments.iter().copied())
                .collect(),
        })
    }

    pub fn inset(&self, twips: u32) -> u32 {
        // 12 px on each side at 96 dpi. Reduce this on narrow pages.
        (twips / self.columns.len().max(1) as u32 / 4).clamp(30, 180)
    }

    pub fn tabs(&self, twips: u32, stops: &mut [u32; 32]) -> i16 {
        self.layout(twips, stops, &mut [0; 32])
    }

    fn layout(&self, twips: u32, stops: &mut [u32; 32], edges: &mut [u32; 32]) -> i16 {
        let count = self.columns.len().saturating_sub(1);
        if count == 0 {
            return 0;
        }
        let total: u32 = self.columns.iter().map(|(n, _)| n).sum();
        // Give each column a minimum gutter so a right-aligned cell
        // cannot move its stop to the left of the previous one.
        let inset = self.inset(twips);
        let distributable = twips.saturating_sub((count + 1) as u32 * 2 * inset);
        let share = |weight| 2 * inset + weight * distributable / total;
        let mut end = share(self.columns[0].0);
        for (index, (&(weight, align), stop)) in self.columns[1..].iter().zip(stops).enumerate() {
            let x = end;
            edges[index] = x;
            end += share(weight);
            // High byte specifies RichEdit's left/center/right tab alignment.
            *stop = match align {
                1 => ((x + end) / 2) | (1 << 24),
                2 => (end - inset) | (2 << 24),
                _ => x + inset,
            };
        }
        count as i16
    }

    // Return only visible separator offsets and the intended boundary in
    // pre-zoom twips. A centered/right-aligned tab stop is NOT the boundary.
    pub fn dividers(
        &self,
        visible: Range<usize>,
        twips: u32,
    ) -> impl Iterator<Item = (usize, u32)> + '_ {
        let mut edges = [0; 32];
        let count = self.layout(twips, &mut [0; 32], &mut edges).max(1) as usize;
        let start = self.separators.partition_point(|&pos| pos < visible.start);
        self.separators[start..]
            .iter()
            .take_while(move |&&pos| pos < visible.end)
            .enumerate()
            .map(move |(i, &pos)| (pos, edges[(i + start) % count]))
    }
}

/// Only paint within an actual horizontal tab gap on one visual line.
pub fn fits_gap(before: (i32, i32), after: (i32, i32), x: i32) -> bool {
    before.1 == after.1 && before.0.saturating_add(3) <= x && x <= after.0.saturating_sub(3)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::offsets::Offsets;
    use justmd_native::ReadingDocument;
    use std::fs;

    #[test]
    fn tag_paint_ranges_preserve_delimiters_and_hash_utf16_as_in_the_editor() {
        let text = " UI, 🧭, , Notion风 ".encode_utf16().collect::<Vec<_>>();
        assert_eq!(
            tags(&text, true).collect::<Vec<_>>(),
            vec![(1..3, 3), (5..7, 1), (11..18, 3)]
        );
        assert_eq!(tags(&text, false).next().unwrap().0, 1..18);
        assert_eq!(tags(&[], true).count(), 0);
    }

    #[test]
    fn content_width_respects_line_breaks_and_compact_column_types() {
        let width = |s: &str, kind, enhanced| {
            cell_width(&s.encode_utf16().collect::<Vec<_>>(), kind, enhanced)
        };
        assert_eq!(width("海水\u{b}砂砾", ColumnKind::Text, true), 24);
        assert_eq!(width("海水🧭", ColumnKind::Text, false), 42);
        assert_eq!(width("2026-12-03", ColumnKind::Date, true), 70);
        assert_eq!(width(&"x".repeat(300), ColumnKind::Url, true), 176);
    }

    #[test]
    fn prototype_columns_are_content_weighted_and_keep_order_on_resize() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("columns.md");
        let sample = concat!(
            "---\nlitemark_tables:\n  0:\n    columns:\n",
            "      状态: {type: single_select}\n      特性标签: {type: multi_select}\n",
            "      更新日期: {type: date}\n      参考链接: {type: url}\n---\n",
            "| 模块 | 状态 | 特性标签 | 更新日期 | 参考链接 |\n",
            "| --- | :---: | --- | :---: | --- |\n",
            "| 表格列属性 | 拓展中 | Notion风, YAML隐藏, P0 | 2026-12-03 | https://www.notion.so |\n",
            "| 大纲双模式 | 已就绪 | UI, 大纲双态 | 2026-12-02 | https://mermaid.js.org |\n",
        );
        fs::write(&path, sample).unwrap();
        let doc = ReadingDocument::open(&path).unwrap();
        let (_, text) = Offsets::encode(&doc, false);
        let grid = Grid::measure(&doc.elements.tables[0], &text).unwrap();
        assert!(grid.enhanced);
        let visible = grid.dividers(0..usize::MAX, 760 * 15).collect::<Vec<_>>();
        assert_eq!(visible.len(), 12);
        for (i, &(pos, x)) in visible.iter().enumerate() {
            assert_eq!(text[pos], 9);
            assert_eq!(x, visible[i % 4].1);
        }
        assert_eq!(
            grid.dividers(visible[5].0..visible[9].0, 760 * 15)
                .collect::<Vec<_>>(),
            visible[5..9]
        );
        assert!(fits_gap((10, 4), (30, 4), 20));
        assert!(!fits_gap((20, 4), (30, 4), 21));
        assert!(!fits_gap((10, 4), (30, 21), 20));
        assert!(!fits_gap((32, 4), (20, 4), 25));
        let mut tabs = [0; 32];
        assert_eq!(grid.tabs(760 * 15, &mut tabs), 4);
        // Anchor estimates from the 760 px seamless preview. The system
        // fallback faces vary, so allow one em of proportional variation.
        for (stop, target) in tabs.iter().zip([145u32, 202, 490, 561]) {
            let anchor = (stop & 0xffffff) / 15;
            assert!(
                anchor.abs_diff(target) <= 14,
                "{anchor} differs from {target}"
            );
        }
        for px in [440, 130, 65] {
            assert_eq!(grid.tabs(px * 15, &mut tabs), 4);
            assert!(
                tabs[..4]
                    .windows(2)
                    .all(|pair| pair[0] & 0xffffff < pair[1] & 0xffffff)
            );
        }
    }

    #[test]
    fn source_and_reading_identify_the_same_figure_after_crlf_and_emoji() {
        use justmd_native::FigureKind;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("figures.md");
        let source = "🧭\r\n\r\n行内 $E=mc^2$ 与 [$x$](next.md)\r\n\r\n$$\r\n\\frac{1}{3}\r\n$$\r\n\r\n~~~mermaid\r\nflowchart LR\r\nA --> B\r\n~~~\r\n\r\n~~~mermaid\r\nunsupported x\r\n~~~";
        fs::write(&path, source).unwrap();
        let doc = ReadingDocument::open(&path).unwrap();
        let e = &doc.elements;
        let (read, text) = Offsets::encode(&doc, false);
        let (raw, _) = Offsets::encode(&doc, true);
        assert_eq!(text.len(), doc.display_len() + 1);
        assert_eq!(e.figures.len(), 4);
        assert!(matches!(
            target_at(e, e.figures[1].range.start),
            Some(Target::Link("next.md"))
        ));
        for (index, kind) in [
            (0, FigureKind::Inline),
            (2, FigureKind::Display),
            (3, FigureKind::Mermaid),
        ] {
            let f = &e.figures[index];
            assert!(
                matches!(target_at(e, f.range.start), Some(Target::Figure(item)) if item.kind == kind && !item.scene.items.is_empty())
            );
            let source_span = raw.selection(&doc, &read, f.range.clone());
            assert_eq!(read.selection(&doc, &raw, source_span), f.range);
            let visible = String::from_utf16(&text[f.range.clone()]).unwrap();
            assert_eq!(
                visible.trim_end(),
                f.source.replace("\r\n", "\r").trim_end()
            );
        }
        assert!(target_at(e, e.code_blocks.last().unwrap().range.start).is_none());
    }

    #[test]
    fn schema_widths_and_line_breaks_keep_table_links_in_place() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("table.md");
        fs::write(&path,"---\nlitemark_tables:\n  0:\n    columns:\n      状态: { type: single_select, width: 320 }\n      网址: { type: url, width: 80 }\n---\n\n|状态|网址|\n|---|---|\n|甲<br>乙|https://example.org|\n").unwrap();
        let doc = ReadingDocument::open(&path).unwrap();
        let (_, text) = Offsets::encode(&doc, false);
        let table = &doc.elements.tables[0];
        let grid = Grid::measure(table, &text).unwrap();
        let mut stops = [0; 32];
        assert_eq!(grid.tabs(10_000, &mut stops), 1);
        assert!(stops[0] > 7500 && stops[0] < 8000);
        assert_eq!(text[table.cells[2].start + 1], 11);
        assert!(matches!(
            target_at(&doc.elements, table.cells[3].start),
            Some(Target::Link("https://example.org"))
        ));
        assert_eq!(text.len(), doc.display_len() + 1);
    }

    #[test]
    fn table_and_media_keep_unicode_positions_and_raw_code() {
        let file = tempfile::tempdir().unwrap();
        let path = file.path().join("文档.md");
        let source = "🧭\r\n\r\n| 左 | 中 | 右 |\r\n| --- | :---: | ---: |\r\n| [中文](#a) | ~~中~~ | 42 |\r\n\r\n![](sample.png)\r\n\r\n~~~rust\r\nlet x = 1;\r\n~~~\r\n";
        fs::write(&path, source).unwrap();
        let doc = ReadingDocument::open(&path).unwrap();
        let (read, text) = Offsets::encode(&doc, false);
        let (raw, _) = Offsets::encode(&doc, true);
        assert_eq!(text.len(), doc.display_len() + 1);
        let elements = &doc.elements;
        let table = Grid::measure(&elements.tables[0], &text).unwrap();
        assert!(!table.enhanced);
        let mut tabs = [0; 32];
        assert_eq!(table.tabs(9000, &mut tabs), 2);
        assert_eq!(tabs[0] >> 24, 1);
        assert_eq!(tabs[1] >> 24, 2);
        assert!(tabs[0] & 0xffffff < tabs[1] & 0xffffff);
        assert_eq!(text[table.header.end - 1], 13);
        assert_eq!(text[table.range.end - 1], 13);
        let link = elements.links[0].range.clone();
        assert!(matches!(
            target_at(elements, link.start),
            Some(Target::Link("#a"))
        ));
        assert!(target_at(elements, link.end).is_none());
        let image = elements.images[0].range.start;
        assert!(matches!(
            target_at(elements, image),
            Some(Target::Image("sample.png"))
        ));
        assert_ne!(text[image], 0xfffc);
        let block = &elements.code_blocks[0];
        assert_eq!(
            code_at(elements, block.range.start).unwrap().trim_end(),
            "let x = 1;"
        );
        assert!(code_at(elements, block.range.end).is_none());
        let range = raw.selection(&doc, &read, link.clone());
        assert_eq!(read.selection(&doc, &raw, range), link);
    }
}
