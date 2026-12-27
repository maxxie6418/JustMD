//! Reader colours in 0xRRGGBB. Keep the order stable for native preferences.
//! The content, sidebar, primary and rule colours follow prototype-themes.css.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Theme {
    #[default]
    System,
    Light,
    Mist,
    Business,
    Warm,
    Sage,
    Oat,
    Clay,
    Dark,
    MistDark,
    SoftDark,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C)]
pub struct Palette {
    pub background: u32,
    pub foreground: u32,
    pub secondary: u32,
    pub accent: u32,
    pub chrome: u32,
    pub separator: u32,
    pub desk: u32,
}

impl Theme {
    pub const ALL: [Self; 11] = [
        Self::System,
        Self::Light,
        Self::Mist,
        Self::Business,
        Self::Warm,
        Self::Sage,
        Self::Oat,
        Self::Clay,
        Self::Dark,
        Self::MistDark,
        Self::SoftDark,
    ];

    pub fn name(self) -> &'static str {
        [
            "跟随系统",
            "纯白",
            "冷雾",
            "商务蓝",
            "暖米",
            "苔绿",
            "浅麦",
            "陶土",
            "柔炭",
            "暮蓝",
            "暖咖",
        ][self as usize]
    }

    pub fn is_dark(self, system_dark: bool) -> bool {
        match self {
            Self::System => system_dark,
            Self::Dark | Self::MistDark | Self::SoftDark => true,
            _ => false,
        }
    }

    pub fn palette(self, system_dark: bool) -> Palette {
        #[rustfmt::skip]
        let [background, foreground, secondary, accent, chrome, separator, desk] = match self {
            Self::System => return if system_dark { Self::Dark } else { Self::Light }.palette(system_dark),
            Self::Light    => [0xffffff, 0x2c2e2d, 0x6b706e, 0x496579, 0xf7f7f6, 0xe4e4e2, 0xf0f0ee],
            Self::Mist     => [0xfafbfd, 0x232c38, 0x546478, 0x3b6391, 0xeef3f8, 0xd7e1ee, 0xe9eff7],
            Self::Business => [0xffffff, 0x1e2430, 0x5b6577, 0x2b579a, 0xf1f3f7, 0xd9dfe8, 0xe9ecf2],
            Self::Warm     => [0xf7f2e7, 0x322b22, 0x6c6152, 0x9e4b35, 0xece5d5, 0xd9ceb7, 0xe7dfd0],
            Self::Sage     => [0xf2f7f3, 0x233027, 0x54675a, 0x3a6b54, 0xe3ece5, 0xcad9cd, 0xdfeae1],
            Self::Oat      => [0xf7f5f1, 0x2f2c28, 0x686259, 0x6b5b4b, 0xebe8e1, 0xd8d2c7, 0xe7e3da],
            Self::Clay     => [0xfaf9f5, 0x141413, 0x87867f, 0xd97757, 0xf0eee6, 0xd1cfc5, 0xf0eee6],
            Self::Dark     => [0x1d1f21, 0xd1d5d9, 0x8f969e, 0x7b9fb8, 0x222427, 0x34383e, 0x16181a],
            Self::MistDark => [0x1d232d, 0xd1d9e4, 0x8f9eb3, 0x84a7d4, 0x222935, 0x364254, 0x151921],
            Self::SoftDark => [0x1f1b17, 0xdad2c6, 0x9b9082, 0xc47d64, 0x25201c, 0x3a322c, 0x171411],
        };
        Palette {
            background,
            foreground,
            secondary,
            accent,
            chrome,
            separator,
            desk,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palette_order_and_system_defaults_follow_desktop() {
        assert_eq!(Theme::System.palette(false), Theme::Light.palette(true));
        assert_eq!(Theme::System.palette(true), Theme::Dark.palette(false));
        for (index, theme) in Theme::ALL.iter().enumerate() {
            assert_eq!(index, *theme as usize);
            assert!(!theme.name().is_empty());
            for dark in [false, true] {
                let colors = theme.palette(dark);
                assert_eq!(colors.background < colors.foreground, theme.is_dark(dark));
            }
        }
    }
}
