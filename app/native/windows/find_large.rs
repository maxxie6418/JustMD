//! Search the visible projection, never a replaceable RichEdit HWND.
//! Record a checkpoint every 64 matches and at frame boundaries. Backward
//! navigation reprojects one frame at most, even with sparse matches.
use super::*;
use justmd_native::windowed::Page;
use regex::{Regex, RegexBuilder};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc::{Receiver, TryRecvError, sync_channel},
};

struct Checkpoint {
    number: u32,
    frame: u32,
    offset: u32,
}

#[derive(Default)]
struct Batch {
    first: Option<Range<usize>>,
    starts: Vec<Checkpoint>,
    count: usize,
}

pub(super) struct Scan {
    page: Page,
    query: Regex,
    replies: Receiver<Batch>,
    starts: Vec<Checkpoint>,
    cancel: Arc<AtomicBool>,
    obsidian: bool,
    pub count: usize,
}

impl Drop for Scan {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl Scan {
    pub fn start(
        page: Page,
        text: &[u16],
        flags: FINDREPLACE_FLAGS,
        obsidian: bool,
    ) -> Option<Self> {
        let value = String::from_utf16(text.strip_suffix(&[0])?).ok()?;
        if value.is_empty() {
            return None;
        }
        let pattern = regex::escape(&value);
        let pattern = if flags.contains(FR_WHOLEWORD) {
            format!(r"(?:\b|\A){pattern}(?:\b|\z)")
        } else {
            pattern
        };
        let query = RegexBuilder::new(&pattern)
            .case_insensitive(!flags.contains(FR_MATCHCASE))
            .build()
            .ok()?;
        let (send, replies) = sync_channel(8);
        let worker = page.clone();
        let search = query.clone();
        let cancel = Arc::new(AtomicBool::new(false));
        let cancelled = cancel.clone();
        std::thread::Builder::new()
            .name("JustMD search".into())
            .spawn(move || {
                let mut batch = Batch::default();
                let mut at = 0;
                let mut count = 0usize;
                while at < worker.text().len() && !cancelled.load(Ordering::Relaxed) {
                    let Ok(frame) = worker.search_frame(at, obsidian) else {
                        return;
                    };
                    let mut first_in_frame = true;
                    for hit in search.find_iter(frame.display()) {
                        let Some(range) = frame.location(hit.range()) else {
                            continue;
                        };
                        if first_in_frame || count.is_multiple_of(64) {
                            batch.starts.push(Checkpoint {
                                number: count as u32,
                                frame: at as u32,
                                offset: hit.start() as u32,
                            });
                            first_in_frame = false;
                        }
                        if count == 0 {
                            batch.first = Some(range);
                        }
                        count += 1;
                        if count == 1 || count.is_multiple_of(16384) {
                            batch.count = count;
                            if send.send(std::mem::take(&mut batch)).is_err() {
                                return;
                            }
                        }
                    }
                    at = frame.next_byte();
                }
                batch.count = count;
                let _ = send.send(batch);
            })
            .ok()?;
        Some(Self {
            page,
            query,
            replies,
            starts: Vec::new(),
            count: 0,
            cancel,
            obsidian,
        })
    }

    pub fn poll(&mut self, view: &View) -> bool {
        for _ in 0..8 {
            match self.replies.try_recv() {
                Ok(batch) => {
                    self.starts.extend(batch.starts);
                    self.count = batch.count;
                    if let Some(range) = batch.first {
                        view.pending_hit.set(Some(range));
                    }
                }
                Err(TryRecvError::Empty) => return true,
                Err(TryRecvError::Disconnected) => return false,
            }
        }
        true
    }
    pub fn locate(&self, index: usize) -> Option<Range<usize>> {
        if index >= self.count {
            return None;
        }
        let which = self
            .starts
            .partition_point(|p| p.number as usize <= index)
            .checked_sub(1)?;
        let checkpoint = &self.starts[which];
        let mut at = checkpoint.offset as usize;
        let mut n = checkpoint.number as usize;
        let frame = self
            .page
            .search_frame(checkpoint.frame as usize, self.obsidian)
            .ok()?;
        while let Some(hit) = self.query.find_at(frame.display(), at) {
            if let Some(range) = frame.location(hit.range()) {
                if n == index {
                    return Some(range);
                }
                n += 1;
            }
            at = hit.end();
        }
        None
    }
}
