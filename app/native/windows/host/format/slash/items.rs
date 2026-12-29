//! The labels, aliases and selected samples match src/features/editor-tools.ts.
//! RichEdit owns the typed line. Confirming a choice is one undoable change.
use super::*;
use Command::*;
use std::ops::Range;

pub(super) struct Item(
    pub &'static str,
    &'static str,
    Option<Command>,
    &'static str,
);

const ITEMS: &[Item] = &[
    Item("正文", "text paragraph", None, "正文内容"),
    Item("一级标题", "h1 heading", Some(Heading(1)), "标题"),
    Item("二级标题", "h2 heading", Some(Heading(2)), "标题"),
    Item("三级标题", "h3 heading", Some(Heading(3)), "标题"),
    Item("无序列表", "list bullet", Some(Bullet), "列表项"),
    Item("有序列表", "ordered list", Some(Ordered), "列表项"),
    Item("待办事项", "task todo", Some(Task), "待办事项"),
    Item("引用", "quote", Some(Quote), "引用内容"),
    Item("代码块", "code", Some(Fence), "// 在这里输入代码"),
    Item("表格", "table", Some(Table), ""),
    Item("分割线", "divider hr", Some(Rule), ""),
];

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Query {
    pub range: Range<usize>,
    line: String,
}

impl Query {
    pub fn read(view: &text::View) -> Option<Self> {
        let at = view.selection();
        if !at.is_empty() || view.composing() {
            return None;
        }
        let (line, local) = view.selection_context()?;
        Self::parse(line, local.start, at.start)
    }

    fn parse(line: String, local: usize, caret: usize) -> Option<Self> {
        // selection_context samples at most 1024 UTF-16 units on either
        // side. A clipped prefix must never be interpreted as a new line.
        if local >= 1024
            || !line.trim_start().starts_with(['/', '／', '、'])
            || line.encode_utf16().count() != local
        {
            return None;
        }
        Some(Self {
            range: caret.checked_sub(local)?..caret,
            line,
        })
    }

    pub fn choices(&self) -> Vec<&'static Item> {
        let mut chars = self.line.trim_start().chars();
        chars.next();
        let q = chars.as_str().trim().to_ascii_lowercase();
        ITEMS
            .iter()
            .filter(|item| {
                q.is_empty()
                    || item.0.contains(&q)
                    || item.1.contains(&q)
                    || q.contains(' ') && format!("{} {}", item.0, item.1).contains(&q)
            })
            .collect()
    }

    // In instant mode, exclude fences and metadata. Run the block parser
    // only once on opening a matching line, never for every filter key.
    pub fn paragraph(&self, source: &str) -> bool {
        use pulldown_cmark::{Event, Options, Parser, Tag};
        let source = source.replace('\r', "\n");
        let mut left = self.range.start;
        let Some(byte) = source.char_indices().find_map(|(i, c)| {
            if left == 0 {
                return Some(i);
            }
            left = left.saturating_sub(c.len_utf16());
            None
        }) else {
            return false;
        };
        let slash = byte + self.line.len() - self.line.trim_start().len();
        Parser::new_ext(&source, Options::all())
            .into_offset_iter()
            .take_while(|(_, r)| r.start <= slash)
            .any(|(event, r)| r.contains(&slash) && matches!(event, Event::Start(Tag::Paragraph)))
    }

    pub fn replacement(&self, item: &Item, source: &str) -> Option<Edit> {
        let sample = item.3;
        let len = sample.encode_utf16().count();
        let (mut text, selection) = match item.2 {
            None => (sample.to_owned(), 0..len),
            Some(cmd) => {
                let edit = commands::edit(sample, 0..len, cmd)?;
                if edit.range != (0..len) {
                    return None;
                }
                (edit.text, edit.selection)
            }
        };
        // Preserve neighbouring paragraphs. A standalone "---" directly
        // after text would otherwise turn that text into a Setext heading.
        let mut base = self.range.start;
        if matches!(item.2, Some(Rule | Table | Fence)) {
            let mut units = source.encode_utf16();
            if self.range.start >= 2 && units.nth(self.range.start - 2).is_some_and(|v| v != 13) {
                text.insert(0, '\r');
                base += 1;
            }
            if source
                .encode_utf16()
                .nth(self.range.end + 1)
                .is_some_and(|v| v != 13)
            {
                text.push('\r');
            }
        }
        Some(Edit {
            range: self.range.clone(),
            text,
            selection: base + selection.start..base + selection.end,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn query(prefix: &str, line: &str) -> Query {
        let len = line.encode_utf16().count();
        Query::parse(line.to_owned(), len, prefix.encode_utf16().count() + len).unwrap()
    }

    #[test]
    fn filter_accepts_chinese_delimiters_labels_and_english_aliases() {
        let matches = |line: &str| {
            query("", line)
                .choices()
                .iter()
                .map(|item| item.0)
                .collect::<Vec<_>>()
        };
        assert_eq!(matches("/").len(), 11);
        assert_eq!(matches("　／ 标题 "), ["一级标题", "二级标题", "三级标题"]);
        assert_eq!(matches("、 H2"), ["二级标题"]);
        assert_eq!(matches("/TODO"), ["待办事项"]);
        assert_eq!(matches(" /list"), ["无序列表", "有序列表"]);
        assert_eq!(matches("/hr"), ["分割线"]);
        assert!(matches("/不存在").is_empty());
        assert!(Query::parse("a/b".into(), 3, 3).is_none());
        assert!(Query::parse("/list".into(), 4, 4).is_none());
        assert!(Query::parse(format!("/{}", "x".repeat(1023)), 1024, 4000).is_none());
        let prefix = "🧭\r\r";
        let q = query(prefix, "／表格");
        assert_eq!(q.range, 4..7);
        assert!(q.paragraph("🧭\r\r／表格"));
        assert!(!query("~~~\r", "/").paragraph("~~~\r/\r~~~"));
    }

    #[test]
    fn command_templates_replace_only_the_query_and_select_the_sample() {
        let prefix = "🧭\r\r";
        let q = query(prefix, "/");
        for item in q.choices() {
            let edit = q.replacement(item, "🧭\r\r/").unwrap();
            assert_eq!(edit.range, 4..5);
            let offset = edit.range.start;
            let selection = edit.selection.start - offset..edit.selection.end - offset;
            let units = edit.text.encode_utf16().collect::<Vec<_>>();
            let expected = if item.2 == Some(Table) {
                "列1"
            } else {
                item.3
            };
            assert_eq!(
                String::from_utf16(&units[selection]).unwrap(),
                expected,
                "{}",
                item.0
            );
        }
        let q = query("甲\r", "／hr");
        let edit = q.replacement(q.choices()[0], "甲\r／hr\r乙").unwrap();
        assert_eq!(edit.text, "\r---\r");
        assert_eq!(edit.selection, 6..6);
    }
}
