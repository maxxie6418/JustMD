use super::*;

/// Edit only an unambiguous existing scalar or a flat tag sequence. The
/// parser verifies the result before it can reach a native undo transaction.
pub fn property(source: &str, key: &str, value: &str) -> Option<Edit> {
    let front = &source[..frontmatter_end(source)];
    let normalized = parser_input(front);
    let (field, r) = crate::metadata::locate(&normalized, key)?;
    if field.kind > 1 || value == field.value || r.is_empty() {
        return None;
    }
    let old = &front[r.clone()];
    let quote = |v: &str| format!("'{}'", v.replace('\'', "''"));
    let text = if field.kind == 0 {
        if value.chars().any(char::is_control) || value.len() > 4096 {
            return None;
        }
        if matches!(old, "true" | "false") {
            if !matches!(value, "true" | "false") {
                return None;
            }
            value.into()
        } else if old.parse::<f64>().is_ok() {
            if value.trim() != value || !value.parse::<f64>().is_ok_and(f64::is_finite) {
                return None;
            }
            value.into()
        } else {
            quote(value)
        }
    } else {
        let tags: Vec<_> = value.lines().collect();
        if tags.len() > 128
            || tags
                .iter()
                .any(|s| s.is_empty() || s.chars().any(char::is_control))
        {
            return None;
        }
        if old.contains(['\r', '\n']) && old.contains('#') {
            return None;
        }
        let values = tags.iter().map(|v| quote(v)).collect::<Vec<_>>();
        if old.starts_with('-') && !values.is_empty() {
            let prefix = &front[line_start(front, r.start)..r.start];
            if !prefix.trim().is_empty() {
                return None;
            }
            format!(
                "- {}",
                values.join(&format!("{}{prefix}- ", eol(front, r.start)))
            )
        } else {
            format!("[{}]", values.join(", "))
        }
    };
    let mut updated = normalized.into_owned();
    updated.replace_range(r.clone(), &parser_input(&text));
    let (check, _) = crate::metadata::locate(&updated, key)?;
    if check.kind != field.kind || check.value != value {
        return None;
    }
    let len = text.len();
    Some(change(source, r, text, 0..len))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn apply(s: &str, k: &str, v: &str) -> String {
        let e = property(s, k, v).unwrap();
        let mut next = s.to_owned();
        next.replace_range(bytes(s, e.range).unwrap(), &e.text);
        next
    }
    #[test]
    fn patches_only_the_requested_value() {
        for sep in ["\r\n", "\n", "\r"] {
            let doc="---\n标题: '日记🌊' # 保留\nother: {k: [1, 2]}\ntags: [海, 海岸] # tag\nlitemark_tables: {}\ncount: 2\n---\n正文".replace('\n',sep);
            assert_eq!(
                apply(&doc, "标题", "甲: 乙's"),
                doc.replace("'日记🌊'", "'甲: 乙''s'")
            );
            assert_eq!(
                apply(&doc, "tags", "假日\n🌊"),
                doc.replace("[海, 海岸]", "['假日', '🌊']")
            );
            assert_eq!(
                apply(&doc, "count", "3"),
                doc.replace("count: 2", "count: 3")
            );
            for key in ["litemark_tables", "other", "missing", "count"] {
                assert!(property(&doc, key, "不修改").is_none());
            }
        }
    }
    #[test]
    fn block_tags_and_protected_fields() {
        let s = "---\ntags:\n  - 海\n  - 晴\n# 注释\nother: 1\n---\n";
        assert_eq!(
            apply(s, "tags", "海\n晴\n☕"),
            s.replace("- 海\n  - 晴", "- '海'\n  - '晴'\n  - '☕'")
        );
        for s in [
            "---\ntags:\n- 甲 # 保留\n- 乙\n---",
            "---\ntags: [1, 2]\n---",
            "---\ntags: [a]\ntags: [b]\n---",
        ] {
            assert!(property(s, "tags", "新").is_none());
        }
    }
}
