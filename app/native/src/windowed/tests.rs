use super::*;
use std::fs;

#[test]
fn window_bytes_copy_reflow_resume_and_edit_use_one_snapshot() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("长文.md");
    let src = format!(
        "---\r\ntitle: 测试\r\n---\r\n# 首章\r\n\r\n{}\r\n## 尾章\r\n\r\n**终点** 🚀",
        "中文 🌊 海风 **浪花** \r\n\r\n".repeat(32000)
    );
    let disk = format!("\u{feff}{src}");
    fs::write(&path, &disk).unwrap();
    let mut reader = Reader::default();
    let ticket = reader.begin_open();
    let first = ReadingDocument::open_windowed(&path, true, |_| {}).unwrap();
    let page = first.page().unwrap().clone();
    assert!(page.can_edit() && page.blocks() > 80);
    assert_eq!(first.headings.len(), 2);
    assert_eq!(first.properties[0].value, "测试");
    assert_eq!(first.revision, file_revision(&path).unwrap());
    assert!(reader.accept(ticket, first));
    fs::write(&path, "外部修改").unwrap();
    for step in (0..=50).chain((0..50).rev()) {
        let byte = page.at_fraction(step as f64 / 50.);
        assert!((page.fraction(byte) - step as f64 / 50.).abs() < 0.001);
        let next = page.project(byte, false).unwrap();
        assert!(next.page().unwrap().contains(byte));
        assert!(next.page().unwrap().range().len() <= 72 * 1024);
        assert!(next.display.len() < 80 * 1024);
        assert!(reader.move_window(next));
        assert_eq!(reader.current().unwrap().headings.len(), 2);
    }
    let byte = src.find("终点").unwrap();
    let tail = page.project(byte, false).unwrap();
    let pos = tail.local_display(byte).unwrap();
    assert!(tail.display.contains("终点"));
    assert_eq!(tail.full_byte(pos, false), Some(byte));
    assert_eq!(tail.full_byte(pos + 2, true), Some(byte + 6));
    assert_eq!(tail.source(), src);
    let backup = dir.path().join("副本.md");
    page.copy_snapshot(&backup).unwrap();
    assert_eq!(fs::read_to_string(&backup).unwrap(), disk);
    assert!(page.copy_snapshot(&backup).is_err());
    assert!(page.copy_snapshot(&path).is_err());
    let all = page.materialize(false).unwrap();
    assert_eq!(all.source(), src);
    assert_eq!(all.path(), path);
    assert_eq!(all.revision, tail.revision);
    assert_eq!(fs::read_to_string(&path).unwrap(), "外部修改");
}

#[test]
fn large_table_code_and_long_unbroken_input_remain_bounded() {
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("混排.md");
    let code = "```rs\n".to_owned() + &"let total = 42;\n".repeat(20000) + "```\n\n";
    let grid = "| 任务 | 状态 |\n| --- | --- |\n".to_owned() + &"| 航海 | 待定 |\n".repeat(24000);
    let src = code.clone() + &grid + "\n\n" + &"🧭".repeat(150000);
    fs::write(&path, &src).unwrap();
    let doc = ReadingDocument::open_windowed(&path, false, |_| unreachable!()).unwrap();
    let page = doc.page().unwrap();
    let codewin = page.project(code.len() / 2, false).unwrap();
    assert_eq!(codewin.elements.code_blocks.len(), 1);
    assert!(!codewin.display.contains("```"));
    let table = page.project(code.len() + grid.len() / 2, false).unwrap();
    assert_eq!(table.elements.tables.len(), 1);
    assert!(table.display.matches("航海").count() < 1100);
    let long = page.project(src.len() - 280000, false).unwrap();
    assert!(long.display.contains("🧭"));
    assert!(long.display.len() < 70000);
    assert!(long.spans.len() < 16);
    assert_eq!(long.source(), src);
}
