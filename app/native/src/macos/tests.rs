use super::*;
use std::ffi::CString;

#[derive(Default)]
struct Render {
    text: String,
    flags: u32,
    error: bool,
}

extern "C" fn append(ctx: *mut c_void, raw: *const u8, length: usize, flags: u32) {
    let out = unsafe { &mut *ctx.cast::<Render>() };
    let data = unsafe { std::slice::from_raw_parts(raw, length) };
    out.text.push_str(&String::from_utf8_lossy(data));
    out.flags |= flags;
}

extern "C" fn heading(_: *mut c_void, _: *const u8, _: usize, _: u8, _: usize, _: usize) {}
extern "C" fn failed(ctx: *mut c_void, _: *const u8, _: usize) {
    unsafe { (*ctx.cast::<Render>()).error = true };
}

#[test]
fn concurrent_loads_and_edits_do_not_share_projection_preferences() {
    let tmp = tempfile::tempdir().unwrap();
    let name = tmp.path().join("海边.md");
    let path = CString::new(name.to_str().unwrap()).unwrap();
    let raw = "[[#岸|灯塔]] 和 ==海浪==\r\n\r\n# 岸\r\n";
    std::fs::write(&name, raw).unwrap();
    assert_eq!(crate::HIGHLIGHT, 1 << 11);
    assert_ne!(crate::HIGHLIGHT, crate::MARKER);
    std::thread::scope(|scope| {
        for enabled in [true, false] {
            let path = &path;
            scope.spawn(move || {
                for edited in [false, true] {
                    let mut out = Render::default();
                    let ctx = (&raw mut out).cast();
                    let loaded = unsafe {
                        if edited {
                            jmd_edited(
                                path.as_ptr(),
                                raw.into(),
                                true,
                                17,
                                enabled,
                                ctx,
                                append,
                                heading,
                                failed,
                            )
                        } else {
                            jmd_load(path.as_ptr(), enabled, ctx, append, heading, failed)
                        }
                    };
                    assert!(!loaded.is_null() && !out.error);
                    let document = unsafe { Box::from_raw(loaded) };
                    assert_eq!(document.bom(), edited);
                    assert_eq!(document.source(), raw);
                    assert_eq!(document.obsidian(), enabled);
                    assert_eq!(out.text, document.display);
                    assert_eq!(out.text.starts_with("灯塔 和 海浪"), enabled);
                    assert_eq!(out.flags & crate::HIGHLIGHT != 0, enabled);
                }
            });
        }
    });
    assert_eq!(std::fs::read_to_string(name).unwrap(), raw);
}
