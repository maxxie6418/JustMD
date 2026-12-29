use super::*;

fn open(src: &str) -> ReadingDocument {
    assert!(src.len() > THRESHOLD);
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("远航.md");
    std::fs::write(&path, format!("\u{feff}{src}")).unwrap();
    ReadingDocument::open_windowed(&path, true, |_| {
        panic!("global syntax must not enter a partial preview")
    })
    .unwrap()
}

fn gap() -> String {
    "普通段落 🌊 中文和空格\r\n\r\n".repeat(10_000)
}

#[test]
fn both_tocs_and_reference_links_use_global_heading_ids() {
    let gap = gap();
    let src = format!(
        concat!(
            "---\r\ntitle: 海岸\r\n---\r\n[tOc]\r\n\r\n# 航线\r\n\r\n",
            "==起点== [资料][mAP] 和 ![地图][图] [远处][END]\r\n\r\n",
            "[start]: #航线\r\n\r\n",
            "{}{}\r\n## 航线\r\n\r\n[TOC]\r\n\r\n[返航][start]\r\n\r\n",
            "[map]: https://example.test/route \"资料题注\"\r\n[图]: 海%20岸.png\r\n[end]: #航线-1\r\n",
            "[start]: https://example.test/shadowed\r\n"
        ),
        gap, gap
    );
    let mut doc = open(&src);
    assert_eq!(doc.headings.len(), 2);
    assert_eq!(doc.headings[1].source_byte, src.find("## 航线").unwrap());
    for enabled in [false, true, false] {
        doc.set_obsidian(enabled);
        assert!(doc.display.starts_with("航线\n  航线\n航线\n"));
        assert_eq!(doc.display.contains("==起点=="), !enabled);
        let links = &doc.elements.links;
        assert_eq!(links.len(), 4, "{links:?}");
        for (i, link) in links.iter().take(2).enumerate() {
            assert_eq!(doc.resolve_link(&link.target), Ok(LinkTarget::Heading(i)));
            assert_eq!(doc.full_byte(link.range.start, false), src.find("[tOc]"));
        }
        assert_eq!(links[2].target, "https://example.test/route");
        assert_eq!(links[2].title, "资料题注");
        assert_eq!(
            doc.resolve_link(&links[3].target),
            Ok(LinkTarget::Heading(1))
        );
        assert_eq!(doc.elements.images[0].target, "海%20岸.png");
    }
    let page = doc.page().unwrap().clone();
    let mut reader = Reader::default();
    let ticket = reader.begin_open();
    assert!(reader.accept(ticket, doc));
    assert!(reader.move_window(page.project(src.find("## 航线").unwrap(), true).unwrap()));
    let tail = reader.current().unwrap();
    assert!(tail.display.contains("航线\n  航线\n返航"));
    assert_eq!(tail.elements.links.len(), 3);
    for (i, link) in tail.elements.links.iter().enumerate() {
        assert_eq!(
            tail.resolve_link(&link.target),
            Ok(LinkTarget::Heading(i % 2))
        );
        if i < 2 {
            assert_eq!(tail.full_byte(link.range.start, false), src.find("[TOC]"));
        }
    }
    assert_eq!(tail.source(), src);
}

#[test]
fn repeated_notes_navigate_to_source_bytes_in_both_directions() {
    let gap = gap();
    let src = format!(
        concat!(
            "# 序\r\n\r\n未定义[^x]，\x60[^z]\x60，第一次[^b]。\r\n\r\n",
            "\x60\x60\x60md\r\n[^b]: 干扰\r\n[^z]\r\n\x60\x60\x60\r\n\r\n",
            "[^c]: 提前定义\r\n\r\n{}\r\n第一次[^a]，再次[^B]，提前[^c]。\r\n\r\n",
            "{}\r\n[^a]: 说明甲\r\n\r\n[^b]: 说明乙\r\n\r\n"
        ),
        gap, gap
    );
    let first = open(&src);
    assert!(first.display.contains("未定义[^x]，[^z]，第一次[1]。"));
    let page = first.page().unwrap();
    let def_b = src.find("[^b]: 说明乙").unwrap();
    assert!(!page.contains(def_b));
    assert_eq!(first.elements.links[0].target, "#^note-1");
    assert_eq!(
        first.full_byte(first.elements.links[0].range.start, false),
        src.find("[^b]")
    );
    assert_eq!(first.elements.links[1].target, "#^back-3-1");
    let mid = page.project(src.find("[^a]").unwrap(), false).unwrap();
    assert!(mid.display.contains("第一次[2]，再次[1]，提前[3]。"));
    let tail = page.project(def_b, false).unwrap();
    assert!(tail.display.contains("[1] ↩2 说明乙"));
    assert!(tail.display.contains("[2] 说明甲"));
    assert_eq!(
        tail.full_byte(tail.local_display(def_b).unwrap(), false),
        Some(def_b)
    );
    let backlinks = &tail.elements.links;
    assert_eq!(backlinks.len(), 3);
    for (link, at) in backlinks.iter().zip(["[^a]", "[^b]", "[^B]"]) {
        let byte = page.note_target(&link.target).unwrap();
        assert_eq!(Some(byte), src.find(at));
        let jump = page.project(byte, false).unwrap();
        let pos = jump.local_display(byte).unwrap();
        assert_eq!(jump.full_byte(pos, false), Some(byte));
    }
    assert_eq!(page.note_target("#^note-1"), Some(def_b));
    assert_eq!(page.note_target("#^note-2"), src.find("[^a]:"));
    assert_eq!(page.note_target("#^note-3"), src.find("[^c]:"));
    assert_eq!(page.note_target("#^back-3-1"), src.rfind("[^c]"));
    for href in ["#^note-0", "#^note-4", "#^back-1-0", "#^back-1-3", "#序"] {
        assert_eq!(page.note_target(href), None);
    }
    assert_eq!(tail.source(), src);
}

#[test]
fn multiline_labels_resolve_but_over_budget_names_stay_literal() {
    let long = "a".repeat(LABEL_BYTES + 1);
    let gap = gap();
    let src = format!(
        "[multi line][] [multi line] [ref][{long}] [^{long}] [^ok]\r\n\r\n{gap}{gap}\r\n[multi\r\nline]: https://example.test\r\n[{long}]: hidden.md\r\n\r\n[^{long}]: 未编号\r\n\r\n[^ok]: 正常\r\n"
    );
    let doc = open(&src);
    let page = doc.page().unwrap();
    assert!(doc.display.starts_with(&format!(
        "multi line multi line [ref][{long}] [^{long}] [1]"
    )));
    assert_eq!(doc.elements.links.len(), 3);
    assert_eq!(doc.elements.links[0].target, "https://example.test");
    assert_eq!(doc.elements.links[1].target, "https://example.test");
    assert_eq!(page.note_target("#^note-1"), src.find("[^ok]:"));
    let tail = page.project(src.len(), false).unwrap();
    assert!(tail.display.contains(&format!("[^{long}]: 未编号")));
    assert!(tail.display.contains("[1] 正常"));
    assert_eq!(tail.source(), src);
}

#[test]
fn oversized_toc_stays_literal_with_the_full_outline_available() {
    let gap = gap();
    let src = format!(
        "[TOC]\r\n\r\n{}{}{}",
        "# 章节\r\n\r\n".repeat(2_049),
        gap,
        gap
    );
    let doc = open(&src);
    assert!(doc.display.starts_with("[TOC]\n"));
    assert!(doc.elements.links.is_empty());
    assert_eq!(doc.headings.len(), 2_049);
    assert_eq!(
        doc.headings.last().unwrap().source_byte,
        src.rfind("# 章节").unwrap()
    );
    assert_eq!(doc.source(), src);
}
