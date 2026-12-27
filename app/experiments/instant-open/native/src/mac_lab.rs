//! AppKit bridge for the same independent-paragraph planner as Windows C3.
use super::runs;
use justmd_core::{
    disk::DiskSnapshot,
    document::DocumentSession,
    storage::{LoadedMarkdown, supports_markdown_path},
};
use std::{
    cell::RefCell,
    ffi::{CStr, OsStr, c_char, c_void},
    os::unix::ffi::OsStrExt,
    path::PathBuf,
    sync::mpsc::{self, Receiver},
};

type Append = extern "C" fn(*mut c_void, *const u8, usize, u32);
type Ready = extern "C" fn(u64);

#[derive(Default)]
struct Reader {
    prefix: usize,
    pending: Option<Receiver<DocumentSession>>,
    session: Option<DocumentSession>,
}

thread_local! {
    static ACTIVE: RefCell<Reader> = const { RefCell::new(Reader {
        prefix: 0, pending: None, session: None,
    }) };
}

fn render(raw: &str, ctx: *mut c_void, append: Append) {
    runs(raw, |s, style| append(ctx, s.as_ptr(), s.len(), style));
}

/// # Safety
/// The path must be NUL-terminated. The main-thread caller owns ctx, and append
/// copies each borrowed slice before returning. ready must stay callable on a
/// worker even if the user has already opened another file.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mac_start(
    path: *const c_char,
    c3: bool,
    ctx: *mut c_void,
    append: Append,
    generation: u64,
    ready: Ready,
) -> u32 {
    let path = PathBuf::from(OsStr::from_bytes(
        unsafe { CStr::from_ptr(path) }.to_bytes(),
    ));
    if !supports_markdown_path(&path)
        || !path
            .metadata()
            .is_ok_and(|m| m.is_file() && m.len() <= 128 * 1024 * 1024)
    {
        return 0;
    }
    let Ok(snapshot) = DiskSnapshot::read(&path) else {
        return 0;
    };
    let file = if c3 {
        snapshot.into_lab_markdown()
    } else {
        snapshot.markdown()
    };
    let Ok(file) = file else { return 0 };
    start(path, file, c3, ctx, append, generation, ready)
}

fn start(
    path: PathBuf,
    file: LoadedMarkdown,
    c3: bool,
    ctx: *mut c_void,
    append: Append,
    generation: u64,
    ready: Ready,
) -> u32 {
    // The shared planner admits files containing only blank lines. A blank
    // prefix would expose no scrollable block, so use full parsing for it.
    let plan = if c3
        && file
            .text
            .bytes()
            .take(128 * 1024)
            .any(|b| !matches!(b, b'\r' | b'\n'))
    {
        DocumentSession::lab_plan(file)
    } else {
        Err(file)
    };
    let (reader, mode) = match plan {
        Err(file) => {
            render(&file.text, ctx, append);
            let session = DocumentSession::new(path, file);
            std::hint::black_box(session.preview_layout());
            (
                Reader {
                    session: Some(session),
                    ..Reader::default()
                },
                1,
            )
        }
        Ok(plan) => {
            // Eligible lines are single, independent paragraphs or headings.
            let prefix = plan.prefix().lines().filter(|s| !s.is_empty()).count();
            render(plan.prefix(), ctx, append);
            let (tx, rx) = mpsc::channel();
            let worker = std::thread::Builder::new().spawn(move || {
                let session = plan.finish(path);
                std::hint::black_box(session.preview_layout());
                if tx.send(session).is_ok() {
                    ready(generation);
                }
            });
            if worker.is_err() {
                return 0;
            }
            (
                Reader {
                    prefix,
                    pending: Some(rx),
                    session: None,
                },
                2,
            )
        }
    };
    // A successful open discards the previous receiver; the AppKit generation
    // check additionally rejects any completion already queued before this.
    ACTIVE.set(reader);
    mode
}

#[unsafe(no_mangle)]
pub extern "C" fn mac_prefix_count() -> usize {
    ACTIVE.with_borrow(|reader| reader.prefix)
}

#[unsafe(no_mangle)]
pub extern "C" fn mac_accept() -> usize {
    ACTIVE.with_borrow_mut(|reader| {
        let Some(session) = reader.pending.as_ref().and_then(|rx| rx.try_recv().ok()) else {
            return 0;
        };
        let count = session.blocks().len();
        reader.pending = None;
        reader.session = Some(session);
        count
    })
}

/// # Safety
/// Same synchronous callback contract as mac_start. Do not reenter the reader
/// while handling a borrowed range.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mac_range(first: usize, count: usize, ctx: *mut c_void, append: Append) {
    ACTIVE.with_borrow(|reader| {
        if reader.prefix == 0 {
            return;
        }
        let Some(session) = &reader.session else {
            return;
        };
        let last = first.saturating_add(count).min(session.blocks().len());
        for index in first..last {
            if let Some(raw) = session.lab_block(index) {
                render(&raw, ctx, append);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use justmd_core::storage::decode_markdown;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{Duration, Instant};

    #[derive(Default, Debug, PartialEq)]
    struct Output {
        text: String,
        styles: Vec<u32>,
    }

    impl Output {
        fn context(&mut self) -> *mut c_void {
            std::ptr::from_mut(self).cast()
        }

        fn append_range(&mut self, start: usize, count: usize) {
            unsafe { mac_range(start, count, self.context(), collect) }
        }

        fn open(&mut self, text: &str, c3: bool) -> u32 {
            start(
                "sample.md".into(),
                decode_markdown(text.as_bytes().to_vec()).unwrap(),
                c3,
                self.context(),
                collect,
                17,
                complete,
            )
        }
    }

    extern "C" fn collect(ctx: *mut c_void, bytes: *const u8, len: usize, style: u32) {
        let out = unsafe { &mut *ctx.cast::<Output>() };
        let bytes = unsafe { std::slice::from_raw_parts(bytes, len) };
        let s = std::str::from_utf8(bytes).unwrap();
        out.text.push_str(s);
        out.styles.extend(s.encode_utf16().map(|_| style));
    }

    static READY: AtomicU64 = AtomicU64::new(0);
    extern "C" fn complete(generation: u64) {
        READY.store(generation, Ordering::Release);
    }

    #[test]
    fn paged_runs_match_full_utf16_and_style_across_prefix() {
        let mut text = String::from("\u{feff}");
        for i in 0..4800 {
            text.push_str(&format!(
                "# 标题 {i} 🧭\r\n\r\n正文 **中文** *mixed* `code`\r\n\r\n"
            ));
        }
        text.push_str("最后一段");
        let mut full = Output::default();
        assert_eq!(full.open(&text, false), 1);
        let mut streamed = Output::default();
        assert_eq!(streamed.open(&text, true), 2);
        let prefix = mac_prefix_count();
        assert_eq!(prefix, streamed.text.lines().count());
        assert!(streamed.text.ends_with('\n'));
        let deadline = Instant::now() + Duration::from_secs(5);
        while READY.load(Ordering::Acquire) != 17 {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(2));
        }
        let total = mac_accept();
        assert_eq!(total, 9601);
        assert!(prefix > 0 && prefix < total);
        assert_eq!(mac_prefix_count(), prefix);
        for start in (prefix..total).step_by(64) {
            streamed.append_range(start, 64);
        }
        streamed.append_range(usize::MAX, 64);
        assert_eq!(streamed, full);
        let mut last = Output::default();
        last.append_range(total - 1, usize::MAX);
        assert_eq!(last.text, "最后一段\n");
        assert_eq!(mac_accept(), 0);
    }

    #[test]
    fn dependent_blocks_and_blank_input_fall_back() {
        for text in [
            "[text][d]\n\n[d]: ./note.md",
            "##  ###",
            "- item\n\n~~~\ncode\n~~~",
            "正文[^1]\n\n[^1]: 注释",
            "a&NewLine;b",
            "\n\n",
            "",
        ] {
            let mut full = Output::default();
            let mut fallback = Output::default();
            assert_eq!(full.open(text, false), 1);
            assert_eq!(fallback.open(text, true), 1);
            assert_eq!(mac_prefix_count(), 0);
            assert_eq!(mac_accept(), 0);
            assert_eq!(fallback, full);
        }
    }
}
