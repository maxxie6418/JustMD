//! AppKit owns one Reader per window, accessed only on the main thread.
//! jmd_load runs on a worker. Its result is consumed once by jmd_accept.
//! All callbacks synchronously copy the borrowed UTF-8 bytes.
mod commands;
mod instant;
mod recovery;
#[cfg(test)]
mod tests;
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

// A URL without a filesystem representation follows the normal invalid-path error.
unsafe fn file_path(path: *const c_char) -> std::path::PathBuf {
    if path.is_null() {
        return std::path::PathBuf::new();
    }
    OsStr::from_bytes(unsafe { CStr::from_ptr(path) }.to_bytes()).into()
}

#[unsafe(no_mangle)]
unsafe extern "C" fn jmd_load(
    path: *const c_char,
    obsidian: bool,
    context: *mut c_void,
    append: Append,
    heading: Heading,
    error: Text,
) -> *mut ReadingDocument {
    let path = unsafe { file_path(path) };
    let result = ReadingDocument::open_with_attachments(&path, true);
    emit_load(result, obsidian, context, append, heading, error)
}

fn emit_load(
    result: Result<ReadingDocument, String>,
    obsidian: bool,
    context: *mut c_void,
    append: Append,
    heading: Heading,
    error: Text,
) -> *mut ReadingDocument {
    let mut doc = match result {
        Ok(doc) => doc,
        Err(message) => {
            error(context, message.as_ptr(), message.len());
            return std::ptr::null_mut();
        }
    };
    doc.set_obsidian(obsidian);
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
extern "C" fn jmd_bom(doc: Option<&ReadingDocument>) -> bool {
    doc.is_some_and(ReadingDocument::bom)
}

#[unsafe(no_mangle)]
unsafe extern "C" fn jmd_instant(
    source: Bytes,
    context: *mut c_void,
    span: extern "C" fn(*mut c_void, usize, usize, u32),
) {
    if let Ok(text) = unsafe { source.text() } {
        for run in crate::instant_spans(text) {
            span(context, run.start, run.length, run.flags);
        }
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn jmd_edited(
    path: *const c_char,
    edited: Bytes,
    bom: bool,
    revision: u64,
    obsidian: bool,
    context: *mut c_void,
    append: Append,
    heading: Heading,
    error: Text,
) -> *mut ReadingDocument {
    let path = unsafe { file_path(path) };
    // AppKit retains mixed endings. Never shift its UTF-16 offsets.
    let result = unsafe { edited.text() }.and_then(|text| {
        ReadingDocument::project_edited(&path, text.to_owned(), bom, revision, true)
    });
    emit_load(result, obsidian, context, append, heading, error)
}

#[unsafe(no_mangle)]
unsafe extern "C" fn jmd_save_source(
    path: *const c_char,
    edited: Bytes,
    bom: bool,
    expected: u64,
    copy: *const c_char,
    context: *mut c_void,
    error: Text,
) -> u64 {
    let path = unsafe { file_path(path) };
    let copy = (!copy.is_null()).then(|| unsafe { file_path(copy) });
    let result = unsafe { edited.text() }
        .map_err(crate::SaveError::Failed)
        .and_then(|text| {
            crate::editing::save_verbatim(&path, text, bom, expected, copy.as_deref())
        });
    match result {
        Ok(revision) => revision,
        Err(crate::SaveError::Conflict) => 0,
        Err(crate::SaveError::Failed(message)) => {
            error(context, message.as_ptr(), message.len());
            0
        }
    }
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

// Only a lookup key for the bounded list of viewport positions. Never
// substitute this for the file revision that guards actual writes.
#[unsafe(no_mangle)]
unsafe extern "C" fn jmd_position_key(path: *const c_char) -> u64 {
    if path.is_null() {
        return 0;
    }
    justmd_core::disk::content_revision(unsafe { CStr::from_ptr(path) }.to_bytes()).max(1)
}

#[unsafe(no_mangle)]
extern "C" fn jmd_map(reader: &Reader, offset: usize, to_source: bool, end: bool) -> usize {
    reader
        .current()
        .and_then(|doc| {
            if to_source {
                doc.to_source(offset, end)
            } else if end {
                doc.to_display_end(offset)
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
        let text = doc.format_label();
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

use crate::{LinkTarget, Primitive};
use std::ops::Range;

#[repr(C)]
struct Bytes {
    data: *const u8,
    length: usize,
}

impl Bytes {
    // Caller provides a readable buffer for the duration of the FFI call.
    unsafe fn text(&self) -> Result<&str, String> {
        if self.length == 0 {
            return Ok("");
        }
        if self.data.is_null() || self.length as u64 > crate::FILE_LIMIT {
            return Err("无法读取当前文档，请检查文本及 16 MiB 大小限制。".into());
        }
        let bytes = unsafe { std::slice::from_raw_parts(self.data, self.length) };
        std::str::from_utf8(bytes).map_err(|_| "当前文档不是有效的 UTF-8 文本。".into())
    }
}

impl From<&str> for Bytes {
    fn from(text: &str) -> Self {
        Self {
            data: text.as_ptr(),
            length: text.len(),
        }
    }
}

#[repr(C)]
struct DisplayRange {
    start: usize,
    length: usize,
}

impl From<&Range<usize>> for DisplayRange {
    fn from(range: &Range<usize>) -> Self {
        Self {
            start: range.start,
            length: range.len(),
        }
    }
}

#[repr(C)]
struct Draw {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    weight: f32,
    op: u8,
    variant: u8,
    ink: u8,
    fill: u8,
    label: Bytes,
}

impl From<&Primitive> for Draw {
    fn from(item: &Primitive) -> Self {
        match *item {
            Primitive::Line {
                x1,
                y1,
                x2,
                y2,
                stroke,
                ink,
                dashed,
            } => Self {
                x: x1,
                y: y1,
                w: x2,
                h: y2,
                weight: stroke,
                op: 0,
                variant: dashed as u8,
                ink: ink as u8,
                fill: 0,
                label: "".into(),
            },
            Primitive::Shape {
                shape,
                x,
                y,
                w,
                h,
                stroke,
                outline,
                fill,
            } => Self {
                x,
                y,
                w,
                h,
                weight: stroke,
                op: 1,
                variant: shape as u8,
                ink: outline as u8,
                fill: fill as u8,
                label: "".into(),
            },
            Primitive::Text {
                ref text,
                x,
                y,
                w,
                h,
                size,
                face,
                ink,
            } => Self {
                x,
                y,
                w,
                h,
                weight: size,
                op: 2,
                variant: face as u8,
                ink: ink as u8,
                fill: 0,
                label: text.as_str().into(),
            },
        }
    }
}

#[repr(C)]
struct Callbacks {
    cell: extern "C" fn(*mut c_void, usize, usize, DisplayRange, u8, u8, u16),
    code: extern "C" fn(*mut c_void, DisplayRange, Bytes, Bytes),
    link: extern "C" fn(*mut c_void, DisplayRange, Bytes, Bytes),
    image: extern "C" fn(*mut c_void, DisplayRange, Bytes, Bytes, Bytes),
    figure: extern "C" fn(*mut c_void, DisplayRange, u8, Bytes, f32, f32, f32, *const Draw, usize),
}

// All presentation metadata is copied while the load belongs to the worker.
#[unsafe(no_mangle)]
extern "C" fn jmd_elements(doc: &ReadingDocument, ctx: *mut c_void, cb: &Callbacks, root: Text) {
    let dir = doc.root.as_os_str().as_bytes();
    root(ctx, dir.as_ptr(), dir.len());
    for table in &doc.elements.tables {
        for (i, cell) in table.cells.iter().enumerate() {
            (cb.cell)(
                ctx,
                table.columns,
                i,
                cell.into(),
                table.alignments[i % table.columns],
                table.kinds[i % table.columns] as u8,
                table.widths[i % table.columns],
            );
        }
    }
    for block in &doc.elements.code_blocks {
        (cb.code)(
            ctx,
            (&block.range).into(),
            block.language.as_str().into(),
            block.text.as_str().into(),
        );
    }
    for figure in &doc.elements.figures {
        let scene = &figure.scene;
        let items: Vec<_> = scene.items.iter().map(Draw::from).collect();
        (cb.figure)(
            ctx,
            (&figure.range).into(),
            figure.kind as u8,
            figure.source.as_str().into(),
            scene.width,
            scene.height,
            scene.baseline,
            items.as_ptr(),
            items.len(),
        );
    }
    for link in &doc.elements.links {
        (cb.link)(
            ctx,
            (&link.range).into(),
            link.target.as_str().into(),
            link.title.as_str().into(),
        );
    }
    for image in &doc.elements.images {
        (cb.image)(
            ctx,
            (&image.range).into(),
            image.target.as_str().into(),
            image.title.as_str().into(),
            image.alt.as_str().into(),
        );
    }
}

// Image workers own both byte buffers and borrow no Reader or active document.
#[unsafe(no_mangle)]
unsafe extern "C" fn jmd_image_data(
    root: Bytes,
    target: Bytes,
    context: *mut c_void,
    copy: Text,
) -> bool {
    if root.data.is_null() || target.data.is_null() {
        return false;
    }
    let root = OsStr::from_bytes(unsafe { std::slice::from_raw_parts(root.data, root.length) });
    let Ok(target) =
        std::str::from_utf8(unsafe { std::slice::from_raw_parts(target.data, target.length) })
    else {
        return false;
    };
    if let Some(data) = crate::resources::read_image(Path::new(root), target) {
        copy(context, data.as_ptr(), data.len());
        true
    } else {
        false
    }
}

#[unsafe(no_mangle)]
extern "C" fn jmd_resolve_link(
    reader: &Reader,
    index: usize,
    ctx: *mut c_void,
    callback: extern "C" fn(*mut c_void, u8, usize, Bytes),
) {
    let Some(doc) = reader.current() else { return };
    let Some(link) = doc.elements.links.get(index) else {
        return;
    };
    match doc.resolve_link(&link.target) {
        Ok(LinkTarget::Position(offset)) => callback(ctx, 4, offset, "".into()),
        Ok(LinkTarget::Heading(i)) => callback(ctx, 1, i, "".into()),
        Ok(LinkTarget::Document(path)) => {
            callback(ctx, 2, 0, path.to_string_lossy().as_ref().into())
        }
        Ok(LinkTarget::Web(url)) => callback(ctx, 3, 0, url.as_str().into()),
        Err(message) => callback(ctx, 0, 0, message.as_str().into()),
    }
}

#[unsafe(no_mangle)]
extern "C" fn jmd_metadata(
    doc: Option<&ReadingDocument>,
    ctx: *mut c_void,
    property: extern "C" fn(*mut c_void, Bytes, Bytes, u8),
) -> u64 {
    let Some(doc) = doc else { return 0 };
    for field in &doc.properties {
        property(
            ctx,
            field.key.as_str().into(),
            field.value.as_str().into(),
            field.kind,
        );
    }
    doc.revision
}

#[unsafe(no_mangle)]
unsafe extern "C" fn jmd_file_revision(path: *const c_char, ctx: *mut c_void, error: Text) -> u64 {
    let path = unsafe { file_path(path) };
    crate::file_revision(&path).unwrap_or_else(|message| {
        error(ctx, message.as_ptr(), message.len());
        0
    })
}

#[unsafe(no_mangle)]
unsafe extern "C" fn jmd_compare_file(
    path: *const c_char,
    current: Bytes,
    source: bool,
    ctx: *mut c_void,
    left: Text,
    right: Text,
    error: Text,
) -> u64 {
    let path = unsafe { file_path(path) };
    match unsafe { current.text() }.and_then(|text| crate::compare_file(&path, text, source)) {
        Ok((revision, a, b)) => {
            left(ctx, a.as_ptr(), a.len());
            right(ctx, b.as_ptr(), b.len());
            revision
        }
        Err(message) => {
            error(ctx, message.as_ptr(), message.len());
            0
        }
    }
}
