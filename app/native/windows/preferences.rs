//! Native preview preferences. Never open or modify the installed editor's settings.
use justmd_native::appearance::Theme;

pub const WIDTHS: [u32; 4] = [600, 760, 960, 0];
pub const WIDTH: u16 = 20;
pub const THEME: u16 = 30;
pub const LARGER: u16 = 50;
pub const SMALLER: u16 = 51;
pub const NORMAL: u16 = 52;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Preferences {
    pub theme: Theme,
    pub width: u32,
    pub size: u32,
    pub body: Body,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            theme: Theme::System,
            width: 760,
            size: 16,
            body: Body::default(),
        }
    }
}

// Stable preset indices. Zero preserves the native reader's original metrics.
pub const BODY_LABELS: [&str; 5] = ["中文字体", "英文字体", "行高", "段落间距", "文字透明度"];
pub const BODY_OPTIONS: [&[&str]; 5] = [
    &["跟随主题", "微软雅黑", "宋体", "楷体", "仿宋", "黑体"],
    &[
        "跟随主题",
        "Segoe UI",
        "Georgia",
        "Times New Roman",
        "Consolas",
        "Cascadia Mono",
        "Courier New",
    ],
    &[
        "1.20", "1.35", "1.50", "1.65", "1.70", "1.80", "2.00", "2.20",
    ],
    &[
        "默认", "0 px", "4 px", "8 px", "12 px", "16 px", "20 px", "24 px", "32 px", "40 px",
    ],
    &[
        "100%", "96%", "92%", "88%", "84%", "80%", "75%", "70%", "65%", "60%",
    ],
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Body([u8; 5]);
impl Body {
    pub fn index(&self, row: usize) -> usize {
        self.0[row] as usize
    }
    pub fn select(&mut self, row: usize, choice: usize) -> bool {
        if BODY_OPTIONS
            .get(row)
            .and_then(|items| items.get(choice))
            .is_none()
        {
            return false;
        }
        self.0[row] = choice as u8;
        true
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Typography {
    pub latin: &'static str,
    pub cjk: &'static str,
    pub code: &'static str,
    pub spacing: i32,
    pub gap: i32,
    pub opacity: u32,
    pub custom_fonts: bool,
}

impl Typography {
    pub fn ink(self, color: u32, paper: u32) -> u32 {
        let component = |shift: u32| {
            let ink = (color >> shift) & 255;
            let base = (paper >> shift) & 255;
            (ink * self.opacity + base * (100 - self.opacity) + 50) / 100
        };
        (component(16) << 16) | (component(8) << 8) | component(0)
    }
}

impl Preferences {
    pub fn typography(self) -> Typography {
        let [cjk, latin, spacing, gap, opacity] = self.body.0.map(usize::from);
        let serif = self.theme == Theme::Warm;
        Typography {
            cjk: [
                if serif {
                    "SimSun"
                } else {
                    "Microsoft YaHei UI"
                },
                "Microsoft YaHei UI",
                "SimSun",
                "KaiTi",
                "FangSong",
                "SimHei",
            ][cjk],
            latin: if latin == 0 {
                if serif { "Georgia" } else { "Segoe UI" }
            } else {
                BODY_OPTIONS[1][latin]
            },
            code: if latin >= 4 {
                BODY_OPTIONS[1][latin]
            } else {
                "Consolas"
            },
            spacing: [24, 27, 30, 33, 34, 36, 40, 44][spacing],
            gap: [80, 0, 60, 120, 180, 240, 300, 360, 480, 600][gap],
            opacity: [100, 96, 92, 88, 84, 80, 75, 70, 65, 60][opacity],
            custom_fonts: cjk != 0 || latin != 0 || serif,
        }
    }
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
    const BODY: [PCWSTR; 5] = [
        w!("ChineseFont"),
        w!("LatinFont"),
        w!("LineHeight"),
        w!("ParagraphGap"),
        w!("TextOpacity"),
    ];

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
        if cfg!(test) {
            return;
        }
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
            for (row, key) in BODY.into_iter().enumerate() {
                if let Some(choice) = read(KEY, key) {
                    settings.body.select(row, choice as usize);
                }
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
            for (row, key) in BODY.into_iter().enumerate() {
                if self.body.index(row) != previous.body.index(row) {
                    write(key, self.body.index(row) as u32);
                }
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
    fn typography_rejects_unknown_indices_and_preserves_existing_defaults() {
        let mut prefs = Preferences::default();
        let initial = prefs.typography();
        assert_eq!(
            (initial.spacing, initial.gap, initial.opacity),
            (24, 80, 100)
        );
        assert_eq!(initial.ink(0x246810, 0xffffff), 0x246810);
        for (row, items) in BODY_OPTIONS.iter().enumerate() {
            assert!(!prefs.body.select(row, usize::MAX));
            assert!(!prefs.body.select(row, items.len()));
            for i in 0..items.len() {
                assert!(prefs.body.select(row, i));
                assert_eq!(prefs.body.index(row), i);
                let _ = prefs.typography();
            }
        }
        assert_eq!(prefs.typography().code, "Courier New");
        assert_eq!(prefs.typography().ink(0, 0xffffff), 0x666666);
        prefs.body = Body::default();
        prefs.theme = Theme::Warm;
        assert_eq!(prefs.typography().cjk, "SimSun");
    }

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
