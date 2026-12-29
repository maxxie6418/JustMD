//! Modal information card inside the same client window. Command dispatch
//! stays in the application's message loop; no nested worker/message pump.
use super::*;
mod notes;
pub(super) mod update;
use crate::toolbar::icons::{card, icon, logo, mix, panel, rect};
use chrome::draw::{label, panel as fill};
use settings::{ABOUT, FONTS, REPOSITORY, SHORTCUTS, SYNTAX};
use update::{RESULT, State};

const CLOSE_CARD: u16 = 1;
const CHECK: u16 = 2;
const NOTES: u16 = 3;
const LINKS: [u16; 6] = [CLOSE_CARD, CHECK, REPOSITORY, SYNTAX, FONTS, SHORTCUTS];
const FIRST_FONT: u16 = 4;
const OFL: u16 = 15;
const MI_LICENSE: u16 = 16;
const FONT_LINKS: [(&str, &str); 13] = [
    (
        "Noto Sans SC",
        "https://fonts.google.com/noto/specimen/Noto+Sans+SC",
    ),
    (
        "Noto Sans",
        "https://fonts.google.com/noto/specimen/Noto+Sans",
    ),
    ("霞鹜文楷 Lite", "https://github.com/lxgw/LxgwWenKai-Lite"),
    ("站酷小薇体", "https://github.com/googlefonts/zcool-xiaowei"),
    ("Inter", "https://github.com/rsms/inter"),
    ("Lora", "https://github.com/cyrealtype/Lora-Cyrillic"),
    (
        "JetBrains Mono",
        "https://github.com/JetBrains/JetBrainsMono",
    ),
    (
        "Cascadia Mono",
        "https://github.com/microsoft/cascadia-code",
    ),
    ("IBM Plex Mono", "https://github.com/IBM/plex"),
    ("MiSans", "https://hyperos.mi.com/font/details/sc"),
    ("MiSans Latin", "https://hyperos.mi.com/font/details/latin"),
    (
        "SIL OFL 1.1",
        "https://openfontlicense.org/open-font-license-official-text/",
    ),
    ("小米字体许可", "https://hyperos.mi.com/font/download"),
];
#[derive(Default, Clone, Copy)]
struct Card {
    page: u16,
    hot: u16,
    focus: usize,
    pressed: u16,
}
impl Card {
    fn show_notes(self) -> bool {
        self.page == ABOUT
            && (self.hot == NOTES || actions(self.page).get(self.focus) == Some(&NOTES))
    }
}

thread_local! {static CARD:Cell<Card>=Cell::new(Card::default());}

fn zone(id: u16, w: i32) -> RECT {
    match id {
        CLOSE_CARD => rect(w - 48, 14, 28, 28),
        CHECK => rect(
            76,
            87,
            RESULT.with_borrow(|s| {
                if matches!(s, State::Current | State::Failed(_)) {
                    102
                } else {
                    72
                }
            }),
            25,
        ),
        NOTES => rect(if w >= 350 { 287 } else { 241 }, 87, 26, 25),
        REPOSITORY => rect(20, 178, w - 40, 24),
        SYNTAX => rect(20, 226, w - 40, 24),
        FONTS => rect(20, 274, w - 40, 24),
        SHORTCUTS => rect(20, 304, 100, 24),
        ABOUT => rect(20, 304, 138, 24),
        OFL => rect(20, 88, 95, 22),
        MI_LICENSE => rect(20, 238, 92, 22),
        FIRST_FONT..=14 => {
            let index = i32::from(id - FIRST_FONT);
            let column = (w - 40) / 2;
            if index < 9 {
                rect(
                    20 + index % 2 * column,
                    113 + index / 2 * 23,
                    column - 3,
                    22,
                )
            } else {
                rect(20 + (index - 9) * column, 262, column - 3, 22)
            }
        }
        _ => RECT::default(),
    }
}
fn actions(page: u16) -> &'static [u16] {
    if page == FONTS {
        &[
            CLOSE_CARD, OFL, 4, 5, 6, 7, 8, 9, 10, 11, 12, MI_LICENSE, 13, 14, ABOUT,
        ]
    } else if page == ABOUT && RESULT.with_borrow(|s| s.notes().is_some()) {
        &[
            CLOSE_CARD, CHECK, NOTES, REPOSITORY, SYNTAX, FONTS, SHORTCUTS,
        ]
    } else if page == ABOUT {
        &LINKS
    } else {
        &[CLOSE_CARD, ABOUT]
    }
}

fn outside(bounds: RECT, pt: POINT) -> bool {
    !(bounds.left..bounds.right).contains(&pt.x) || !(bounds.top..bounds.bottom).contains(&pt.y)
}
pub(super) fn reset() {
    CARD.set(Card::default());
    notes::reset();
}
pub(super) fn open() -> bool {
    CARD.get().page != 0
}

impl Host {
    pub(in crate::host) fn about_card(&mut self, page: u16) -> Result<()> {
        if page == ABOUT && CARD.get().page == ABOUT {
            return self.dismiss_about();
        }
        CARD.set(Card {
            page,
            ..Default::default()
        });
        self.navigation.style = false;
        self.layout()?;
        unsafe {
            let _ = SetFocus(visible(self.window, INFO_CARD));
        }
        Ok(())
    }
    fn dismiss_about(&mut self) -> Result<()> {
        reset();
        self.layout()?;
        unsafe {
            let _ = SetFocus(Some(self.window));
        }
        Ok(())
    }
    pub(super) fn about_message(&mut self, msg: &MSG) -> Result<bool> {
        let mut state = CARD.get();
        let Some(hwnd) = visible(self.window, INFO_CARD) else {
            return Ok(false);
        };
        let commands = actions(state.page);
        let shown = state.show_notes();
        let mut action = 0;
        match msg.message {
            WM_KEYDOWN => {
                let n = commands.len();
                state.hot = 0;
                if shown && notes::key(VIRTUAL_KEY(msg.wParam.0 as u16)) {
                    unsafe {
                        let _ = InvalidateRect(Some(hwnd), None, false);
                    }
                    return Ok(true);
                }
                match VIRTUAL_KEY(msg.wParam.0 as u16) {
                    VK_ESCAPE => action = CLOSE_CARD,
                    VK_TAB => {
                        state.focus = (state.focus
                            + if unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0 {
                                n - 1
                            } else {
                                1
                            })
                            % n
                    }
                    VK_UP | VK_LEFT => state.focus = (state.focus + n - 1) % n,
                    VK_DOWN | VK_RIGHT => state.focus = (state.focus + 1) % n,
                    // Holding Enter to check must not start the browser
                    // when the button changes to “下载更新” under the key.
                    VK_RETURN | VK_SPACE if msg.lParam.0 & (1 << 30) == 0 => {
                        action = commands[state.focus]
                    }
                    _ => return Ok(true),
                }
            }
            WM_NCLBUTTONDOWN => return self.dismiss_about().map(|_| true),
            WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP => {
                let mut bounds = RECT::default();
                let dpi = unsafe {
                    GetWindowRect(hwnd, &mut bounds)?;
                    GetDpiForWindow(hwnd).max(96) as i32
                };
                if msg.message == WM_LBUTTONDOWN && outside(bounds, msg.pt) {
                    return self.dismiss_about().map(|_| true);
                }
                let x = (msg.pt.x - bounds.left) * 96 / dpi;
                let y = (msg.pt.y - bounds.top) * 96 / dpi;
                let width = (bounds.right - bounds.left) * 96 / dpi;
                if shown && notes::contains(x, y, width) {
                    if msg.message == WM_LBUTTONDOWN {
                        state.pressed = 0;
                        CARD.set(state);
                    }
                    return Ok(true);
                }
                let hit = commands
                    .iter()
                    .copied()
                    .find(|&id| {
                        let r = zone(id, width);
                        (r.left..r.right).contains(&x) && (r.top..r.bottom).contains(&y)
                    })
                    .unwrap_or(0);
                if msg.message == WM_LBUTTONDOWN {
                    state.pressed = hit;
                    state.focus = commands.iter().position(|id| *id == hit).unwrap_or(0);
                } else if msg.message == WM_LBUTTONUP {
                    if state.pressed == hit {
                        action = hit;
                    }
                    state.pressed = 0;
                } else if state.hot == hit {
                    return Ok(true);
                }
                state.hot = hit;
            }
            WM_MOUSEWHEEL if shown => {
                let delta = (msg.wParam.0 >> 16) as i16;
                notes::scroll(-3 * i32::from(delta.signum()));
            }
            WM_MOUSEWHEEL | WM_RBUTTONDOWN | WM_RBUTTONUP | WM_MBUTTONUP | WM_LBUTTONDBLCLK => {
                return Ok(true);
            }
            _ => return Ok(false),
        }
        if !state.show_notes() {
            notes::reset();
        }
        CARD.set(state);
        if action == CLOSE_CARD {
            self.dismiss_about()?;
        } else if action == CHECK {
            update::activate(self.window)?;
            unsafe {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
        } else if action == NOTES {
            state.focus = commands.iter().position(|id| *id == NOTES).unwrap_or(0);
            CARD.set(state);
            unsafe {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
        } else if (FIRST_FONT..=MI_LICENSE).contains(&action) {
            shell_open(self.window, FONT_LINKS[usize::from(action - FIRST_FONT)].1)?;
        } else if action != 0 {
            self.setting(action)?;
        } else {
            unsafe {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
        }
        Ok(true)
    }
}
pub(super) fn layout(c: &mut Children, parent: HWND, w: i32, h: i32) -> Result<()> {
    let width = 416.min(w - 32);
    c.place(
        parent,
        INFO_CARD,
        "关于 JustMD",
        [(w - width) / 2, (h - 348) / 2, width, 348],
        false,
    )?;
    Ok(())
}

pub(super) fn paint(item: &DRAWITEMSTRUCT, p: Palette) {
    let state = CARD.get();
    let dc = item.hDC;
    let dpi = unsafe { GetDpiForWindow(item.hwndItem) }.max(96) as i32;
    let px = |v: i32| (v * dpi + 48) / 96;
    let r = item.rcItem;
    let width = r.right * 96 / dpi;
    let at = |x, y, w, h| rect(px(x), px(y), px(w), px(h));
    let bg = card(p);
    let header = match state.page {
        SHORTCUTS => "快捷键",
        FONTS => "字体与许可",
        _ => "关于 JustMD",
    };
    panel(dc, r, px(16), 0, p.background, bg, p.separator);
    logo(dc, at(20, 14, 28, 28), bg);
    let title = unsafe {
        CreateFontW(
            -px(14),
            0,
            0,
            0,
            600,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            0,
            w!("Microsoft YaHei UI"),
        )
    };
    unsafe {
        let old = SelectObject(dc, title.into());
        label(
            dc,
            at(60, 0, width - 110, 56),
            header,
            p.foreground,
            DT_LEFT,
        );
        SelectObject(dc, old);
        let _ = DeleteObject(title.into());
    }
    fill(dc, at(1, 56, width - 2, 1), p.separator, 0, 0);
    let row = |y, text: &str, color| label(dc, at(20, y, width - 40, 19), text, color, DT_LEFT);
    if state.page == ABOUT {
        for (y, title) in [
            (66, "项目版本"),
            (160, "GitHub 仓库"),
            (208, "Obsidian 语法文档"),
            (256, "字体与许可"),
        ] {
            row(y, title, p.secondary);
        }
        row(90, env!("CARGO_PKG_VERSION"), p.foreground);
        RESULT.with_borrow(|s| {
            if let State::Failed(failure) = s {
                row(119, &failure.reason(), p.secondary);
            }
            if let State::Available { version, .. } = s {
                let description = if width >= 350 {
                    format!("发现新版本 {}。", version.trim_start_matches('v'))
                } else {
                    version.clone()
                };
                label(
                    dc,
                    at(154, 87, zone(NOTES, width).left - 154, 25),
                    &description,
                    p.secondary,
                    DT_LEFT,
                );
            }
        });
    } else if state.page == SHORTCUTS {
        for (i, (name, key)) in [
            ("打开文档 / 文件夹", "Ctrl+O / Ctrl+Shift+O"),
            ("新建文档 / 保存", "Ctrl+N / Ctrl+S"),
            ("切换预览与编辑", "Ctrl+E"),
            ("切换即时编辑与源码", "Ctrl+/"),
            ("文内查找", "Ctrl+F"),
            ("加粗 / 斜体 / 链接", "Ctrl+B / I / K"),
            ("有序 / 无序列表", "Ctrl+Shift+7 / 8"),
            ("撤销 / 重做", "Ctrl+Z / Ctrl+Y"),
            ("专注 / 退出专注", "F11 / Esc"),
            ("切换标签 / 关闭标签", "Ctrl+Tab / Ctrl+W"),
        ]
        .into_iter()
        .enumerate()
        {
            let y = 70 + i as i32 * 22;
            label(dc, at(20, y, 116, 21), name, p.secondary, DT_LEFT);
            label(dc, at(138, y, width - 158, 21), key, p.foreground, DT_RIGHT);
        }
    } else {
        row(65, "按需加载字体，缺失时使用系统字体。", p.secondary);
        label(
            dc,
            at(115, 238, width - 132, 22),
            "小米科技有限责任公司提供",
            p.secondary,
            DT_LEFT,
        );
    }
    for (index, &id) in actions(state.page).iter().enumerate() {
        let b = zone(id, width);
        let area = at(b.left, b.top, b.right - b.left, b.bottom - b.top);
        let disabled = id == CHECK && RESULT.with_borrow(State::disabled);
        let selected = !disabled && (state.hot == id || state.hot == 0 && state.focus == index);
        let surface = if selected { mix(bg, p.accent, 23) } else { bg };
        if selected || id == CHECK {
            panel(
                dc,
                area,
                px(6),
                0,
                bg,
                surface,
                if id == CHECK { p.separator } else { surface },
            );
        }
        let text = match id {
            CLOSE_CARD => {
                icon(
                    dc,
                    "tab-close",
                    at(width - 41, 21, 14, 14),
                    surface,
                    p.secondary,
                );
                continue;
            }
            CHECK => RESULT.with_borrow(State::button),
            NOTES => "ⓘ",
            REPOSITORY => "https://github.com/maxxie6418/JustMD",
            SYNTAX => "https://obsidian.md/help/syntax",
            FONTS => "11 款字体（含 MiSans）及许可",
            FIRST_FONT..=MI_LICENSE => FONT_LINKS[usize::from(id - FIRST_FONT)].0,
            SHORTCUTS => "键盘快捷键",
            _ => "返回关于 JustMD",
        };
        label(
            dc,
            area,
            text,
            if disabled { p.secondary } else { p.accent },
            if id == CHECK || id == NOTES {
                DT_CENTER
            } else {
                DT_LEFT
            },
        );
    }
    if state.show_notes() {
        RESULT.with_borrow(|s| {
            if let Some(notes) = s.notes() {
                notes::paint(item, p, bg, width, dpi, notes);
            }
        });
    }
}

#[cfg(test)]
pub(super) fn sample_update(active: bool) {
    if active {
        RESULT.set(update::sample(concat!(
            "模拟更新说明\n• 改进窄窗口的布局和长标题换行。\n• 调整预览、编辑和保存状态提示。\n",
            "• 修正文档树在不同缩放下的显示。\n• 增加字体缺失时的回退。\n• 改进列表编辑与撤销操作。\n",
            "• 保留文档的编码与换行格式。\n• 修正外部变更时的提示。\n测试数据，非正式发布。"
        )));
        let mut state = CARD.get();
        state.hot = NOTES;
        CARD.set(state);
    } else {
        RESULT.set(State::Idle);
        notes::reset();
    }
}

#[cfg(test)]
#[test]
fn font_project_and_license_targets_match_the_original_application() {
    let html = include_str!("../../../../index.html");
    for (i, (name, url)) in FONT_LINKS.iter().enumerate() {
        let id = FIRST_FONT + i as u16;
        assert!(html.contains(&format!("href=\"{url}\">{name}</a>")));
        assert!(actions(FONTS).contains(&id));
        for w in [288, 416] {
            let r = zone(id, w);
            assert!(r.left >= 20 && r.right <= w - 20 && r.bottom <= 300);
            assert!(r.left < r.right && r.top < r.bottom);
        }
    }
}

#[cfg(test)]
#[test]
fn about_hit_boundaries_focus_and_hover_share_the_notes_target() {
    let area = rect(-650, 20, 288, 348);
    assert!(!outside(
        area,
        POINT {
            x: area.left,
            y: area.top
        }
    ));
    assert!(outside(
        area,
        POINT {
            x: area.right,
            y: area.bottom - 1
        }
    ));
    assert!(outside(
        area,
        POINT {
            x: area.left - 1,
            y: area.top
        }
    ));
    RESULT.set(update::sample("修复说明"));
    let index = actions(ABOUT).iter().position(|id| *id == NOTES).unwrap();
    let mut state = Card {
        page: ABOUT,
        focus: index,
        ..Default::default()
    };
    assert!(state.show_notes());
    state.focus = 0;
    assert!(!state.show_notes());
    state.hot = NOTES;
    assert!(state.show_notes());
    for width in [288, 358, 416] {
        let trigger = zone(NOTES, width);
        assert!(trigger.left - zone(CHECK, width).right >= 52);
        assert!(trigger.right <= width - 20);
        assert_eq!(
            zone(REPOSITORY, width).top - 18 - zone(CHECK, width).bottom,
            3 * 16
        );
    }
    RESULT.set(update::sample(""));
    assert!(!actions(ABOUT).contains(&NOTES));
    RESULT.set(State::Idle);
}

#[cfg(test)]
#[test]
#[ignore = "isolated secondary display only, synthetic messages to a dedicated hidden test window"]
fn about_outside_click_is_consumed_without_activating_the_underlying_view() -> Result<()> {
    with_window(|window, _| {
        let mut host = Host::new(window)?;
        host.command(ABOUT, 0)?;
        let card = visible(window, INFO_CARD).unwrap();
        let mut bounds = RECT::default();
        unsafe {
            GetWindowRect(card, &mut bounds)?;
        }
        let inside = POINT {
            x: bounds.left + 1,
            y: bounds.top + 1,
        };
        for message in [WM_LBUTTONDOWN, WM_LBUTTONUP] {
            assert!(host.navigation_message(&MSG {
                hwnd: card,
                message,
                pt: inside,
                ..Default::default()
            })?);
            assert!(open());
        }
        assert!(host.navigation_message(&MSG {
            hwnd: window,
            message: WM_LBUTTONDOWN,
            pt: POINT {
                x: bounds.left - 1,
                y: bounds.top + 1
            },
            ..Default::default()
        })?);
        assert!(!open());
        assert!(visible(window, INFO_CARD).is_none());
        assert!(host.tabs.is_empty());
        host.command(ABOUT, 0)?;
        assert!(host.navigation_message(&MSG {
            hwnd: window,
            message: WM_NCLBUTTONDOWN,
            ..Default::default()
        })?);
        assert!(!open());
        Ok(())
    })
}
