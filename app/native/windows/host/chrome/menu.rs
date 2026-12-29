//! Build the visible, compact menus from the command menus. Copy enabled
//! states and shortcuts on demand; never share submenu ownership.
use super::*;
#[cfg(test)]
mod hover;
use crate::toolbar::icons::{icon, mix};
use windows::{
    Win32::UI::Controls::{MEASUREITEMSTRUCT, ODS_SELECTED, ODT_MENU},
    core::PCWSTR,
};

struct Item {
    title: String,
    key: String,
    disabled: bool,
    checked: bool,
}
thread_local! { static ITEMS:RefCell<Vec<Item>>=const {RefCell::new(Vec::new())}; }

pub(super) fn message(window: HWND, msg: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
    if w.0 != 0 || l.0 == 0 || !matches!(msg, WM_MEASUREITEM | WM_DRAWITEM) {
        return None;
    }
    unsafe {
        let dpi = GetDpiForWindow(window).max(96) as i32;
        let px = |n: i32| (n * dpi + 48) / 96;
        if msg == WM_MEASUREITEM {
            let item = &mut *(l.0 as *mut MEASUREITEMSTRUCT);
            if item.CtlType != ODT_MENU {
                return None;
            }
            return ITEMS.with_borrow(|items| {
                let value = items.get(item.itemData.checked_sub(1)?)?;
                let mut bounds = RECT::default();
                GetClientRect(window, &mut bounds).ok()?;
                item.itemHeight = px(if value.title.is_empty() { 9 } else { 28 }) as u32;
                let nominal =
                    (value.title.chars().count() as i32 * 12 + value.key.len() as i32 * 7 + 42)
                        .clamp(191, 340);
                item.itemWidth = px(nominal).min(bounds.right - px(40)).max(px(155)) as u32;
                Some(LRESULT(1))
            });
        }
        let item = &*(l.0 as *const DRAWITEMSTRUCT);
        if item.CtlType != ODT_MENU {
            return None;
        }
        ITEMS.with_borrow(|items| {
            let entry = items.get(item.itemData.checked_sub(1)?)?;
            let dc = item.hDC;
            let r = item.rcItem;
            let pal = ROW.with_borrow(|row| row.colors)?;
            let saved = SaveDC(dc);
            let fg = if entry.disabled {
                mix(pal.background, pal.secondary, 130)
            } else {
                pal.foreground
            };
            let selected = item.itemState.0 & ODS_SELECTED.0 != 0 && !entry.disabled;
            let bg = if selected {
                mix(pal.background, pal.accent, 31)
            } else {
                pal.background
            };
            draw::panel(dc, r, pal.background, 0, 0);
            if entry.title.is_empty() {
                let y = (r.top + r.bottom) / 2;
                draw::panel(
                    dc,
                    RECT {
                        top: y,
                        bottom: y + 1,
                        left: r.left + px(7),
                        right: r.right - px(7),
                    },
                    pal.separator,
                    0,
                    0,
                );
            } else {
                if selected {
                    draw::panel(
                        dc,
                        RECT {
                            left: r.left + px(3),
                            right: r.right - px(3),
                            ..r
                        },
                        bg,
                        bg,
                        px(5),
                    );
                }
                if let Ok(bar) = GetDlgItem(Some(window), BAR.into()) {
                    SelectObject(
                        dc,
                        HGDIOBJ(SendMessageW(bar, WM_GETFONT, None, None).0 as _),
                    );
                }
                let bounds = RECT {
                    left: r.left + px(24),
                    right: r.right - px(17),
                    ..r
                };
                if entry.checked {
                    let middle = (r.top + r.bottom) / 2;
                    icon(
                        dc,
                        "check",
                        RECT {
                            left: r.left + px(6),
                            right: r.left + px(20),
                            top: middle - px(7),
                            bottom: middle + px(7),
                        },
                        bg,
                        pal.accent,
                    );
                }
                let reserve = if entry.key.is_empty() {
                    0
                } else {
                    px((entry.key.chars().count() as i32 * 8 + 6).min(105))
                };
                draw::label(
                    dc,
                    RECT {
                        right: bounds.right - reserve,
                        ..bounds
                    },
                    &entry.title,
                    fg,
                    DT_LEFT,
                );
                if !entry.key.is_empty() {
                    draw::label(dc, bounds, &entry.key, pal.secondary, DT_RIGHT);
                }
            }
            let _ = RestoreDC(dc, saved);
            Some(LRESULT(1))
        })
    }
}

struct Popup(HMENU);
impl Popup {
    fn track(&self, window: HWND, at: POINT) -> usize {
        let id = unsafe {
            TrackPopupMenu(
                self.0,
                TPM_RETURNCMD | TPM_NONOTIFY,
                at.x,
                at.y,
                None,
                window,
                None,
            )
            .0 as usize
        };
        ITEMS.with_borrow_mut(Vec::clear);
        id
    }
    fn new() -> Result<Self> {
        unsafe { CreatePopupMenu().map(Self) }
    }
    fn add(
        &self,
        title: &str,
        command: usize,
        branch: bool,
        checked: bool,
        disabled: bool,
    ) -> Result<()> {
        let (name, key) = title.split_once('\t').unwrap_or((title, ""));
        let index = ITEMS.with_borrow_mut(|items| {
            items.push(Item {
                title: name.replace("&&", "&"),
                key: key.into(),
                checked,
                disabled,
            });
            items.len()
        });
        let mut flags = MF_OWNERDRAW;
        if branch {
            flags |= MF_POPUP
        }
        if disabled || title.is_empty() {
            flags |= MF_GRAYED
        }
        // Owner-drawn items store an integer index in dwItemData, never a
        // borrowed string pointer.
        unsafe { AppendMenuW(self.0, flags, command, PCWSTR(index as _)) }
    }
    fn cmd(&self, title: &str, cmd: u16, checked: bool, disabled: bool) -> Result<()> {
        self.add(title, cmd.into(), false, checked, disabled)
    }
    fn line(&self) -> Result<()> {
        self.cmd("", 0, false, true)
    }
    fn branch(&self, title: &str, other: Popup, disabled: bool) -> Result<()> {
        self.add(title, other.0.0 as usize, true, false, disabled)?;
        std::mem::forget(other);
        Ok(())
    }
    fn copy(&self, source: HMENU) -> Result<()> {
        unsafe {
            for index in 0..GetMenuItemCount(Some(source)) {
                let mut label = [0u16; 512];
                let len = GetMenuStringW(source, index as u32, Some(&mut label), MF_BYPOSITION);
                let name = String::from_utf16_lossy(&label[..len.max(0) as usize]);
                let state = GetMenuState(source, index as u32, MF_BYPOSITION);
                let disabled = state & (MF_GRAYED | MF_DISABLED).0 != 0;
                let sub = GetSubMenu(source, index);
                if !sub.is_invalid() {
                    let child = Popup::new()?;
                    child.copy(sub)?;
                    self.branch(&name, child, disabled)?;
                } else {
                    let id = GetMenuItemID(source, index) as u16;
                    self.cmd(
                        &name,
                        id,
                        state & MF_CHECKED.0 != 0,
                        disabled || !settings::available_choice(id),
                    )?;
                }
            }
        }
        Ok(())
    }
    fn branch_copy(&self, host: &Host, index: i32, title: &str, disabled: bool) -> Result<()> {
        let child = Self::new()?;
        child.copy(unsafe { GetSubMenu(host.menu, index) })?;
        self.branch(title, child, disabled)
    }
    fn append_command(&self, host: &Host, label: &str, id: u16) -> Result<()> {
        let state = unsafe { GetMenuState(host.menu, id.into(), MF_BYCOMMAND) };
        self.cmd(
            label,
            id,
            state & MF_CHECKED.0 != 0,
            state & (MF_GRAYED | MF_DISABLED).0 != 0,
        )
    }
    fn populate(&self, host: &Host, index: i32) -> Result<()> {
        let open = host.view.is_some();
        match index {
            0 => {
                self.cmd("首页", HOME, false, !open)?;
                self.cmd("新建\tCtrl+N", NEW, false, false)?;
                self.cmd("打开文件\tCtrl+O", OPEN, false, false)?;
                let recent = Self::new()?;
                recent.copy(unsafe { GetSubMenu(GetSubMenu(host.menu, 0), RECENT_INDEX) })?;
                self.branch("打开最近", recent, host.recent.paths.is_empty())?;
                self.cmd("打开文件夹\tCtrl+Shift+O", navigation::FOLDER, false, false)?;
                self.line()?;
                self.cmd("保存\tCtrl+S", SAVE, false, !open)?;
                self.cmd("在文档中查找\tCtrl+F", FIND, false, !open)?;
                self.cmd("复制全文 .md 源码", SOURCE, false, !open)?;
                let export = Self::new()?;
                export.cmd("Markdown (.md)", export::MARKDOWN, false, !open)?;
                export.cmd("HTML (.html)", export::HTML, false, !open)?;
                export.cmd("PDF", export::PDF, false, !open)?;
                self.branch("导出", export, !open)?;
                self.line()?;
                self.cmd("另存为副本…\tCtrl+Shift+S", SAVE_COPY, false, !open)?;
                self.cmd("恢复未保存的文档…", RECOVER, false, false)?;
                self.branch_copy(host, 4, "打开的文档", host.tabs.is_empty())?;
                self.cmd("关闭窗口\tCtrl+Shift+W", CLOSE, false, false)?;
            }
            2 => {
                self.cmd(
                    &format!(
                        "主题风格\t{} · {}",
                        host.navigation.style_name(),
                        host.prefs.theme.name()
                    ),
                    navigation::PAINT,
                    host.navigation.style,
                    false,
                )?;
                self.cmd("自定义文档样式…", text::CUSTOM_STYLE, false, false)?;
                let theme = Self::new()?;
                for (mode, name) in [
                    (navigation::LIGHT_MODE, "浅色"),
                    (navigation::DARK_MODE, "深色"),
                    (navigation::SYSTEM_MODE, "跟随系统"),
                ] {
                    theme.cmd(name, mode, host.navigation.mode() == mode, false)?;
                }
                self.branch(
                    &format!(
                        "明暗主题\t{}",
                        match host.navigation.mode() {
                            navigation::LIGHT_MODE => "浅色",
                            navigation::DARK_MODE => "深色",
                            _ => "跟随系统",
                        }
                    ),
                    theme,
                    false,
                )?;
                self.line()?;
                let view = unsafe { GetSubMenu(host.menu, 2) };
                let group = |title: &str, index: i32| -> Result<()> {
                    let child = Self::new()?;
                    child.copy(unsafe { GetSubMenu(view, index) })?;
                    self.branch(title, child, host.focused && index == 17)
                };
                let width = if host.prefs.width == 0 {
                    "全宽".into()
                } else {
                    format!("{} px", host.prefs.width)
                };
                group(&format!("正文宽度\t{width}"), WIDTH_INDEX)?;
                self.cmd(
                    if text::paper() {
                        "纸张模式\t开启"
                    } else {
                        "纸张模式\t关闭"
                    },
                    text::PAPER,
                    false,
                    false,
                )?;
                self.line()?;
                let toggle = |label: &str, id: u16, on: &str, off: &str| -> Result<()> {
                    let state = unsafe { GetMenuState(host.menu, id.into(), MF_BYCOMMAND) };
                    self.cmd(
                        &format!(
                            "{label}\t{}",
                            if state & MF_CHECKED.0 != 0 { on } else { off }
                        ),
                        id,
                        false,
                        state & (MF_GRAYED | MF_DISABLED).0 != 0,
                    )
                };
                toggle("文档树侧栏", navigation::TREE, "显示中", "已隐藏")?;
                self.branch_copy(host, 3, "右侧大纲", !open)?;
                group("编辑工具栏", 17)?;
                toggle("字数胶囊", dock::HIDE_STATUS, "开启", "关闭")?;
                toggle("文档属性", dock::PIN_HEADER, "文档顶部", "状态胶囊")?;
                self.append_command(host, "文档状态与属性", dock::STATUS)?;
                self.line()?;
                self.cmd("专注模式\tF11", FOCUS, host.focused, !open)?;
                self.cmd("返回首页\tCtrl+Shift+H", HOME, false, !open)?;
            }
            8 => {
                self.append_command(host, "即时模式（所见即所得）", INSTANT)?;
                self.append_command(host, "源码模式（.md 纯文本）", RAW)?;
                self.line()?;
                self.branch_copy(host, 1, "编辑", !open)?;
                self.branch_copy(
                    host,
                    5,
                    "格式",
                    !host.view.as_ref().is_some_and(|v| v.editable),
                )?;
            }
            9 => {
                for (i, label) in ["工具 Dock", "状态胶囊", "大纲视图"]
                    .into_iter()
                    .enumerate()
                {
                    self.cmd(label, 400 + i as u16, host.navigation.components[i], false)?;
                }
            }
            10..=14 => {
                let row = (index - 10) as usize;
                for (i, &label) in BODY_OPTIONS[row].iter().enumerate() {
                    let enabled = available(row, i);
                    let name = if enabled {
                        label.to_string()
                    } else {
                        format!("{label}\t未安装")
                    };
                    self.cmd(
                        &name,
                        settings::choice(row, i),
                        i == host.prefs.body.index(row),
                        !enabled,
                    )?;
                }
            }
            _ => self.copy(unsafe { GetSubMenu(host.menu, index) })?,
        }
        Ok(())
    }
}
impl Drop for Popup {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyMenu(self.0);
        }
    }
}

pub(in crate::host) fn context_menu(
    window: HWND,
    at: POINT,
    rows: &[(&str, u16, bool)],
) -> Result<u16> {
    ITEMS.with_borrow_mut(Vec::clear);
    let popup = Popup::new()?;
    for &(name, id, disabled) in rows {
        if name.is_empty() {
            popup.line()?;
        } else {
            popup.cmd(name, id, false, disabled)?;
        }
    }
    Ok(popup.track(window, at) as u16)
}

pub(super) fn show(host: &Host, index: i32, at: POINT) -> Result<u16> {
    ITEMS.with_borrow_mut(Vec::clear);
    let popup = Popup::new()?;
    popup.populate(host, index)?;
    #[cfg(test)]
    if let Some((window, row, anchor, choice)) = TYPE_PROBE.take() {
        assert_eq!(host.window, window);
        assert_eq!(index, 10 + row as i32);
        assert_eq!((at.x, at.y), (anchor.x, anchor.y));
        let labels = BODY_OPTIONS[row];
        assert_eq!(
            unsafe { GetMenuItemCount(Some(popup.0)) } as usize,
            labels.len()
        );
        let entries = ITEMS.take();
        assert_eq!(entries.len(), labels.len());
        for (i, entry) in entries.iter().enumerate() {
            let id = unsafe { GetMenuItemID(popup.0, i as i32) };
            assert_eq!(id, u32::from(settings::choice(row, i)));
            assert_eq!(entry.title, labels[i]);
            assert_eq!(entry.checked, i == host.prefs.body.index(row));
            assert_eq!(entry.disabled, !available(row, i));
        }
        return Ok(choice.map_or(0, |i| {
            assert!(!entries[i].disabled);
            unsafe { GetMenuItemID(popup.0, i as i32) as u16 }
        }));
    }
    let owners = if index == 0 {
        drafts::owners(host.window)
    } else {
        Vec::new()
    };
    const DRAFT: usize = 1 << 16;
    if !owners.is_empty() {
        let list = Popup::new()?;
        for (index, owner) in owners.iter().enumerate() {
            list.add(&owner.label(), DRAFT + index, false, false, false)?;
        }
        popup.branch("其他窗口的草稿", list, false)?;
    }
    let id = popup.track(host.window, at);
    if let Some(owner) = id.checked_sub(DRAFT).and_then(|n| owners.get(n)) {
        owner.activate()?;
        return Ok(0);
    }
    Ok(id as u16)
}

// Only the single explicitly armed typography command replaces TrackPopupMenu.
// Its native menu, item metadata, anchor and returned command remain real.
#[cfg(test)]
type TypeProbe = (HWND, usize, POINT, Option<usize>);
#[cfg(test)]
thread_local! { static TYPE_PROBE:Cell<Option<TypeProbe>> = const {Cell::new(None)}; }
#[cfg(test)]
impl Host {
    pub(in crate::host) fn probe_type_menu(
        &mut self,
        id: u16,
        row: usize,
        anchor: POINT,
        choice: Option<usize>,
    ) -> Result<()> {
        assert!(
            TYPE_PROBE
                .replace(Some((self.window, row, anchor, choice)))
                .is_none()
        );
        let result = self.command(id, 0);
        let pending = TYPE_PROBE.take();
        result?;
        assert!(pending.is_none(), "font command never built its dropdown");
        Ok(())
    }
}

#[cfg(test)]
pub(super) fn check(host: &Host) -> Result<()> {
    for index in [0, 2, 4, 6, 7, 8, 9] {
        ITEMS.with_borrow_mut(Vec::clear);
        let popup = Popup::new()?;
        popup.populate(host, index)?;
        assert!(unsafe { GetMenuItemCount(Some(popup.0)) } > 0);
        let mut measured = MEASUREITEMSTRUCT {
            CtlType: ODT_MENU,
            itemData: 1,
            ..Default::default()
        };
        unsafe {
            SendMessageW(
                host.window,
                WM_MEASUREITEM,
                None,
                Some(LPARAM((&raw mut measured) as isize)),
            );
        }
        assert!(measured.itemHeight >= 28 && measured.itemWidth >= 155);
        if index == 0 {
            let targets = [export::MARKDOWN, export::HTML, export::PDF];
            // Check the actual submenu handles, not just the menu strings.
            let found = unsafe {
                (0..GetMenuItemCount(Some(popup.0))).any(|i| {
                    let sub = GetSubMenu(popup.0, i);
                    !sub.is_invalid()
                        && GetMenuItemCount(Some(sub)) == 3
                        && targets
                            .iter()
                            .enumerate()
                            .all(|(at, id)| GetMenuItemID(sub, at as i32) == u32::from(*id))
                })
            };
            assert!(found, "export formats should share a flyout");
        }
        if index == 2 {
            ITEMS.with_borrow(|items| {
                assert!(items.iter().any(|i| i.title.contains("760")));
                assert!(
                    items
                        .iter()
                        .any(|i| i.title.contains("悬浮") || i.title.contains("浮动")),
                    "toolbar commands missing"
                );
            });
        }
    }
    ITEMS.with_borrow_mut(Vec::clear);
    Ok(())
}
