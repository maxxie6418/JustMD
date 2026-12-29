//! Non-recursive notifications for the currently visible Markdown file.
//! The directory remains open across atomic replacements; the file itself
//! is only opened for a checked read in the existing revision worker.
use super::Request;
use std::{
    ffi::{OsStr, OsString},
    io,
    os::windows::{
        ffi::OsStringExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread::{self, JoinHandle},
};
use windows::{
    Win32::{
        Foundation::{HANDLE, WAIT_OBJECT_0},
        Storage::FileSystem::*,
        System::{
            IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED},
            Threading::{CreateEventW, INFINITE, ResetEvent, SetEvent, WaitForMultipleObjects},
        },
    },
    core::HSTRING,
};

pub(super) struct Listener {
    cancel: Arc<OwnedHandle>,
    queued: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

fn signal() -> io::Result<OwnedHandle> {
    let event = unsafe { CreateEventW(None, true, false, None)? };
    Ok(unsafe { OwnedHandle::from_raw_handle(event.0) })
}

impl Listener {
    pub fn start(path: &Path, epoch: u64, tx: mpsc::Sender<(u64, Request)>) -> io::Result<Self> {
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let name = path
            .file_name()
            .ok_or(io::ErrorKind::InvalidInput)?
            .to_owned();
        // No recursive traversal, attribute changes or exclusive locks.
        let handle = unsafe {
            CreateFileW(
                &HSTRING::from(parent.as_os_str()),
                FILE_LIST_DIRECTORY.0,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                None,
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED,
                None,
            )?
        };
        let directory = unsafe { OwnedHandle::from_raw_handle(handle.0) };
        let cancel = Arc::new(signal()?);
        let stop = cancel.clone();
        let queued = Arc::new(AtomicBool::new(false));
        let pending = queued.clone();
        let (ready, started) = mpsc::channel();
        let thread = thread::Builder::new()
            .name("visible-directory".into())
            .spawn(move || {
                let notify = || {
                    if !pending.swap(true, Ordering::AcqRel) {
                        let _ = tx.send((epoch, Request::Check));
                    }
                };
                let mut ready = Some(ready);
                if listen(&directory, &name, &stop, &mut ready, notify).is_err() && ready.is_none()
                {
                    // The directory could have been removed or access revoked.
                    // An epoch-scoped check also schedules a bounded reattachment.
                    let _ = tx.send((epoch, Request::WatchLost));
                }
            })?;
        let listener = Self {
            cancel,
            queued,
            thread: Some(thread),
        };
        // Establish the first outstanding read before the baseline probe so
        // a replacement between registration and startup cannot be missed.
        started.recv().map_err(|_| io::ErrorKind::Unsupported)?;
        Ok(listener)
    }

    pub fn acknowledge(&self) {
        self.queued.store(false, Ordering::Release);
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        unsafe {
            let _ = SetEvent(HANDLE(self.cancel.as_raw_handle()));
        }
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

fn listen(
    directory: &OwnedHandle,
    name: &OsStr,
    cancel: &OwnedHandle,
    ready: &mut Option<mpsc::Sender<()>>,
    notify: impl Fn(),
) -> io::Result<()> {
    let dir = HANDLE(directory.as_raw_handle());
    let changed = signal()?;
    let handles = [
        HANDLE(cancel.as_raw_handle()),
        HANDLE(changed.as_raw_handle()),
    ];
    // FILE_NOTIFY_INFORMATION must be DWORD-aligned. Directory changes that
    // arrive while consuming a batch are queued on the same directory handle.
    let mut buffer = [0u32; 4096];
    let filter = FILE_NOTIFY_CHANGE_FILE_NAME
        | FILE_NOTIFY_CHANGE_LAST_WRITE
        | FILE_NOTIFY_CHANGE_SIZE
        | FILE_NOTIFY_CHANGE_CREATION
        | FILE_NOTIFY_CHANGE_ATTRIBUTES
        | FILE_NOTIFY_CHANGE_SECURITY;
    loop {
        let mut read = OVERLAPPED {
            hEvent: handles[1],
            ..Default::default()
        };
        let mut count = 0;
        unsafe {
            ResetEvent(handles[1])?;
            ReadDirectoryChangesW(
                dir,
                buffer.as_mut_ptr().cast(),
                size_of_val(&buffer) as u32,
                false,
                filter,
                None,
                Some(&raw mut read),
                None,
            )?;
            if let Some(signal) = ready.take() {
                let _ = signal.send(());
            }
            let event = WaitForMultipleObjects(&handles, false, INFINITE);
            if event.0 != WAIT_OBJECT_0.0 + 1 {
                // Cancellation is asynchronous. The OVERLAPPED and buffer
                // must outlive completion even if cancellation loses a race.
                let _ = CancelIoEx(dir, Some(&raw const read));
                let _ = GetOverlappedResult(dir, &raw const read, &mut count, true);
                if event == WAIT_OBJECT_0 {
                    return Ok(());
                }
                return Err(io::Error::last_os_error());
            }
            GetOverlappedResult(dir, &raw const read, &mut count, true)?;
        }
        if relevant(&buffer, count as usize, name) {
            notify();
        }
    }
}

// A malformed/truncated batch or overflow is a request to re-read, never
// proof that the document is unchanged. Never join reported names to paths.
fn relevant(batch: &[u32], mut bytes: usize, name: &OsStr) -> bool {
    let mut words = batch;
    loop {
        if bytes < 12 || bytes > size_of_val(words) {
            return true;
        }
        let next = words[0] as usize;
        let length = words[2] as usize;
        if length == 0 || !length.is_multiple_of(2) || length > bytes - 12 {
            return true;
        }
        let filename =
            unsafe { std::slice::from_raw_parts(words[3..].as_ptr().cast::<u16>(), length / 2) };
        let reported = OsString::from_wide(filename);
        if reported.eq_ignore_ascii_case(name)
            || reported.to_string_lossy().to_lowercase() == name.to_string_lossy().to_lowercase()
        {
            return true;
        }
        if next == 0 {
            return false;
        }
        if next < 12 + length || !next.is_multiple_of(4) || next >= bytes {
            return true;
        }
        words = &words[next / 4..];
        bytes -= next;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filter_handles_batched_names_and_rescans_after_overflow() {
        // FILE_NOTIFY_INFORMATION records for "ab" and "XY".
        let batch = [16, 1, 4, 0x00620061, 0, 2, 4, 0x00590058];
        assert!(relevant(&batch, 32, OsStr::new("xy")));
        assert!(!relevant(&batch, 32, OsStr::new("else")));
        assert!(relevant(&batch, 0, OsStr::new("else")));
        assert!(relevant(&batch, 31, OsStr::new("else")));
        assert!(relevant(&[4, 1, 2, 0], 16, OsStr::new("else")));
    }
}
