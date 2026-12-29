//! Independent, per-document clocks. Recovery is deliberately separate from
//! source writes. Clearing a saved/discarded record invalidates queued writes.
use justmd_native::{Recovery, RecoveryData, RecoveryEntry, autosave_delay};
use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u32)]
pub enum Mode {
    #[default]
    Off,
    OnChange,
    Three,
    Five,
}
impl From<u32> for Mode {
    fn from(value: u32) -> Self {
        match value {
            1 => Self::OnChange,
            2 => Self::Three,
            3 => Self::Five,
            _ => Self::Off,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Paused {
    Recovered,
    Declined,
    Conflict,
    Error,
}

#[derive(Default)]
pub struct Schedule {
    first: Option<Instant>,
    last: Option<Instant>,
    checkpoint: Option<Instant>,
    pub paused: Option<Paused>,
}

impl Schedule {
    pub fn changed(&mut self, now: Instant) {
        self.first.get_or_insert(now);
        self.last = Some(now);
        self.checkpoint.get_or_insert(now);
    }

    pub fn ensure_started(&mut self, now: Instant) {
        if self.first.is_none() {
            self.changed(now);
        }
    }

    pub fn idle(&mut self) {
        self.first = None;
        self.last = None;
        self.checkpoint = None;
    }

    pub fn backed_up(&mut self) {
        self.checkpoint = None;
    }

    pub fn backup(&self) -> Option<Instant> {
        // A quiet burst writes once. Continuous typing still receives a
        // checkpoint, without resetting the original autosave deadline.
        Some(
            (self.last? + Duration::from_millis(250))
                .min(self.checkpoint? + Duration::from_secs(2)),
        )
    }

    pub fn autosave(&self, mode: Mode) -> Option<Instant> {
        if self.paused.is_some() {
            return None;
        }
        // Evaluate at the last edit. A later keystroke moves the quiet
        // deadline only. The 3/5 minute schedules stay anchored at first.
        let last = self.last?;
        let first_ms = last.saturating_duration_since(self.first?).as_millis() as u64;
        let delay = autosave_delay(mode as u8, first_ms, 0);
        (delay != u64::MAX).then(|| last + Duration::from_millis(delay))
    }
}

#[derive(Default)]
struct Slot {
    ticket: AtomicU64,
    claim: Mutex<Option<Recovery>>,
}

impl Slot {
    fn claim(&self) -> Result<std::sync::MutexGuard<'_, Option<Recovery>>, String> {
        self.claim
            .lock()
            .map_err(|_| "恢复缓存暂不可用。".to_owned())
    }

    fn put(&self, ticket: u64, root: &std::path::Path, data: RecoveryData) -> Result<(), String> {
        let mut claim = self.claim()?;
        if self.ticket.load(Ordering::SeqCst) != ticket {
            return Ok(());
        }
        if claim.is_none() {
            *claim = Some(Recovery::claim(root, None)?);
        }
        let edited = justmd_native::restore_endings(&data.original, &data.edited)?;
        claim.as_ref().unwrap().put(
            data.path.as_deref(),
            &data.original,
            &edited,
            data.bom,
            data.revision,
        )
    }

    fn clear(&self) -> Result<(), String> {
        self.ticket.fetch_add(1, Ordering::SeqCst);
        // A checkpoint that started before invalidation must finish first.
        let mut claim = self.claim()?;
        if let Some(record) = claim.as_ref() {
            record.clear()?;
        }
        *claim = None;
        Ok(())
    }
}

#[derive(Default)]
pub struct Protection {
    pub untitled: bool,
    pub draft_serial: usize,
    pub schedule: Schedule,
    pub cache_failed: bool,
    slot: Arc<Slot>,
}

impl Protection {
    pub fn checkpoint_id(&self) -> Option<usize> {
        let guard = self.slot.claim.try_lock().ok()?;
        let claim = guard.as_ref()?;
        Some(justmd_core::disk::content_revision(claim.id().as_bytes()) as usize)
    }
    pub fn new_draft() -> Self {
        Self {
            untitled: true,
            ..Default::default()
        }
    }

    pub fn recovered(untitled: bool, claim: Recovery) -> Self {
        Self {
            untitled,
            draft_serial: 0,
            schedule: Schedule {
                paused: Some(Paused::Recovered),
                ..Default::default()
            },
            slot: Arc::new(Slot {
                claim: Mutex::new(Some(claim)),
                ..Default::default()
            }),
            cache_failed: false,
        }
    }

    pub fn next(&self, mode: Mode) -> Option<Instant> {
        [self.schedule.backup(), self.autosave(mode)]
            .into_iter()
            .flatten()
            .min()
    }

    pub fn autosave(&self, mode: Mode) -> Option<Instant> {
        if self.untitled {
            None
        } else {
            self.schedule.autosave(mode)
        }
    }

    // The user can still cancel closing a later tab. Keep the editor and
    // recovery lease until closure succeeds, but honor "don't save" now.
    pub fn decline_save(&mut self) {
        self.schedule.paused.get_or_insert(Paused::Declined);
    }

    pub fn saved(&mut self) {
        self.schedule.paused = None;
        if self.clear().is_err() {
            self.cache_failed = true;
        }
    }

    // Returning to the baseline only removes the checkpoint. Undo may
    // bring a recovered draft back, so it must never grant write access.
    pub fn clear(&mut self) -> Result<(), String> {
        self.schedule.idle();
        self.slot.clear()?;
        self.cache_failed = false;
        Ok(())
    }

    pub fn status(&self) -> &'static str {
        if self.cache_failed {
            return "恢复缓存写入失败";
        }
        match self.schedule.paused {
            Some(Paused::Recovered) => "已恢复，需手动保存",
            Some(Paused::Declined) => "自动保存已暂停，需手动保存",
            Some(Paused::Conflict) => "源文件变化，自动保存已暂停",
            Some(Paused::Error) => "自动保存失败，请手动保存",
            None if self.untitled => "未命名",
            None => "",
        }
    }
}

struct Checkpoint {
    slot: Arc<Slot>,
    ticket: u64,
    data: RecoveryData,
}

pub struct Report {
    slot: Arc<Slot>,
    ticket: u64,
    pub failed: bool,
}
impl Report {
    pub fn current(&self, protection: &Protection) -> bool {
        Arc::ptr_eq(&self.slot, &protection.slot)
            && self.slot.ticket.load(Ordering::SeqCst) == self.ticket
    }
}

pub struct Cache {
    pub directory: Option<PathBuf>,
    send: Sender<Checkpoint>,
    pub reports: Receiver<Report>,
    pub startup: Receiver<Result<Vec<RecoveryEntry>, String>>,
}

impl Cache {
    pub fn start(directory: Option<PathBuf>, wake: impl Fn() + Send + 'static) -> Self {
        let (send, inbox) = mpsc::channel::<Checkpoint>();
        let (out, reports) = mpsc::channel();
        let (announce, startup) = mpsc::channel();
        let root = directory.clone();
        // A missing cache directory or failed worker must never block a
        // normal document open. The first real checkpoint reports failure.
        let _ = std::thread::Builder::new()
            .name("JustMD recovery".into())
            .spawn(move || {
                if let Some(dir) = root.as_ref().filter(|d| d.exists()) {
                    let _ = announce.send(Recovery::list(dir));
                    wake();
                }
                while let Ok(Checkpoint { slot, ticket, data }) = inbox.recv() {
                    let failed = root
                        .as_ref()
                        .is_none_or(|root| slot.put(ticket, root, data).is_err());
                    if out
                        .send(Report {
                            slot,
                            ticket,
                            failed,
                        })
                        .is_err()
                    {
                        break;
                    }
                    wake();
                }
            });
        Self {
            directory,
            send,
            reports,
            startup,
        }
    }

    pub fn queue(&self, protection: &mut Protection, data: RecoveryData) {
        let slot = protection.slot.clone();
        let ticket = slot.ticket.fetch_add(1, Ordering::SeqCst).wrapping_add(1);
        protection.schedule.backed_up();
        if self.send.send(Checkpoint { slot, ticket, data }).is_err() {
            protection.cache_failed = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn independent_deadlines_survive_typing_and_never_auto_publish_a_draft() {
        let t = Instant::now();
        let mut a = Protection::default();
        let mut b = Protection {
            untitled: true,
            ..Default::default()
        };
        a.schedule.changed(t);
        b.schedule.changed(t + Duration::from_secs(90));
        assert_eq!(a.next(Mode::Off), Some(t + Duration::from_millis(250)));
        a.schedule.changed(t + Duration::from_secs(1));
        a.schedule.changed(t + Duration::from_millis(1900));
        assert_eq!(a.next(Mode::OnChange), Some(t + Duration::from_secs(2)));
        a.schedule.backed_up();
        assert_eq!(a.next(Mode::Off), None);
        assert_eq!(
            a.next(Mode::OnChange),
            Some(t + Duration::from_millis(2200))
        );
        assert_eq!(a.next(Mode::Three), Some(t + Duration::from_secs(180)));
        assert_eq!(a.next(Mode::Five), Some(t + Duration::from_secs(300)));
        assert!(b.autosave(Mode::OnChange).is_none());
        b.untitled = false;
        assert_eq!(b.autosave(Mode::Three), Some(t + Duration::from_secs(270)));
        for reason in [Paused::Recovered, Paused::Error, Paused::Conflict] {
            a.schedule.paused = Some(reason);
            a.schedule.changed(t);
            assert!(a.autosave(Mode::Three).is_none());
            assert!(a.schedule.backup().is_some());
            a.schedule.idle();
            assert_eq!(a.schedule.paused, Some(reason));
        }
    }

    #[test]
    fn declining_one_tab_does_not_auto_write_during_or_after_another_confirmation() {
        let now = Instant::now();
        let mut first = Protection::default();
        let mut second = Protection::default();
        first.schedule.changed(now);
        second.schedule.changed(now);
        first.decline_save();
        first.schedule.backed_up();
        assert_eq!(first.next(Mode::OnChange), None);
        assert!(second.autosave(Mode::OnChange).is_some());
        first.schedule.changed(now + Duration::from_secs(400));
        assert_eq!(first.autosave(Mode::Three), None);
        assert!(first.schedule.backup().is_some());
        first.saved();
        first.schedule.changed(now);
        assert!(first.autosave(Mode::OnChange).is_some());
    }

    #[test]
    fn crash_recovery_retains_unpublished_draft_but_discard_cancels_queued_writes() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let data = || RecoveryData {
            path: None,
            original: String::new(),
            edited: "草稿\r😀".into(),
            revision: 0,
            bom: false,
        };
        let cache = Cache::start(Some(root.to_owned()), || {});
        let wait = || cache.reports.recv_timeout(Duration::from_secs(4)).unwrap();
        let mut p = Protection {
            untitled: true,
            ..Default::default()
        };
        cache.queue(&mut p, data());
        let ack = wait();
        assert!(ack.current(&p) && !ack.failed);
        drop(ack);
        drop(p);
        let id = Recovery::list(root).unwrap().pop().unwrap().id;
        let slot = Recovery::claim(root, Some(&id)).unwrap();
        assert_eq!(slot.read().unwrap().edited, "草稿\n😀");
        let mut restored = Protection::recovered(true, slot);
        assert!(restored.autosave(Mode::OnChange).is_none());
        cache.queue(&mut restored, data());
        restored.clear().unwrap();
        assert!(!wait().current(&restored));
        assert!(Recovery::list(root).unwrap().is_empty());
    }
}
