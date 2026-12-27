//! Native preview preferences. Never open or modify the installed editor's settings.
use justmd_native::appearance::Theme;

pub const WIDTHS: [u32; 4] = [600, 760, 960, 0];
pub const WIDTH: u16 = 20;
pub const THEME: u16 = 30;
pub const LARGER: u16 = 50;
pub const SMALLER: u16 = 51;
pub const NORMAL: u16 = 52;

#[derive(Clone, Copy)]
pub struct Preferences {
    pub theme: Theme,
    pub width: u32,
    pub size: u32,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            theme: Theme::System,
            width: 760,
            size: 16,
        }
    }
}

impl Preferences {
    pub fn changed(mut self, cmd: u16) -> Option<Self> {
        match cmd {
            LARGER => self.size = (self.size + 1).min(32),
            SMALLER => self.size = (self.size - 1).max(12),
            NORMAL => self.size = Self::default().size,
            THEME.. => self.theme = *Theme::ALL.get(usize::from(cmd - THEME))?,
            WIDTH.. => self.width = *WIDTHS.get(usize::from(cmd - WIDTH))?,
            _ => return None,
        }
        Some(self)
    }
}

// All presets are logical pixels. Even a very small window must retain a
// nonempty formatting rectangle after subtracting the scrollbar and margins.
pub fn inset(client: i32, width: u32, dpi: i32) -> i32 {
    let margin = 22 * dpi / 96;
    let centered = if width == 0 {
        0
    } else {
        (client - width as i32 * dpi / 96) / 2
    };
    margin.max(centered).min(client / 3)
}

#[cfg(windows)]
pub mod registry {
    use super::*;
    use windows::{
        Win32::System::Registry::*,
        core::{PCWSTR, w},
    };

    pub(crate) const KEY: PCWSTR = w!("Software\\JustMD\\NativePreview");

    pub(crate) fn read(key: PCWSTR, value: PCWSTR) -> Option<u32> {
        let mut data = 0u32;
        let mut size = size_of_val(&data) as u32;
        unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key,
                value,
                RRF_RT_REG_DWORD,
                None,
                Some((&raw mut data).cast()),
                Some(&mut size),
            )
            .ok()
            .ok()?;
        }
        Some(data)
    }

    pub(crate) fn write(value: PCWSTR, data: u32) {
        unsafe {
            // A policy may prohibit saving. The current view is still usable.
            let _ = RegSetKeyValueW(
                HKEY_CURRENT_USER,
                KEY,
                value,
                REG_DWORD.0,
                Some((&raw const data).cast()),
                size_of_val(&data) as u32,
            );
        }
    }

    impl Preferences {
        pub fn load() -> Self {
            let mut settings = Self::default();
            if let Some(theme) = read(KEY, w!("Palette")).and_then(|i| Theme::ALL.get(i as usize)) {
                settings.theme = *theme;
            }
            if let Some(width) = read(KEY, w!("Width")).filter(|n| WIDTHS.contains(n)) {
                settings.width = width;
            }
            if let Some(size @ 12..=32) = read(KEY, w!("FontSize")) {
                settings.size = size;
            }
            settings
        }

        pub fn save_changes(self, previous: Self) {
            if self.theme != previous.theme {
                write(w!("Palette"), self.theme as u32);
            }
            if self.width != previous.width {
                write(w!("Width"), self.width);
            }
            if self.size != previous.size {
                write(w!("FontSize"), self.size);
            }
        }

        pub fn system_dark(self) -> bool {
            self.theme == Theme::System
                && read(
                    w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
                    w!("AppsUseLightTheme"),
                ) == Some(0)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_and_zoom_commands_keep_a_readable_column() {
        let mut prefs = Preferences::default();
        assert_eq!(inset(1200, prefs.width, 96), 220);
        assert_eq!(inset(2400, prefs.width, 192), 440);
        prefs = prefs.changed(WIDTH + 3).unwrap();
        assert_eq!(inset(1200, prefs.width, 96), 22);
        assert_eq!(inset(12, prefs.width, 144), 4);
        assert!(prefs.changed(WIDTH + 4).is_none());
        assert!(prefs.changed(THEME + Theme::ALL.len() as u16).is_none());
        for (i, theme) in Theme::ALL.iter().enumerate() {
            assert_eq!(prefs.changed(THEME + i as u16).unwrap().theme, *theme);
        }
        for _ in 0..40 {
            prefs = prefs.changed(LARGER).unwrap();
        }
        assert_eq!(prefs.size, 32);
        for _ in 0..40 {
            prefs = prefs.changed(SMALLER).unwrap();
        }
        assert_eq!(prefs.changed(NORMAL).unwrap().size, 16);
        assert_eq!(prefs.size, 12);
    }
}
