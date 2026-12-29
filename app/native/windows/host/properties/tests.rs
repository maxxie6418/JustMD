use super::*;
use std::fs;

fn selected(raw: &str, range: std::ops::Range<usize>) -> String {
    String::from_utf16(&raw.encode_utf16().collect::<Vec<_>>()[range]).unwrap()
}

#[test]
fn yaml_selection_stays_inside_top_level_metadata() {
    for sep in ["\r", "\n", "\r\n"] {
        let raw =
            "---\n# 🧭 坐标\nother: {坐标: 42}\n坐标: [1, 2]\n...\n坐标: 正文".replace('\n', sep);
        let start = raw[..raw.find("坐标: [").unwrap()].encode_utf16().count();
        assert_eq!(source::selection(&raw, Some("坐标")), start..start + 2);
        let first = 3 + sep.len();
        assert_eq!(source::selection(&raw, None), first..first);
        assert_eq!(source::selection(&raw, Some("正文")), first..first);
    }
    let flow = "---\r{a: &anchor [1,2], b: *anchor, '地区: 沿海': {a: 1}}\r---\r";
    assert_eq!(
        selected(flow, source::selection(flow, Some("地区: 沿海"))),
        "'地区: 沿海'"
    );
    assert_eq!(
        source::selection("---\rkey: [\r---\rYAML: 正文", Some("YAML")),
        4..4
    );
    assert_eq!(source::selection("正文\rkey: [1]", Some("key")), 0..0);
}

fn choice(host: &Host, key: &str) -> usize {
    host.reader
        .current()
        .unwrap()
        .properties
        .iter()
        .position(|p| p.key == key)
        .unwrap()
        + 1
}

// Invoke the same choice, mode change, property edit and undo as the menu.
// No popup, dialog, clipboard, persistent preferences or real input.
#[test]
fn complex_source_and_tag_history() -> Result<()> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("属性.md");
    let source = "---\n标题: '海岸 🧭'\nother:\n  '路线: 🗺': 嵌套\n'路线: 🗺':\n  起点: 北岛\n  终点: [码头, 灯塔] # 留下\nlitemark_tables: {}\ntags: [观测, '海,岛'] # 标签\n---\n\n正文中也有 路线: 🗺\n";
    let disk = format!("\u{feff}{}", source.replace('\n', "\r\n"));
    let raw = source.replace('\n', "\r");
    fs::write(&path, &disk).unwrap();
    with_window(|window, _| {
        let doc = ReadingDocument::open(&path).unwrap();
        let mut host = Host::new(window)?;
        host.automatic = Mode::Off;
        let view = text::View::prepare(window, &doc, true, host.prefs)?;
        let ticket = host.reader.begin_open();
        host.reader.accept(ticket, doc);
        host.view = Some(view);
        host.tabs.push(Tab {
            path: path.clone(),
            parked: None,
            notice: Notice::default(),
            editor: None,
            draft: Draft::default(),
            protection: Protection::default(),
        });
        host.select_mode(INSTANT)?;
        host.sync()?;
        let id = choice(&host, "路线: 🗺");
        host.property_choice(id, |_, _| panic!("complex values must bypass the dialog"))?;
        let view = host.view.as_ref().unwrap();
        assert!(view.source() && !view.instant());
        let range = view.selection();
        assert_eq!(
            range.start,
            raw[..raw.find("\r'路线: 🗺':").unwrap() + 1]
                .encode_utf16()
                .count()
        );
        assert_eq!(selected(&raw, range), "'路线: 🗺'");
        assert_eq!(view.content()?, raw);
        assert!(!host.tabs[0].draft.dirty());
        host.property_choice(SOURCE, |_, _| panic!("source action opened a dialog"))?;
        assert_eq!(host.view.as_ref().unwrap().selection(), 4..4);
        host.select_mode(INSTANT)?;
        let tags = choice(&host, "tags");
        host.property_choice(tags, |_, _| Ok(None))?;
        assert_eq!(host.view.as_ref().unwrap().content()?, raw);
        host.property_choice(tags, |_, field| {
            assert_eq!(field.kind, 1);
            assert_eq!(field.value, "观测\n海,岛");
            Ok(Some("风向 🌊\nO'Brien".into()))
        })?;
        let updated = raw.replace("[观测, '海,岛']", "['风向 🌊', 'O''Brien']");
        let view = host.view.as_ref().unwrap();
        assert!(view.instant());
        assert_eq!(view.content()?, updated);
        assert!(host.tabs[0].draft.dirty());
        let doc = host.reader.current().unwrap();
        assert_eq!(doc.properties[tags - 1].value, "风向 🌊\nO'Brien");
        assert!(doc.bom());
        host.command(UNDO, 0)?;
        host.sync()?;
        assert_eq!(host.view.as_ref().unwrap().content()?, raw);
        assert!(!host.tabs[0].draft.dirty());
        assert_eq!(fs::read(&path).unwrap(), disk.as_bytes());
        Ok(())
    })
}
