//! The caller serializes access on its recovery queue. Callbacks borrow the
//! given slices only until they return. Dropping a lease never clears data.
use super::{Bytes, Text, file_path};
use crate::Recovery;
use std::{
    ffi::{CStr, c_char, c_void},
    path::Path,
};

#[unsafe(no_mangle)]
extern "C" fn jmd_autosave_delay(mode: u8, first_ms: u64, last_ms: u64) -> u64 {
    crate::autosave_delay(mode, first_ms, last_ms)
}

fn report<T>(result: Result<T, String>, ctx: *mut c_void, error: Text) -> Option<T> {
    match result {
        Ok(value) => Some(value),
        Err(message) => {
            error(ctx, message.as_ptr(), message.len());
            None
        }
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn jmd_recovery_claim(
    directory: *const c_char,
    id: *const c_char,
    ctx: *mut c_void,
    error: Text,
) -> *mut Recovery {
    let directory = unsafe { file_path(directory) };
    let id = if id.is_null() {
        None
    } else {
        Some(unsafe { CStr::from_ptr(id) }.to_str().unwrap_or_default())
    };
    report(Recovery::claim(&directory, id), ctx, error)
        .map_or(std::ptr::null_mut(), |lease| Box::into_raw(Box::new(lease)))
}

#[unsafe(no_mangle)]
unsafe extern "C" fn jmd_recovery_release(lease: *mut Recovery) {
    if !lease.is_null() {
        drop(unsafe { Box::from_raw(lease) });
    }
}

fn claimed(lease: Option<&Recovery>) -> Result<&Recovery, String> {
    lease.ok_or_else(|| "无法获取恢复记录。".into())
}

#[unsafe(no_mangle)]
unsafe extern "C" fn jmd_recovery_put(
    lease: Option<&Recovery>,
    path: *const c_char,
    original: Bytes,
    edited: Bytes,
    bom: bool,
    revision: u64,
    ctx: *mut c_void,
    error: Text,
) -> bool {
    let path = (!path.is_null()).then(|| unsafe { file_path(path) });
    let result = claimed(lease).and_then(|claim| {
        claim.put(
            path.as_deref(),
            unsafe { original.text() }?,
            unsafe { edited.text() }?,
            bom,
            revision,
        )
    });
    report(result, ctx, error).is_some()
}

#[unsafe(no_mangle)]
extern "C" fn jmd_recovery_clear(lease: Option<&Recovery>, ctx: *mut c_void, error: Text) -> bool {
    report(claimed(lease).and_then(Recovery::clear), ctx, error).is_some()
}

fn encoded(path: Option<&Path>) -> Bytes {
    path.and_then(Path::to_str).unwrap_or_default().into()
}

#[unsafe(no_mangle)]
unsafe extern "C" fn jmd_recovery_list(
    directory: *const c_char,
    ctx: *mut c_void,
    entry: extern "C" fn(*mut c_void, Bytes, Bytes),
    error: Text,
) -> bool {
    let directory = unsafe { file_path(directory) };
    let Some(entries) = report(Recovery::list(&directory), ctx, error) else {
        return false;
    };
    for item in entries {
        entry(ctx, item.id.as_str().into(), encoded(item.path.as_deref()));
    }
    true
}

#[unsafe(no_mangle)]
extern "C" fn jmd_recovery_read(
    lease: Option<&Recovery>,
    ctx: *mut c_void,
    data: extern "C" fn(*mut c_void, Bytes, Bytes, Bytes, bool, u64),
    error: Text,
) -> bool {
    let Some(value) = report(claimed(lease).and_then(Recovery::read), ctx, error) else {
        return false;
    };
    data(
        ctx,
        encoded(value.path.as_deref()),
        value.original.as_str().into(),
        value.edited.as_str().into(),
        value.bom,
        value.revision,
    );
    true
}
