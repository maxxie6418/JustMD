//! Read-only disk probes and bounded, plain-text comparisons for both shells.
use crate::{
    open_checked, projection::frontmatter_end, read_error, read_limited, size_error,
    windowed::READ_LIMIT,
};
use justmd_core::{disk::utf8_content_revision, storage::decode_markdown};
use pulldown_cmark::{Event, Options, Parser, Tag};
use similar::{Algorithm, DiffTag, TextDiff};
use std::{borrow::Cow, fmt::Write, path::Path, time::Duration};

pub fn file_revision(path: &Path) -> Result<u64, String> {
    let (_, _, mut input) = open_checked(path, READ_LIMIT)?;
    let revision = utf8_content_revision(&mut input).map_err(read_error)?;
    if input.limit() == 0 {
        return Err(size_error(READ_LIMIT));
    }
    revision.ok_or_else(|| "该文件不是有效的 UTF-8 文本。".into())
}

/// Pass the original Markdown without BOM. The returned revision and right
/// column always describe the same read, even during a second external save.
pub fn compare_file(
    path: &Path,
    current: &str,
    source: bool,
) -> Result<(u64, String, String), String> {
    if current.len() as u64 > READ_LIMIT {
        return Err("比较文档不能超过 128 MiB。".into());
    }
    let (_, bytes, revision) = read_limited(path, READ_LIMIT, |_| {})?;
    let disk = decode_markdown(bytes)?;
    let (left, right) = compare(&normalize(current), &normalize(&disk.text), source);
    Ok((revision, left, right))
}

fn normalize(text: &str) -> Cow<'_, str> {
    if text.contains('\r') {
        text.replace("\r\n", "\n").replace('\r', "\n").into()
    } else {
        text.into()
    }
}

const TRUNCATED: &str = "… 仅显示部分差异";
const MAX_LINE: usize = 2048;
const MAX_ROWS: usize = 256;

fn compare(left: &str, right: &str, source: bool) -> (String, String) {
    if left == right {
        let message = "正文一致，请检查 UTF-8 BOM 或换行格式的变化。";
        return (message.into(), message.into());
    }
    let body = left.trim_end_matches('\n');
    if body == right.trim_end_matches('\n') {
        let ending = |text: &str| format!("文件末尾有 {} 个换行符。", text.len() - body.len());
        return (ending(left), ending(right));
    }
    // Avoid building an unbounded diff index for extremely long documents.
    if [left, right]
        .iter()
        .any(|s| s.len() > 2 * 1024 * 1024 || s.lines().take(40001).count() > 40000)
    {
        let first = left
            .split_inclusive('\n')
            .zip(right.split_inclusive('\n'))
            .take_while(|(a, b)| a == b)
            .count();
        let excerpt = |text: &str, other: &str, marker| {
            let peer = other.split_inclusive('\n').nth(first).unwrap_or("");
            let mut out = String::new();
            for (i, line) in text
                .split_inclusive('\n')
                .enumerate()
                .skip(first.saturating_sub(3))
                .take(7)
            {
                row(
                    &mut out,
                    i,
                    if i == first { marker } else { ' ' },
                    line,
                    peer,
                );
            }
            out.push_str(TRUNCATED);
            out
        };
        return (excerpt(left, right, '−'), excerpt(right, left, '+'));
    }
    let diff = TextDiff::configure()
        .algorithm(Algorithm::Patience)
        .timeout(Duration::from_millis(160))
        .diff_lines(left, right);
    let header_lines = |text: &str| text[..frontmatter_end(text)].lines().count();
    let (lh, rh) = (header_lines(left), header_lines(right));
    let (mut a, mut b) = (String::new(), String::new());
    let mut rows = 0;
    for group in diff.grouped_ops(3) {
        if rows > 0 {
            a.push_str("…\n");
            b.push_str("…\n");
        }
        for op in group {
            let (x, y) = (op.old_range(), op.new_range());
            let changed = op.tag() != DiffTag::Equal;
            for k in 0..x.len().max(y.len()) {
                if rows >= MAX_ROWS || a.len().max(b.len()) >= 64 * 1024 {
                    a.push_str(TRUNCATED);
                    b.push_str(TRUNCATED);
                    return (a, b);
                }
                let l = diff.old_slices()[x.clone()].get(k).copied();
                let r = diff.new_slices()[y.clone()].get(k).copied();
                let (i, j) = (x.start + k, y.start + k);
                let raw = source || i < lh || j < rh;
                let old = readable(l.unwrap_or(""), raw);
                let new = readable(r.unwrap_or(""), raw);
                // A link target or emphasis may be the only change. Retain
                // literal markup on such rows so the change remains visible.
                let literal = changed && old == new;
                if let Some(line) = l {
                    row(
                        &mut a,
                        i,
                        if changed { '−' } else { ' ' },
                        if literal { line } else { &old },
                        &new,
                    );
                } else {
                    a.push('\n');
                }
                if let Some(line) = r {
                    row(
                        &mut b,
                        j,
                        if changed { '+' } else { ' ' },
                        if literal { line } else { &new },
                        &old,
                    );
                } else {
                    b.push('\n');
                }
                rows += 1;
            }
        }
    }
    (a, b)
}

fn row(out: &mut String, index: usize, marker: char, line: &str, peer: &str) {
    let text = line.trim_end_matches('\n');
    // Long rows need a shared window around the first difference, even if
    // the differing code point is the final character of a huge paragraph.
    let start = if marker != ' ' && text.len() > MAX_LINE {
        let common = text
            .bytes()
            .zip(peer.bytes())
            .take_while(|(a, b)| a == b)
            .count();
        text.floor_char_boundary(common.saturating_sub(MAX_LINE / 2))
    } else {
        0
    };
    let end = text.floor_char_boundary(start + MAX_LINE);
    let _ = writeln!(
        out,
        "{:>4} {marker} {}{}{}",
        index + 1,
        if start > 0 { "…" } else { "" },
        &text[start..end],
        if end < text.len() { "…" } else { "" }
    );
}

fn readable(line: &str, raw: bool) -> Cow<'_, str> {
    if raw || line.len() > MAX_LINE {
        return line.into();
    }
    let mut out = String::new();
    for event in Parser::new_ext(
        line,
        Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS | Options::ENABLE_MATH,
    ) {
        match event {
            Event::Text(t) | Event::Code(t) | Event::InlineMath(t) | Event::DisplayMath(t) => {
                out.push_str(&t)
            }
            // Preserve the destination even when the label changes as well.
            Event::Start(Tag::Link { .. } | Tag::Image { .. }) => return line.into(),
            Event::TaskListMarker(done) => out.push_str(if done { "☑ " } else { "☐ " }),
            _ => {}
        }
    }
    if out.is_empty() {
        line.into()
    } else {
        out.into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ReadingDocument;
    use std::fs;

    #[test]
    fn probe_matches_snapshot_across_utf8_boundaries_and_rejects_partial_input() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("文档.MARKDOWN");
        for split in 1..4 {
            let raw = format!("\u{feff}{}🌊\r\n尾", "a".repeat(64 * 1024 - 3 - split));
            fs::write(&path, &raw).unwrap();
            let (_, _, snapshot) = read_limited(&path, READ_LIMIT, |_| {}).unwrap();
            assert_eq!(file_revision(&path).unwrap(), snapshot);
            fs::write(&path, &raw.as_bytes()[..64 * 1024]).unwrap();
            assert_eq!(
                file_revision(&path).unwrap_err(),
                "该文件不是有效的 UTF-8 文本。"
            );
        }
    }

    #[test]
    fn probe_handles_the_full_read_only_limit_and_growth_after_open() {
        use std::io::{Read, Write};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("limit.md");
        let mut file = fs::File::create(&path).unwrap();
        let (_, _, mut bounded) = open_checked(&path, 8).unwrap();
        file.write_all(b"1234567890").unwrap();
        assert_eq!(
            utf8_content_revision(&mut bounded).unwrap(),
            Some(justmd_core::disk::content_revision(b"123456789"))
        );
        assert_eq!(bounded.limit(), 0);
        file.set_len(READ_LIMIT).unwrap();
        let bytes = b"1234567890"
            .as_slice()
            .chain(std::io::repeat(0).take(READ_LIMIT - 10));
        assert_eq!(
            Some(file_revision(&path).unwrap()),
            utf8_content_revision(bytes).unwrap()
        );
        file.set_len(READ_LIMIT + 1).unwrap();
        assert_eq!(file_revision(&path).unwrap_err(), size_error(READ_LIMIT));
    }

    #[cfg(unix)]
    #[test]
    fn probe_checks_the_canonical_target_extension() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("plain.txt");
        let link = dir.path().join("disguised.md");
        fs::write(&target, "text").unwrap();
        std::os::unix::fs::symlink(target, &link).unwrap();
        assert!(file_revision(&link).unwrap_err().contains(".md"));
    }

    #[test]
    fn probe_tracks_exact_original_bytes_and_same_size_replacements() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("🌲.md");
        let replacement = dir.path().join("临时文件");
        let raw = "\u{feff}---\r\ntitle: 原\r\n---\r\n# 原\r\n";
        fs::write(&path, raw).unwrap();
        let doc = ReadingDocument::open(&path).unwrap();
        assert_ne!(doc.revision, 0);
        assert_eq!(doc.revision, file_revision(&path).unwrap());
        assert_eq!(doc.properties[0].value, "原");
        assert_eq!(doc.format_label(), "UTF-8 BOM · CRLF");
        let current = doc.source();
        fs::write(&path, &current).unwrap();
        let no_bom = file_revision(&path).unwrap();
        assert_ne!(doc.revision, no_bom);
        assert!(
            compare_file(&path, &current, false)
                .unwrap()
                .1
                .contains("BOM")
        );
        fs::write(&path, current.replace("\r\n", "\n")).unwrap();
        let (lf, left, right) = compare_file(&path, &current, true).unwrap();
        assert_ne!(lf, no_bom);
        assert_eq!(left, right);
        assert!(right.contains("换行"));
        fs::write(&replacement, raw.replace('原', "新")).unwrap();
        fs::rename(&replacement, &path).unwrap();
        let (new, left, right) = compare_file(&path, &current, false).unwrap();
        assert_ne!(new, doc.revision);
        assert_eq!(new, file_revision(&path).unwrap());
        assert!(left.contains("2 − title: 原"));
        assert!(right.contains("4 + 新"));
        assert_eq!(doc.source(), current);
        assert_eq!(fs::read_to_string(&path).unwrap(), raw.replace('原', "新"));
    }

    #[test]
    fn probe_and_comparison_reject_missing_invalid_and_oversized_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.markdown");
        let check = |expected: &str| {
            assert!(file_revision(&path).unwrap_err().contains(expected));
            assert!(
                compare_file(&path, "old", true)
                    .unwrap_err()
                    .contains(expected)
            );
        };
        fs::write(&path, [0xff]).unwrap();
        check("UTF-8");
        fs::File::create(&path)
            .unwrap()
            .set_len(READ_LIMIT + 1)
            .unwrap();
        check("128 MiB");
        fs::remove_file(&path).unwrap();
        check("无法读取");
        fs::create_dir(&path).unwrap();
        check(".md");
        assert!(file_revision(&dir.path().join("test.txt")).is_err());
    }

    #[test]
    fn readable_diff_keeps_yaml_and_invisible_link_changes() {
        let a = "---\ntitle: '**标题**'\n---\n# **以前**\n[地址](one)\n末尾\n";
        let b = a.replace("以前", "现在").replace("one", "two");
        let (left, right) = compare(a, &b, false);
        assert!(left.contains("2   title: '**标题**'"));
        assert!(left.contains("4 − 以前"));
        assert!(right.contains("4 + 现在"));
        assert!(left.contains("[地址](one)"));
        assert!(right.contains("[地址](two)"));
        let (old, new) = compare("[旧标题](a.md)", "[新标题](b.md)", false);
        assert!(old.contains("a.md") && new.contains("b.md"));
        assert!(right.contains("6   末尾"));
        assert!(compare(a, &b, true).0.contains("# **以前**"));
    }

    #[test]
    fn trailing_newline_is_a_visible_change() {
        let (a, b) = compare("a\nb\n", "a\nb", false);
        assert!(a.contains("1 个换行符"));
        assert!(b.contains("0 个换行符"));
    }

    #[test]
    fn diff_bounds_extreme_input_on_unicode_boundaries() {
        for size in [600, 400_000] {
            let prefix = "中文🗺".repeat(size);
            let (a, b) = compare(&format!("{prefix}旧"), &format!("{prefix}新"), false);
            assert!(a.contains("旧"));
            assert!(b.contains("新"));
            assert!(a.len() < MAX_LINE + 256);
        }
        let common = "行\n".repeat(41_000);
        let long = "🗺文".repeat(30_000);
        let (left, right) = compare(&common, &format!("{common}{long}"), false);
        assert!(left.contains(TRUNCATED));
        assert!(right.contains("41001 + 🗺文"));
        assert!(right.len() < MAX_LINE + 256);
        let (_, many) = compare("", "新增\n".repeat(10_000).as_str(), false);
        assert!(many.ends_with(TRUNCATED));
        assert!(many.lines().count() <= MAX_ROWS + 1);
    }
}
