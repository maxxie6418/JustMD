//! Only the visible tab is polled. The UI keeps its document until it has
//! prepared a replacement matching the revision the reader chose to load.
use justmd_native::{ReadingDocument, compare_file, file_revision};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, RecvTimeoutError, Sender},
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
}

pub enum Event {
    Changed(Revision),
    Compared(isize, Result<(u64, String, String), String>),
    Updated(isize, Result<Box<ReadingDocument>, String>),
}

pub struct Worker {
    pub requests: Sender<(u64, Request)>,
    pub events: Receiver<(u64, Event)>,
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
        std::thread::Builder::new()
            .name("file-changes".into())
            .spawn(move || {
                let mut watch: Option<(u64, PathBuf)> = None;
                let mut probe = Probe::default();
                loop {
                    let request = if watch.is_some() {
                        work.recv_timeout(Duration::from_millis(1100))
                    } else {
                        work.recv().map_err(|_| RecvTimeoutError::Disconnected)
                    };
                    let action = match request {
                        Err(RecvTimeoutError::Disconnected) => break,
                        Err(RecvTimeoutError::Timeout) => None,
                        Ok((epoch, Request::Watch(path))) => {
                            probe = Probe::default();
                            watch = path.map(|path| (epoch, path));
                            Some(Request::Check)
                        }
                        Ok((epoch, action))
                            if watch.as_ref().is_some_and(|(id, _)| epoch == *id) =>
                        {
                            Some(action)
                        }
                        _ => continue,
                    };
                    let Some((epoch, path)) = &watch else {
                        continue;
                    };
                    let event = match action {
                        Some(Request::Compare(tag, current, source)) => {
                            probe = Probe::default();
                            Event::Compared(tag, compare_file(path, &current, source))
                        }
                        Some(Request::Update(tag)) => {
                            probe = Probe::default();
                            Event::Updated(tag, ReadingDocument::open(path).map(Box::new))
                        }
                        _ => {
                            let Some(rev) = probe.check(path, action.is_some()) else {
                                continue;
                            };
                            Event::Changed(rev)
                        }
                    };
                    if done.send((*epoch, event)).is_err() {
                        break;
                    }
                    wake();
                }
            })?;
        Ok(Self { requests, events })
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
