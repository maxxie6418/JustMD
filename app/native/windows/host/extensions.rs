use super::*;

// Convert preview coordinates through the original source. A source control
// stays alive with its undo stack regardless of display-only preferences.
pub(super) fn project(reader: &mut Reader, mark: &mut text::Bookmark, enabled: bool) {
    let Some(doc) = reader.current() else { return };
    if doc.obsidian() == enabled {
        return;
    }
    if mark.source {
        reader.set_obsidian(enabled);
        return;
    }
    let top = doc.source_offset(mark.top);
    let start = doc.to_source(mark.selection.start, false);
    let end = doc.to_source(mark.selection.end, true);
    reader.set_obsidian(enabled);
    let doc = reader.current().unwrap();
    mark.top = top.and_then(|n| doc.display_offset(n)).unwrap_or(0);
    let from = start.and_then(|n| doc.to_display(n)).unwrap_or(0);
    let until = if mark.selection.is_empty() {
        from
    } else {
        end.and_then(|n| doc.to_display_end(n))
            .unwrap_or(from)
            .max(from)
    };
    mark.selection = from..until;
}

impl Host {
    pub(super) fn toggle_obsidian(&mut self) -> Result<()> {
        if self.composing() || self.dock.comparing || self.table_editor.is_some() {
            return Ok(());
        }
        self.sync()?;
        let enabled = !self.obsidian;
        if let Some(old) = &self.view {
            let mut mark = old.bookmark();
            project(&mut self.reader, &mut mark, enabled);
            if !mark.source {
                let doc = self.reader.current().unwrap();
                let mut new = match text::View::reopen(self.window, doc, self.prefs, &mark) {
                    Ok(view) => view,
                    Err(e) => {
                        self.reader.set_obsidian(self.obsidian);
                        return Err(e);
                    }
                };
                new.dirty = old.dirty;
                new.protection_status = old.protection_status;
                new.show(self.window, doc);
                self.view = Some(new);
                self.dock.reset();
            }
        }
        self.obsidian = enabled;
        registry::write(w!("Obsidian"), enabled.into());
        self.menus();
        self.layout()
    }
}

#[cfg(test)]
#[test]
fn extension_preserves_editor_history_and_projection_across_tabs() -> Result<()> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("标题.md");
    let src = "[[#标题|跳转]] 和 ==高亮==\r\n\r\n# 标题\r\n\r\n旧码头";
    std::fs::write(&path, src).unwrap();
    with_window(|window, _| {
        let mut host = Host::new(window)?;
        host.multiple = true;
        host.obsidian = false;
        host.open(path.clone())?;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !host.pending.is_empty() {
            host.receive();
            assert!(std::time::Instant::now() < deadline);
        }
        let doc = host.reader.current().unwrap();
        let at = doc.display_offset(src.find("旧码头").unwrap()).unwrap();
        host.view.as_ref().unwrap().set_selection(at..at + 3);
        host.command(OBSIDIAN, 0)?;
        let v = host.view.as_ref().unwrap();
        assert!(v.content()?.starts_with("跳转 和 高亮"));
        let text = v.content()?;
        let sel = v.selection();
        assert_eq!(
            String::from_utf16(&text.encode_utf16().collect::<Vec<_>>()[sel]).unwrap(),
            "旧码头"
        );
        host.command(INSTANT, 0)?;
        host.command(toolbar::BOLD, 0)?;
        host.command(PREVIEW, 0)?;
        assert!(
            host.reader
                .current()
                .unwrap()
                .source()
                .contains("**旧码头**")
        );
        host.new_draft()?;
        host.command(OBSIDIAN, 0)?;
        host.switch(0)?;
        assert!(
            host.view
                .as_ref()
                .unwrap()
                .content()?
                .starts_with("[[#标题|跳转]]")
        );
        host.command(RAW, 0)?;
        host.command(UNDO, 0)?;
        host.sync()?;
        assert_eq!(host.reader.current().unwrap().source(), src);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), src);
        Ok(())
    })
}
