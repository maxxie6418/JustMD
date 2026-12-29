//! Shared document styles. A dialog edits a private draft. Reformatting is
//! delayed until Apply so that neither Cancel nor preview touches the story.
use super::*;
use crate::{host::navigation, preferences::registry, toolbar::icons::mix};
use std::cell::Cell;
mod dialog;
#[cfg(test)]
pub(crate) use dialog::capture;
pub(crate) use dialog::open;

const INK: i32 = -1;
const PRIMARY: i32 = -2;
const BORDER: i32 = -3;
const AUTO: i32 = -4;
const GROUPS: [&str; 6] = [
    "一级标题 H1",
    "二级标题 H2",
    "三级标题 H3",
    "引用块",
    "链接与下划线",
    "分割线",
];
#[derive(Clone, Copy)]
struct Setting {
    label: &'static str,
    default: i32,
    min: i32,
    max: i32,
    step: i32,
    unit: &'static str,
}
const fn range(
    label: &'static str,
    default: i32,
    min: i32,
    max: i32,
    unit: &'static str,
) -> Setting {
    Setting {
        label,
        default,
        min,
        max,
        step: 1,
        unit,
    }
}
const fn color(label: &'static str, default: i32) -> Setting {
    range(label, default, BORDER, 0xffffff, "color")
}
const fn alpha(default: i32) -> Setting {
    range("透明度", default, 0, 100, "%")
}
const fn title(
    size: i32,
    weight: i32,
    length: i32,
    bar: i32,
    opacity: i32,
    width: i32,
    line_alpha: i32,
) -> [Setting; 14] {
    [
        range("字号", size, 12, 52, "px"),
        Setting {
            step: 100,
            ..range("字重", weight, 300, 900, "")
        },
        range("透明度", 100, 20, 100, "%"),
        color("颜色", INK),
        range("左侧竖线标记", 0, 0, 1, "toggle"),
        range("长度", length, 8, 64, "px"),
        range("粗细", bar, 1, 10, "px"),
        alpha(opacity),
        color("颜色", PRIMARY),
        range(
            "标题底线",
            if size == 28 { AUTO } else { 0 },
            0,
            1,
            "toggle",
        ),
        range("长度", width, 5, 100, "%"),
        range("粗细", 1, 1, 8, "px"),
        alpha(line_alpha),
        color("颜色", BORDER),
    ]
}
const FIELDS: [&[Setting]; 6] = [
    &title(28, 700, 24, 4, 85, 100, 100),
    &title(20, 600, 18, 3, 80, 22, 70),
    &title(16, 600, 14, 3, 65, 16, 55),
    &[
        range("标线宽度", 3, 0, 8, "px"),
        range("标线透明度", 85, 0, 100, "%"),
        color("标线颜色", PRIMARY),
        range("文字透明度", 95, 20, 100, "%"),
    ],
    &[
        color("链接颜色", PRIMARY),
        range("链接透明度", 45, 0, 100, "%"),
        color("文字底线颜色", PRIMARY),
        range("底线透明度", 70, 0, 100, "%"),
    ],
    &[range("粗细", 1, 0, 6, "px"), alpha(75)],
];
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Styles([[i32; 14]; 6]);
impl Default for Styles {
    fn default() -> Self {
        let mut styles = Self([[0; 14]; 6]);
        for (g, group) in FIELDS.iter().enumerate() {
            for (i, item) in group.iter().enumerate() {
                styles.0[g][i] = item.default;
            }
        }
        styles
    }
}
fn field_name(g: usize, i: usize) -> HSTRING {
    HSTRING::from(format!("DocumentStyle.{g}.{i}"))
}
impl Styles {
    fn load() -> Self {
        let mut styles = Self::default();
        if !cfg!(test) {
            for (g, group) in FIELDS.iter().enumerate() {
                for (i, item) in group.iter().enumerate() {
                    let key = field_name(g, i);
                    if let Some(n) =
                        registry::read(registry::KEY, PCWSTR(key.as_ptr())).map(|v| v as i32)
                        && (item.min..=item.max).contains(&n)
                        && (n - item.min) % item.step == 0
                    {
                        styles.0[g][i] = n;
                    }
                }
            }
        }
        styles
    }
    fn save(self) {
        let old = CURRENT.replace(self);
        for (g, group) in FIELDS.iter().enumerate() {
            for i in 0..group.len() {
                if old.0[g][i] != self.0[g][i] {
                    let key = field_name(g, i);
                    registry::write(PCWSTR(key.as_ptr()), self.0[g][i] as u32);
                }
            }
        }
    }
    fn group(&self, g: usize) -> [i32; 14] {
        let mut v = self.0[g];
        if v[9] == AUTO {
            v[9] = i32::from(!matches!(navigation::ui_style(), 0 | 4));
        }
        v
    }
}
thread_local! {static CURRENT:Cell<Styles>=Cell::new(Styles::load());}
pub(super) fn current() -> Styles {
    CURRENT.get()
}
pub(super) fn resolved() -> Styles {
    let mut style = current();
    style.0[0] = style.group(0);
    style
}
fn resolve(p: Palette, token: i32, alpha: i32) -> u32 {
    let rgb = match token {
        PRIMARY => p.accent,
        INK => p.foreground,
        BORDER => p.separator,
        _ => token as u32,
    };
    mix(p.background, rgb, (alpha as u32 * 255 + 50) / 100)
}
#[derive(Debug, Copy, Clone)]
pub(super) struct Heading([i32; 14]);
impl Heading {
    pub fn size(self) -> i32 {
        self.0[0]
    }
    pub fn weight(self) -> i32 {
        self.0[1]
    }
    pub fn color(self, p: Palette) -> u32 {
        resolve(p, self.0[3], self.0[2])
    }
    pub fn inset(self) -> i32 {
        if self.0[4] != 0 { self.0[6] + 12 } else { 0 }
    }
    pub fn height(self) -> i32 {
        ((self.size() * 135 + 50) / 100).max(self.0[4] * self.0[5])
    }
    pub fn rule(self) -> i32 {
        self.0[9] * self.0[11]
    }
    pub fn decorations(
        self,
        p: Palette,
        width: i32,
        height: i32,
        gap: i32,
        mut add: impl FnMut(i32, i32, i32, i32, u32),
    ) {
        let v = self.0;
        if v[4] != 0 {
            add(0, (height - v[5]) / 2, v[6], v[5], resolve(p, v[8], v[7]));
        }
        if v[9] != 0 {
            add(
                0,
                height + gap,
                width * v[10] / 100,
                v[11],
                resolve(p, v[13], v[12]),
            );
        }
    }
}
pub(super) fn heading(level: usize) -> Option<Heading> {
    (1..=3)
        .contains(&level)
        .then(|| Heading(current().group(level - 1)))
}
pub(super) fn quote(p: Palette) -> (i32, u32, u32) {
    let v = current().group(3);
    (
        v[0],
        resolve(p, v[2], v[1]),
        resolve(p, p.secondary as i32, v[3]),
    )
}
pub(super) fn quote_indent(flags: u32) -> i32 {
    let mut indent = 15
        + current().group(3)[0]
        + (justmd_native::quote_depth(flags).saturating_sub(1) as i32) * 20;
    if flags & justmd_native::ALERT_TITLE != 0 {
        indent += 18;
    }
    indent
}
pub(super) fn tone(flags: u32, p: Palette) -> u32 {
    let color =
        [p.accent, p.accent, 0x16825b, 0x8056bc, 0xbc710d, 0xca4545][justmd_native::alert(flags)];
    if p.background < 0x808080 {
        mix(color, p.foreground, 75)
    } else {
        color
    }
}
pub(super) fn link(p: Palette, underline: bool) -> (u32, u32) {
    let v = current().group(4);
    let i = if underline { 2 } else { 0 };
    (resolve(p, v[i], 100), resolve(p, v[i], v[i + 1]))
}
pub(super) fn divider(p: Palette) -> (i32, u32) {
    let v = current().group(5);
    (v[0], resolve(p, p.separator as i32, v[1]))
}
