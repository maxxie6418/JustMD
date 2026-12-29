//! A document keeps its recovery lease and save deadlines while parked.
//! Only manual publication changes the identity of an untitled document.
use super::*;
use justmd_native::{Recovery, RecoveryData, RecoveryEntry, save_source};
use std::time::{Duration, Instant};

pub(super) fn directory() -> Option<PathBuf> {
    if cfg!(test) {
        return None;
    }
    ["LOCALAPPDATA", "APPDATA"]
        .into_iter()
        .filter_map(std::env::var_os)
        .map(PathBuf::from)
        .find(|p| p.is_absolute())
        .map(|p| p.join(r"JustMD\NativePreview\Recovery"))
}

fn error(message: String) -> Error {
    Error::new(E_FAIL, message)
}

impl Host {
    fn unnamed(&mut self) -> PathBuf {
        self.unnamed_serial += 1;
        self.cache
            .directory
            .clone()
            .unwrap_or_else(std::env::temp_dir)
            .join("Untitled")
            .join(format!("未命名文档 {}.md", self.unnamed_serial))
    }

    pub(super) fn new_draft(&mut self) -> Result<()> {
        let doc = ReadingDocument::edited(&self.unnamed(), "", "", false, 0).map_err(error)?;
        self.attach(doc, Draft::default(), Protection::new_draft())
    }

    fn attach(
        &mut self,
        mut doc: ReadingDocument,
        draft: Draft,
        mut protection: Protection,
    ) -> Result<()> {
        doc.set_obsidian(self.obsidian);
        self.sync()?;
        let path = doc.path().to_owned();
        if protection.untitled {
            protection.draft_serial = self.unnamed_serial as usize;
        }
        // A recovered record for an open path can replace a clean projection.
        // Never let another draft or a pending load silently replace it.
        let existing = (!protection.untitled)
            .then(|| {
                self.tabs.iter().position(|t| {
                    !t.protection.untitled && crate::recent::same_path(&t.path, &path)
                })
            })
            .flatten();
        if let Some(i) = existing
            && self.tabs[i].draft.dirty()
        {
            self.switch(i)?;
            return Err(Error::new(
                E_FAIL,
                "此文档已有未保存的修改。处理后可在“文件”菜单中重新恢复。",
            ));
        }
        let mut view = text::View::prepare(self.window, &doc, true, self.prefs)?;
        view.dirty = draft.dirty();
        view.protection_status = protection.status();
        if let Some(i) = existing {
            self.switch(i)?;
            self.retire(i);
            self.tabs.remove(i);
        } else if self.multiple {
            self.park();
        } else {
            if !self.confirm_tabs(None)? {
                return Ok(());
            }
            self.remember_visible();
            self.pending.clear();
            self.retire_except(None);
            self.tabs.clear();
        }
        viewer::close();
        home::hide();
        self.current = existing.unwrap_or(self.tabs.len());
        self.tabs.insert(
            self.current,
            Tab {
                path: path.clone(),
                parked: None,
                notice: Notice::default(),
                draft,
                protection,
                editor: None,
            },
        );
        let ticket = self.reader.begin_open();
        self.reader.accept(ticket, doc);
        view.show(self.window, self.reader.current().unwrap());
        self.view = Some(view);
        self.menus();
        self.watch(Some(path))
    }

    /// All fallible preparation precedes the create-only write. Keep both
    /// the visible and parked controls so publication cannot lose undo.
    pub(super) fn publish(&mut self, path: PathBuf) -> Result<bool> {
        if !self.tabs[self.current].protection.untitled
            || self
                .tabs
                .iter()
                .any(|t| !t.protection.untitled && crate::recent::same_path(&t.path, &path))
        {
            return Err(Error::new(E_FAIL, "该路径已在使用，请选择其他文件名。"));
        }
        let doc = self.reader.current().unwrap();
        let text = doc.source();
        let mut next = ReadingDocument::edited(&path, &text, &text, doc.bom(), 0).map_err(error)?;
        next.set_obsidian(self.obsidian);
        next.revision = save_source(doc.path(), &text, &text, doc.bom(), 0, Some(&path)).map_err(
            |e| match e {
                SaveError::Failed(s) => error(s),
                SaveError::Conflict => Error::new(E_FAIL, "文件已存在，请选择其他文件名。"),
            },
        )?;
        let ticket = self.reader.begin_open();
        self.reader.accept(ticket, next);
        let tab = &mut self.tabs[self.current];
        tab.path = path.clone();
        tab.draft = Draft::default();
        tab.protection.untitled = false;
        let published = self.reader.current().unwrap();
        for view in self.view.iter().chain(tab.editor.iter()) {
            view.bind_published_images(published);
        }
        self.saved(self.current);
        if !cfg!(test) {
            self.recent.opened(&path);
        }
        self.menus();
        self.watch(Some(path))?;
        Ok(true)
    }

    pub(super) fn retire(&mut self, index: usize) {
        if let Err(e) = self.tabs[index].protection.clear() {
            alert(Some(self.window), &format!("未能清理恢复缓存。\n{e}"));
        }
    }

    pub(super) fn retire_except(&mut self, keep: Option<usize>) {
        for i in 0..self.tabs.len() {
            if Some(i) != keep {
                self.retire(i);
            }
        }
    }

    fn status(&mut self) {
        if let (Some(view), Some(doc)) = (&mut self.view, self.reader.current()) {
            view.protection_status = self.tabs[self.current].protection.status();
            view.title(self.window, doc);
            let _ = self.navigation_layout();
            self.navigation.front();
        }
    }

    pub(super) fn saved(&mut self, i: usize) {
        let tab = &mut self.tabs[i];
        tab.notice = Notice::default();
        tab.protection.saved();
        if let Some(editor) = &mut tab.editor {
            editor.boundary();
        }
        if self.current == i
            && let Some(view) = &mut self.view
        {
            view.boundary();
            view.dirty = false;
            self.status();
        }
    }

    pub(super) fn pause_current(&mut self, reason: Paused) {
        self.tabs[self.current].protection.schedule.paused = Some(reason);
        self.status();
    }

    // Keep one timer per window. An early wakeup is cheaper than resetting
    // a Win32 timer on every character during rapid typing.
    pub(super) fn arm(&mut self) {
        let now = Instant::now();
        let composing = self.composing();
        let next = self
            .tabs
            .iter()
            .enumerate()
            .filter_map(|(i, t)| {
                let due = t.protection.next(self.automatic)?;
                Some(if i == self.current && composing {
                    due.max(now + Duration::from_millis(100))
                } else {
                    due
                })
            })
            .min();
        if self
            .timer
            .is_some_and(|old| next.is_some_and(|at| old <= at))
        {
            return;
        }
        unsafe {
            if self.timer.take().is_some() {
                let _ = KillTimer(Some(self.window), PROTECTION_TIMER);
            }
            if let Some(at) = next {
                let delay = at
                    .saturating_duration_since(now)
                    .as_millis()
                    .clamp(10, 300_000) as u32;
                if SetTimer(Some(self.window), PROTECTION_TIMER, delay, None) != 0 {
                    self.timer = Some(at);
                }
            }
        }
    }

    fn checkpoint(&mut self, i: usize) -> Result<()> {
        let tab = &mut self.tabs[i];
        let (doc, source) = match &tab.parked {
            Some((reader, _)) => (reader.current().unwrap(), None),
            None => (
                self.reader.current().unwrap(),
                self.view.as_ref().filter(|v| v.editable),
            ),
        };
        let edited = match source {
            Some(v) => v.content()?,
            None => doc.source(),
        };
        let dirty = if source.is_some() {
            tab.draft.differs(doc, &edited)
        } else {
            tab.draft.dirty()
        };
        if !dirty {
            return tab.protection.clear().map_err(error);
        }
        let data = RecoveryData {
            path: (!tab.protection.untitled).then(|| tab.path.clone()),
            original: tab.draft.original(doc),
            edited,
            bom: doc.bom(),
            revision: tab.draft.baseline(doc),
        };
        self.cache.queue(&mut tab.protection, data);
        Ok(())
    }

    fn auto_write(&mut self, i: usize) -> std::result::Result<(), Paused> {
        let active = self.tabs[i].parked.is_none();
        let tab = &self.tabs[i];
        if tab.protection.untitled || tab.protection.schedule.paused.is_some() {
            return Ok(());
        }
        if tab.notice.pending.is_some()
            || tab.notice.ignored.is_some()
            || active && (self.dock.comparing || self.dock.busy || self.dock.stale)
        {
            return Err(Paused::Conflict);
        }
        if active {
            self.sync().map_err(|_| Paused::Error)?;
        }
        let tab = &mut self.tabs[i];
        if !tab.draft.dirty() {
            tab.protection.clear().map_err(|_| Paused::Error)?;
            return Ok(());
        }
        let reader = tab.parked.as_ref().map_or(&self.reader, |(r, _)| r);
        let doc = reader.current().unwrap();
        match tab.draft.write(doc, tab.draft.baseline(doc), None) {
            Ok(()) => {
                self.saved(i);
                if active {
                    // Retire polls started before our own write, leaving
                    // focus, selection and any open search UI untouched.
                    self.epoch = self.epoch.wrapping_add(1);
                    let _ = self.request(Request::Watch(Some(self.tabs[i].path.clone())));
                }
                Ok(())
            }
            Err(SaveError::Conflict) => {
                if active {
                    let _ = self.request(Request::Check);
                }
                Err(Paused::Conflict)
            }
            Err(SaveError::Failed(_)) => Err(Paused::Error),
        }
    }

    pub(super) fn protect_due(&mut self) {
        unsafe {
            let _ = KillTimer(Some(self.window), PROTECTION_TIMER);
        }
        self.timer = None;
        let now = Instant::now();
        for i in 0..self.tabs.len() {
            if i == self.current && self.composing() {
                continue;
            }
            if self.tabs[i]
                .protection
                .schedule
                .backup()
                .is_some_and(|at| at <= now)
                && self.checkpoint(i).is_err()
            {
                let p = &mut self.tabs[i].protection;
                p.cache_failed = true;
                p.schedule.backed_up();
            }
            if self.tabs[i]
                .protection
                .autosave(self.automatic)
                .is_some_and(|at| at <= now)
                && let Err(reason) = self.auto_write(i)
            {
                self.tabs[i].protection.schedule.paused = Some(reason);
            }
        }
        self.status();
        self.menus();
        self.arm();
    }

    pub(super) fn poll_cache(&mut self) {
        let mut changed = false;
        while let Ok(report) = self.cache.reports.try_recv() {
            changed = true;
            if let Some(tab) = self.tabs.iter_mut().find(|t| report.current(&t.protection))
                && tab.protection.cache_failed != report.failed
            {
                tab.protection.cache_failed = report.failed;
                self.status();
            }
        }
        if changed {
            chrome::drafts::publish(self.window, &self.tabs);
        }
        // A double-click should go straight to the requested document.
        // Offer recovery on Home, or on demand through the File menu.
        if self.prompted || self.view.is_some() || !self.pending.is_empty() || self.composing() {
            return;
        }
        let entries = match self.cache.startup.try_recv() {
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => Ok(Vec::new()),
            Ok(entries) => entries,
        };
        self.prompted = true;
        if let Err(e) = entries.map_err(error).and_then(|items| self.offer(items)) {
            alert(Some(self.window), &e.to_string());
        }
    }

    pub(super) fn offer_recovery(&mut self) -> Result<()> {
        self.prompted = true;
        if !self.pending.is_empty() {
            return Err(Error::new(E_FAIL, "请等待文档打开后再恢复。"));
        }
        let root = self
            .cache
            .directory
            .as_ref()
            .ok_or_else(|| Error::new(E_FAIL, "无法访问恢复目录。"))?;
        let entries = Recovery::list(root).map_err(error)?;
        if entries.is_empty() {
            unsafe {
                MessageBoxW(
                    Some(self.window),
                    w!("没有待恢复的文档。"),
                    w!("JustMD"),
                    MB_OK | MB_ICONINFORMATION,
                );
            }
        }
        self.offer(entries)
    }

    fn offer(&mut self, entries: Vec<RecoveryEntry>) -> Result<()> {
        for (n, entry) in entries.iter().enumerate() {
            // Lock before the prompt. A different window may have recovered
            // or edited this record since the background enumeration.
            let claim =
                match Recovery::claim(self.cache.directory.as_ref().unwrap(), Some(&entry.id)) {
                    Ok(claim) => claim,
                    Err(e) => {
                        if entry.path.is_none() && chrome::drafts::activate_checkpoint(&entry.id) {
                            continue;
                        }
                        alert(Some(self.window), &e);
                        continue;
                    }
                };
            let data = claim.read().map_err(error)?;
            let name = data.path.as_ref().map_or_else(
                || {
                    let preview = data
                        .edited
                        .trim_start()
                        .chars()
                        .take(38)
                        .take_while(|c| !c.is_control())
                        .collect::<String>();
                    format!("未命名文档 · {preview}")
                },
                |p| p.display().to_string(),
            );
            let question = format!(
                "发现未保存的文档（{} / {}）\n{name}\n\n是否恢复到编辑器？恢复后需手动保存。\n选择“否”可丢弃，选择“取消”可稍后从“文件”菜单恢复。",
                n + 1,
                entries.len()
            );
            let result = unsafe {
                MessageBoxW(
                    Some(self.window),
                    &HSTRING::from(question),
                    w!("JustMD · 文档恢复"),
                    MB_YESNOCANCEL | MB_ICONQUESTION,
                )
            };
            if !matches!(result, IDYES | IDNO) {
                break;
            }
            if result == IDNO && !self.confirm(&format!("确认永久丢弃「{name}」的恢复记录？"))
            {
                continue;
            }
            if result == IDNO {
                claim.clear().map_err(error)?;
            } else {
                let untitled = data.path.is_none();
                let path = data.path.unwrap_or_else(|| self.unnamed());
                let doc = ReadingDocument::edited(
                    &path,
                    &data.edited,
                    &data.edited,
                    data.bom,
                    data.revision,
                )
                .map_err(error)?;
                self.attach(
                    doc,
                    Draft::recovered(data.original),
                    Protection::recovered(untitled, claim),
                )?;
                if !self.multiple {
                    break;
                }
            }
        }
        Ok(())
    }
}
