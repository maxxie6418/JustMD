//! Separate the surface treatment, the two remembered palettes, and the
//! user's light/dark/system mode. Preferences still holds the colours the
//! renderer actually uses. The old Palette key remains usable on downgrade.
use super::*;

pub(super) const STYLES: [&str; 8] = [
    "无界", "纸张", "刊物", "扁平", "轻卡", "商务", "极客", "刊廊",
];

#[derive(Clone, Copy)]
pub(super) struct Appearance {
    pub pair: [Theme; 2],
    pub mode: u16,
}
impl Default for Appearance {
    fn default() -> Self {
        Self {
            pair: [Theme::Light, Theme::Dark],
            mode: SYSTEM_MODE,
        }
    }
}

impl Appearance {
    fn resolved(self) -> Theme {
        match self.mode {
            LIGHT_MODE => self.pair[0],
            DARK_MODE => self.pair[1],
            _ if self.pair == [Theme::Light, Theme::Dark] => Theme::System,
            _ => self.pair[usize::from(Preferences::default().system_dark())],
        }
    }
    fn remember(&mut self, t: Theme) {
        if t == Theme::System {
            self.mode = SYSTEM_MODE;
        } else {
            let dark = usize::from(t.is_dark(false));
            self.pair[dark] = t;
            self.mode = LIGHT_MODE + dark as u16;
        }
    }
    fn save(self) {
        registry::write(
            w!("Palette"),
            if self.mode == SYSTEM_MODE {
                Theme::System
            } else {
                self.resolved()
            } as u32,
        );
        registry::write(w!("LightPalette"), self.pair[0] as u32);
        registry::write(w!("DarkPalette"), self.pair[1] as u32);
    }
}

impl Navigation {
    pub(in crate::host) fn restore_appearance(&mut self, prefs: &mut Preferences) {
        if !cfg!(test) {
            let style = registry::read(registry::KEY, w!("UIStyle"))
                .filter(|&i| (i as usize) < STYLES.len())
                .unwrap_or(0);
            UI_STYLE.set(style);
            for (i, key) in [w!("LightPalette"), w!("DarkPalette")]
                .into_iter()
                .enumerate()
            {
                if let Some(&t) =
                    registry::read(registry::KEY, key).and_then(|n| Theme::ALL.get(n as usize))
                    && t != Theme::System
                    && t.is_dark(false) == (i == 1)
                {
                    self.appearance.pair[i] = t;
                }
            }
        }
        self.appearance.remember(prefs.theme);
        prefs.theme = self.appearance.resolved();
    }
    pub(in crate::host) fn mode(&self) -> u16 {
        self.appearance.mode
    }
    pub(in crate::host) fn style_name(&self) -> &'static str {
        STYLES[ui_style() as usize]
    }
}

pub(in crate::host) fn topbar(p: Palette, style: u32) -> u32 {
    use crate::toolbar::icons::mix;
    let dark = p.foreground > p.background;
    match style {
        1 => mix(p.desk, p.foreground, if dark { 15 } else { 10 }),
        2 => mix(p.desk, p.foreground, if dark { 10 } else { 6 }),
        3 | 5 | 6 => p.chrome,
        _ => p.background,
    }
}
pub(in crate::host) fn radius() -> i32 {
    [6, 5, 4, 2, 10, 6, 3, 12][ui_style() as usize]
}

impl Host {
    pub(in crate::host) fn adjust_colors(&mut self, cmd: u16) -> Result<()> {
        let prev = self.navigation.appearance;
        let mut next = prev;
        match cmd {
            SWITCH_MODE => {
                next.mode = if self.prefs.theme.is_dark(self.prefs.system_dark()) {
                    LIGHT_MODE
                } else {
                    DARK_MODE
                }
            }
            LIGHT_MODE..=SYSTEM_MODE => next.mode = cmd,
            SYSTEM_CHANGED => {}
            THEME.. if let Some(&t) = Theme::ALL.get(usize::from(cmd - THEME)) => next.remember(t),
            _ => return Ok(()),
        }
        let prefs = Preferences {
            theme: next.resolved(),
            ..self.prefs
        };
        self.navigation.appearance = next;
        if let Err(error) = self.apply_preferences(prefs) {
            self.navigation.appearance = prev;
            return Err(error);
        }
        if cmd != SYSTEM_CHANGED {
            next.save();
        }
        Ok(())
    }

    pub(super) fn select_style(&mut self, cmd: u16) -> Result<()> {
        let style = u32::from(cmd - SET_STYLE);
        let previous = UI_STYLE.replace(style);
        // Only these presets suppress the default H1 rule. When that
        // changes we need fresh paragraph margins as well as new chrome.
        if matches!(previous, 0 | 4) != matches!(style, 0 | 4)
            && let Err(error) = self.restyle(self.prefs)
        {
            UI_STYLE.set(previous);
            return Err(error);
        }
        self.layout()?;
        if let Some(v) = &self.view {
            text::resize(self.window, v.handle());
            v.reflow(self.prefs.size);
        }
        unsafe {
            let _ = RedrawWindow(
                Some(self.window),
                None,
                None,
                RDW_INVALIDATE | RDW_ALLCHILDREN,
            );
        }
        registry::write(w!("UIStyle"), style);
        Ok(())
    }
}

#[test]
fn preserves_independent_swatches_across_mode_changes() {
    let mut a = Appearance::default();
    a.remember(Theme::Sage);
    a.remember(Theme::MistDark);
    assert_eq!(a.resolved(), Theme::MistDark);
    a.mode = LIGHT_MODE;
    assert_eq!(a.resolved(), Theme::Sage);
    a.remember(Theme::System);
    assert_eq!(a.pair, [Theme::Sage, Theme::MistDark]);
}

#[test]
fn popover_tabs_and_color_mode_preserve_source_state() -> Result<()> {
    let files = tempfile::tempdir().unwrap();
    let paths = [
        files.path().join("第一份.md"),
        files.path().join("第二份.md"),
    ];
    let source = "# 标题\r\n\r\n跨文档切换";
    for path in &paths {
        std::fs::write(path, source).unwrap();
    }
    with_window(|window, _| {
        let mut host = Host::new(window)?;
        host.multiple = true;
        host.automatic = Mode::Off;
        host.prefs = Preferences::default();
        for path in &paths {
            host.park();
            let doc = ReadingDocument::open(path).unwrap();
            let ticket = host.reader.begin_open();
            host.current = host.tabs.len();
            host.tabs.push(Tab {
                path: path.clone(),
                parked: None,
                notice: Notice::default(),
                editor: None,
                draft: Draft::default(),
                protection: Protection::default(),
            });
            let view = text::View::prepare(window, &doc, true, host.prefs)?;
            view.show(window, &doc);
            view.set_selection(2..4);
            host.reader.accept(ticket, doc);
            host.view = Some(view);
        }
        host.menus();
        host.layout()?;
        host.navigate(PAINT)?;
        let panel = visible(window, STYLE).unwrap();
        let mut point = POINT { x: 140, y: 118 };
        unsafe {
            let dpi = GetDpiForWindow(window).max(96) as i32;
            point.x = point.x * dpi / 96;
            point.y = point.y * dpi / 96;
            ClientToScreen(panel, &mut point).ok()?;
        }
        for message in [WM_LBUTTONDOWN, WM_LBUTTONUP] {
            assert!(host.navigation_message(&MSG {
                hwnd: panel,
                message,
                pt: point,
                ..Default::default()
            })?);
        }
        assert_eq!(ui_style(), 1);
        host.command(THEME + Theme::Sage as u16, 0)?;
        host.command(THEME + Theme::MistDark as u16, 0)?;
        host.navigate(STYLE_CLOSE)?;
        assert!(visible(window, STYLE).is_none());
        host.switch(0)?;
        assert!(host.view.as_ref().unwrap().dark);
        assert_eq!(host.view.as_ref().unwrap().selection(), 2..4);
        host.navigate(SWITCH_MODE)?;
        assert_eq!(host.prefs.theme, Theme::Sage);
        host.switch(1)?;
        let view = host.view.as_ref().unwrap();
        assert!(!view.dark);
        assert_eq!(view.selection(), 2..4);
        assert_eq!(view.content()?.replace('\r', "\r\n"), source);
        host.command(settings::ABOUT, 0)?;
        let about = visible(window, INFO_CARD).unwrap();
        assert!(host.navigation_message(&MSG {
            hwnd: about,
            message: WM_KEYDOWN,
            wParam: WPARAM(VK_ESCAPE.0 as usize),
            ..Default::default()
        })?);
        assert!(visible(window, INFO_CARD).is_none());
        host.close_window()
    })?;
    for path in &paths {
        assert_eq!(std::fs::read_to_string(path).unwrap(), source);
    }
    Ok(())
}
