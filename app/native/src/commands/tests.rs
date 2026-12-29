use super::{Command::*, *};

fn find(s: &str, needle: &str) -> Range<usize> {
    let a = units(&s[..s.find(needle).unwrap()]);
    a..a + units(needle)
}

fn run(s: &str, e: Edit) -> (String, Range<usize>) {
    let mut text = s.to_owned();
    text.replace_range(bytes(s, e.range).unwrap(), &e.text);
    assert!(
        bytes(&text, e.selection.clone()).is_some(),
        "{text:?} {:?}",
        e.selection
    );
    (text, e.selection)
}

fn act(s: &str, sel: Range<usize>, cmd: Command) -> (String, Range<usize>) {
    run(s, edit(s, sel, cmd).unwrap())
}

#[test]
fn unicode_toggle_preserves_original_bytes() {
    let src = "😃\r\n从旧码头e\u{301}出发。\r\n**白色灯塔**";
    for cmd in [Bold, Italic, Strike, Highlight, Code] {
        let sel = find(src, "旧码头e\u{301}");
        let (next, selected) = act(src, sel.clone(), cmd);
        assert_eq!(selected, find(&next, "旧码头e\u{301}"));
        assert!(active(&next, selected.clone(), cmd));
        assert_eq!(act(&next, selected, cmd), (src.to_owned(), sel));
    }
    for sel in [1..1, 3..4, 0..usize::MAX, Range { start: 7, end: 6 }] {
        assert!(edit(src, sel, Bold).is_none());
    }
}

#[test]
fn nested_partial_escaped_and_empty() {
    assert_eq!(act("开始", 2..2, Bold), ("开始****".into(), 4..4));
    assert_eq!(act("开始****", 4..4, Bold), ("开始".into(), 2..2));
    assert_eq!(act("**沿海散步**", 3..5, Bold).0, "**沿**海散**步**");
    assert_eq!(act("***文字***", 3..5, Bold).0, "*文字*");
    assert_eq!(act("***文字***", 3..5, Italic).0, "**文字**");
    assert_eq!(act("**文字**", 0..6, Bold).0, "文字");
    assert_eq!(act("**文字**", 2..4, Italic).0, "***文字***");
    assert!(!active(r"\**文字**", 3..5, Bold));
    assert_eq!(act("  旧码头  ", 0..7, Bold).0, "  **旧码头**  ");
    let (s, r) = act("`x`y", 0..4, Code);
    assert_eq!(s, "`` `x`y ``");
    assert_eq!(act(&s, r, Code).0, "`x`y");
}

#[test]
fn across_paragraphs_and_mixed_breaks() {
    let s = "首句\r\n- 列表\n\r> 引文\r末句";
    let (out, r) = act(s, 0..units(s), Bold);
    assert_eq!(out, "**首句**\r\n- **列表**\n\r> **引文**\r**末句**");
    assert_eq!(act(&out, r, Bold).0, s);
    let (out, r) = act("甲\r\n乙\r\n丙", 0..6, Quote);
    assert_eq!(out, "> 甲\r\n> 乙\r\n丙");
    assert_eq!(act(&out, r, Quote).0, "甲\r\n乙\r\n丙");
    assert_eq!(act("### 活动", 4..6, Heading(2)), ("## 活动".into(), 3..5));
    assert!(edit("标题", 0..2, Heading(7)).is_none());
}

#[test]
fn lists_do_not_steal_keys_outside_items() {
    for (source, expected) in [
        ("- 甲", "- 甲\n- "),
        ("  + [x] 完成", "  + [x] 完成\n  + [ ] "),
        ("1. 甲\r2. 乙", "1. 甲\r2. 乙\r3. "),
        ("> 9) 九", "> 9) 九\n> 10) "),
        ("- [ ] ", ""),
        ("1. ", ""),
        ("> - ", "> "),
    ] {
        let at = units(source);
        assert_eq!(act(source, at..at, Enter).0, expected);
    }
    for source in ["正文", "---", "```\r- 甲", "~~~\n- 乙", "-x", "| a | b |"] {
        let at = units(source);
        assert!(edit(source, at..at, Enter).is_none());
        assert!(edit(source, at..at, Indent).is_none());
    }
    let (s, r) = act("甲\n乙", 0..3, Ordered);
    assert_eq!(s, "1. 甲\n2. 乙");
    let (nested, sel) = act(&s, r.clone(), Indent);
    assert_eq!(nested, "  1. 甲\n  2. 乙");
    assert_eq!(act(&nested, sel, Outdent), (s, r));
}

#[test]
fn blocks_do_not_destroy_adjacent_source() {
    let s = "甲\r\n乙\r\n\r\n尾";
    let (out, r) = act(s, 0..1, Table);
    assert!(out.starts_with("甲\r\n乙\r\n\r\n| 列1"));
    assert!(out.ends_with("| 内容 | 内容 |\r\n\r\n尾"));
    assert_eq!(r, find(&out, "列1"));
    let s = "段落\n\n```rust\nx\n```\n\n下一段";
    let (out, _) = act(s, find(s, "x"), Mermaid);
    assert!(out.contains("x\n```\n\n```mermaid"));
    let (out, r) = act("```", 0..3, Fence);
    assert_eq!(out, "````\n```\n````");
    assert_eq!(r, 5..8);
}

#[test]
fn reference_edit_selects_definition_without_changing_text() {
    for label in ["[航线][sea]", "[sea][]", "[sea]", "[正文][SEA]"] {
        for nl in ["\r", "\n", "\r\n"] {
            let s = format!("📖 {label}{nl}{nl}[sea]: <海岸.md> \"题目\"{nl}");
            let e = edit(&s, find(&s, label), Link).unwrap();
            assert!(e.range.is_empty() && e.text.is_empty(), "{s:?}, {e:?}");
            assert_eq!(e.selection, find(&s, "海岸.md"));
        }
    }
}

#[test]
fn every_native_selection_has_valid_replacement_boundaries() {
    for src in [
        "- 甲\r\n🌷\n乙",
        "**甲**\r\n> 文",
        " # 甲\r\n\r\n",
        "中\r\n\n\r末",
        "1) \r\n- [ ] 🦀",
        " *中*\n二",
    ] {
        for start in 0..=units(src) {
            for end in start..=units(src) {
                for cmd in [
                    Bold,
                    Italic,
                    Code,
                    Quote,
                    Task,
                    Heading(3),
                    Ordered,
                    Enter,
                    Indent,
                    Outdent,
                    Link,
                    Fence,
                    Table,
                    Rule,
                ] {
                    if let Some(e) = edit(src, start..end, cmd) {
                        run(src, e);
                    }
                }
            }
        }
    }
}

#[test]
fn links_and_scoped_images() {
    let (out, r) = act("链接名", 0..3, Link);
    assert_eq!(out, "[链接名](https://)");
    assert_eq!(r, find(&out, "https://"));
    let s = "前 [链接](a.md \"标题\") 后";
    let e = edit(s, find(s, "链接"), Link).unwrap();
    assert_eq!(e.selection, find(s, "a.md"));
    assert!(e.range.is_empty() && e.text.is_empty());
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("docs");
    std::fs::create_dir(&root).unwrap();
    let path = root.join("图 (1)#%.png");
    let doc = root.join("文章.md");
    std::fs::write(&path, b"test").unwrap();
    let (md, _) = run("", image("", 0..0, Some(&doc), &path).unwrap());
    assert!(md.contains("%20%281%29%23%25.png"));
    std::fs::write(&doc, md).unwrap();
    let loaded = crate::ReadingDocument::open(&doc).unwrap();
    assert_eq!(
        loaded
            .image_path(&loaded.elements.images[0].target)
            .unwrap(),
        path.canonicalize().unwrap()
    );
    let outside = dir.path().join("outside.png");
    std::fs::write(&outside, b"test").unwrap();
    assert!(image("", 0..0, Some(&doc), &outside).is_none());
    assert!(image("", 0..0, None, &path).is_none());
}

#[test]
fn real_copy_failure_conflict_and_save_as_keep_original_session() {
    use crate::{ReadingDocument, SaveError, save_source};
    use std::fs;
    let dir = tempfile::tempdir().unwrap();
    let doc = dir.path().join("北岛.md");
    let copy = dir.path().join("另存.md");
    let src = include_str!("../../examples/instant.md")
        .replace("\r\n", "\n")
        .replace('\n', "\r\n");
    let raw = format!("\u{feff}{src}");
    fs::write(&doc, &raw).unwrap();
    let opened = ReadingDocument::open(&doc).unwrap();
    let (next, _) = act(&src, find(&src, "旧码头"), Bold);
    let edited = ReadingDocument::edited(&doc, &src, &next, true, opened.revision).unwrap();
    let save = |to: Option<&Path>| {
        save_source(
            edited.path(),
            &src,
            &next,
            edited.bom(),
            opened.revision,
            to,
        )
    };
    let perms = doc.metadata().unwrap().permissions();
    let mut ro = perms.clone();
    ro.set_readonly(true);
    fs::set_permissions(&doc, ro).unwrap();
    let failure = save(None);
    fs::set_permissions(&doc, perms).unwrap();
    assert!(matches!(failure, Err(SaveError::Failed(_))));
    assert_eq!(fs::read_to_string(&doc).unwrap(), raw);
    fs::write(&doc, "外部改写").unwrap();
    assert_eq!(save(None), Err(SaveError::Conflict));
    save(Some(&copy)).unwrap();
    assert_eq!(
        fs::read_to_string(&copy).unwrap(),
        raw.replacen("旧码头", "**旧码头**", 1)
    );
    assert_eq!(edited.path(), doc);
    assert_eq!(edited.source(), next);
    assert_eq!(save(None), Err(SaveError::Conflict));
    assert_eq!(fs::read_to_string(doc).unwrap(), "外部改写");
}
