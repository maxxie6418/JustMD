//! A temporary read-only projection for typography changes on the home page.
use super::*;
pub(super) mod panel;

const SAMPLE: &str = "# 阅读与排版

中英文混排示例。A clear layout makes long documents easier to read.

## 段落与标题

用标题划分章节，用段落组织信息。字号、行高和间距的变化会显示在这里。

> 阅读时，可以根据需要调整文字和背景的对比度。

- **粗体**标出重点，`inline code` 单独呈现。";

impl Host {
    pub(in crate::host) fn show_typography(&mut self) -> Result<()> {
        if !self.navigation.style {
            self.navigate(PAINT)?;
        }
        panel::reset(true);
        self.layout()?;
        if let Some(button) = visible(self.window, STYLE) {
            unsafe {
                let _ = SetFocus(Some(button));
            }
        }
        Ok(())
    }

    pub(super) fn sample_layout(&mut self) -> Result<()> {
        let nav = &mut self.navigation;
        if self.view.is_some() || self.first_page.is_some() {
            if nav.sample.take().is_some() {
                nav.style = false;
            }
            return Ok(());
        }
        if !nav.style {
            if nav.sample.is_some() {
                home::show(self.window, self.prefs, &self.recent)?;
                nav.sample = None;
            }
            return Ok(());
        }
        nav.tree.open = false;
        let dark = self.prefs.system_dark();
        if let Some((prefs, system, view)) = &nav.sample
            && *prefs == self.prefs
            && *system == dark
        {
            text::resize(self.window, view.handle());
            return Ok(());
        }
        let sample =
            ReadingDocument::edited(std::path::Path::new("样式范例.md"), "", SAMPLE, false, 0)
                .map_err(|message| Error::new(E_FAIL, message))?;
        let view = if let Some((_, _, old)) = &nav.sample {
            text::View::reopen(self.window, &sample, self.prefs, &old.bookmark())?
        } else {
            text::View::prepare(self.window, &sample, false, self.prefs)?
        };
        home::hide();
        view.show_child(self.window);
        unsafe {
            let _ = SetWindowTextW(self.window, w!("阅读与排版 · 样式范例 — JustMD"));
        }
        nav.sample = Some((self.prefs, dark, view));
        Ok(())
    }
}

impl Children {
    // This projection has no persistent scroll anchor. Keep its example
    // readable behind the floating panel without moving a real document.
    pub(super) fn fit_sample(&self, view: HWND, width: i32) -> Result<()> {
        use windows::Win32::UI::Controls::{EM_GETRECT, EM_SETRECT};
        unsafe {
            let mut bounds = RECT::default();
            GetWindowRect(self.handles[&STYLE], &mut bounds)?;
            let mut edge = POINT {
                x: bounds.right,
                y: bounds.top,
            };
            ScreenToClient(view, &mut edge).ok()?;
            let mut paper = RECT::default();
            SendMessageW(
                view,
                EM_GETRECT,
                None,
                Some(LPARAM((&raw mut paper) as isize)),
            );
            if width < 700 {
                paper.bottom = paper
                    .bottom
                    .min((edge.y - 10 * self.dpi / 96).max(paper.top + 32));
            } else {
                paper.left = paper.left.max(edge.x + 14 * self.dpi / 96);
            }
            SendMessageW(
                view,
                EM_SETRECT,
                None,
                Some(LPARAM((&raw const paper) as isize)),
            );
        }
        Ok(())
    }
}
