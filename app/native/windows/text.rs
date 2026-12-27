//! A single rich edit child. Rust offsets and RichEdit character positions
//! count UTF-16 units, including exactly one unit per paragraph separator.
use crate::offsets::Offsets;
use justmd_native::{CODE, EMPHASIS, LINK, QUOTE, ReadingDocument, STRONG};
use std::ops::Range;
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::{COLOR_GRAYTEXT, COLOR_HOTLIGHT, COLOR_WINDOWTEXT, GetSysColor},
        System::{DataExchange::*, Memory::*, Ole::CF_UNICODETEXT},
        UI::{
            Controls::{
                EM_GETFIRSTVISIBLELINE, EM_LINEINDEX, EM_LINESCROLL, EM_REPLACESEL, EM_SETREADONLY,
                EM_SETRECT, EM_SETSEL, RichEdit::*,
            },
            HiDpi::GetDpiForWindow,
            Input::KeyboardAndMouse::SetFocus,
            WindowsAndMessaging::*,
        },
    },
    core::{Error, HSTRING, Result},
};

// Every call is synchronous and targets a RichEdit child on the UI thread.
fn send(edit: HWND, message: u32, w: usize, l: isize) -> isize {
    unsafe { SendMessageW(edit, message, Some(WPARAM(w)), Some(LPARAM(l))).0 }
}

pub fn resize(parent: HWND, edit: HWND) {
    unsafe {
        let mut rect = RECT::default();
        if GetClientRect(parent, &mut rect).is_err() || rect.right == 0 || rect.bottom == 0 {
            return;
        }
        let _ = MoveWindow(edit, 0, 0, rect.right, rect.bottom, true);
        let dpi = GetDpiForWindow(parent) as i32;
        let margin = (22 * dpi / 96)
            .max((rect.right - 740 * dpi / 96) / 2)
            .min(rect.right / 3);
        rect.left = margin;
        rect.right -= margin;
        rect.top = (26 * dpi / 96).min(rect.bottom / 3);
        rect.bottom -= rect.top;
        send(edit, EM_SETRECT, 0, &rect as *const _ as isize);
    }
}

fn style(flags: u32) -> CHARFORMATW {
    let heading = (flags & 7) as usize;
    let code = flags & CODE != 0;
    let points = if code {
        11
    } else {
        [12, 23, 18, 15, 14, 12, 11][heading]
    };
    let font = if code { "Consolas" } else { "Segoe UI" };
    let color = if flags & LINK != 0 {
        COLOR_HOTLIGHT
    } else if flags & QUOTE != 0 {
        COLOR_GRAYTEXT
    } else {
        COLOR_WINDOWTEXT
    };
    let mut format = CHARFORMATW {
        cbSize: size_of::<CHARFORMATW>() as u32,
        dwMask: CFM_BOLD | CFM_ITALIC | CFM_SIZE | CFM_FACE | CFM_COLOR,
        yHeight: points * 20,
        crTextColor: COLORREF(unsafe { GetSysColor(color) }),
        ..Default::default()
    };
    if heading != 0 || flags & STRONG != 0 {
        format.dwEffects |= CFE_BOLD;
    }
    if flags & EMPHASIS != 0 {
        format.dwEffects |= CFE_ITALIC;
    }
    for (unit, slot) in font.encode_utf16().zip(&mut format.szFaceName) {
        *slot = unit;
    }
    format
}

fn format(edit: HWND, scope: u32, flags: u32) -> Result<()> {
    let fmt = style(flags);
    if send(
        edit,
        EM_SETCHARFORMAT,
        scope as usize,
        &fmt as *const _ as isize,
    ) == 0
    {
        return Err(Error::new(E_FAIL, "无法设置正文样式。"));
    }
    Ok(())
}

fn populate(edit: HWND, doc: &ReadingDocument, source: bool) -> Result<Offsets> {
    // Insert plain text, even if a code fence contains a literal RTF header.
    let (offsets, text) = Offsets::encode(doc, source);
    send(edit, EM_SETUNDOLIMIT, 0, 0);
    send(edit, EM_EXLIMITTEXT, 0, i32::MAX as isize - 1);
    send(edit, EM_REPLACESEL, 0, text.as_ptr() as isize);
    let query = GETTEXTLENGTHEX {
        flags: GTL_PRECISE | GTL_NUMCHARS,
        codepage: 1200,
    };
    let count = send(edit, EM_GETTEXTLENGTHEX, &query as *const _ as usize, 0);
    if count != (text.len() - 1) as isize {
        return Err(Error::new(E_FAIL, "文档未能完整显示。"));
    }
    if count > 0 {
        format(edit, SCF_ALL, if source { CODE } else { 0 })?;
    }
    if !source {
        for span in &doc.spans {
            if span.flags != 0 && span.len != 0 {
                send(
                    edit,
                    EM_SETSEL,
                    span.start,
                    (span.start + span.len) as isize,
                );
                format(edit, SCF_SELECTION, span.flags)?;
            }
        }
    }
    send(edit, EM_SETSEL, 0, 0);
    if send(edit, EM_SETREADONLY, 1, 0) == 0 {
        return Err(Error::new(E_FAIL, "无法启用只读模式。"));
    }
    Ok(offsets)
}

pub struct View {
    edit: HWND,
    offsets: Offsets,
}

impl Drop for View {
    fn drop(&mut self) {
        unsafe {
            if IsWindow(Some(self.edit)).as_bool() {
                let _ = DestroyWindow(self.edit);
            }
        }
    }
}

impl View {
    pub fn prepare(parent: HWND, doc: &ReadingDocument, source: bool) -> Result<Self> {
        // Keep the current control alive and visible until its replacement is ready.
        let edit = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                MSFTEDIT_CLASS,
                None,
                WS_CHILD
                    | WS_VSCROLL
                    | WINDOW_STYLE((ES_MULTILINE | ES_AUTOVSCROLL | ES_NOHIDESEL) as u32),
                0,
                0,
                0,
                0,
                Some(parent),
                None,
                None,
                None,
            )?
        };
        resize(parent, edit);
        match populate(edit, doc, source) {
            Ok(offsets) => Ok(Self { edit, offsets }),
            Err(error) => {
                unsafe {
                    let _ = DestroyWindow(edit);
                }
                Err(error)
            }
        }
    }

    pub fn show(&self, parent: HWND, doc: &ReadingDocument) {
        let mut name = doc.path().file_name().unwrap_or_default().to_owned();
        if self.offsets.source() {
            name.push(" — Markdown 源码（只读）");
        }
        unsafe {
            let _ = SetWindowTextW(parent, &HSTRING::from(name.as_os_str()));
            let _ = ShowWindow(self.edit, SW_SHOW);
            if !IsWindowVisible(parent).as_bool() {
                let _ = ShowWindow(parent, SW_SHOW);
            }
            let _ = SetFocus(Some(self.edit));
        }
    }

    pub fn top(&self, doc: &ReadingDocument) -> usize {
        let line = send(self.edit, EM_GETFIRSTVISIBLELINE, 0, 0);
        let pos = send(self.edit, EM_LINEINDEX, line as usize, 0).max(0) as usize;
        self.offsets.display(doc, pos)
    }

    fn selection(&self) -> Range<usize> {
        let mut range = CHARRANGE::default();
        send(self.edit, EM_EXGETSEL, 0, &mut range as *mut _ as isize);
        range.cpMin.max(0) as usize..range.cpMax.max(0) as usize
    }

    pub fn select_all(&self) {
        send(self.edit, EM_SETSEL, 0, -1);
    }

    pub fn copy(&self) {
        send(self.edit, WM_COPY, 0, 0);
    }

    fn restore(&self, top: usize, selection: Range<usize>) {
        send(
            self.edit,
            EM_SETSEL,
            selection.start,
            selection.end as isize,
        );
        let line = send(self.edit, EM_EXLINEFROMCHAR, 0, top as isize);
        let first = send(self.edit, EM_GETFIRSTVISIBLELINE, 0, 0);
        send(self.edit, EM_LINESCROLL, 0, line - first);
    }

    pub fn toggle(&self, parent: HWND, doc: &ReadingDocument) -> Result<Self> {
        let view = Self::prepare(parent, doc, !self.offsets.source())?;
        let top = view.offsets.viewport(doc, self.top(doc));
        let selection = view.offsets.selection(doc, &self.offsets, self.selection());
        view.restore(top, selection);
        view.show(parent, doc);
        Ok(view)
    }

    pub fn jump(&self, doc: &ReadingDocument, offset: usize) {
        let pos = self.offsets.viewport(doc, offset);
        self.restore(pos, pos..pos);
    }

    pub fn heading(&self, doc: &ReadingDocument, next: bool) {
        if let Some(pos) = self
            .offsets
            .heading(&doc.headings, self.selection().start, next)
        {
            self.restore(pos, pos..pos);
        }
    }
}

pub fn copy_source(owner: HWND, source: &str) -> Result<()> {
    if source.contains('\0') {
        return Err(Error::new(E_FAIL, "源码含有空字符，无法完整复制到剪贴板。"));
    }
    let units: Vec<_> = source.encode_utf16().chain([0]).collect();
    unsafe {
        let memory = GlobalAlloc(GMEM_MOVEABLE, size_of_val(units.as_slice()))?;
        let dst = GlobalLock(memory).cast::<u16>();
        if dst.is_null() {
            let error = Error::from_thread();
            let _ = GlobalFree(Some(memory));
            return Err(error);
        }
        dst.copy_from_nonoverlapping(units.as_ptr(), units.len());
        let _ = GlobalUnlock(memory);
        let result = OpenClipboard(Some(owner)).and_then(|_| {
            let transfer = EmptyClipboard()
                .and_then(|_| SetClipboardData(CF_UNICODETEXT.0.into(), Some(HANDLE(memory.0))));
            let _ = CloseClipboard();
            transfer
        });
        // The system owns the allocation only after a successful transfer.
        if result.is_err() {
            let _ = GlobalFree(Some(memory));
        }
        result.map(|_| ())
    }
}

#[test]
fn rich_edit_renders_and_selects_read_only_unicode_without_showing_a_window() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("文档.md");
    std::fs::write(&path, "# 🧭\r\n\r\n**正文**\r\n").unwrap();
    let doc = ReadingDocument::open(&path).unwrap();
    crate::host::with_window(|parent, _| {
        let read = View::prepare(parent, &doc, false)?;
        read.restore(0, 3..5);
        assert_eq!(read.selection(), 3..5);
        assert_ne!(
            send(read.edit, EM_GETOPTIONS, 0, 0) as u32 & ECO_READONLY,
            0
        );
        let mut format = CHARFORMATW {
            cbSize: size_of::<CHARFORMATW>() as u32,
            ..Default::default()
        };
        send(
            read.edit,
            EM_GETCHARFORMAT,
            SCF_SELECTION as usize,
            &mut format as *mut _ as isize,
        );
        assert!(format.dwEffects.contains(CFE_BOLD));

        let source = View::prepare(parent, &doc, true)?;
        source.restore(
            0,
            source
                .offsets
                .selection(&doc, &read.offsets, read.selection()),
        );
        assert_eq!(source.selection(), 8..10);
        assert_ne!(
            send(source.edit, EM_GETOPTIONS, 0, 0) as u32 & ECO_READONLY,
            0
        );
        Ok(())
    })
    .unwrap();
}
