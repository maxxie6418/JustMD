//! Edits are computed on the exact NSString snapshot. Rust only borrows the
//! source; the owner copies the replacement before mutating the live text.
use super::{Bytes, DisplayRange, file_path};
use crate::commands::{self, Command, Edit};
use crate::{
    ColumnKind,
    table_edit::{self, Action, Alignment},
};
use std::ffi::{c_char, c_void};
use std::ops::Range;
use std::{io::Write, path::Path};
use tempfile::NamedTempFile;

type Change = extern "C" fn(*mut c_void, DisplayRange, Bytes, DisplayRange);

// Values shared with JMDFormat in Commands.h. Never take a Rust enum from C.
fn command(value: u8) -> Option<Command> {
    Some(match value {
        1 => Command::Bold,
        2 => Command::Italic,
        3 => Command::Strike,
        4 => Command::Highlight,
        5 => Command::Code,
        6 => Command::Quote,
        7 => Command::Bullet,
        8 => Command::Ordered,
        9 => Command::Task,
        10 => Command::Rule,
        11 => Command::Fence,
        12 => Command::Mermaid,
        13 => Command::Table,
        14 => Command::Link,
        15 => Command::Enter,
        16 => Command::Indent,
        17 => Command::Outdent,
        21..=26 => Command::Heading(value - 20),
        _ => return None,
    })
}

fn selection(span: DisplayRange) -> Option<Range<usize>> {
    Some(span.start..span.start.checked_add(span.length)?)
}

fn emit(change: Option<Edit>, ctx: *mut c_void, apply: Change) {
    if let Some(edit) = change {
        apply(
            ctx,
            (&edit.range).into(),
            edit.text.as_str().into(),
            (&edit.selection).into(),
        );
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn jmd_format(
    source: Bytes,
    span: DisplayRange,
    value: u8,
    ctx: *mut c_void,
    apply: Change,
) {
    if let (Ok(text), Some(range), Some(cmd)) =
        (unsafe { source.text() }, selection(span), command(value))
    {
        emit(commands::edit(text, range, cmd), ctx, apply);
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn jmd_inline_state(line: Bytes, span: DisplayRange) -> u32 {
    let (Ok(text), Some(range)) = (unsafe { line.text() }, selection(span)) else {
        return 0;
    };
    let mut state = 0;
    for value in 1..=5 {
        if command(value).is_some_and(|cmd| commands::active(text, range.clone(), cmd)) {
            state |= 1 << value;
        }
    }
    state
}

#[unsafe(no_mangle)]
unsafe extern "C" fn jmd_insert_image(
    source: Bytes,
    span: DisplayRange,
    document: *const c_char,
    image: *const c_char,
    ctx: *mut c_void,
    apply: Change,
) {
    let (Ok(text), Some(range)) = (unsafe { source.text() }, selection(span)) else {
        return;
    };
    if image.is_null() {
        return;
    }
    let document = (!document.is_null()).then(|| unsafe { file_path(document) });
    let path = unsafe { file_path(image) };
    emit(
        commands::image(text, range, document.as_deref(), &path),
        ctx,
        apply,
    );
}

// ImageIO has checked the file's dimensions and type. Never derive a path
// from pasteboard-provided names. Keep the exclusive file handle until the
// main thread has applied the command to the same tab and selection.
fn stage(doc: &Path, data: &[u8], ext: &str) -> std::io::Result<NamedTempFile> {
    let Some(dir) = doc.parent() else {
        return Err(std::io::ErrorKind::InvalidInput.into());
    };
    if !doc.is_file()
        || data.is_empty()
        || data.len() > 20 * 1024 * 1024
        || !matches!(ext, "png" | "jpg" | "gif" | "webp" | "bmp" | "avif")
    {
        return Err(std::io::ErrorKind::InvalidInput.into());
    }
    let mut file = tempfile::Builder::new()
        .prefix("image-")
        .suffix(&format!(".{ext}"))
        .tempfile_in(dir)?;
    file.write_all(data)?;
    file.as_file().sync_all()?;
    Ok(file)
}

#[unsafe(no_mangle)]
unsafe extern "C" fn jmd_stage_image(
    document: *const c_char,
    data: Bytes,
    ext: Bytes,
    ctx: *mut c_void,
    path: super::Text,
) -> *mut NamedTempFile {
    let invalid = std::ptr::null_mut();
    if data.data.is_null() || data.length == 0 || data.length > 20 * 1024 * 1024 {
        return invalid;
    }
    let Ok(ext) = (unsafe { ext.text() }) else {
        return invalid;
    };
    let doc = unsafe { file_path(document) };
    let data = unsafe { std::slice::from_raw_parts(data.data, data.length) };
    let Ok(file) = stage(&doc, data, ext) else {
        return invalid;
    };
    let Some(name) = file.path().to_str() else {
        return invalid;
    };
    path(ctx, name.as_ptr(), name.len());
    Box::into_raw(Box::new(file))
}

#[unsafe(no_mangle)]
unsafe extern "C" fn jmd_finish_image(file: *mut NamedTempFile, inserted: bool) {
    if !file.is_null() {
        let mut owner = unsafe { Box::from_raw(file) };
        owner.disable_cleanup(inserted);
    }
}

#[cfg(test)]
#[test]
fn staged_images_are_exclusive_and_cancel_cleans_only_the_lease() {
    let dir = tempfile::tempdir().unwrap();
    let doc = dir.path().join("海边.md");
    assert!(stage(&doc, b"png", "png").is_err());
    std::fs::write(&doc, "original").unwrap();
    assert!(stage(&doc, b"png", "../md").is_err());
    let first = stage(&doc, b"first", "png").unwrap();
    let second = stage(&doc, b"second", "png").unwrap();
    let keep = first.path().to_owned();
    let cancelled = second.path().to_owned();
    assert_ne!(keep, cancelled);
    unsafe {
        jmd_finish_image(Box::into_raw(Box::new(first)), true);
        jmd_finish_image(Box::into_raw(Box::new(second)), false);
    }
    assert!(!cancelled.exists());
    assert_eq!(std::fs::read(&keep).unwrap(), b"first");
    assert_eq!(std::fs::read(&doc).unwrap(), b"original");
}

/// Action IDs agree with JMDTableAction in Commands.h. Combined schema and
/// body changes pass through the same undoable edit as ordinary formatting.
#[unsafe(no_mangle)]
unsafe extern "C" fn jmd_table_edit(
    source: Bytes,
    at: usize,
    value: u8,
    arg: Bytes,
    ctx: *mut c_void,
    apply: Change,
) {
    let (Ok(text), Ok(arg)) = (unsafe { source.text() }, unsafe { arg.text() }) else {
        return;
    };
    let options;
    let action = match value {
        1 => Action::Set(arg),
        2 => Action::Paste(arg),
        3 => Action::Next,
        4 => Action::Previous,
        5 => Action::InsertRow,
        6 => Action::DeleteRow,
        7 => Action::InsertColumn,
        8 => Action::DeleteColumn,
        9..=12 => {
            let Some(cell) = table_edit::locate(text, at) else {
                return;
            };
            match value {
                9 if cell.row > 1 => Action::MoveRow(cell.row - 1),
                10 if cell.row + 1 < cell.rows => Action::MoveRow(cell.row + 1),
                11 if cell.column > 0 => Action::MoveColumn(cell.column - 1),
                12 if cell.column + 1 < cell.columns => Action::MoveColumn(cell.column + 1),
                _ => return,
            }
        }
        13 => Action::Align(Alignment::Left),
        14 => Action::Align(Alignment::Center),
        15 => Action::Align(Alignment::Right),
        16 => Action::Align(Alignment::None),
        17 if arg.is_empty() => Action::Width(None),
        17 => {
            let Ok(width @ 72..=560) = arg.parse::<u16>() else {
                return;
            };
            Action::Width(Some(width))
        }
        18 => Action::Kind(ColumnKind::Text),
        19 => Action::Kind(ColumnKind::Single),
        20 => Action::Kind(ColumnKind::Multi),
        21 => Action::Kind(ColumnKind::Date),
        22 => Action::Kind(ColumnKind::Url),
        23 => {
            options = arg
                .lines()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect::<Vec<_>>();
            Action::Options(&options)
        }
        24 | 25 => Action::Sort {
            descending: value == 25,
        },
        26 => {
            let Some(cell) = table_edit::locate(text, at) else {
                return;
            };
            if cell.row == 0 {
                Action::Set(arg)
            } else {
                Action::Choose(arg)
            }
        }
        27 | 28 => {
            let Ok(index) = arg.parse::<usize>() else {
                return;
            };
            if value == 27 {
                Action::MoveRow(index)
            } else {
                Action::MoveColumn(index)
            }
        }
        29 => {
            let Some((row, column)) = arg.split_once(',') else {
                return;
            };
            let (Ok(row), Ok(column)) = (row.parse(), column.parse()) else {
                return;
            };
            if let Some(current) = table_edit::locate(text, at)
                && let Some(cell) = table_edit::cell(text, current.table, row, column)
            {
                emit(
                    Some(Edit {
                        range: 0..0,
                        text: String::new(),
                        selection: cell.range,
                    }),
                    ctx,
                    apply,
                );
            }
            return;
        }
        _ => return,
    };
    emit(table_edit::edit(text, at, action), ctx, apply);
}

#[repr(C)]
struct CellTarget {
    range: DisplayRange,
    field: DisplayRange,
    row_range: DisplayRange,
    table: usize,
    row: usize,
    column: usize,
    rows: usize,
    columns: usize,
}

#[unsafe(no_mangle)]
unsafe extern "C" fn jmd_table_cell(
    source: Bytes,
    at: usize,
    ctx: *mut c_void,
    cell: extern "C" fn(*mut c_void, CellTarget, Bytes),
) {
    if let Ok(text) = unsafe { source.text() }
        && let Some(value) = table_edit::locate(text, at)
    {
        let target = CellTarget {
            range: (&value.range).into(),
            field: (&value.field_range).into(),
            row_range: (&value.row_range).into(),
            table: value.table,
            row: value.row,
            column: value.column,
            rows: value.rows,
            columns: value.columns,
        };
        cell(ctx, target, value.text.as_str().into());
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn jmd_table_column(
    source: Bytes,
    at: usize,
    ctx: *mut c_void,
    column: extern "C" fn(*mut c_void, u8, u16, Bytes),
) {
    if let Ok(text) = unsafe { source.text() }
        && let Some(value) = table_edit::column(text, at)
    {
        let options = value.options.join("\n");
        column(
            ctx,
            value.kind as u8,
            value.width.unwrap_or_default(),
            options.as_str().into(),
        );
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn jmd_table_copy(
    source: Bytes,
    span: DisplayRange,
    ctx: *mut c_void,
    copy: super::Text,
) {
    if let Ok(text) = unsafe { source.text() }
        && let Some(range) = selection(span)
        && let Some(first) = table_edit::locate(text, range.start)
        && let Some(last) = table_edit::locate(text, range.end)
        && first.table == last.table
        && (first.range != last.range || first.range == range)
        && let Some(output) = table_edit::copy(text, range.start, range.end)
    {
        copy(ctx, output.as_ptr(), output.len());
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn jmd_set_property(
    source: Bytes,
    key: Bytes,
    value: Bytes,
    ctx: *mut c_void,
    apply: Change,
) {
    if let (Ok(text), Ok(key), Ok(value)) =
        (unsafe { source.text() }, unsafe { key.text() }, unsafe {
            value.text()
        })
    {
        emit(commands::property(text, key, value), ctx, apply);
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn jmd_export_html(
    path: *const c_char,
    source: Bytes,
    target: *const c_char,
    ctx: *mut c_void,
    error: super::Text,
) -> bool {
    let path = unsafe { file_path(path) };
    let target = unsafe { file_path(target) };
    let result = unsafe { source.text() }.and_then(|text| crate::export_html(&path, text, &target));
    if let Err(message) = result {
        error(ctx, message.as_ptr(), message.len());
        return false;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    const SAMPLE: &str = include_str!("../../examples/tables.md");

    extern "C" fn changed(
        ctx: *mut c_void,
        range: DisplayRange,
        text: Bytes,
        selection: DisplayRange,
    ) {
        let out = unsafe { &mut *ctx.cast::<Option<Edit>>() };
        *out = Some(Edit {
            range: range.start..range.start + range.length,
            text: unsafe { text.text() }.unwrap_or_default().to_owned(),
            selection: selection.start..selection.start + selection.length,
        });
    }

    fn edit(source: &str, at: usize, code: u8, arg: &str) -> Option<(String, Range<usize>)> {
        let mut result: Option<Edit> = None;
        unsafe {
            jmd_table_edit(
                source.into(),
                at,
                code,
                arg.into(),
                (&raw mut result).cast(),
                changed,
            );
        }
        let result = result?;
        let mut text: Vec<_> = source.encode_utf16().collect();
        text.splice(result.range, result.text.encode_utf16());
        Some((String::from_utf16(&text).unwrap(), result.selection))
    }

    #[test]
    fn table_picker_and_drag_use_source_coordinates() {
        let cell = table_edit::cell(SAMPLE, 0, 1, 1).unwrap();
        extern "C" fn capture(ctx: *mut c_void, cell: CellTarget, _: Bytes) {
            unsafe {
                *ctx.cast::<Option<CellTarget>>() = Some(cell);
            }
        }
        let mut target: Option<CellTarget> = None;
        unsafe {
            jmd_table_cell(
                SAMPLE.into(),
                cell.range.start,
                (&raw mut target).cast(),
                capture,
            );
        }
        let target = target.unwrap();
        assert_eq!(
            (
                target.table,
                target.row,
                target.column,
                target.rows,
                target.columns
            ),
            (0, 1, 1, 4, 5)
        );
        assert_eq!(target.field.start, cell.field_range.start);
        assert_eq!(target.row_range.length, cell.row_range.len());
        let (selected, at) = edit(SAMPLE, cell.range.start, 26, "已发布").unwrap();
        assert_eq!(selected.matches("已发布").count(), 2);
        let (moved, at) = edit(&selected, at.start, 28, "3").unwrap();
        let (moved, at) = edit(&moved, at.start, 27, "2").unwrap();
        let cell = table_edit::locate(&moved, at.start).unwrap();
        assert_eq!(
            (cell.row, cell.column, cell.text.as_str()),
            (2, 3, "已发布")
        );
        let (same, pos) = edit(&moved, at.start, 29, "3,4").unwrap();
        assert_eq!(same, moved);
        assert_eq!(
            table_edit::locate(&same, pos.start).unwrap().text,
            "https://mermaid.js.org"
        );
        assert!(edit(&same, pos.start, 26, "file:///tmp/secret").is_none());
        assert!(edit(&same, pos.start, 29, "-1,0").is_none());
        assert!(edit(&same, pos.start, 27, "0").is_none());
    }

    #[test]
    fn paste_and_temporary_view_keep_yaml_and_mixed_unicode() {
        let source =
            "# 🔎\r\n\r\n| 地点 | 天气 |\r\n| :--- | ---: |\r\n| 码头 | 晴 |\r\n| 灯塔 | 阴 |\r\n";
        let header = table_edit::cell(source, 0, 0, 0).unwrap();
        assert!(edit(source, header.range.start, 2, "a\tb").is_none());
        let (same, at) = edit(source, header.range.start, 29, "1,0").unwrap();
        assert_eq!(same, source);
        let (moved, _) = edit(source, at.start, 28, "1").unwrap();
        assert!(moved.contains("| 天气 | 地点 |\r\n| ---: | :--- |\r\n| 晴 | 码头 |"));
        let (written, _) = edit(source, at.start, 2, "A|B\t多云\n🧭\t晴").unwrap();
        assert!(written.ends_with("| A\\|B | 多云 |\r\n| 🧭 | 晴 |\r\n"));
    }
}
