//! Read only the column descriptions used by the existing Markdown editor.
//! A streaming parser accepts both flow and block mappings without expanding
//! YAML aliases or constructing unrelated metadata in memory.
use crate::ColumnKind;
use saphyr_parser::{Event, Parser};
use std::{borrow::Cow, collections::HashMap};

#[derive(Default)]
pub(crate) struct Column {
    pub kind: ColumnKind,
    pub width: u16,
}

pub(crate) type Schemas = HashMap<usize, HashMap<String, Column>>;

pub(crate) fn read(frontmatter: &str) -> Schemas {
    if frontmatter.len() > 256 * 1024 || !frontmatter.contains("litemark_tables") {
        return Schemas::new();
    }
    // The final Markdown --- would start a second YAML document.
    let data = frontmatter.trim_end().trim_end_matches("---");
    parse(data).unwrap_or_default()
}

fn parse(data: &str) -> Option<Schemas> {
    let mut schemas = Schemas::new();
    let mut path: Vec<Option<Cow<'_, str>>> = Vec::new();
    let mut sequence = 0;
    for (index, event) in Parser::new_from_str(data).enumerate() {
        if index >= 16384 || path.len() > 32 {
            return None;
        }
        let (event, _) = event.ok()?;
        match event {
            Event::SequenceStart(..) => sequence += 1,
            Event::SequenceEnd => {
                sequence -= 1;
                if sequence == 0 {
                    path.last_mut()?.take()?;
                }
            }
            _ if sequence > 0 => continue,
            Event::MappingStart(..) => {
                if path.last().is_some_and(Option::is_none) {
                    return None;
                }
                path.push(None);
            }
            Event::MappingEnd => {
                path.pop()?;
                if let Some(key) = path.last_mut() {
                    key.take()?;
                }
            }
            Event::Scalar(value, ..) => {
                let key = path.last_mut()?;
                let Some(field) = key.take() else {
                    *key = Some(value);
                    continue;
                };
                if let [Some(root), Some(number), Some(columns), Some(name), _] = path.as_slice()
                    && root == "litemark_tables"
                    && columns == "columns"
                    && let Ok(table) = number.parse::<usize>()
                    && name.len() <= 512
                    && matches!(field.as_ref(), "type" | "width")
                {
                    let column = schemas
                        .entry(table)
                        .or_default()
                        .entry(name.to_string())
                        .or_default();
                    if field == "type" {
                        column.kind = match value.as_ref() {
                            "single_select" => ColumnKind::Single,
                            "multi_select" => ColumnKind::Multi,
                            "date" => ColumnKind::Date,
                            "url" => ColumnKind::Url,
                            _ => ColumnKind::Text,
                        };
                    } else if let Ok(width) = value.parse::<u16>() {
                        column.width = width.clamp(72, 560);
                    }
                }
            }
            Event::Alias(_) => return None,
            _ => {}
        }
    }
    Some(schemas)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixed_flow_and_block_yaml_match_editor_column_names() {
        let input = "---\ntags: [m, n]\nlitemark_tables:\n  0:\n    columns:\n      状态: {type: single_select, options: [完成, 待办], width: 190}\n      'Due date':\n        type: date\n        width: 999\n  '2': {columns: {Web: {type: url}}}\n---\n";
        let data = read(input);
        assert_eq!(data[&0]["状态"].kind, ColumnKind::Single);
        assert_eq!(data[&0]["状态"].width, 190);
        assert_eq!(data[&0]["Due date"].kind, ColumnKind::Date);
        assert_eq!(data[&0]["Due date"].width, 560);
        assert_eq!(data[&2]["Web"].kind, ColumnKind::Url);
        assert!(read("---\nlitemark_tables: { 0: [\n---\n").is_empty());
    }
}
