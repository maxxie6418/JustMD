use super::*;
use std::fs;

fn open(source: &str) -> ReadingDocument {
    assert!(source.len() >= THRESHOLD);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("多段表格.md");
    fs::write(&path, source).unwrap();
    ReadingDocument::open_windowed(&path, false, |_| unreachable!()).unwrap()
}

#[test]
fn repeated_delimiters_are_data_and_keep_the_original_header() {
    let header = "| 项目 | 备注 |\r\n| --- | --- |\r\n";
    let source = format!("{header}{}", "| --- | --- |\r\n".repeat(40_000));
    let doc = open(&source);
    let page = doc.page().unwrap();
    let blocks = &page.book.index.blocks;
    assert!(blocks.len() > 100);
    assert_eq!(blocks.last().unwrap().table_start, 1);
    for pair in blocks.windows(2) {
        let block = &pair[0];
        let part = &source[block.byte..pair[1].byte];
        assert!(part.len() <= index::HARD);
        assert!(part.lines().count() <= index::ROWS * 2);
        assert_eq!(block.table_start, 0);
        if block.byte > 0 {
            assert_eq!(&source[block.lead.clone()], header);
        }
    }
    for byte in [0, source.len() / 2, source.len()] {
        let window = page.project(byte, false).unwrap();
        assert_eq!(window.elements.tables.len(), 1);
        assert_eq!(window.display.matches("项目").count(), 1);
        assert!(window.page().unwrap().range().len() <= index::HARD * 4);
    }
}

#[test]
fn header_at_hard_limit_stays_with_its_delimiter() {
    let header = "| 项目 | 备注 |\r\n";
    let prefix = format!("# {}\n", "a".repeat(index::HARD - 3 - header.len()));
    let source = format!("{prefix}{header}| --- | --- |\r\n| 甲 | 乙 |\r\n");
    let (index, _) = Index::build(&source);
    assert_eq!(index.blocks[1].byte, prefix.len());
    assert!(index.blocks[1].lead.is_empty());
    assert_eq!(index.blocks[1].table_start, 0);
    assert_eq!(index.blocks.last().unwrap().table_start, 1);
    let split_crlf = format!("{}\r\n正文", "x".repeat(index::HARD - 1));
    let (index, _) = Index::build(&split_crlf);
    for pair in index.blocks.windows(2) {
        assert!(pair[1].byte - pair[0].byte <= index::HARD);
        assert!(!split_crlf[pair[0].byte..].starts_with('\n'));
    }
}

#[test]
fn later_windows_use_the_global_table_number_for_matching_column_names() {
    let header = "| 状态 |\n| :---: |\n";
    let mut source = String::from(
        "---\nlitemark_tables:\n  0: {columns: {状态: {type: single_select, width: 144}}}\n  1: {columns: {状态: {type: date, width: 220}}}\n---\n\n",
    );
    // A fence and a header with mismatched arity consume no schema slots.
    source.push_str(&format!(
        "~~~md\n{header}| 示例 |\n~~~\n\n| 甲 | 乙 |\n| --- |\n\n"
    ));
    let first = source.len();
    source.push_str(header);
    source.push_str(&"| 已完成 |\n".repeat(16_000));
    source.push('\n');
    let second = source.len();
    source.push_str(header);
    source.push_str(&"| 2026-12-29 |\n".repeat(32_000));
    let end = source.len();
    source.push_str(&"\n正文\n\n".repeat(1024));
    let third = source.len();
    source.push_str(&format!("{header}| 未配置 |\n"));
    let doc = open(&source);
    let page = doc.page().unwrap();
    let check = |at: usize, kind, width| {
        let window = page.project(at, false).unwrap();
        let table = window.elements.tables.last().unwrap();
        assert_eq!(table.kinds, [kind], "at byte {at}");
        assert_eq!(table.widths, [width], "at byte {at}");
    };
    check(first, ColumnKind::Single, 144);
    check((first + second) / 2, ColumnKind::Single, 144);
    // This projection carries the first table's header, then starts #1.
    let both = page.project(second, false).unwrap();
    assert_eq!(both.elements.tables.len(), 2);
    assert_eq!(both.elements.tables[0].widths, [144]);
    assert_eq!(both.elements.tables[1].widths, [220]);
    check((second + end) / 2, ColumnKind::Date, 220);
    check(end - 1, ColumnKind::Date, 220);
    check(third, ColumnKind::Text, 0);
    assert_eq!(page.book.index.blocks.last().unwrap().table_start, 3);
}
