//! A single rich edit child. Rust offsets and RichEdit character positions
//! count UTF-16 units, including exactly one unit per paragraph separator.
use crate::{
    offsets::Offsets,
    preferences::{Preferences, inset},
};
use justmd_native::appearance::Palette;
use justmd_native::{CODE, EMPHASIS, LINK, QUOTE, ReadingDocument, STRONG};
use std::ops::Range;
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute},
        System::{DataExchange::*, Memory::*, Ole::CF_UNICODETEXT},
        UI::{
            Controls::{
                Dialogs::{FINDREPLACE_FLAGS, FR_DOWN},
                EM_GETFIRSTVISIBLELINE, EM_LINEINDEX, EM_LINESCROLL, EM_REPLACESEL, EM_SCROLLCARET,
                EM_SETREADONLY, EM_SETRECT, EM_SETSEL,
                RichEdit::*,
            },
            HiDpi::GetDpiForWindow,
            Input::KeyboardAndMouse::SetFocus,
            WindowsAndMessaging::*,
        },
    },
    core::{Error, HSTRING, PCWSTR, Result},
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
        if GetClientRect(edit, &mut rect).is_err() {
            return;
        }
        let margin = inset(
            rect.right,
            GetWindowLongPtrW(parent, GWLP_USERDATA) as u32,
            dpi,
        );
        rect.left = margin;
        rect.right -= margin;
        rect.top = (26 * dpi / 96).min(rect.bottom / 3);
        rect.bottom -= rect.top;
        send(edit, EM_SETRECT, 0, &rect as *const _ as isize);
    }
}

fn bgr(rgb: u32) -> COLORREF {
    COLORREF(rgb.swap_bytes() >> 8)
}

fn style(flags: u32, palette: Palette) -> CHARFORMATW {
    let heading = (flags & 7) as usize;
    let code = flags & CODE != 0;
    let points = if code {
        11
    } else {
        [12, 23, 18, 15, 14, 12, 11][heading]
    };
    let font = if code { "Consolas" } else { "Segoe UI" };
    let color = if flags & LINK != 0 {
        palette.accent
    } else if flags & QUOTE != 0 {
        palette.secondary
    } else {
        palette.foreground
    };
    let mut format = CHARFORMATW {
        cbSize: size_of::<CHARFORMATW>() as u32,
        dwMask: CFM_BOLD | CFM_ITALIC | CFM_SIZE | CFM_FACE | CFM_COLOR,
        yHeight: points * 20,
        crTextColor: bgr(color),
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

fn format(edit: HWND, scope: u32, flags: u32, palette: Palette) -> Result<()> {
    let fmt = style(flags, palette);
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

fn populate(edit: HWND, doc: &ReadingDocument, source: bool, palette: Palette) -> Result<Offsets> {
    // Insert plain text, even if a code fence contains a literal RTF header.
    let (offsets, text) = Offsets::encode(doc, source);
    send(
        edit,
        EM_SETBKGNDCOLOR,
        0,
        bgr(palette.background).0 as isize,
    );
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
        format(edit, SCF_ALL, if source { CODE } else { 0 }, palette)?;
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
                format(edit, SCF_SELECTION, span.flags, palette)?;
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
    pub dark: bool,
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
    pub fn prepare(
        parent: HWND,
        doc: &ReadingDocument,
        source: bool,
        prefs: Preferences,
    ) -> Result<Self> {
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
        let system_dark = prefs.system_dark();
        let dark = prefs.theme.is_dark(system_dark);
        match populate(edit, doc, source, prefs.theme.palette(system_dark)) {
            Ok(offsets) => {
                send(edit, EM_SETZOOM, prefs.size as usize, 16);
                Ok(Self {
                    edit,
                    offsets,
                    dark,
                })
            }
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
        let mode = if self.offsets.source() {
            "源码"
        } else {
            "预览"
        };
        name.push(format!(
            "  —  {mode}（只读） · {} 字 · 约 {} 分钟",
            doc.characters(),
            doc.reading_minutes()
        ));
        unsafe {
            let dark = self.dark as i32;
            let _ = DwmSetWindowAttribute(
                parent,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                (&raw const dark).cast(),
                size_of_val(&dark) as u32,
            );
            let _ = SetWindowTextW(parent, &HSTRING::from(name.as_os_str()));
            let _ = ShowWindow(self.edit, SW_SHOW);
            if !IsWindowVisible(parent).as_bool() {
                let _ = ShowWindow(parent, SW_SHOW);
            }
            let _ = SetFocus(Some(self.edit));
        }
    }

    fn first_char(&self) -> usize {
        let line = send(self.edit, EM_GETFIRSTVISIBLELINE, 0, 0);
        send(self.edit, EM_LINEINDEX, line as usize, 0).max(0) as usize
    }

    pub fn top(&self, doc: &ReadingDocument) -> usize {
        self.offsets.display(doc, self.first_char())
    }

    pub fn layout(&self, parent: HWND, prefs: Preferences) {
        let top = self.first_char();
        let selection = self.selection();
        unsafe {
            SetWindowLongPtrW(parent, GWLP_USERDATA, prefs.width as isize);
        }
        send(self.edit, EM_SETZOOM, prefs.size as usize, 16);
        resize(parent, self.edit);
        self.restore(top, selection);
    }

    pub fn refresh_theme(
        &self,
        parent: HWND,
        doc: &ReadingDocument,
        prefs: Preferences,
    ) -> Result<Self> {
        let view = Self::prepare(parent, doc, self.offsets.source(), prefs)?;
        view.restore(self.first_char(), self.selection());
        view.show(parent, doc);
        Ok(view)
    }

    pub fn find(&self, text: &[u16], flags: FINDREPLACE_FLAGS) -> bool {
        if text.first() == Some(&0) || text.last() != Some(&0) {
            return false;
        }
        let selection = self.selection();
        let down = flags.contains(FR_DOWN);
        let mut query = FINDTEXTEXW {
            chrg: CHARRANGE {
                cpMin: if down { selection.end } else { selection.start } as i32,
                cpMax: if down { -1 } else { 0 },
            },
            lpstrText: PCWSTR(text.as_ptr()),
            ..Default::default()
        };
        for _ in 0..2 {
            if send(
                self.edit,
                EM_FINDTEXTEXW,
                flags.0 as usize,
                (&raw mut query) as isize,
            ) >= 0
            {
                send(
                    self.edit,
                    EM_SETSEL,
                    query.chrgText.cpMin as usize,
                    query.chrgText.cpMax as isize,
                );
                send(self.edit, EM_SCROLLCARET, 0, 0);
                return true;
            }
            // Search once more from the far edge to wrap.
            query.chrg.cpMin = if down { 0 } else { self.offsets.len() as i32 };
        }
        false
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

    pub fn toggle(&self, parent: HWND, doc: &ReadingDocument, prefs: Preferences) -> Result<Self> {
        let view = Self::prepare(parent, doc, !self.offsets.source(), prefs)?;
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
        let read = View::prepare(parent, &doc, false, Preferences::default())?;
        let term = "正文".encode_utf16().chain([0]).collect::<Vec<_>>();
        assert!(read.find(&term, FR_DOWN));
        assert_eq!(read.selection(), 3..5);
        assert!(read.find(&term, FINDREPLACE_FLAGS(0)));
        read.layout(
            parent,
            Preferences {
                width: 600,
                size: 18,
                ..Default::default()
            },
        );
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

        let source = View::prepare(
            parent,
            &doc,
            true,
            Preferences {
                theme: justmd_native::appearance::Theme::Dark,
                ..Default::default()
            },
        )?;
        assert!(source.dark);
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
