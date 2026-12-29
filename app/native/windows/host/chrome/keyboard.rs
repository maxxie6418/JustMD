//! The client title bar is one owner-drawn control. F10 and arrow keys
//! navigate its visible targets without transferring the editor's caret.
use super::*;

const HINT_TIMER: usize = 0x5276;
impl Row {
    pub(super) fn highlight(&self) -> Option<Action> {
        self.keyboard.or(self.hot)
    }
    pub(super) fn capsule_alpha(&self) -> u32 {
        if self.over_capsule || self.capsule_menu {
            255
        } else {
            115
        }
    }
    fn next(&self, at: Action, reverse: bool, capsule: bool) -> Action {
        if capsule {
            return if at == Action::Menu(9) {
                Action::Command(FOCUS)
            } else {
                Action::Menu(9)
            };
        }
        let mut parts: Vec<_> = self
            .parts
            .iter()
            .filter_map(|p| p.action.map(|a| (p.x, a)))
            .collect();
        parts.sort_by_key(|p| p.0);
        let n = parts.len();
        let Some(i) = parts.iter().position(|p| p.1 == at) else {
            return Action::Menu(0);
        };
        parts[(i + if reverse { n - 1 } else { 1 }) % n].1
    }
}
pub(in crate::host) fn mode_hint() -> Option<(i32, &'static str)> {
    ROW.with_borrow(|r| {
        let label = match r.hint? {
            Action::Command(PREVIEW) => "预览",
            Action::Command(TOGGLE) => "编辑",
            _ => return None,
        };
        let part = r.parts.iter().find(|p| p.action == r.hint)?;
        Some((part.x + part.width / 2, label))
    })
}
impl Host {
    pub(in crate::host) fn title_keyboard_active(&self) -> bool {
        ROW.with_borrow(|r| r.keyboard.is_some())
    }
    pub(super) fn title_highlight(
        &mut self,
        action: Option<Action>,
        keyboard: bool,
        capsule: bool,
    ) -> Result<()> {
        let Some(layout) = ROW.with_borrow_mut(|r| {
            let previous = r.highlight();
            if previous == action && r.keyboard.is_some() == keyboard && r.over_capsule == capsule {
                return None;
            }
            r.keyboard = action.filter(|_| keyboard);
            r.hot = action.filter(|_| !keyboard);
            r.over_capsule = capsule;
            let hint = r.hint.take();
            Some(
                hint.is_some()
                    || previous == Some(Action::Status)
                    || action == Some(Action::Status),
            )
        }) else {
            return Ok(());
        };
        unsafe {
            let _ = KillTimer(Some(self.window), HINT_TIMER);
            if matches!(action, Some(Action::Command(PREVIEW | TOGGLE))) {
                SetTimer(
                    Some(self.window),
                    HINT_TIMER,
                    if keyboard { 120 } else { 300 },
                    None,
                );
            }
            for id in [BAR, FOCUS_CAPSULE] {
                if let Ok(h) = GetDlgItem(Some(self.window), id.into()) {
                    let _ = InvalidateRect(Some(h), None, false);
                }
            }
        }
        if layout {
            self.navigation_layout()?;
            self.navigation.front();
        }
        Ok(())
    }
    pub(super) fn hint_timer(&mut self, msg: &MSG) -> Result<bool> {
        if msg.message != WM_TIMER || msg.hwnd != self.window || msg.wParam.0 != HINT_TIMER {
            return Ok(false);
        }
        unsafe {
            let _ = KillTimer(Some(self.window), HINT_TIMER);
        }
        ROW.with_borrow_mut(|r| r.hint = r.highlight());
        if mode_hint().is_some() {
            self.navigation_layout()?;
            self.navigation.front();
        }
        Ok(true)
    }
    pub(super) fn title_key(&mut self, key: VIRTUAL_KEY) -> Result<bool> {
        let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
        self.title_input(key, shift)
    }
    fn title_input(&mut self, key: VIRTUAL_KEY, shift: bool) -> Result<bool> {
        let current = ROW.with_borrow(|r| r.keyboard);
        let capsule = self.focused && !self.navigation.peek;
        if key == VK_F10 && !shift {
            let initial = if capsule {
                Action::Command(FOCUS)
            } else {
                Action::Menu(0)
            };
            self.title_highlight(
                current.is_none().then_some(initial),
                current.is_none(),
                capsule && current.is_none(),
            )?;
            return Ok(true);
        }
        let Some(action) = current else {
            return Ok(false);
        };
        match key {
            VK_ESCAPE => self.title_highlight(None, false, false)?,
            VK_TAB | VK_LEFT | VK_RIGHT => {
                let reverse = key == VK_LEFT || key == VK_TAB && shift;
                let target = ROW.with_borrow(|r| r.next(action, reverse, capsule));
                self.title_highlight(Some(target), true, capsule)?;
            }
            VK_SPACE | VK_RETURN | VK_DOWN => {
                let mut anchor = POINT::default();
                if capsule {
                    let mut area = RECT::default();
                    unsafe {
                        GetWindowRect(
                            GetDlgItem(Some(self.window), FOCUS_CAPSULE.into())?,
                            &mut area,
                        )?;
                    }
                    anchor = POINT {
                        x: area.left,
                        y: area.bottom,
                    };
                }
                if !matches!(action, Action::Menu(_)) {
                    self.title_highlight(None, false, false)?;
                }
                self.title_action(action, anchor)?;
            }
            VK_SHIFT | VK_CONTROL | VK_MENU => {}
            _ => {
                self.title_highlight(None, false, false)?;
                return Ok(false);
            }
        }
        Ok(true)
    }
}

#[cfg(test)]
impl Host {
    pub(in crate::host) fn check_title_tab(&mut self, hwnd: HWND) -> Result<()> {
        let key = |host: &mut Host, key: VIRTUAL_KEY| -> Result<()> {
            assert!(host.editor_message(&MSG {
                hwnd,
                message: WM_KEYDOWN,
                wParam: WPARAM(usize::from(key.0)),
                ..Default::default()
            })?);
            Ok(())
        };
        key(self, VK_F10)?;
        let first = ROW.with_borrow(|r| r.keyboard);
        assert_eq!(first, Some(Action::Menu(0)));
        key(self, VK_TAB)?;
        assert_ne!(ROW.with_borrow(|r| r.keyboard), first);
        assert!(self.title_input(VK_TAB, true)?);
        assert_eq!(ROW.with_borrow(|r| r.keyboard), first);
        key(self, VK_ESCAPE)?;
        assert!(!self.title_keyboard_active());
        Ok(())
    }
    pub(in crate::host) fn check_title_focus(&mut self) -> Result<()> {
        let window = self.window;
        let bar = unsafe { GetDlgItem(Some(window), BAR.into())? };
        let mut bounds = RECT::default();
        unsafe {
            GetWindowRect(bar, &mut bounds)?;
        }
        let show = |host: &mut Host| -> Result<()> {
            let msg = MSG {
                hwnd: window,
                message: WM_TIMER,
                wParam: WPARAM(HINT_TIMER),
                ..Default::default()
            };
            assert!(host.chrome_message(&msg)?);
            Ok(())
        };
        let key = |host: &mut Host, key: VIRTUAL_KEY| -> Result<()> {
            assert!(host.title_key(key)?);
            Ok(())
        };
        key(self, VK_F10)?;
        assert_eq!(ROW.with_borrow(|r| r.keyboard), Some(Action::Menu(0)));
        for (command, label) in [(PREVIEW, "预览"), (TOGGLE, "编辑")] {
            let action = Action::Command(command);
            for _ in 0..ROW.with_borrow(|r| r.parts.len()) {
                if ROW.with_borrow(|r| r.keyboard == Some(action)) {
                    break;
                }
                key(self, VK_RIGHT)?;
            }
            assert_eq!(mode_hint(), None);
            show(self)?;
            let (cx, text) = mode_hint().expect("The focused title action should reveal its mode");
            assert_eq!(text, label);
            let tip = unsafe { GetDlgItem(Some(window), navigation::MODE_HINT.into())? };
            assert_ne!(
                unsafe { GetWindowLongPtrW(tip, GWL_STYLE) } & WS_VISIBLE.0 as isize,
                0
            );
            key(self, VK_ESCAPE)?;
            assert_eq!(mode_hint(), None);
            let dpi = unsafe { GetDpiForWindow(window) } as i32;
            self.chrome_message(&MSG {
                hwnd: bar,
                message: WM_MOUSEMOVE,
                pt: POINT {
                    x: bounds.left + cx * dpi / 96,
                    y: bounds.top + 14 * dpi / 96,
                },
                ..Default::default()
            })?;
            show(self)?;
            assert_eq!(mode_hint(), Some((cx, label)));
            self.title_highlight(None, false, false)?;
            key(self, VK_F10)?;
        }
        key(self, VK_ESCAPE)?;
        let view = self.view.as_mut().unwrap();
        let old = view.protection_status;
        view.protection_status = "源文件变化，自动保存已暂停";
        self.title_highlight(Some(Action::Status), true, false)?;
        let detail = unsafe { GetDlgItem(Some(window), navigation::SAVE_DETAILS.into())? };
        let mut rect = RECT::default();
        unsafe {
            GetClientRect(detail, &mut rect)?;
        }
        assert!(rect.bottom > 84 * unsafe { GetDpiForWindow(window) } as i32 / 96);
        assert!(self.save_details().unwrap().1.contains("自动保存已暂停"));
        self.view.as_mut().unwrap().protection_status = old;
        self.title_highlight(None, false, false)?;
        Ok(())
    }
    pub(in crate::host) fn check_capsule_focus(&mut self) -> Result<()> {
        assert_eq!(ROW.with_borrow(Row::capsule_alpha), 115);
        self.title_key(VK_F10)?;
        assert_eq!(ROW.with_borrow(Row::capsule_alpha), 255);
        self.title_key(VK_RIGHT)?;
        assert_eq!(ROW.with_borrow(Row::highlight), Some(Action::Menu(9)));
        self.title_key(VK_ESCAPE)?;
        assert_eq!(ROW.with_borrow(Row::capsule_alpha), 115);
        Ok(())
    }
}
