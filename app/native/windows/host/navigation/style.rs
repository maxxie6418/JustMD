//! A temporary read-only projection for typography changes on the home page.
use super::*;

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
        if let Some(button) = visible(self.window, LARGE) {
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
    pub(super) fn style_key(&self, id: u16, key: VIRTUAL_KEY) -> bool {
        if !matches!(id, STYLE..=STYLE_CLOSE | TYPOGRAPHY..=RESET_BODY) {
            return false;
        }
        let mut order = vec![RESET, SMALL, LARGE, STYLE_CLOSE, STYLE];
        order.extend(TYPOGRAPHY..=RESET_BODY);
        let Some(index) = order.iter().position(|i| *i == id) else {
            return false;
        };
        unsafe {
            let next = match key {
                VK_TAB if GetKeyState(VK_CONTROL.0 as i32) >= 0 => {
                    if GetKeyState(VK_SHIFT.0 as i32) < 0 {
                        (index + order.len() - 1) % order.len()
                    } else {
                        (index + 1) % order.len()
                    }
                }
                VK_RETURN if id != STYLE => {
                    SendMessageW(self.handles[&id], BM_CLICK, None, None);
                    return true;
                }
                _ => return false,
            };
            let _ = SetFocus(Some(self.handles[&order[next]]));
        }
        true
    }

    // This projection has no persistent scroll anchor. Keep its example
    // readable behind the floating panel without moving a real document.
    pub(super) fn fit_sample(&self, view: HWND, width: i32) -> Result<()> {
        use windows::Win32::UI::Controls::{EM_GETRECT, EM_SETRECT};
        unsafe {
            let mut bounds = RECT::default();
            GetWindowRect(self.handles[&STYLE_CLOSE], &mut bounds)?;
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
            if width < 720 {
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

    pub(super) fn style_panel(
        &mut self,
        window: HWND,
        prefs: Preferences,
        w: i32,
        h: i32,
        top: i32,
    ) -> Result<()> {
        let x = 8;
        let width = 220;
        let bottom = h - if top == 0 { 10 } else { 82 };
        let first = if top == 0 { 10 } else { top + 40 };
        let available = bottom - first;
        let row_h = if available >= 254 { 28 } else { 22 };
        let controls = row_h * (BODY_OPTIONS.len() as i32 + 2);
        let list_h = (available - controls).clamp(26, if w < 720 { 104 } else { 286 });
        let y = if w < 720 {
            (bottom - controls - list_h).max(top)
        } else {
            first
        };
        self.place(
            window,
            RESET,
            &format!("正文  {} px", prefs.size),
            [x, y, 115, row_h],
            false,
        )?;
        self.place(window, SMALL, "－", [x + 115, y, 35, row_h], false)?;
        self.place(window, LARGE, "＋", [x + 150, y, 35, row_h], false)?;
        self.place(window, STYLE_CLOSE, "×", [x + 185, y, 35, row_h], false)?;
        let list = self.place(
            window,
            STYLE,
            "主题配色",
            [x, y + row_h, width, list_h],
            false,
        )?;
        unsafe {
            if SendMessageW(list, LB_GETCOUNT, None, None).0 == 0 {
                set_list(
                    list,
                    Theme::ALL.into_iter().map(|t| format!("  {}", t.name())),
                );
            }
            SendMessageW(list, LB_SETCURSEL, Some(WPARAM(prefs.theme as usize)), None);
        }
        let mut y = y + row_h + list_h;
        for (row, items) in BODY_OPTIONS.iter().enumerate() {
            let id = TYPOGRAPHY + row as u16 * 3;
            let label = format!("{}   {}", BODY_LABELS[row], items[prefs.body.index(row)]);
            self.place(window, id, "‹", [x, y, 23, row_h], false)?;
            self.place(
                window,
                id + 1,
                &label,
                [x + 23, y, width - 46, row_h],
                false,
            )?;
            self.place(window, id + 2, "›", [x + width - 23, y, 23, row_h], false)?;
            y += row_h;
        }
        self.place(
            window,
            RESET_BODY,
            "恢复默认排版",
            [x, y, width, row_h],
            false,
        )?;
        Ok(())
    }
}
