//! The reader, the plain source and the current instant block have different
//! selection semantics. Only the explicit paste command reads clipboard data.
use super::*;
use justmd_native::table_edit as grid;
use std::ops::Range;
use windows::Win32::System::{
    DataExchange::{IsClipboardFormatAvailable, RegisterClipboardFormatW},
    Ole::{CF_BITMAP, CF_UNICODETEXT},
};

pub(super) const CUT: u16 = 1;
pub(super) const CLIP_COPY: u16 = 2;
pub(super) const PASTE: u16 = 3;
pub(super) const ALL: u16 = 4;

fn entries(
    editable: bool,
    instant: bool,
    selected: bool,
    multi: bool,
    paste: bool,
) -> Vec<(&'static str, u16, bool)> {
    let mut menu = vec![];
    if editable {
        menu.push(("剪切\tCtrl+X", CUT, !selected || multi));
    }
    menu.push(("复制\tCtrl+C", CLIP_COPY, !selected));
    if editable {
        menu.push(("粘贴\tCtrl+V", PASTE, !paste));
    }
    let all = if !editable {
        "全选正文"
    } else if instant {
        "全选当前块"
    } else {
        "全选\tCtrl+A"
    };
    menu.push((all, ALL, false));
    if editable && !multi {
        menu.push(("", 0, true));
        for id in [BOLD, ITALIC, STRIKE, CODE] {
            menu.push((crate::toolbar::label(id), id, false));
        }
    }
    menu
}

fn has_paste(table: bool) -> bool {
    unsafe {
        if table {
            return IsClipboardFormatAvailable(CF_UNICODETEXT.0.into()).is_ok();
        }
        [
            CF_UNICODETEXT.0.into(),
            CF_BITMAP.0.into(),
            RegisterClipboardFormatW(w!("PNG")),
        ]
        .into_iter()
        .any(|f| f != 0 && IsClipboardFormatAvailable(f).is_ok())
    }
}

// RichEdit normalizes breaks to CR. Normalize to LF without changing their
// UTF-16 length, so ranges returned by the Markdown parser still line up.
fn block(text: &str, at: usize) -> Range<usize> {
    let normalized = text.replace('\r', "\n");
    let mut pos = 0;
    let byte = normalized
        .char_indices()
        .find_map(|(i, c)| {
            if pos >= at {
                return Some(i);
            }
            pos += c.len_utf16();
            None
        })
        .unwrap_or(normalized.len());
    let parser = pulldown_cmark::Parser::new_ext(&normalized, pulldown_cmark::Options::all());
    for (event, range) in parser.into_offset_iter() {
        if range.start > byte {
            break;
        }
        if matches!(event, pulldown_cmark::Event::Start(_))
            && (range.contains(&byte) || range.end == byte && byte == normalized.len())
        {
            let start = normalized[..range.start].encode_utf16().count();
            return start
                ..start
                    + normalized[range]
                        .trim_end_matches('\n')
                        .encode_utf16()
                        .count();
        }
    }
    at..at
}

impl Host {
    pub(super) fn document_menu(&mut self, msg: &MSG) -> Result<()> {
        // An opt-in UI test must prove isolation before even querying which
        // formats are available. The ordinary fast checks pass a stub instead.
        #[cfg(test)]
        station::verify()?;
        #[cfg(test)]
        if station::local() {
            return self.document_menu_using(
                msg,
                |_| station::data::available(),
                chrome::context_menu,
            );
        }
        self.document_menu_using(msg, has_paste, chrome::context_menu)
    }

    fn document_menu_using(
        &mut self,
        msg: &MSG,
        can_paste: impl FnOnce(bool) -> bool,
        track: impl FnOnce(HWND, POINT, &[(&str, u16, bool)]) -> Result<u16>,
    ) -> Result<()> {
        let Some(view) = &self.view else {
            return Ok(());
        };
        let edit = view.handle();
        let at = if msg.message == WM_RBUTTONUP {
            if view.selection().is_empty() && view.editable {
                let p = POINTL {
                    x: msg.lParam.0 as i16 as i32,
                    y: (msg.lParam.0 >> 16) as i16 as i32,
                };
                let hit = unsafe {
                    SendMessageW(
                        edit,
                        WM_USER + 39,
                        None,
                        Some(LPARAM((&raw const p) as isize)),
                    )
                }
                .0;
                if let Ok(hit) = usize::try_from(hit)
                    && view.len().is_some_and(|n| hit <= n)
                {
                    view.set_selection(hit..hit);
                }
            }
            msg.pt
        } else {
            caret(view).unwrap_or_else(|_| {
                let mut p = POINT { x: 32, y: 92 };
                unsafe {
                    let _ = ClientToScreen(edit, &mut p);
                }
                p
            })
        };
        let range = view.selection();
        let marked = text::grid::selected(edit, range.clone());
        let table =
            view.instant() && (marked.is_some() || text::grid::field(edit, range.start).is_some());
        let multi = marked.as_ref().is_some_and(|m| m.cells.len() > 1)
            || table
                && !range.is_empty()
                && text::grid::field(edit, range.start) != text::grid::field(edit, range.end);
        let rows = entries(
            view.editable,
            view.instant(),
            !range.is_empty() || marked.is_some(),
            multi,
            view.editable && can_paste(table),
        );
        let id = track(self.window, at, &rows)?;
        if view.composing()
            || view.selection() != range
            || !rows
                .iter()
                .any(|&(_, key, disabled)| key == id && !disabled)
        {
            return Ok(());
        }
        #[cfg(test)]
        if matches!(id, CLIP_COPY | CUT | PASTE) {
            station::verify()?;
            if station::local() {
                return station::data::transfer(view, id);
            }
        }
        match id {
            CLIP_COPY => {
                if let Some(cells) = marked {
                    return tables::selection::copy(self.window, cells);
                } else if !view.source()
                    && let Some(tsv) = text::grid::copy(edit, range.clone())
                {
                    text::copy_source(self.window, &tsv)?;
                } else if table
                    && grid::locate(&view.content()?, range.start)
                        .is_some_and(|cell| cell.range == range || multi)
                {
                    return self.table_command(tables::COPY_CELLS);
                } else {
                    view.copy();
                }
            }
            CUT => unsafe {
                SendMessageW(edit, WM_CUT, None, None);
            },
            PASTE => {
                if table {
                    if marked.is_some()
                        || multi
                        || range.is_empty()
                        || grid::locate(&view.content()?, range.start)
                            .is_some_and(|cell| cell.range == range)
                    {
                        return self.table_command(tables::PASTE_CELLS);
                    }
                } else if self.paste_image(false)? {
                    return Ok(());
                }
                unsafe {
                    SendMessageW(edit, WM_PASTE, None, None);
                }
            }
            ALL if view.instant() => view.set_selection(block(&view.content()?, range.start)),
            ALL => view.select_all(),
            _ => self.format(id)?,
        }
        Ok(())
    }
}

#[test]
fn context_modes_and_block_selection() {
    let preview = entries(false, false, true, false, true);
    assert_eq!(
        preview,
        [("复制\tCtrl+C", CLIP_COPY, false), ("全选正文", ALL, false)]
    );
    let empty = entries(true, true, false, false, true);
    assert!(empty.iter().any(|&(_, id, disabled)| id == CUT && disabled));
    assert!(
        empty
            .iter()
            .any(|&(_, id, disabled)| id == BOLD && !disabled)
    );
    let cells = entries(true, true, true, true, false);
    assert!(!cells.iter().any(|&(_, id, _)| id == BOLD));
    assert!(
        cells
            .iter()
            .any(|&(_, id, disabled)| id == PASTE && disabled)
    );
    assert_eq!(block("# 🧭\r\r正文\r同段\r\r结束", 7), 6..11);
    assert_eq!(block("一\r\r二", 4), 3..4);
}

#[cfg(test)]
pub(super) fn check(host: &mut Host, start: usize) -> Result<()> {
    // Send only the local event to the menu handler. No pointer, system
    // popup, real clipboard contents or active-desktop keyboard state.
    let source = host.view.as_ref().unwrap().content()?;
    for mode in [RAW, INSTANT] {
        host.command(mode, 0)?;
        let view = host.view.as_ref().unwrap();
        let right = MSG {
            hwnd: view.handle(),
            message: WM_RBUTTONUP,
            ..Default::default()
        };
        view.set_selection(start..start + 3);
        host.document_menu_using(
            &right,
            |_| false,
            |_, _, rows| {
                for id in [CUT, CLIP_COPY, ALL, BOLD, ITALIC, STRIKE, CODE] {
                    assert!(
                        rows.iter()
                            .any(|&(_, cmd, disabled)| cmd == id && !disabled)
                    );
                }
                assert!(
                    rows.iter()
                        .any(|&(_, cmd, disabled)| cmd == PASTE && disabled)
                );
                Ok(BOLD)
            },
        )?;
        host.edited(None)?;
        let view = host.view.as_ref().unwrap();
        assert_eq!(view.content()?, source.replace("旧码头", "**旧码头**"));
        assert_eq!(view.selection(), start + 2..start + 5);
        host.command(UNDO, 0)?;
        host.edited(None)?;
        let view = host.view.as_ref().unwrap();
        assert_eq!(view.content()?, source);
        view.set_selection(start..start + 3);
        host.document_menu_using(
            &right,
            |_| true,
            |_, _, rows| {
                assert!(
                    rows.iter()
                        .any(|&(_, cmd, disabled)| cmd == PASTE && !disabled)
                );
                Ok(ALL)
            },
        )?;
        let view = host.view.as_ref().unwrap();
        let expected = if mode == RAW {
            0..source.encode_utf16().count()
        } else {
            block(&source, start)
        };
        assert_eq!(view.selection(), expected);
    }
    Ok(())
}
