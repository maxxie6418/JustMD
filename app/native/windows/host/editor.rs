//! All destructive actions pass through the same editor snapshot and prompts.
//! No polling result or menu command can bypass the shared checked write.
use super::*;

fn choose_copy(owner: HWND, source: &std::path::Path, publish: bool) -> Result<Option<PathBuf>> {
    let mut name = source.file_stem().unwrap_or_default().to_owned();
    name.push(if publish { ".md" } else { " - 副本.md" });
    let mut path = vec![0u16; 32768];
    for (slot, c) in path.iter_mut().zip(name.encode_wide()) {
        *slot = c;
    }
    let mut dialog = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        lpstrFilter: w!("Markdown (*.md, *.markdown)\0*.md;*.markdown\0"),
        lpstrDefExt: w!("md"),
        lpstrTitle: if publish {
            w!("保存 Markdown 文档（请选择新文件名）")
        } else {
            w!("另存为 Markdown 副本（请选择新文件名）")
        },
        lpstrFile: PWSTR(path.as_mut_ptr()),
        nMaxFile: path.len() as u32,
        Flags: OFN_EXPLORER | OFN_PATHMUSTEXIST | OFN_HIDEREADONLY | OFN_NOCHANGEDIR,
        ..Default::default()
    };
    unsafe {
        if !GetSaveFileNameW(&mut dialog).as_bool() {
            if CommDlgExtendedError().0 != 0 {
                return Err(Error::new(E_FAIL, "无法打开系统文件保存对话框。"));
            }
            return Ok(None);
        }
    }
    let n = path.iter().position(|&c| c == 0).unwrap_or(path.len());
    Ok(Some(PathBuf::from(OsString::from_wide(&path[..n]))))
}

impl Host {
    pub(super) fn composing(&self) -> bool {
        self.view.as_ref().is_some_and(|v| v.composing())
    }

    // React to typing immediately, but defer full character counting until
    // a pause. Selection and undo continue to belong to the live control.
    pub(super) fn edited(&mut self, control: Option<usize>) -> Result<()> {
        let (Some(view), Some(doc)) = (&mut self.view, self.reader.current()) else {
            return Ok(());
        };
        if !view.editable || control.is_some_and(|id| !view.owns(id)) {
            return Ok(());
        }
        let previous = view.dirty;
        if control.is_some() {
            self.tabs[self.current]
                .protection
                .schedule
                .changed(std::time::Instant::now());
            view.dirty = true;
            view.invalidate_projection();
            let had_search = self.dock.invalidate_search();
            if previous && !had_search && !self.dock.comparing && !self.dock.busy {
                return Ok(());
            }
            if self.dock.comparing || self.dock.busy {
                self.dock.changed();
            }
        } else if !view.composing() {
            let text = view.content()?;
            view.characters = text.chars().filter(|ch| !ch.is_whitespace()).count();
            view.dirty = self.tabs[self.current].draft.differs(doc, &text);
            if view.instant() {
                view.refresh_overlay(text)?;
            }
        } else {
            // Composition may still own the selection when the pause
            // timer fires. Catch up after commit or cancellation.
            unsafe {
                SetTimer(Some(self.window), EDIT_TIMER, 160, None);
            }
        }
        if previous != view.dirty || control.is_none() {
            view.title(self.window, doc);
            self.menus();
        }
        self.layout()
    }

    // Re-read the actual control even if an EN_CHANGE was delayed inside a
    // system dialog. A failed projection never replaces or hides the source.
    pub(super) fn sync(&mut self) -> Result<()> {
        let Some(view) = &mut self.view else {
            return Ok(());
        };
        if !view.editable {
            return Ok(());
        }
        if view.composing() {
            return Err(Error::new(E_FAIL, "请先完成当前输入。"));
        }
        let draft = &mut self.tabs[self.current].draft;
        let doc = self.reader.current().unwrap();
        let text = view.content()?;
        if let Some(mut next) = draft
            .project(doc, &text)
            .map_err(|s| Error::new(E_FAIL, s))?
        {
            next.set_obsidian(self.obsidian);
            view.remap(&next);
            let ticket = self.reader.begin_open();
            self.reader.accept(ticket, next);
            if self.dock.comparing {
                self.dock.changed();
            }
        }
        view.dirty = draft.dirty();
        if view.dirty {
            self.tabs[self.current]
                .protection
                .schedule
                .ensure_started(std::time::Instant::now());
        }
        view.title(self.window, self.reader.current().unwrap());
        self.arm();
        self.menus();
        Ok(())
    }

    pub(super) fn toggle(&mut self) -> Result<()> {
        self.select_mode(TOGGLE)
    }

    pub(super) fn select_mode(&mut self, cmd: u16) -> Result<()> {
        let Some(current) = &self.view else {
            return Ok(());
        };
        // While previewing, the parked editor holds the tab's preference.
        let instant = if current.source() {
            current.instant()
        } else {
            self.tabs[self.current].editor.as_ref().map_or_else(
                || positions::instant(&self.tabs[self.current].path),
                |v| v.instant(),
            )
        };
        let to_preview = cmd == PREVIEW || cmd == TOGGLE && current.source();
        let to_instant = match cmd {
            INSTANT => true,
            RAW => false,
            OTHER_EDITOR => !instant,
            _ => instant,
        };
        let currently_previewing = !current.source();
        if currently_previewing == to_preview {
            if current.source() && current.instant() != to_instant {
                let view = self.view.as_mut().unwrap();
                view.boundary();
                view.set_instant(to_instant)?;
                view.show(self.window, self.reader.current().unwrap());
                self.menus();
                self.layout()?;
            }
            return Ok(());
        }
        self.sync()?;
        let (Some(old), Some(doc)) = (&self.view, self.reader.current()) else {
            return Ok(());
        };
        let tab = &mut self.tabs[self.current];
        if to_preview
            && doc.use_windowed_preview()
            && !tab.draft.dirty()
            && !tab.protection.untitled
        {
            return self.preview_windowed();
        }
        if !to_preview && doc.page().is_some() {
            return self.edit_windowed(to_instant);
        }
        let mut view = if to_preview {
            let mut preview = text::View::prepare(self.window, doc, false, self.prefs)?;
            preview.inherit(old, doc);
            preview
        } else {
            if tab.editor.is_none() {
                tab.editor = Some(text::View::prepare(self.window, doc, true, self.prefs)?);
            }
            let editor = tab.editor.as_mut().unwrap();
            editor.restyle_source(self.window, self.prefs)?;
            editor.inherit(old, doc);
            editor.set_instant(to_instant)?;
            tab.editor.take().unwrap()
        };
        view.dirty = tab.draft.dirty();
        view.protection_status = tab.protection.status();
        if old.source() {
            old.hide_source();
            tab.editor = self.view.take();
        }
        view.show(self.window, doc);
        self.view = Some(view);
        self.dock.reset();
        self.menus();
        self.layout()
    }

    pub(super) fn restyle(&mut self, prefs: Preferences) -> Result<()> {
        let (Some(view), Some(doc)) = (&mut self.view, self.reader.current()) else {
            return Ok(());
        };
        if view.source() {
            view.restyle_source(self.window, prefs)?;
            view.show(self.window, doc);
        } else {
            self.view = Some(view.refresh_theme(self.window, doc, prefs)?);
        }
        viewer::refresh_theme(prefs);
        Ok(())
    }

    pub(super) fn confirm(&self, question: &str) -> bool {
        unsafe {
            MessageBoxW(
                Some(self.window),
                &HSTRING::from(question),
                w!("JustMD · 请确认"),
                MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2,
            ) == IDYES
        }
    }

    pub(super) fn discard_for_update(&mut self) -> Result<bool> {
        self.sync()?;
        Ok(!self.dock.stale
            && (!self.tabs[self.current].draft.dirty()
                || self.confirm("当前文档有未保存的修改。确定抛弃当前修改，改用源文件版本？")))
    }

    /// Always show the exact local source being saved. If a new write was
    /// observed, preserve the frozen comparison until the user refreshes it.
    fn conflict(&mut self) -> Result<bool> {
        self.pause_current(Paused::Conflict);
        let doc = self.reader.current().unwrap();
        let tab = &mut self.tabs[self.current];
        tab.notice.ignored = None;
        match compare_file(
            &tab.path,
            &doc.source(),
            self.view
                .as_ref()
                .is_some_and(|v| v.source() && !v.instant()),
        ) {
            Ok((revision, left, right)) => {
                if tab
                    .notice
                    .observe(tab.draft.baseline(doc), Revision::File(revision))
                    || !self.dock.comparing
                {
                    self.dock.changed();
                }
                self.dock.conflict = true;
                if !self.dock.comparing {
                    self.dock.compare(&left, &right);
                }
            }
            Err(message) => {
                let disk = if tab.path.exists() {
                    Revision::Unreadable
                } else {
                    Revision::Missing
                };
                tab.notice.observe(tab.draft.baseline(doc), disk);
                self.dock.changed();
                self.dock.conflict = true;
                if !self.dock.comparing {
                    self.dock
                        .compare("当前内容保留在编辑器，可另存为副本。", &message);
                }
            }
        }
        self.layout()?;
        Ok(false)
    }

    /// A true result is the only write outcome that permits closing the tab.
    /// A copy never changes document ownership, dirtiness or conflict state.
    pub(super) fn save(&mut self, cmd: u16) -> Result<bool> {
        self.save_using(cmd, choose_copy)
    }

    fn save_using(
        &mut self,
        cmd: u16,
        choose_copy: impl FnOnce(HWND, &std::path::Path, bool) -> Result<Option<PathBuf>>,
    ) -> Result<bool> {
        self.sync()?;
        let (Some(view), Some(doc)) = (&self.view, self.reader.current()) else {
            return Ok(false);
        };
        let tab = &self.tabs[self.current];
        let copy_requested = matches!(cmd, SAVE_COPY | dock::SAVE_AS);
        if tab.protection.untitled && !copy_requested {
            if cmd != SAVE {
                return Ok(false);
            }
            let Some(path) = choose_copy(self.window, &tab.path, true)? else {
                return Ok(false);
            };
            return self.publish(path);
        }
        let baseline = tab.draft.baseline(doc);
        let copy = if copy_requested {
            let Some(path) = choose_copy(self.window, &tab.path, false)? else {
                return Ok(false);
            };
            Some(path)
        } else {
            None
        };
        if let Some(page) = doc.page() {
            if let Some(copy) = copy {
                page.copy_snapshot(&copy)
                    .map_err(|e| Error::new(E_FAIL, e))?;
                dock::notice(
                    self.window,
                    dock::Level::Normal,
                    "副本已保存",
                    "当前文档仍指向原文件",
                );
            }
            return Ok(false);
        }
        if copy.is_none() && (self.dock.busy || self.dock.stale) {
            return Ok(false);
        }
        let accepted = if cmd == dock::OVERWRITE {
            let Some(Revision::File(accepted)) = tab.notice.pending else {
                return Ok(false);
            };
            if !self.dock.comparing
                || !self.dock.conflict
                || !self.confirm("确定用当前文档覆盖对比中的磁盘版本？此操作将替换源文件。")
            {
                return Ok(false);
            }
            accepted
        } else {
            if copy.is_none() && !tab.draft.dirty() {
                if file_revision(&tab.path).ok() == Some(baseline) {
                    self.saved(self.current);
                    self.watch(Some(self.tabs[self.current].path.clone()))?;
                    return Ok(true);
                }
                return self.conflict();
            }
            baseline
        };
        view.boundary();
        let tab = &mut self.tabs[self.current];
        match tab.draft.write(doc, accepted, copy.as_deref()) {
            Ok(()) if copy.is_some() => {
                if !cfg!(test) {
                    unsafe {
                        MessageBoxW(
                            Some(self.window),
                            if tab.protection.untitled {
                                w!("副本已保存。当前草稿仍未命名，继续编辑不会改写副本。")
                            } else {
                                w!(
                                    "副本已保存。当前文档仍关联原文件，修改和原文件的冲突状态会保留。"
                                )
                            },
                            w!("JustMD"),
                            MB_OK | MB_ICONINFORMATION,
                        );
                    }
                }
                Ok(false)
            }
            Ok(()) => {
                // Ignore any pre-save poll already in flight.
                let path = tab.path.clone();
                self.saved(self.current);
                self.menus();
                self.watch(Some(path))?;
                Ok(true)
            }
            Err(SaveError::Conflict) => self.conflict(),
            Err(SaveError::Failed(message)) => {
                if copy.is_none() {
                    self.pause_current(Paused::Error);
                }
                Err(Error::new(E_FAIL, message))
            }
        }
    }

    pub(super) fn confirm_current(&mut self) -> Result<bool> {
        if self.composing() {
            return Ok(false);
        }
        if let Err(error) = self.sync() {
            let accepted = self.confirm(&format!("{error}\n确定放弃无法保存的修改并关闭文档？"));
            if accepted {
                self.tabs[self.current].protection.decline_save();
            }
            return Ok(accepted);
        }
        if self.view.is_none() || !self.tabs[self.current].draft.dirty() {
            return Ok(true);
        }
        let tab = &self.tabs[self.current];
        let path = if tab.protection.untitled {
            std::path::Path::new(tab.path.file_name().unwrap())
        } else {
            tab.path.as_path()
        };
        let question = format!(
            "是否保存对「{}」的修改？\n选择“否”会放弃当前修改。",
            path.display()
        );
        let action = unsafe {
            MessageBoxW(
                Some(self.window),
                &HSTRING::from(question),
                w!("JustMD · 未保存的修改"),
                MB_YESNOCANCEL | MB_ICONWARNING,
            )
        };
        match action {
            IDYES => self.save(SAVE),
            IDNO => {
                self.tabs[self.current].protection.decline_save();
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    pub(super) fn confirm_tabs(&mut self, keep: Option<usize>) -> Result<bool> {
        let start = self.current;
        if self.view.is_some() && keep != Some(start) && !self.confirm_current()? {
            return Ok(false);
        }
        let visible = self.view.is_some().then_some(start);
        for i in 0..self.tabs.len() {
            if Some(i) == keep || Some(i) == visible || !self.tabs[i].draft.dirty() {
                continue;
            }
            self.switch(i)?;
            if !self.confirm_current()? {
                return Ok(false);
            }
        }
        if let Some(i) = keep {
            self.switch(i)?;
        }
        Ok(true)
    }

    pub(super) fn close_window(&mut self) -> Result<()> {
        if self.confirm_tabs(None)? {
            self.remember_visible();
            self.retire_except(None);
            placement::save(self.window);
            unsafe {
                DestroyWindow(self.window)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
pub(crate) fn check_editor(window: HWND, path: &std::path::Path) -> Result<()> {
    // The host's normal save and mode-switch code, with temporary files and
    // no UI prompts. Even if EN_CHANGE has not been pumped, save sees the text.
    use windows::Win32::UI::Controls::EM_REPLACESEL;
    let initial = "\u{feff}# 中文\r\n\r\n第一段\r\n";
    std::fs::write(path, initial).unwrap();
    let doc = ReadingDocument::open(path).unwrap();
    let mut host = Host::new(window)?;
    host.view = Some(text::View::prepare(window, &doc, true, host.prefs)?);
    host.tabs.push(Tab {
        path: path.to_owned(),
        parked: None,
        notice: Notice::default(),
        editor: None,
        draft: Draft::default(),
        protection: Protection::default(),
    });
    let ticket = host.reader.begin_open();
    host.reader.accept(ticket, doc);
    host.layout()?;
    let replace = |host: &Host, s: &str| {
        let view = host.view.as_ref().unwrap();
        view.set_selection(6..9);
        unsafe {
            SendMessageW(
                view.handle(),
                EM_REPLACESEL,
                Some(WPARAM(1)),
                Some(LPARAM(HSTRING::from(s).as_ptr() as isize)),
            );
        }
    };
    // Switch through a folded heading without losing a marker selection.
    let editor = host.view.as_ref().unwrap();
    editor.set_selection(0..2);
    let original_handle = editor.handle();
    host.command(INSTANT, 0)?;
    assert!(host.view.as_ref().unwrap().instant());
    host.toggle()?;
    assert!(!host.view.as_ref().unwrap().source());
    host.toggle()?;
    let editor = host.view.as_ref().unwrap();
    assert!(editor.instant());
    assert_eq!(editor.handle(), original_handle);
    assert_eq!(editor.selection(), 0..2);
    host.command(OTHER_EDITOR, 0)?;
    assert!(!host.view.as_ref().unwrap().instant());
    host.command(PREVIEW, 0)?;
    host.command(OTHER_EDITOR, 0)?;
    assert!(host.view.as_ref().unwrap().instant());
    replace(&host, "第二段");
    let source = host.view.as_ref().unwrap().handle();
    host.toggle()?;
    assert!(!host.view.as_ref().unwrap().source());
    assert!(host.reader.current().unwrap().display.contains("第二段"));
    host.toggle()?;
    assert_eq!(host.view.as_ref().unwrap().handle(), source);
    host.park();
    host.switch(0)?;
    assert_eq!(host.view.as_ref().unwrap().handle(), source);
    assert!(host.save(SAVE)?);
    assert_eq!(
        std::fs::read_to_string(path).unwrap(),
        initial.replace('一', "二")
    );
    host.command(RAW, 0)?;
    host.command(UNDO, 0)?;
    host.sync()?;
    assert!(host.tabs[0].draft.dirty());
    assert_eq!(host.reader.current().unwrap().source(), &initial[3..]);
    host.command(INSTANT, 0)?;
    host.command(REDO, 0)?;
    host.sync()?;
    assert!(!host.tabs[0].draft.dirty());
    replace(&host, "第三段");
    let previous = std::fs::metadata(path).unwrap().permissions();
    let mut readonly = previous.clone();
    readonly.set_readonly(true);
    std::fs::set_permissions(path, readonly).unwrap();
    let failed = host.save(SAVE);
    std::fs::set_permissions(path, previous).unwrap();
    assert!(failed.is_err() && host.tabs[0].draft.dirty());
    assert_eq!(
        std::fs::read_to_string(path).unwrap(),
        initial.replace('一', "二")
    );
    assert!(host.view.as_ref().unwrap().content()?.contains("第三段"));
    std::fs::write(path, "外部版本").unwrap();
    assert!(!host.save(SAVE)?);
    assert!(host.dock.comparing && host.dock.conflict && !host.dock.stale);
    let conflict_copy = path.with_file_name("保留修改副本.md");
    assert!(!host.save_using(dock::SAVE_AS, |_, original, publish| {
        assert_eq!(original, path);
        assert!(!publish);
        Ok(Some(conflict_copy.clone()))
    })?);
    assert_eq!(host.reader.current().unwrap().path(), path);
    assert_eq!(host.tabs[host.current].path, path);
    assert_eq!(
        std::fs::read_to_string(&conflict_copy).unwrap(),
        initial.replace('一', "三")
    );
    assert!(host.tabs[0].draft.dirty() && host.dock.conflict);
    assert_eq!(std::fs::read_to_string(path).unwrap(), "外部版本");
    std::fs::write(path, "新版本").unwrap();
    host.disk_event(Event::Changed(Revision::File(file_revision(path).unwrap())))?;
    assert!(host.dock.stale);
    assert!(!host.save(dock::OVERWRITE)?);
    assert_eq!(std::fs::read_to_string(path).unwrap(), "新版本");
    assert!(host.view.as_ref().unwrap().content()?.contains("第三段"));
    host.dock.close_comparison();
    std::fs::remove_file(path).unwrap();
    assert!(!host.save(SAVE)?);
    assert!(host.dock.comparing && host.dock.conflict);
    assert_eq!(host.tabs[0].notice.pending, Some(Revision::Missing));
    assert!(!path.exists());

    // Drive the real Ctrl+N and publication paths without a modal picker.
    host.multiple = true;
    host.automatic = Mode::OnChange;
    host.command(NEW, 0)?;
    assert_eq!(host.current, 1);
    assert!(host.tabs[1].protection.untitled);
    let synthetic = host.tabs[1].path.clone();
    let editor = host.view.as_ref().unwrap();
    assert!(editor.editable && editor.content()?.is_empty());
    let handle = editor.handle();
    replace(&host, "第一份草稿");
    host.sync()?;
    assert!(host.tabs[1].protection.autosave(Mode::OnChange).is_none());
    let snapshot = path.with_file_name("未命名副本.md");
    assert!(!host.save_using(SAVE_COPY, |_, _, publish| {
        assert!(!publish);
        Ok(None)
    })?);
    assert!(!host.save_using(SAVE_COPY, |_, _, publish| {
        assert!(!publish);
        Ok(Some(snapshot.clone()))
    })?);
    assert!(
        host.save_using(dock::SAVE_AS, |_, _, publish| {
            assert!(!publish);
            Ok(Some(snapshot.clone()))
        })
        .is_err()
    );
    assert!(host.tabs[1].protection.untitled && host.tabs[1].draft.dirty());
    assert_eq!(host.tabs[1].path, synthetic);
    assert_eq!(host.reader.current().unwrap().path(), synthetic);
    assert!(host.tabs[1].protection.autosave(Mode::OnChange).is_none());
    assert_eq!(std::fs::read_to_string(&snapshot).unwrap(), "第一份草稿");
    let target = path.with_file_name("正式.md");
    std::fs::write(&target, "不可覆盖").unwrap();
    assert!(host.publish(target.clone()).is_err());
    assert!(host.tabs[1].protection.untitled && host.tabs[1].draft.dirty());
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "不可覆盖");
    std::fs::remove_file(&target).unwrap();
    assert!(host.publish(target.clone())?);
    assert!(!synthetic.exists());
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "第一份草稿");
    assert_eq!(host.tabs[1].path, target);
    assert!(!host.tabs[1].protection.untitled && !host.tabs[1].draft.dirty());
    assert_eq!(host.view.as_ref().unwrap().handle(), handle);
    host.command(UNDO, 0)?;
    host.sync()?;
    assert!(host.tabs[1].draft.dirty());
    assert!(host.view.as_ref().unwrap().content()?.is_empty());

    // The timer is shared, but a deadline only affects its own document.
    host.command(NEW, 0)?;
    let expired = std::time::Instant::now() - std::time::Duration::from_secs(1);
    host.tabs[1].protection.schedule.changed(expired);
    host.protect_due();
    assert_eq!(host.current, 2);
    assert!(host.tabs[2].protection.untitled);
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "");
    assert_eq!(std::fs::read_to_string(&snapshot).unwrap(), "第一份草稿");
    assert!(!host.tabs[1].draft.dirty());
    host.switch(1)?;
    host.command(REDO, 0)?;
    host.sync()?;
    assert_eq!(host.view.as_ref().unwrap().content()?, "第一份草稿");
    std::fs::write(&target, "外部编辑").unwrap();
    host.tabs[1].protection.schedule.changed(expired);
    host.protect_due();
    assert_eq!(
        host.tabs[1].protection.schedule.paused,
        Some(Paused::Conflict)
    );
    assert!(host.tabs[1].draft.dirty());
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "外部编辑");
    Ok(())
}
