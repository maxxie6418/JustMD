//! RichEdit keeps one UTF-16 character per table separator and image marker.
//! The resulting text positions are also the shared reader positions.
use justmd_native::{Elements, Figure, Table};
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

pub struct Grid {
    pub range: Range<usize>,
    pub header: Range<usize>,
    columns: Vec<(u32, u8)>,
}

impl Grid {
    pub fn measure(table: &Table, text: &[u16]) -> Option<Self> {
        // Windows PARAFORMAT holds at most 32 explicit stops. Wider tables
        // retain the remaining cells at the control's default tab interval.
        let columns = table.columns.min(33);
        let mut widths = vec![6; columns];
        for row in table.cells.chunks(table.columns.max(1)).take(128) {
            for (cell, width) in row.iter().zip(&mut widths) {
                let length: u32 = text
                    .get(cell.start..cell.end.checked_sub(1)?)?
                    .iter()
                    .take(48)
                    .map(|&unit| if unit >= 0x2e80 { 2 } else { 1 })
                    .sum();
                // Keep room for neighbouring columns even when a cell has
                // unusually long content that will wrap.
                *width = (*width).max((length + 3).min(48));
            }
        }
        // Schema widths are CSS pixels. Compare with the measured weights
        // at roughly 8 px per Latin character before fitting to the page.
        for (weight, &pixels) in widths.iter_mut().zip(&table.widths) {
            if pixels > 0 {
                *weight = u32::from(pixels.clamp(72, 560)).div_ceil(8);
            }
        }
        let end = table.cells.get(table.columns.checked_sub(1)?)?.end;
        Some(Self {
            range: table.range.clone(),
            header: table.range.start..end,
            columns: widths
                .into_iter()
                .zip(table.alignments.iter().copied())
                .collect(),
        })
    }

    pub fn tabs(&self, twips: u32, stops: &mut [u32; 32]) -> i16 {
        let count = self.columns.len().saturating_sub(1);
        if count == 0 {
            return 0;
        }
        let total: u32 = self.columns.iter().map(|(n, _)| n).sum();
        // Give each column a minimum gutter so a right-aligned cell
        // cannot move its stop to the left of the previous one.
        let distributable = twips.saturating_sub((count + 1) as u32 * 240);
        let share = |weight| 240 + weight * distributable / total;
        let mut end = share(self.columns[0].0);
        for (&(weight, align), stop) in self.columns[1..].iter().zip(stops) {
            let x = end;
            end += share(weight);
            // High byte specifies RichEdit's left/center/right tab alignment.
            *stop = match align {
                1 => ((x + end) / 2) | (1 << 24),
                2 => end.saturating_sub(90) | (2 << 24),
                _ => x,
            };
        }
        count as i16
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::offsets::Offsets;
    use justmd_native::ReadingDocument;
    use std::fs;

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
