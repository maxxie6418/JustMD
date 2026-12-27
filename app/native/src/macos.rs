//! The AppKit host copies each UTF-8 span synchronously. It owns the returned
//! session until the corresponding document is replaced or closed.
use justmd_core::document::DocumentSession;
use std::{
    ffi::{CStr, OsStr, c_char, c_void},
    os::unix::ffi::OsStrExt,
    path::Path,
};

type Append = extern "C" fn(*mut c_void, *const u8, usize, u32);
type Text = extern "C" fn(*mut c_void, *const u8, usize);

#[unsafe(no_mangle)]
unsafe extern "C" fn jmd_open(
    path: *const c_char,
    context: *mut c_void,
    append: Append,
    error: Text,
) -> *mut DocumentSession {
    let path = Path::new(OsStr::from_bytes(
        unsafe { CStr::from_ptr(path) }.to_bytes(),
    ));
    match super::read(path, |span, style| {
        append(context, span.as_ptr(), span.len(), style)
    }) {
        Ok(doc) => Box::into_raw(Box::new(doc)),
        Err(message) => {
            error(context, message.as_ptr(), message.len());
            std::ptr::null_mut()
        }
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn jmd_source(doc: *const DocumentSession, context: *mut c_void, copy: Text) {
    let source = unsafe { &*doc }.text();
    copy(context, source.as_ptr(), source.len());
}

#[unsafe(no_mangle)]
unsafe extern "C" fn jmd_close(doc: *mut DocumentSession) {
    if !doc.is_null() {
        drop(unsafe { Box::from_raw(doc) });
    }
}
