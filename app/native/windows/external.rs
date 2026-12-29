//! Only the visible tab is watched. The UI keeps its document until it has
//! prepared a replacement matching the revision the reader chose to load.
#[cfg(windows)]
mod directory;
use justmd_native::{ReadingDocument, compare_file, file_revision};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
    },
    time::{Duration, SystemTime},
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Revision {
    File(u64),
    Missing,
    Unreadable,
}

#[derive(Default)]
pub struct Notice {
    pub ignored: Option<Revision>,
    pub pending: Option<Revision>,
}

impl Notice {
    pub fn observe(&mut self, current: u64, disk: Revision) -> bool {
        if self.ignored != Some(disk) {
            self.ignored = None;
        }
        let next = (disk != Revision::File(current) && self.ignored.is_none()).then_some(disk);
        let changed = next != self.pending;
        self.pending = next;
        changed
    }

    pub fn ignore(&mut self) {
        self.ignored = self.pending.take();
    }
}

pub enum Request {
    Watch(Option<PathBuf>),
    Check,
    Compare(isize, String, bool),
    Update(isize),
    #[cfg(windows)]
    WatchLost,
    Stop,
}

pub enum Event {
    Changed(Revision),
    Compared(isize, Result<(u64, String, String), String>),
    Updated(isize, Result<Box<ReadingDocument>, String>),
}

pub struct Worker {
    pub requests: Sender<(u64, Request)>,
    pub events: Receiver<(u64, Event)>,
    thread: Option<std::thread::JoinHandle<()>>,
    stopping: Arc<AtomicBool>,
}

type Stamp = (u64, SystemTime, Option<SystemTime>);

fn stamp(path: &Path) -> Result<Option<Stamp>, Revision> {
    let meta = fs::metadata(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => Revision::Missing,
        _ => Revision::Unreadable,
    })?;
    if !meta.is_file() {
        return Err(Revision::Unreadable);
    }
    Ok(meta
        .modified()
        .ok()
        .map(|modified| (meta.len(), modified, meta.created().ok())))
}

#[derive(Default)]
struct Probe {
    last: Option<Stamp>,
    reported: Option<Revision>,
}

impl Probe {
    fn check(&mut self, path: &Path, force: bool) -> Option<Revision> {
        let revision = match stamp(path) {
            Ok(meta) => {
                if !force && meta.is_some() && self.last == meta {
                    return None;
                }
                match file_revision(path) {
                    Ok(rev) => {
                        self.last = meta;
                        Revision::File(rev)
                    }
                    Err(_) => Revision::Unreadable,
                }
            }
            Err(err) => err,
        };
        if !matches!(revision, Revision::File(_)) {
            // Retry transient save locks even when the timestamp is unchanged.
            self.last = None;
        }
        (self.reported.replace(revision) != Some(revision)).then_some(revision)
    }
}

impl Worker {
    pub fn start(wake: impl Fn() + Send + 'static) -> std::io::Result<Self> {
        let (requests, work) = mpsc::channel();
        let (done, events) = mpsc::channel();
        let stopping = Arc::new(AtomicBool::new(false));
        let cancelled = stopping.clone();
        #[cfg(windows)]
        let changes = requests.clone();
        let thread = std::thread::Builder::new()
            .name("file-changes".into())
            .spawn(move || {
                let mut watch: Option<(u64, PathBuf)> = None;
                let mut probe = Probe::default();
                #[cfg(windows)]
                let mut listener: Option<directory::Listener> = None;
                // Some programs hold an exclusive lock for a short interval
                // after their last write. Retry that failure only, then wait
                // for an actual event, a manual check or a new tab.
                let mut retries = 0;
                let mut delay = None;
                while !cancelled.load(Ordering::Acquire) {
                    let request = if let Some(wait) = delay {
                        work.recv_timeout(wait)
                    } else {
                        work.recv().map_err(|_| RecvTimeoutError::Disconnected)
                    };
                    let action = match request {
                        Err(RecvTimeoutError::Disconnected) | Ok((_, Request::Stop)) => break,
                        Err(RecvTimeoutError::Timeout) => Request::Check,
                        Ok((epoch, Request::Watch(path))) => {
                            #[cfg(windows)]
                            {
                                listener = None;
                            }
                            probe = Probe::default();
                            retries = 0;
                            watch = path.map(|path| (epoch, path));
                            Request::Check
                        }
                        #[cfg(windows)]
                        Ok((epoch, Request::WatchLost))
                            if watch.as_ref().is_some_and(|(id, _)| epoch == *id) =>
                        {
                            // A provider may accept a read and immediately
                            // reject it at completion. Bound retries there too.
                            Request::WatchLost
                        }
                        Ok((epoch, action))
                            if watch.as_ref().is_some_and(|(id, _)| epoch == *id) =>
                        {
                            retries = 0;
                            action
                        }
                        _ => continue,
                    };
                    delay = None;
                    let Some((epoch, path)) = &watch else {
                        continue;
                    };
                    #[cfg(windows)]
                    {
                        if matches!(action, Request::WatchLost) {
                            listener = None;
                        } else if listener.is_none() {
                            listener =
                                directory::Listener::start(path, *epoch, changes.clone()).ok();
                        }
                        if let Some(watcher) = &listener {
                            watcher.acknowledge();
                        }
                    }
                    if cancelled.load(Ordering::Acquire) {
                        break;
                    }
                    let event = match action {
                        Request::Compare(tag, current, source) => {
                            probe = Probe::default();
                            Some(Event::Compared(tag, compare_file(path, &current, source)))
                        }
                        Request::Update(tag) => {
                            probe = Probe::default();
                            Some(Event::Updated(
                                tag,
                                ReadingDocument::open_windowed(path, false, |_| {}).map(Box::new),
                            ))
                        }
                        _ => probe.check(path, true).map(Event::Changed),
                    };
                    let transient = probe.reported == Some(Revision::Unreadable);
                    #[cfg(windows)]
                    let transient = transient || listener.is_none();
                    if transient && let Some(&ms) = [60, 200, 650, 1800, 3500].get(retries) {
                        retries += 1;
                        delay = Some(Duration::from_millis(ms));
                    }
                    let Some(event) = event else { continue };
                    if cancelled.load(Ordering::Acquire) || done.send((*epoch, event)).is_err() {
                        break;
                    }
                    wake();
                }
            })?;
        Ok(Self {
            requests,
            events,
            thread: Some(thread),
            stopping,
        })
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        // The directory listener has a sender too. Explicitly stop rather
        // than waiting for a sender-disconnect cycle, then release handles.
        self.stopping.store(true, Ordering::Release);
        let _ = self.requests.send((0, Request::Stop));
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ignored_revision_does_not_suppress_new_content_or_recovery() {
        use Revision::*;
        let mut n = Notice::default();
        assert!(!n.observe(1, File(1)));
        assert!(n.observe(1, File(2)));
        n.ignore();
        assert!(!n.observe(1, File(2)));
        assert!(n.observe(1, File(3)));
        assert!(n.observe(1, Missing));
        n.ignore();
        assert!(!n.observe(1, Missing));
        assert!(n.observe(1, File(2)));
        assert!(n.observe(1, File(1)));
        assert_eq!(n.pending, None);
    }

    #[test]
    fn old_tab_actions_cannot_load_the_new_tab() {
        let worker = Worker::start(|| {}).unwrap();
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("test.md");
        fs::write(&file, "# Before").unwrap();
        let tx = &worker.requests;
        let recv = || worker.events.recv_timeout(Duration::from_secs(4)).unwrap();
        tx.send((1, Request::Watch(Some(file.clone())))).unwrap();
        assert!(matches!(recv(), (1, Event::Changed(Revision::File(_)))));
        tx.send((2, Request::Watch(Some(file.clone())))).unwrap();
        tx.send((1, Request::Update(5))).unwrap();
        tx.send((2, Request::Compare(9, "Current".into(), true)))
            .unwrap();
        assert!(matches!(recv(), (2, Event::Changed(Revision::File(_)))));
        let (2, Event::Compared(9, Ok((disk, _, _)))) = recv() else {
            panic!("stale tab or comparison")
        };
        assert_eq!(disk, file_revision(&file).unwrap());
        fs::write(&file, "# After").unwrap();
        tx.send((2, Request::Update(10))).unwrap();
        loop {
            match recv() {
                (2, Event::Changed(_)) => continue,
                (2, Event::Updated(10, Ok(next))) => {
                    assert_ne!(next.revision, disk);
                    assert_eq!(next.source(), "# After");
                    break;
                }
                _ => panic!("unexpected response"),
            }
        }
    }

    #[test]
    fn probe_deduplicates_changes_and_recovers_after_replacement() {
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("file.md");
        let mut probe = Probe::default();
        assert_eq!(probe.check(&file, false), Some(Revision::Missing));
        fs::write(&file, "# Before").unwrap();
        let old = file_revision(&file).unwrap();
        assert_eq!(probe.check(&file, false), Some(Revision::File(old)));
        assert_eq!(probe.check(&file, true), None);
        fs::remove_file(&file).unwrap();
        assert_eq!(probe.check(&file, false), Some(Revision::Missing));
        fs::write(&file, "# After").unwrap();
        assert_eq!(
            probe.check(&file, false),
            Some(Revision::File(file_revision(&file).unwrap()))
        );
    }
}

#[cfg(all(windows, test))]
mod windows_tests {
    use super::*;
    use std::{fs::OpenOptions, os::windows::fs::OpenOptionsExt, time::Instant};

    fn wait_for(worker: &Worker, epoch: u64, expected: Revision) {
        let end = Instant::now() + Duration::from_secs(4);
        loop {
            let event = worker
                .events
                .recv_timeout(end.saturating_duration_since(Instant::now()));
            match event {
                Ok((id, Event::Changed(rev))) if id == epoch && rev == expected => break,
                Ok((_, Event::Changed(_))) => continue,
                _ => panic!("missing revision {expected:?} for watch {epoch}"),
            }
        }
    }

    fn watch(worker: &Worker, path: &Path, epoch: u64) {
        worker
            .requests
            .send((epoch, Request::Watch(Some(path.to_owned()))))
            .unwrap();
        wait_for(worker, epoch, Revision::File(file_revision(path).unwrap()));
    }

    #[test]
    fn visible_file_atomic_replace_delete_and_recreate_are_event_driven() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("潮汐🌊.md");
        let swap = dir.path().join("replacement.tmp");
        fs::write(&path, "旧版").unwrap();
        let worker = Worker::start(|| {}).unwrap();
        watch(&worker, &path, 7);
        let initial = fs::metadata(&path).unwrap().modified().unwrap();
        fs::write(&swap, "新版").unwrap();
        // Equal mtime and byte length must not suppress a changed revision.
        OpenOptions::new()
            .write(true)
            .open(&swap)
            .unwrap()
            .set_modified(initial)
            .unwrap();
        fs::rename(&swap, &path).unwrap();
        wait_for(&worker, 7, Revision::File(file_revision(&path).unwrap()));
        fs::remove_file(&path).unwrap();
        wait_for(&worker, 7, Revision::Missing);
        fs::write(&path, "恢复后的内容").unwrap();
        wait_for(&worker, 7, Revision::File(file_revision(&path).unwrap()));
        fs::write(&path, "原位写入").unwrap();
        wait_for(&worker, 7, Revision::File(file_revision(&path).unwrap()));
        worker.requests.send((8, Request::Watch(None))).unwrap();
        // A fresh epoch in another folder acknowledges that the old listener
        // was cancelled before the first probe of the new tab.
        let other = tempfile::tempdir().unwrap();
        let next = other.path().join("潮汐🌊.md");
        fs::write(&next, "另一个文件").unwrap();
        watch(&worker, &next, 9);
        fs::write(&path, "旧文件再次更新").unwrap();
        assert!(matches!(
            worker.events.recv_timeout(Duration::from_millis(120)),
            Err(RecvTimeoutError::Timeout)
        ));
        dir.close().unwrap();
        let tx = worker.requests.clone();
        let start = Instant::now();
        drop(worker);
        assert!(start.elapsed() < Duration::from_secs(1));
        assert!(tx.send((9, Request::Check)).is_err());
        other.close().unwrap();
    }

    #[test]
    fn recovers_after_an_exclusive_lock_without_new_writes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("lock.md");
        fs::write(&path, "original").unwrap();
        let worker = Worker::start(|| {}).unwrap();
        watch(&worker, &path, 1);
        let lock = OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&path)
            .unwrap();
        worker.requests.send((1, Request::Check)).unwrap();
        wait_for(&worker, 1, Revision::Unreadable);
        drop(lock);
        wait_for(&worker, 1, Revision::File(file_revision(&path).unwrap()));
    }

    #[test]
    fn quiet_and_unrelated_notifications_do_not_schedule_checks() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("target.md");
        let (tx, events) = mpsc::channel();
        let listener = directory::Listener::start(&path, 5, tx).unwrap();
        for n in 0..10 {
            fs::write(dir.path().join(format!("other-{n}.md")), "unrelated").unwrap();
        }
        assert!(matches!(
            events.recv_timeout(Duration::from_millis(150)),
            Err(RecvTimeoutError::Timeout)
        ));
        fs::write(&path, "active").unwrap();
        assert!(matches!(
            events.recv_timeout(Duration::from_secs(2)),
            Ok((5, Request::Check))
        ));
        // Several more writes coalesce while one request is outstanding.
        for _ in 0..8 {
            fs::write(&path, "active").unwrap();
        }
        assert!(matches!(
            events.recv_timeout(Duration::from_millis(100)),
            Err(RecvTimeoutError::Timeout)
        ));
        drop(listener);
        assert!(matches!(
            events.recv_timeout(Duration::from_millis(50)),
            Err(RecvTimeoutError::Disconnected)
        ));
        dir.close().unwrap();
    }

    #[test]
    fn inaccessible_parent_recovers_and_fast_shutdown_skips_old_tab_queue() {
        let temp = tempfile::tempdir().unwrap();
        let folder = temp.path().join("new");
        let path = folder.join("Later.md");
        let worker = Worker::start(|| {}).unwrap();
        worker
            .requests
            .send((3, Request::Watch(Some(path.clone()))))
            .unwrap();
        wait_for(&worker, 3, Revision::Missing);
        fs::create_dir(&folder).unwrap();
        fs::write(&path, "available").unwrap();
        wait_for(&worker, 3, Revision::File(file_revision(&path).unwrap()));
        fs::write(&path, "another change").unwrap();
        wait_for(&worker, 3, Revision::File(file_revision(&path).unwrap()));
        for epoch in 4..504 {
            worker
                .requests
                .send((epoch, Request::Watch(Some(path.clone()))))
                .unwrap();
        }
        let start = Instant::now();
        drop(worker);
        assert!(start.elapsed() < Duration::from_secs(1));
        temp.close().unwrap();
    }
}
