//! Place cited definitions after the article without rewriting Markdown.
//! Delay a list marker if its only content may move to the notes section.
use crate::{ReadingDocument, Span};
use pulldown_cmark::{Event, Tag, TagEnd};
use std::{
    collections::{BTreeMap, HashMap},
    ops::Range,
};

type Entry<'a> = (Event<'a>, Range<usize>);
pub(crate) fn ordered<'a, 'n>(
    parser: impl Iterator<Item = Entry<'a>> + 'n,
    order: &'n HashMap<String, (usize, usize)>,
) -> impl Iterator<Item = Entry<'a>> + 'n
where
    'a: 'n,
{
    let mut deferred = BTreeMap::new();
    let mut tail = Vec::new().into_iter();
    let mut parser = parser.peekable();
    let mut pending_item = None;
    let mut pending_event = None;
    std::iter::from_fn(move || {
        loop {
            if let Some(ev) = pending_event.take().or_else(|| tail.next()) {
                return Some(ev);
            }
            let Some((event, range)) = parser.next() else {
                let (_, group) = deferred.pop_first()?;
                tail = Vec::into_iter(group);
                continue;
            };
            if let Event::Start(Tag::FootnoteDefinition(label)) = &event
                && let Some(&(id, _)) = order.get(&label.to_lowercase())
            {
                let at = range.start;
                let mut group = vec![(event, range)];
                let mut levels = 1usize;
                for pair in parser.by_ref() {
                    match pair.0 {
                        Event::Start(Tag::FootnoteDefinition(_)) => levels += 1,
                        Event::End(TagEnd::FootnoteDefinition) => levels -= 1,
                        _ => {}
                    }
                    group.push(pair);
                    if levels == 0 {
                        break;
                    }
                }
                deferred.insert((id, at), group);
                continue;
            }
            if let Some(item) = pending_item.take() {
                if matches!(event, Event::End(TagEnd::Item)) {
                    continue;
                }
                pending_event = Some((event, range));
                return Some(item);
            }
            if !order.is_empty()
                && matches!(event, Event::Start(Tag::Item))
                && matches!(
                    parser.peek(),
                    Some((Event::Start(Tag::FootnoteDefinition(_)), _))
                )
            {
                pending_item = Some((event, range));
                continue;
            }
            return Some((event, range));
        }
    })
}
impl ReadingDocument {
    pub(crate) fn index_source(&mut self) {
        self.source_order.clear();
        if !self.elements.notes.is_empty()
            && self
                .spans
                .windows(2)
                .any(|pair| pair[0].source.end > pair[1].source.end)
        {
            self.source_order.extend(0..self.spans.len());
            self.source_order.sort_by_key(|&n| self.spans[n].source.end);
        }
    }
    pub(crate) fn source_span(&self, byte: usize, end: bool) -> Option<&Span> {
        let earlier = |span: &Span| span.source.end < byte || !end && span.source.end == byte;
        if self.source_order.is_empty() {
            return self.spans.get(self.spans.partition_point(earlier));
        }
        let i = self
            .source_order
            .partition_point(|&n| earlier(&self.spans[n]));
        self.source_order.get(i).map(|&n| &self.spans[n])
    }
}
#[test]
fn out_of_order_footnotes_keep_both_offset_directions_and_backlinks() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("脚注.md");
    let source = "[^b]: 后引用 🔭\r\n\r\n# 标题\r\n\r\n先[^a]，再[^b]，再次[^a]。\r\n\r\n[^a]: 首条 **批注**\r\n\r\n正文末尾 ==高亮==";
    std::fs::write(&path, source).unwrap();
    let mut doc = ReadingDocument::open(&path).unwrap();
    for enabled in [false, true, false] {
        doc.set_obsidian(enabled);
        let view = &doc.display;
        assert!(
            view.find("正文末尾") < view.find("首条") && view.find("首条") < view.find("后引用")
        );
        for word in [
            "标题",
            "先",
            "再",
            "正文末尾",
            "首条",
            "批注",
            "后引用",
            "🔭",
        ] {
            let byte = source.find(word).unwrap();
            let at = view[..view.find(word).unwrap()].encode_utf16().count();
            assert_eq!(doc.display_offset(byte), Some(at), "{word}");
            assert_eq!(doc.source_offset(at), Some(byte), "{word}");
        }
        for target in [
            "#^note-1",
            "#^note-2",
            "#^back-1-1",
            "#^back-1-2",
            "#^back-2-1",
        ] {
            assert!(doc.resolve_link(target).is_ok(), "{target}");
        }
        assert_eq!(doc.source(), source);
    }
}

#[test]
fn quoted_and_list_definitions_do_not_leave_orphan_markers() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("脚注容器.md");
    let source = "> 保留引文\n>\n> [^q]: 引文注释 📖\n\n- [^l]: 列表注释\n- 保留列表\n\n先[^l]，后[^q]，再[^l]。\n\n末段";
    std::fs::write(&path, source).unwrap();
    let doc = ReadingDocument::open(&path).unwrap();
    let view = &doc.display;
    assert!(
        view.contains("保留引文") && view.contains("保留列表"),
        "{view}"
    );
    assert_eq!(view.matches('•').count(), 1, "{view}");
    assert!(
        view.find("末段").unwrap() < view.find("列表注释").unwrap(),
        "{view}"
    );
    assert!(
        view.find("列表注释").unwrap() < view.find("引文注释").unwrap(),
        "{view}"
    );
    for word in ["保留引文", "保留列表", "列表注释", "引文注释", "末段", "📖"] {
        let byte = source.find(word).unwrap();
        let at = view[..view.find(word).unwrap()].encode_utf16().count();
        assert_eq!(doc.display_offset(byte), Some(at), "{word}");
        assert_eq!(doc.source_offset(at), Some(byte), "{word}");
    }
    for link in [
        "#^note-1",
        "#^note-2",
        "#^back-1-1",
        "#^back-1-2",
        "#^back-2-1",
    ] {
        assert!(doc.resolve_link(link).is_ok(), "{link}");
    }
    assert_eq!(doc.source(), source);
}
