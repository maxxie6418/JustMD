//! One preference dispatcher for the home sample, reader and both editors.
//! No sample ever enters Reader, the open-file queue or the recovery cache.
use super::*;

const INDEX: i32 = toolbar::FORMAT_INDEX + 1;
pub(super) const FIRST: u16 = 280;
const SINGLE: u16 = FIRST;
const TABS: u16 = FIRST + 1;
const SHOW_RECENT: u16 = FIRST + 2;
const DEFAULT_APP: u16 = FIRST + 3;
const AUTO: u16 = FIRST + 4;
const AUTOMATIC_END: u16 = AUTO + AUTO_LAST - AUTO_FIRST;
pub(super) const TABLES: u16 = FIRST + 8;
const SHOW_STYLE: u16 = FIRST + 9;
pub(super) const RESET: u16 = FIRST + 10;
const ABOUT: u16 = FIRST + 11;
const REPOSITORY: u16 = FIRST + 12;
const RELEASES: u16 = FIRST + 13;
const SYNTAX: u16 = FIRST + 14;
const FONTS: u16 = FIRST + 15;
const SHORTCUTS: u16 = FIRST + 16;
const CHOICES: u16 = 300;
const STRIDE: u16 = 16;
pub(super) const LAST: u16 = CHOICES + STRIDE * BODY_OPTIONS.len() as u16 - 1;

pub(super) const fn choice(row: usize, index: usize) -> u16 {
    CHOICES + row as u16 * STRIDE + index as u16
}

fn item(menu: HMENU, id: u16, title: &str) -> Result<()> {
    unsafe { AppendMenuW(menu, MF_STRING, id.into(), &HSTRING::from(title)) }
}

fn group(menu: HMENU, title: &str) -> Result<HMENU> {
    unsafe {
        let sub = CreatePopupMenu()?;
        if let Err(error) = AppendMenuW(menu, MF_POPUP, sub.0 as usize, &HSTRING::from(title)) {
            let _ = DestroyMenu(sub);
            return Err(error);
        }
        Ok(sub)
    }
}

pub(super) fn install(menu: HMENU) -> Result<()> {
    let settings = group(menu, "设置")?;
    let mode = group(settings, "文档打开方式")?;
    item(mode, SINGLE, "单文档")?;
    item(mode, TABS, "多标签")?;
    item(settings, SHOW_RECENT, "首页显示最近文档")?;
    let automatic = group(settings, "自动保存")?;
    for (i, label) in ["关闭", "修改即存", "每 3 分钟", "每 5 分钟"]
        .into_iter()
        .enumerate()
    {
        item(automatic, AUTO + i as u16, label)?;
    }
    item(settings, DEFAULT_APP, "设置 Markdown 默认应用…")?;
    unsafe { AppendMenuW(settings, MF_SEPARATOR, 0, None)? };
    item(settings, SHOW_STYLE, "主题风格…")?;
    let layout = group(settings, "字体与排版")?;
    for (row, items) in BODY_OPTIONS.iter().enumerate() {
        let submenu = group(layout, BODY_LABELS[row])?;
        for (index, label) in items.iter().enumerate() {
            item(submenu, choice(row, index), label)?;
        }
    }
    item(layout, RESET, "恢复默认排版")?;
    let extensions = group(settings, "扩展")?;
    item(extensions, OBSIDIAN, "Obsidian 兼容语法")?;
    item(extensions, TABLES, "交互表格")?;
    let about = group(menu, "关于")?;
    item(about, ABOUT, concat!("JustMD  ", env!("CARGO_PKG_VERSION")))?;
    item(about, SHORTCUTS, "快捷键…")?;
    item(about, FONTS, "字体与许可…")?;
    unsafe { AppendMenuW(about, MF_SEPARATOR, 0, None)? };
    item(about, REPOSITORY, "GitHub 仓库")?;
    item(about, RELEASES, "查看发布版本")?;
    item(about, SYNTAX, "Obsidian 语法文档")
}

impl Host {
    pub(super) fn check_settings(&self) {
        unsafe {
            let menu = GetSubMenu(self.menu, INDEX);
            let check = |id: u16, checked| {
                let _ = CheckMenuItem(
                    menu,
                    id.into(),
                    if checked { MF_CHECKED } else { MF_UNCHECKED }.0,
                );
            };
            check(SINGLE, !self.multiple);
            check(TABS, self.multiple);
            check(SHOW_RECENT, !self.recent.hidden);
            check(OBSIDIAN, self.obsidian);
            check(TABLES, tables::interactive());
            for id in AUTO..=AUTOMATIC_END {
                check(id, id - AUTO == self.automatic as u16);
            }
            for (row, items) in BODY_OPTIONS.iter().enumerate() {
                for index in 0..items.len() {
                    check(choice(row, index), self.prefs.body.index(row) == index);
                }
            }
        }
    }

    pub(super) fn choose_type(&mut self, row: usize, anchor: HWND) -> Result<()> {
        let mut bounds = RECT::default();
        let id = unsafe {
            GetWindowRect(anchor, &mut bounds)?;
            let menu = CreatePopupMenu()?;
            let picked = (|| -> Result<u16> {
                for (index, label) in BODY_OPTIONS[row].iter().enumerate() {
                    let cmd = choice(row, index);
                    item(menu, cmd, label)?;
                    if self.prefs.body.index(row) == index {
                        CheckMenuItem(menu, cmd.into(), MF_CHECKED.0);
                    }
                }
                Ok(TrackPopupMenu(
                    menu,
                    TPM_LEFTALIGN | TPM_RETURNCMD | TPM_NONOTIFY,
                    bounds.left,
                    bounds.bottom,
                    None,
                    self.window,
                    None,
                )
                .0 as u16)
            })();
            let _ = DestroyMenu(menu);
            picked?
        };
        if id != 0 {
            self.command(id, 0)?;
        }
        Ok(())
    }

    pub(super) fn apply_preferences(&mut self, prefs: Preferences) -> Result<()> {
        let previous = self.prefs;
        let focus = unsafe { GetFocus() };
        let keep_focus = self.navigation.style
            && unsafe { IsChild(self.window, focus).as_bool() && GetDlgCtrlID(focus) > 0 };
        if let Some(view) = self.view.as_ref() {
            if previous.theme != prefs.theme || previous.body != prefs.body {
                self.restyle(prefs)?;
            } else {
                view.layout(self.window, prefs);
            }
        } else {
            if !self.navigation.style {
                home::show(self.window, prefs, &self.recent)?;
            }
            unsafe {
                SetWindowLongPtrW(self.window, GWLP_USERDATA, prefs.width as isize);
            }
        }
        self.prefs = prefs;
        self.layout()?;
        if keep_focus && unsafe { IsWindow(Some(focus)).as_bool() } {
            unsafe {
                let _ = SetFocus(Some(focus));
            }
        }
        update_checks(self.menu, prefs);
        self.check_settings();
        prefs.save_changes(previous);
        Ok(())
    }

    pub(super) fn setting(&mut self, cmd: u16) -> Result<()> {
        let mut prefs = self.prefs;
        let info = |title: &str, text: &str| unsafe {
            MessageBoxW(
                Some(self.window),
                &HSTRING::from(text),
                &HSTRING::from(title),
                MB_OK | MB_ICONINFORMATION,
            );
        };
        match cmd {
            SINGLE | TABS if self.multiple != (cmd == TABS) => self.command(MULTIPLE, 0)?,
            SHOW_RECENT => self.command(HIDE_RECENT, 0)?,
            AUTO..=AUTOMATIC_END => self.command(AUTO_FIRST + cmd - AUTO, 0)?,
            DEFAULT_APP => {
                info(
                    "默认打开应用",
                    "在 Windows 默认应用设置中搜索 .md，再选择要用于打开 Markdown 的应用。",
                );
                shell_open(self.window, "ms-settings:defaultapps")?;
            }
            TABLES => self.command(tables::INTERACTIVE, 0)?,
            SHOW_STYLE => self.navigate(navigation::PAINT)?,
            ABOUT => info(
                "关于 JustMD",
                concat!(
                    "JustMD  ",
                    env!("CARGO_PKG_VERSION"),
                    "\nWindows 原生版\n\n本地 Markdown 阅读与编辑。"
                ),
            ),
            SHORTCUTS => info(
                "快捷键",
                "Ctrl+O    打开文档\nCtrl+Shift+O    打开文件夹\nCtrl+S    保存文档\nCtrl+E    预览与编辑\nCtrl+/    即时编辑与源码\nCtrl+F    查找\nCtrl+B / I / K    加粗、斜体、链接\nCtrl+Shift+X    删除线\nCtrl+Shift+7 / 8    有序、无序列表\nCtrl+Z / Y    撤销、重做\nF11    专注模式\nEsc    退出专注或关闭浮窗",
            ),
            FONTS => info(
                "字体与许可",
                "本版使用 Windows 本机安装的字体，缺少字体时由系统回退。\n\n中文　微软雅黑、宋体、楷体、仿宋、黑体\n英文　Segoe UI、Georgia、Times New Roman\n等宽　Consolas、Cascadia Mono、Courier New\n\n字体使用遵循各字体及系统许可。",
            ),
            REPOSITORY => shell_open(self.window, "https://github.com/maxxie6418/JustMD")?,
            RELEASES => shell_open(self.window, "https://github.com/maxxie6418/JustMD/releases")?,
            SYNTAX => shell_open(self.window, "https://obsidian.md/help/syntax")?,
            RESET => {
                prefs.body = Body::default();
                prefs.size = Preferences::default().size;
                self.apply_preferences(prefs)?;
            }
            CHOICES..=LAST => {
                let row = usize::from((cmd - CHOICES) / STRIDE);
                let index = usize::from((cmd - CHOICES) % STRIDE);
                if prefs.body.select(row, index) {
                    if self.view.is_none() {
                        self.navigation.style = true;
                    }
                    self.apply_preferences(prefs)?;
                }
            }
            _ => {}
        }
        Ok(())
    }
}

#[cfg(test)]
pub(super) fn check_home(host: &mut Host) -> Result<()> {
    use windows::Win32::UI::Controls::{EM_SETSEL, RichEdit::*};
    let window = host.window;
    host.prefs = Preferences {
        theme: Theme::Light,
        ..Default::default()
    };
    host.recent = Recent::default();
    host.menus();
    host.command(SHOW_STYLE, 0)?;
    host.command(THEME + Theme::Dark as u16, 0)?;
    host.command(LARGER, 0)?;
    for (row, index) in [2, 2, 3, 5, 2].into_iter().enumerate() {
        host.command(choice(row, index), 0)?;
        unsafe {
            let settings = GetSubMenu(host.menu, INDEX);
            let state = GetMenuState(settings, choice(row, index).into(), MF_BYCOMMAND);
            assert_ne!(state, u32::MAX);
            assert_ne!(state & MF_CHECKED.0, 0);
        }
    }
    assert_eq!(host.prefs.size, 17);
    let sample = text::reader(window)?;
    unsafe {
        assert_ne!(
            SendMessageW(sample, EM_GETOPTIONS, None, None).0 as u32 & ECO_READONLY,
            0
        );
        let mut body = vec![0; 500];
        let n = GetWindowTextW(sample, &mut body);
        let body = String::from_utf16(&body[..n as usize])
            .unwrap()
            .replace("\r\n", "\r");
        let position = |text: &str| body[..body.find(text).unwrap()].encode_utf16().count();
        let fmt = |pos| {
            SendMessageW(
                sample,
                EM_SETSEL,
                Some(WPARAM(pos)),
                Some(LPARAM(pos as isize + 1)),
            );
            let mut font = CHARFORMAT2W::default();
            font.Base.cbSize = size_of::<CHARFORMAT2W>() as u32;
            SendMessageW(
                sample,
                EM_GETCHARFORMAT,
                Some(WPARAM(SCF_SELECTION as usize)),
                Some(LPARAM((&raw mut font) as isize)),
            );
            let name = font.Base.szFaceName;
            String::from_utf16(&name[..name.iter().position(|c| *c == 0).unwrap()]).unwrap()
        };
        assert_eq!(fmt(position("A clear")), "Georgia");
        assert!(matches!(
            fmt(position("中英文")).as_str(),
            "SimSun" | "宋体"
        ));
        assert_eq!(fmt(position("inline code")), "Consolas");
        assert!(!IsWindowVisible(window).as_bool());
    }
    host.command(RESET, 0)?;
    assert_eq!(host.prefs.body, Body::default());
    assert_eq!(host.prefs.size, Preferences::default().size);
    host.command(SHOW_STYLE, 0)?;
    assert!(text::reader(window).is_err());
    assert!(
        host.reader.current().is_none() && host.tabs.is_empty() && host.recent.paths.is_empty()
    );
    host.command(THEME + Theme::Light as u16, 0)?;
    home::hide();
    Ok(())
}
