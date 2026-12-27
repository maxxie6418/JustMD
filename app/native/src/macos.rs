//! AppKit owns one Reader per window, accessed only on the main thread.
//! jmd_load runs on a worker. Its result is consumed once by jmd_accept.
//! All callbacks synchronously copy the borrowed UTF-8 bytes.
use crate::{Reader, ReadingDocument};
use std::{
    ffi::{CStr, OsStr, c_char, c_void},
    os::unix::ffi::OsStrExt,
    path::Path,
};

type Append = extern "C" fn(*mut c_void, *const u8, usize, u32);
type Text = extern "C" fn(*mut c_void, *const u8, usize);
type Heading = extern "C" fn(*mut c_void, *const u8, usize, u8, usize, usize);

#[unsafe(no_mangle)]
extern "C" fn jmd_create() -> *mut Reader {
    Box::into_raw(Box::new(Reader::default()))
}

#[unsafe(no_mangle)]
unsafe extern "C" fn jmd_destroy(reader: *mut Reader) {
    if !reader.is_null() {
        drop(unsafe { Box::from_raw(reader) });
    }
}

#[unsafe(no_mangle)]
extern "C" fn jmd_begin(reader: &mut Reader) -> u64 {
    reader.begin_open()
}

#[unsafe(no_mangle)]
extern "C" fn jmd_fail(reader: &mut Reader, ticket: u64) -> bool {
    reader.fail(ticket)
}

#[unsafe(no_mangle)]
unsafe extern "C" fn jmd_load(
    path: *const c_char,
    context: *mut c_void,
    append: Append,
    heading: Heading,
    error: Text,
) -> *mut ReadingDocument {
    let path = Path::new(OsStr::from_bytes(
        unsafe { CStr::from_ptr(path) }.to_bytes(),
    ));
    let doc = match ReadingDocument::open(path) {
        Ok(doc) => doc,
        Err(message) => {
            error(context, message.as_ptr(), message.len());
            return std::ptr::null_mut();
        }
    };
    for span in &doc.spans {
        let text = doc.span_text(span);
        append(context, text.as_ptr(), text.len(), span.flags);
    }
    for h in &doc.headings {
        heading(
            context,
            h.title.as_ptr(),
            h.title.len(),
            h.level,
            h.offset,
            h.source_utf16,
        );
    }
    Box::into_raw(Box::new(doc))
}

#[unsafe(no_mangle)]
unsafe extern "C" fn jmd_accept(
    reader: *mut Reader,
    ticket: u64,
    loaded: *mut ReadingDocument,
    previous: usize,
) -> bool {
    // An old window can have been released before delivery on the main queue.
    let doc = unsafe { Box::from_raw(loaded) };
    let Some(reader) = (unsafe { reader.as_mut() }) else {
        return false;
    };
    if !reader.is_pending(ticket) {
        return false;
    }
    reader.remember(previous);
    reader.accept(ticket, *doc)
}

#[unsafe(no_mangle)]
extern "C" fn jmd_resume(reader: &Reader) -> usize {
    reader.resume()
}

#[unsafe(no_mangle)]
extern "C" fn jmd_map(reader: &Reader, offset: usize, to_source: bool, end: bool) -> usize {
    reader
        .current()
        .and_then(|doc| {
            if to_source {
                doc.to_source(offset, end)
            } else {
                doc.to_display(offset)
            }
        })
        .unwrap_or(0)
}

#[unsafe(no_mangle)]
extern "C" fn jmd_source(reader: &Reader, context: *mut c_void, copy: Text) {
    if let Some(doc) = reader.current() {
        let source = doc.source();
        copy(context, source.as_ptr(), source.len());
    }
}

#[unsafe(no_mangle)]
extern "C" fn jmd_close(reader: &mut Reader) {
    reader.close();
}

use crate::appearance::{Palette, Theme};
use justmd_core::storage::LineEnding;

#[unsafe(no_mangle)]
extern "C" fn jmd_palette(index: usize, system_dark: bool) -> Palette {
    Theme::ALL
        .get(index)
        .copied()
        .unwrap_or_default()
        .palette(system_dark)
}

#[unsafe(no_mangle)]
extern "C" fn jmd_theme_names(context: *mut c_void, callback: Text) {
    for theme in Theme::ALL {
        let name = theme.name();
        callback(context, name.as_ptr(), name.len());
    }
}

#[unsafe(no_mangle)]
extern "C" fn jmd_status(
    reader: &Reader,
    count: &mut usize,
    minutes: &mut usize,
    context: *mut c_void,
    copy: Text,
) {
    if let Some(doc) = reader.current() {
        *count = doc.characters();
        *minutes = doc.reading_minutes();
        let format = &doc.session.format;
        let encoding = if format.bom { "UTF-8 BOM" } else { "UTF-8" };
        let line = match format.line_ending {
            LineEnding::None => "",
            LineEnding::Lf => " · LF",
            LineEnding::Crlf => " · CRLF",
            LineEnding::Cr => " · CR",
            LineEnding::Mixed => " · 混合换行",
        };
        let text = format!("{encoding}{line}");
        copy(context, text.as_ptr(), text.len());
    }
}

#[unsafe(no_mangle)]
extern "C" fn jmd_restyle(
    reader: &Reader,
    context: *mut c_void,
    apply: extern "C" fn(*mut c_void, usize, usize, u32),
) {
    if let Some(doc) = reader.current() {
        for span in &doc.spans {
            apply(context, span.start, span.len, span.flags);
        }
    }
}
