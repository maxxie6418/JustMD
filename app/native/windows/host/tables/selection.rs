//! A table gesture can straddle paragraphs. Only table cells participate.
//! Leave the host clipboard interoperable as ordinary CRLF-separated TSV.
use super::*;
use justmd_native::commands::Edit;
use std::{cell::RefCell, ops::Range};

thread_local! {
    // Keep no clipboard contents. Only our own immutable clipboard generation
    // supplies the boundaries between tables, so an empty spreadsheet row
    // pasted from another app cannot accidentally target a second table.
    static GROUPS:RefCell<(u32,Vec<usize>)>=const{RefCell::new((0,Vec::new()))};
}

pub(in crate::host) fn copy(window: HWND, marked: text::grid::Selected) -> Result<()> {
    text::copy_source(window, &marked.blocks.join("\r\n\r\n"))?;
    let seq = unsafe { GetClipboardSequenceNumber() };
    GROUPS.replace((seq, marked.blocks.iter().map(String::len).collect()));
    Ok(())
}

fn split<'a>(text: &'a str, lengths: &[usize]) -> Option<Vec<&'a str>> {
    let mut rest = text;
    let mut blocks = Vec::new();
    for &n in lengths {
        if !blocks.is_empty() {
            rest = rest.strip_prefix("\r\n\r\n")?;
        }
        let (entry, next) = rest.split_at_checked(n)?;
        blocks.push(entry);
        rest = next;
    }
    rest.is_empty().then_some(blocks)
}

#[test]
fn native_table_mouse_groups_paste_alignment_and_undo() -> Result<()> {
    use windows::Win32::{Graphics::Gdi::*, UI::Controls::EM_POSFROMCHAR};
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("双表.md");
    let source = "# 表格🌊\r\r| 项 | 中 | 右 |\r|---|:---:|---:|\r| 甲 | 中央 | 32 |\r| 乙 | 海水 | 48 |\r\r中间正文不得改动。\r\r| A | B |\r|---|---|\r| 北 | 南 |\r| 东 | 西 |\r\r结尾";
    std::fs::write(&path, source).unwrap();
    let doc = ReadingDocument::open(&path).unwrap();
    crate::host::with_window(|parent, _| unsafe {
        SetWindowPos(
            parent,
            None,
            0,
            0,
            1060,
            960,
            SWP_NOMOVE | SWP_NOACTIVATE | SWP_NOZORDER,
        )?;
        let mut view = text::View::prepare(parent, &doc, true, Preferences::default())?;
        view.show(parent, &doc);
        view.set_instant(true)?;
        let hwnd = view.handle();
        let paint = || {
            let dc = CreateCompatibleDC(None);
            SendMessageW(
                hwnd,
                WM_PRINTCLIENT,
                Some(WPARAM(dc.0 as usize)),
                Some(LPARAM(PRF_CLIENT as isize)),
            );
            let _ = DeleteDC(dc);
        };
        let gesture = |msg, table, row, col| {
            let c = grid::cell(source, table, row, col).unwrap();
            let r = text::grid::field(hwnd, c.range.start).unwrap();
            let l = ((((r.top + r.bottom) / 2) << 16) | (r.left + 18)) as isize;
            SendMessageW(hwnd, msg, None, Some(LPARAM(l)));
        };
        let previous = interactive();
        for enabled in [false, true] {
            text::grid::extended(enabled);
            paint();
            gesture(WM_LBUTTONDOWN, 0, 1, 1);
            gesture(WM_MOUSEMOVE, 0, 2, 2);
            gesture(WM_LBUTTONUP, 0, 2, 2);
            let rect = text::grid::selected(hwnd, view.selection()).unwrap();
            assert_eq!(rect.blocks, ["中央\t32\r\n海水\t48"]);
            assert_eq!(rect.cells.len(), 4);
            gesture(WM_LBUTTONDOWN, 1, 1, 0);
            gesture(WM_MOUSEMOVE, 0, 2, 1);
            gesture(WM_LBUTTONUP, 0, 2, 1);
            let marked = text::grid::selected(hwnd, view.selection()).unwrap();
            assert_eq!(marked.blocks, ["海水\t48", "北"]);
            assert_eq!(marked.cells.len(), 3);
            let tsv = marked.blocks.join("\r\n\r\n");
            let mut groups =
                split(&tsv, &[marked.blocks[0].len(), marked.blocks[1].len()]).unwrap();
            assert_eq!(groups, ["海水\t48", "北"]);
            groups[1] = "西\t东";
            let first = grid::cell(source, 0, 1, 0).unwrap();
            let change = paste_groups(source, first.range.start, &groups).unwrap();
            view.apply_edit(change)?;
            assert_eq!(
                view.content()?,
                source
                    .replace("| 甲 | 中央 |", "| 海水 | 48 |")
                    .replace("| 北 | 南 |", "| 西 | 东 |")
            );
            view.undo(false);
            assert_eq!(view.content()?, source);
            view.apply_edit(clear(source, &marked.cells).unwrap())?;
            assert_eq!(
                view.content()?,
                source
                    .replace("| 乙 | 海水 | 48 |", "| 乙 |  |  |")
                    .replace("| 北 |", "|  |")
            );
            view.undo(false);
            assert_eq!(view.content()?, source);
            view.refresh_overlay(view.content()?)?;
            paint();
            for col in 0..3 {
                let target = grid::cell(source, 0, 1, col).unwrap();
                let expected = text::grid::input(hwnd, target.range.start).unwrap();
                let value = target.text.encode_utf16().collect::<Vec<_>>();
                let editor =
                    Editor::open(parent, &view, source.into(), target, EDIT_CELL, enabled)?;
                let child = editor.input;
                assert_eq!(
                    GetWindowLongPtrW(child, GWL_EXSTYLE) as u32 & WS_EX_CLIENTEDGE.0,
                    0
                );
                let mut origin = POINT::default();
                ClientToScreen(child, &mut origin).ok()?;
                ScreenToClient(hwnd, &mut origin).ok()?;
                let dc = GetDC(Some(child));
                let before = SelectObject(dc, editor.font.into());
                let mut size = SIZE::default();
                GetTextExtentPoint32W(dc, &value, &mut size).ok()?;
                SelectObject(dc, before);
                ReleaseDC(Some(child), dc);
                let raw = SendMessageW(child, EM_POSFROMCHAR, Some(WPARAM(0)), None).0;
                let x = origin.x + raw as i16 as i32;
                let y = origin.y + (raw >> 16) as i16 as i32;
                let r = expected.rect;
                let want = [r.left, (r.left + r.right - size.cx) / 2, r.right - size.cx][col];
                assert!(
                    (x - want).abs() <= 1 && (y - r.top).abs() <= 1,
                    "col {col}: ({x},{y}) expected ({want},{})",
                    r.top
                );
                drop(editor);
            }
            assert_eq!(view.content()?, source);
        }
        text::grid::extended(previous);
        Ok(())
    })?;
    assert_eq!(std::fs::read_to_string(path).unwrap(), source);
    Ok(())
}

pub(super) fn paste_clipboard(
    view: &text::View,
    source: &str,
    at: usize,
    text: &str,
) -> Result<()> {
    let at = text::grid::selected(view.handle(), view.selection())
        .and_then(|s| s.cells.first().map(|r| r.start))
        .unwrap_or(at);
    let seq = unsafe { GetClipboardSequenceNumber() };
    let blocks = GROUPS.with_borrow(|(id, lengths)| {
        if seq != 0 && *id == seq && lengths.len() > 1 {
            split(text, lengths)
        } else {
            None
        }
    });
    if let Some(blocks) = blocks {
        return view.apply_edit(paste_groups(source, at, &blocks).ok_or_else(invalid)?);
    }
    super::paste(view, source, at, text)
}

// Each group uses the ordinary GFM transaction, which validates escaping,
// row and column bounds and table shape. Compose disjoint ranges once for
// RichEdit so a single Undo restores every table and intervening paragraph.
fn paste_groups(source: &str, at: usize, blocks: &[&str]) -> Option<Edit> {
    let start = grid::locate(source, at)?;
    let mut changes = Vec::new();
    for (index, block) in blocks.iter().enumerate() {
        let pos = if index == 0 {
            at
        } else if let Some(c) = grid::cell(source, start.table + index, 1, 0) {
            c.range.start
        } else {
            break;
        };
        changes.push(grid::edit(source, pos, Action::Paste(block))?);
    }
    let selection = changes.first()?.selection.clone();
    changes.retain(|e| !e.range.is_empty() || !e.text.is_empty());
    if changes.is_empty() {
        return Some(Edit {
            range: 0..0,
            text: String::new(),
            selection,
        });
    }
    let units = source.encode_utf16().collect::<Vec<_>>();
    let begin = changes.first()?.range.start;
    let mut cursor = begin;
    let mut merged = Vec::new();
    for change in changes {
        merged.extend_from_slice(units.get(cursor..change.range.start)?);
        merged.extend(change.text.encode_utf16());
        cursor = change.range.end;
    }
    Some(Edit {
        range: begin..cursor,
        text: String::from_utf16(&merged).ok()?,
        selection,
    })
}

pub(super) fn clear(source: &str, cells: &[Range<usize>]) -> Option<Edit> {
    let begin = cells.first()?.start;
    // A delayed mouse command cannot be allowed to remove arbitrary prose
    // if the underlying source changed after the cells were measured.
    let tables = grid::regions(source);
    let mut body = tables
        .iter()
        .flat_map(|t| t.cells.iter().skip(t.columns.len()));
    for field in cells {
        if !body.any(|r| r == field) {
            return None;
        }
    }
    let units = source.encode_utf16().collect::<Vec<_>>();
    let mut cursor = begin;
    let mut next = Vec::new();
    for field in cells {
        next.extend_from_slice(units.get(cursor..field.start)?);
        cursor = field.end;
    }
    let change = Edit {
        range: begin..cursor,
        text: String::from_utf16(&next).ok()?,
        selection: begin..begin,
    };
    // A pipe-less first/last value may become an outer Markdown delimiter.
    // Reject any such structural change instead of deleting surrounding text.
    next.extend_from_slice(units.get(cursor..)?);
    let mut result = String::from_utf16(units.get(..begin)?).ok()?;
    result.push_str(&String::from_utf16(&next).ok()?);
    let shape = |tables: &[grid::Region]| {
        tables
            .iter()
            .map(|t| (t.rows.len(), t.columns.len()))
            .collect::<Vec<_>>()
    };
    (shape(&grid::regions(&result)) == shape(&tables)).then_some(change)
}
