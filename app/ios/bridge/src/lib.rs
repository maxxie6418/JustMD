//! Read-only attachment bridge. Open once while the provider grant is live.
//! Each worker retains its owner until the synchronous callback completes.
use justmd_core::mobile::{MAX_ATTACHMENT_BYTES, MobileDocument};
use std::{
    ffi::{CStr, c_char, c_void},
    fs::File,
    io::Read,
    path::Path,
};

type Text = extern "C" fn(*mut c_void, *const u8, usize);

fn open(file: &Path, name: &str) -> Result<MobileDocument, String> {
    let ext = Path::new(name)
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let markdown = match ext.as_str() {
        "md" | "markdown" => true,
        "txt" => false,
        _ => return Err("请选择 Markdown 或 TXT 附件。".into()),
    };
    let io = |e: std::io::Error| format!("无法读取文件，请重新选择附件（{e}）。");
    let input = File::open(file).map_err(io)?;
    let metadata = input.metadata().map_err(io)?;
    if !metadata.is_file() || metadata.len() > MAX_ATTACHMENT_BYTES {
        return Err("请选择不超过 32 MiB 的本地附件。".into());
    }
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    input
        .take(MAX_ATTACHMENT_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(io)?;
    MobileDocument::open(name, bytes, markdown)
}

unsafe fn text<'a>(raw: *const c_char) -> Result<&'a str, String> {
    if !raw.is_null()
        && let Ok(value) = unsafe { CStr::from_ptr(raw) }.to_str()
    {
        return Ok(value);
    }
    Err("文件名无效，请重新选择附件。".into())
}

#[unsafe(no_mangle)]
unsafe extern "C" fn jmd_ios_open(
    file: *const c_char,
    name: *const c_char,
    context: *mut c_void,
    error: Text,
) -> *mut MobileDocument {
    let document =
        unsafe { text(file) }.and_then(|path| open(Path::new(path), unsafe { text(name) }?));
    match document {
        Ok(doc) => Box::into_raw(Box::new(doc)),
        Err(message) => {
            error(context, message.as_ptr(), message.len());
            std::ptr::null_mut()
        }
    }
}

#[unsafe(no_mangle)]
extern "C" fn jmd_ios_count(document: &MobileDocument) -> usize {
    document.count()
}

#[unsafe(no_mangle)]
extern "C" fn jmd_ios_id(doc: &MobileDocument, context: *mut c_void, receive: Text) {
    let id = doc.id();
    receive(context, id.as_ptr(), id.len());
}

#[unsafe(no_mangle)]
extern "C" fn jmd_ios_chunk(
    doc: &MobileDocument,
    index: usize,
    context: *mut c_void,
    receive: Text,
) {
    if let Some(chunk) = doc.chunk(index) {
        receive(context, chunk.as_ptr(), chunk.len());
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn jmd_ios_release(doc: *mut MobileDocument) {
    if !doc.is_null() {
        drop(unsafe { Box::from_raw(doc) });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{ffi::CString, fs};

    extern "C" fn receive(ctx: *mut c_void, data: *const u8, length: usize) {
        let out = unsafe { &mut *ctx.cast::<String>() };
        let bytes = unsafe { std::slice::from_raw_parts(data, length) };
        out.push_str(std::str::from_utf8(bytes).unwrap());
    }

    #[test]
    fn attachment_outlives_provider_without_writes() {
        let tmp = std::env::temp_dir().join(format!("jmd-ios-{}", std::process::id()));
        fs::create_dir(&tmp).unwrap();
        let path = tmp.join("附件.md");
        let body = "# 中文\n\n".to_owned() + &"🌊\n\n".repeat(4500);
        fs::write(&path, &body).unwrap();
        assert!(open(&path, "wrong.html").is_err());
        let mut output = String::new();
        let ctx = (&mut output as *mut String).cast();
        let file = CString::new(path.to_str().unwrap()).unwrap();
        let doc = unsafe { jmd_ios_open(file.as_ptr(), c"附件.md".as_ptr(), ctx, receive) };
        assert!(!doc.is_null() && output.is_empty());
        assert_eq!(body, fs::read_to_string(&path).unwrap());
        fs::remove_file(&path).unwrap();
        fs::remove_dir(&tmp).unwrap();
        let snapshot = unsafe { &*doc };
        let count = jmd_ios_count(snapshot);
        assert!(count > 1);
        jmd_ios_chunk(snapshot, 0, ctx, receive);
        assert!(output.contains("中文") && output.contains("<h1"));
        output.clear();
        jmd_ios_chunk(snapshot, count, ctx, receive);
        assert!(output.is_empty());
        jmd_ios_id(snapshot, ctx, receive);
        assert_eq!(output.len(), 64);
        unsafe { jmd_ios_release(doc) };
    }
}
