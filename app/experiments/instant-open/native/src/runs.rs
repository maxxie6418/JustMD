use pulldown_cmark::{Event, Parser, Tag, TagEnd};

pub(super) fn runs(source: &str, mut emit: impl FnMut(&str, u32)) {
    let mut style = 0;
    let mut stack = Vec::new();
    let mut lists = Vec::new();
    let mut newline = true;
    for event in Parser::new(source) {
        match event {
            Event::Start(tag) => {
                stack.push(style);
                match tag {
                    Tag::Heading { level, .. } => style |= level as u32,
                    Tag::Strong => style |= 8,
                    Tag::Emphasis => style |= 16,
                    Tag::CodeBlock(_) => style |= 32,
                    Tag::BlockQuote(_) => style |= 64,
                    Tag::Link { .. } => style |= 128,
                    Tag::List(start) => lists.push(start),
                    Tag::Item => {
                        if let Some(Some(n)) = lists.last_mut() {
                            emit(&format!("{}.  ", n), style);
                            *n = n.saturating_add(1);
                        } else {
                            emit("•  ", style);
                        }
                        newline = false;
                    }
                    _ => {}
                }
            }
            Event::End(tag) => {
                if matches!(tag, TagEnd::List(_)) {
                    lists.pop();
                }
                if !newline
                    && matches!(
                        tag,
                        TagEnd::Paragraph | TagEnd::Heading(_) | TagEnd::Item | TagEnd::CodeBlock
                    )
                {
                    emit("\n", style);
                    newline = true;
                }
                style = stack.pop().unwrap_or_default();
            }
            Event::Text(s) | Event::Html(s) | Event::InlineHtml(s) => {
                emit(&s, style);
                newline = s.ends_with('\n');
            }
            Event::Code(s) => {
                emit(&s, style | 32);
                newline = false;
            }
            Event::SoftBreak => emit(" ", style),
            Event::HardBreak => {
                emit("\n", style);
                newline = true;
            }
            Event::Rule => {
                emit("────────\n", style | 64);
                newline = true;
            }
            _ => {}
        }
    }
}
