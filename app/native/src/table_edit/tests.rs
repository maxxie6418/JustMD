use super::*;

const SAMPLE: &str = include_str!("../../examples/tables.md");
const ADVANCED: &str = include_str!("../../examples/advanced.md");
const BASIC: &str = "⛵️🌊\r\n\r\n| A  | B | C |\r\n| :---- | --: | :-: |\n|  🍎  | y | b  |\r| a\\|b |   | c |\n\n尾段";

fn apply(s: &str, edit: &Edit) -> String {
    let mut t = s.to_owned();
    let r = byte(s, edit.range.start).unwrap()..byte(s, edit.range.end).unwrap();
    t.replace_range(r, &edit.text);
    t
}

#[test]
fn native_layout_tracks_editor_offsets_through_mixed_newlines_and_metadata() {
    for source in [BASIC.to_owned(), format!("{ADVANCED}\r\n\r\n{BASIC}")] {
        let grids = regions(&source);
        assert_eq!(grids.len(), if source == BASIC { 1 } else { 3 });
        if source != BASIC {
            assert_eq!(
                grids[0].columns[3],
                (Alignment::Center, ColumnKind::Date, 162)
            );
            assert_eq!(grids[1].columns[1], (Alignment::Left, ColumnKind::Url, 305));
        }
        for (table, grid) in grids.iter().enumerate() {
            let cols = grid.columns.len();
            assert_eq!(grid.cells.len(), cols * grid.rows.len());
            assert!(grid.rows.windows(2).all(|r| r[0].end == r[1].start));
            for (i, span) in grid.cells.iter().enumerate() {
                let row = &grid.rows[i / cols];
                assert!(row.start <= span.start && span.end <= row.end);
                assert_eq!(
                    cell(&source, table, i / cols, i % cols).unwrap().range,
                    *span
                );
            }
        }
    }
    // Missing columns are legal GFM. Do not fabricate clickable ranges in raw source.
    assert!(regions("a | b | c\n- | - | -\nx | y\n").is_empty());
}

fn run(s: &str, table: usize, row: usize, col: usize, action: Action) -> String {
    let target = cell(s, table, row, col).unwrap();
    let change = edit(s, target.range.start, action)
        .unwrap_or_else(|| panic!("{action:?} failed at {target:?}, {s}"));
    let next = apply(s, &change);
    let selected = locate(&next, change.selection.start).unwrap();
    assert_eq!(selected.range, change.selection);
    assert_eq!(selected.table, table);
    // Invert exactly the edited range, as the native control does on Undo.
    let end = change.range.start + units(&change.text);
    let mut restored = next.clone();
    let original = &s[byte(s, change.range.start).unwrap()..byte(s, change.range.end).unwrap()];
    restored.replace_range(
        byte(&next, change.range.start).unwrap()..byte(&next, end).unwrap(),
        original,
    );
    assert_eq!(restored, s);
    next
}

#[test]
fn literal_pipes_clipboard_gfm_code_and_mixed_endings() {
    let a = cell(BASIC, 0, 1, 0).unwrap();
    let b = cell(BASIC, 0, 2, 1).unwrap();
    assert_eq!(a.text, "🍎");
    assert!(locate(BASIC, a.range.start + 1).is_none());
    assert_eq!(
        copy(BASIC, b.range.start, a.range.end).unwrap(),
        "🍎\ty\na|b\t"
    );
    let next = run(BASIC, 0, 1, 0, Action::Paste("西|岸\tA\r\nB\t🍑\n"));
    assert_eq!(
        next,
        BASIC
            .replace("🍎", "西\\|岸")
            .replace(" y ", " A ")
            .replace("a\\|b", "B")
            .replace("|   |", "| 🍑  |")
    );
    let next = run(BASIC, 0, 2, 2, Action::Paste("甲\t越界\n越界\t越界"));
    assert_eq!(next, BASIC.replace(" c ", " 甲 "));
    let next = run(BASIC, 0, 2, 0, Action::Set("内联 \\| 管道，中文"));
    assert_eq!(cell(&next, 0, 2, 0).unwrap().text, "内联 | 管道，中文");
    let next = run(&next, 0, 2, 0, Action::Set("\u{60}x|y\u{60}"));
    assert!(next.contains("\u{60}x\\|y\u{60}"));
}

#[test]
fn navigation_wraps_across_existing_rows_and_stops_at_edges() {
    let s = BASIC.replace("\r\n", "\n").replace('\n', "\r");
    let select = |r, c, action| edit(&s, cell(&s, 0, r, c).unwrap().range.start, action).unwrap();
    for (r, c, action, rr, cc) in [
        (1, 0, Action::Previous, 1, 0),
        (1, 2, Action::Next, 2, 0),
        (2, 0, Action::Previous, 1, 2),
        (2, 2, Action::Next, 2, 2),
    ] {
        let command = select(r, c, action);
        assert_eq!(command.selection, cell(&s, 0, rr, cc).unwrap().range);
        assert!(command.range.is_empty() && command.text.is_empty());
    }
    assert!(locate(&s, units(&s[..s.find("---").unwrap()])).is_none());
    let s = format!("~~~\n{BASIC}\n~~~\n");
    assert!(cell(&s, 0, 0, 0).is_none());
}

#[test]
fn rows_and_columns_retain_non_target_content_and_no_final_break() {
    let s = BASIC.strip_suffix("\n\n尾段").unwrap();
    let added = run(s, 0, 2, 1, Action::InsertRow);
    assert_eq!(run(&added, 0, 3, 0, Action::DeleteRow), s);
    let moved = run(s, 0, 1, 1, Action::MoveRow(2));
    assert_eq!(run(&moved, 0, 2, 1, Action::MoveRow(1)), s);
    let added = run(s, 0, 1, 0, Action::InsertColumn);
    assert_eq!(run(&added, 0, 1, 1, Action::DeleteColumn), s);
    let right = run(s, 0, 1, 0, Action::Align(Alignment::Right));
    assert_eq!(right, s.replace(":----", "---:"));
    let only = run(
        &run(s, 0, 0, 0, Action::DeleteColumn),
        0,
        0,
        0,
        Action::DeleteColumn,
    );
    assert!(
        edit(
            &only,
            cell(&only, 0, 1, 0).unwrap().range.start,
            Action::DeleteColumn
        )
        .is_none()
    );
}

#[test]
fn nested_tables_missing_cells_non_destructive_updates() {
    let s = "> | a | b | c |\n> | --- | --- | --- |\n> |  x |\n> |  y | z | \u{60}code\u{60} |\n\n正文\n";
    let next = run(s, 0, 1, 0, Action::Paste("one\ttwo\tthree"));
    assert!(next.contains("> |  one | two | three |"));
    assert_eq!(
        run(s, 0, 2, 1, Action::Set("片段")),
        s.replace(" z ", " 片段 ")
    );
    let plain = "头1|头2\n---|---\n乙|丙\n甲|丁\n";
    assert_eq!(
        run(plain, 0, 2, 0, Action::Set("新")),
        plain.replace("甲", "新")
    );
}

#[test]
fn width_kind_options_and_header_rename_preserve_yaml() {
    let s = SAMPLE
        .replace("litemark_tables:", "owner: 🌊  # 保持\nlitemark_tables:")
        .replace(
            "type: single_select",
            "type: single_select # 文档状态\n        future: {x: [a, b]}",
        );
    let width = run(&s, 0, 1, 1, Action::Width(Some(671)));
    let cfg = column(&width, cell(&width, 0, 1, 1).unwrap().range.start).unwrap();
    assert_eq!(cfg.width, Some(560));
    assert_eq!(cfg.kind, ColumnKind::Single);
    assert_eq!(cfg.options, ["已就绪", "拓展中", "待规划"]);
    let auto = run(&width, 0, 1, 1, Action::Width(None));
    assert_eq!(auto, s);
    let changed = run(&s, 0, 0, 1, Action::Kind(ColumnKind::Multi));
    assert_eq!(
        changed,
        s.replacen("type: single_select", "type: multi_select", 1)
    );
    let renamed = run(&s, 0, 0, 1, Action::Set("进度: 新"));
    assert_eq!(
        renamed,
        s.replace("      状态:", "      '进度: 新':")
            .replace("| 状态 |", "| 进度: 新 |")
    );
    let tags = run(
        &s,
        0,
        0,
        1,
        Action::Options(&["大海".into(), "风'景".into(), "大海".into()]),
    );
    assert!(tags.contains("options: ['大海', '风''景']"));
    let del = run(&s, 0, 1, 1, Action::DeleteColumn);
    assert!(!del.contains("single_select"));
    assert!(del.contains("owner: 🌊  # 保持"));
}

#[test]
fn flow_configuration_moves_with_columns_and_second_table_unchanged() {
    let lf = ADVANCED.replace("\r\n", "\n");
    for s in [lf.clone(), lf.replace('\n', "\r"), lf.replace('\n', "\r\n")] {
        let left = run(&s, 0, 1, 1, Action::MoveColumn(4));
        assert_eq!(cell(&left, 0, 0, 4).unwrap().text, "进度");
        assert!(left.find("      换算:").unwrap() < left.find("      进度:").unwrap());
        assert_eq!(
            column(&left, cell(&left, 0, 0, 4).unwrap().range.start)
                .unwrap()
                .width,
            Some(115)
        );
        assert_eq!(run(&left, 0, 1, 4, Action::MoveColumn(1)), s);
        let second = run(&s, 1, 1, 1, Action::Width(Some(20)));
        assert_eq!(second, s.replace("width: 305", "width: 72"));
        assert_eq!(
            run(&s, 1, 1, 1, Action::Width(None)),
            s.replace(", width: 305", "")
        );
    }
}

#[test]
fn insertion_and_new_config_preserve_unknown_fields() {
    let plain = "标题\n\n| A | B |\n| --- | --- |\n| 1 | 2 |";
    let with_schema = run(plain, 0, 1, 1, Action::Kind(ColumnKind::Date));
    assert!(with_schema.ends_with(plain));
    let front = "---\nuntouched: [x, y]  # 注释\n---\n\n";
    let configured = run(
        &format!("{front}{plain}"),
        0,
        0,
        0,
        Action::Width(Some(210)),
    );
    assert!(configured.contains("untouched: [x, y]  # 注释\n---\n\n标题"));
    let at = units(&configured[..configured.find("| A |").unwrap()]);
    let cmd = insert(
        &configured,
        Edit {
            range: at..at,
            text: "| c |\n| --- |\n| 1 |\n\n".into(),
            selection: at + 2..at + 3,
        },
    )
    .unwrap();
    let shifted = apply(&configured, &cmd);
    assert_eq!(locate(&shifted, cmd.selection.start).unwrap().text, "c");
    assert_eq!(
        column(&shifted, cell(&shifted, 1, 1, 0).unwrap().range.start)
            .unwrap()
            .width,
        Some(210)
    );
    assert_eq!(
        column(&shifted, cell(&shifted, 0, 1, 0).unwrap().range.start)
            .unwrap()
            .width,
        None
    );
    let bad = SAMPLE.replace("litemark_tables:", "litemark_tables: {");
    assert!(
        edit(
            &bad,
            cell(&bad, 0, 1, 1).unwrap().range.start,
            Action::Width(Some(104))
        )
        .is_none()
    );
}

#[test]
fn temporary_view_and_typed_inputs() {
    assert_eq!(
        view(ADVANCED, 0, "海水", Some((3, false))).unwrap(),
        [4, 1, 3]
    );
    let ordered = run(ADVANCED, 0, 1, 3, Action::Sort { descending: false });
    assert_eq!(cell(&ordered, 0, 1, 3).unwrap().text, "2026-06-12");
    assert_eq!(typed(ColumnKind::Date, "2024-02-29").unwrap(), "2024-02-29");
    assert!(typed(ColumnKind::Date, "2026-02-29").is_none());
    assert!(typed(ColumnKind::Url, "javascript:alert(1)").is_none());
    assert!(typed(ColumnKind::Url, "https://example.org/页面").is_some());
    assert_eq!(typed(ColumnKind::Multi, " 早,晚, 早 ").unwrap(), "早, 晚");
    assert!(typed(ColumnKind::Single, "早, 晚").is_none());
}

#[test]
fn quoted_values_keep_inline_comments_and_unknown_yaml() {
    let s = "---\ntitle: '日记🌊'  # 不能更改\nlitemark_tables:\n  '0':\n    columns:\n      '状态':\n        type: 'single_select'  # 不要丢\n        width: \"152\"   # 尺寸\n        options: ['A''颗', 'B']  # 标签\n      日期: {type: date}  # 说明\n---\n\n| 状态 | 日期 |\n| --- | --- |\n| A | 2026-09-12 |\n";
    let change = run(s, 0, 1, 0, Action::Kind(ColumnKind::Multi));
    assert_eq!(change, s.replace("'single_select'", "multi_select"));
    assert_eq!(
        run(s, 0, 1, 0, Action::Width(Some(220))),
        s.replace("\"152\"", "220")
    );
    assert_eq!(
        run(s, 0, 1, 0, Action::Options(&["甲".into()])),
        s.replace("['A''颗', 'B']", "['甲']")
    );
    assert_eq!(
        run(s, 0, 0, 0, Action::Set("阶段")),
        s.replace("状态", "阶段")
    );
}

#[test]
fn typed_selection_changes_options_and_body_together() {
    let next = run(SAMPLE, 0, 1, 2, Action::Choose("UI, 海🌊, UI"));
    assert_eq!(cell(&next, 0, 1, 2).unwrap().text, "UI, 海🌊");
    let spec = column(&next, cell(&next, 0, 1, 2).unwrap().range.start).unwrap();
    assert_eq!(
        spec.options,
        ["UI", "Notion风", "YAML隐藏", "大纲双态", "P0", "海🌊"]
    );
    let chosen = run(SAMPLE, 0, 1, 1, Action::Choose("拓展中"));
    assert_eq!(chosen, SAMPLE.replace("| 已就绪 | UI |", "| 拓展中 | UI |"));
    assert!(
        edit(
            SAMPLE,
            cell(SAMPLE, 0, 1, 3).unwrap().range.start,
            Action::Choose("2026-02-29")
        )
        .is_none()
    );
    let rows = snapshot(ADVANCED, 0, "海水", Some((3, true))).unwrap();
    assert_eq!(rows.iter().map(|row| row.0).collect::<Vec<_>>(), [3, 1, 4]);
    assert_eq!(rows[0].1[3], "2026-06-18");
}

#[test]
fn untouched_sparse_rows_and_invisible_unicode_are_byte_stable() {
    let s = "A|B\n--|--\n单元格\n末尾\\\n甲|乙\n首|　海　\n";
    let update = run(s, 0, 3, 1, Action::Set("丙"));
    assert_eq!(update, s.replace("甲|乙", "甲|丙"));
    let wide = cell(&update, 0, 4, 1).unwrap();
    assert_eq!(wide.text, "　海　");
    assert_eq!(wide.range.len(), 3);
}

#[test]
fn reorder_moves_comments_without_swapping_unrelated_metadata() {
    let s = "---\nlitemark_tables:\n  0:\n    columns:\n      A: {type: date}  # 日期\n      B: {type: text}  # 文本\n      X: {unknown: 1}\n---\n\n| A | B |\n| --- | --- |\n| 甲 | 乙 |\n";
    let reordered = run(s, 0, 1, 0, Action::MoveColumn(1));
    assert!(
        reordered.contains(
            "B: {type: text}  # 文本\n      A: {type: date}  # 日期\n      X: {unknown: 1}"
        )
    );
    assert_eq!(run(&reordered, 0, 1, 1, Action::MoveColumn(0)), s);
}
