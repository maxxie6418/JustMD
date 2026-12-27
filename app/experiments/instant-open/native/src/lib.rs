use justmd_core::{disk::DiskSnapshot, storage::supports_markdown_path};
mod mac_lab;
mod runs;
use runs::runs;
use std::{
    ffi::{CStr, OsStr, c_char, c_void},
    os::unix::ffi::OsStrExt,
    path::Path,
};

/// # Safety
/// The caller owns a NUL-terminated path and a live context until return.
/// The synchronous callback must copy each borrowed UTF-8 slice before returning.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn read_runs(
    path: *const c_char,
    ctx: *mut c_void,
    append: extern "C" fn(*mut c_void, *const u8, usize, u32),
) -> bool {
    let path = Path::new(OsStr::from_bytes(
        unsafe { CStr::from_ptr(path) }.to_bytes(),
    ));
    if !supports_markdown_path(path)
        || !path
            .metadata()
            .is_ok_and(|m| m.is_file() && m.len() <= 2 * 1024 * 1024)
    {
        return false;
    }
    let Ok(snapshot) = DiskSnapshot::read(path) else {
        return false;
    };
    let Ok(file) = snapshot.markdown() else {
        return false;
    };
    runs(&file.text, |s, flags| {
        append(ctx, s.as_ptr(), s.len(), flags)
    });
    true
}

#[test]
fn structure_and_unicode() {
    let mut result = Vec::new();
    runs(
        "# 中文 🧭\n\n**strong** and [link][id]\n\n[id]: /a\n\n1. one\n2. two",
        |s, f| result.push((s.to_owned(), f)),
    );
    assert_eq!(result[0], ("中文 🧭".into(), 1));
    assert!(result.contains(&("strong".into(), 8)));
    assert!(result.contains(&("link".into(), 128)));
    assert_eq!(
        result.into_iter().map(|(s, _)| s).collect::<String>(),
        "中文 🧭\nstrong and link\n1.  one\n2.  two\n"
    );
}
