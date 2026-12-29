//! Modeless, read-only table snapshot. The owner-data list view only asks
//! for visible cells. Sorting and filtering change row IDs, never Markdown.
use super::*;
use std::{cell::RefCell, rc::Rc};
use windows::Win32::{
    Graphics::{
        Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute},
        Gdi::*,
    },
    UI::Controls::*,
};

const REFRESH: usize = 1;
thread_local! {
    static ACTIVE:RefCell<Option<Rc<Sheet>>>=const{RefCell::new(None)};
}

struct Data {
    title: String,
    columns: Vec<String>,
    widths: Vec<u16>,
    align: Vec<u8>,
    rows: Vec<Vec<String>>,
}

impl Data {
    fn snapshot(doc: &ReadingDocument, index: usize) -> Result<Self> {
        let table = doc.elements.tables.get(index).ok_or_else(invalid)?;
        let start = table.range.start;
        let units: Vec<_> = doc
            .display
            .encode_utf16()
            .skip(start)
            .take(table.range.len())
            .collect();
        let mut chunks = table.cells.chunks_exact(table.columns).map(|line| {
            line.iter()
                .map(|range| {
                    // Each display cell includes its terminating tab or newline.
                    let end = range.end.checked_sub(start + 1)?;
                    let raw = units.get(range.start.checked_sub(start)?..end)?;
                    Some(
                        String::from_utf16(raw)
                            .ok()?
                            .replace(['\t', '\r', '\n'], " "),
                    )
                })
                .collect::<Option<Vec<_>>>()
        });
        let file = doc.path().file_name().unwrap_or_default().to_string_lossy();
        Ok(Self {
            title: format!("{file} · 表格 {} · 只读快照", index + 1),
            columns: chunks.next().flatten().ok_or_else(invalid)?,
            widths: table.widths.clone(),
            align: table.alignments.clone(),
            rows: chunks.collect::<Option<_>>().ok_or_else(invalid)?,
        })
    }

    fn visible(&self, filter: &str, sort: Option<(usize, bool)>) -> Vec<usize> {
        let needle = filter.trim().to_lowercase();
        let mut rows: Vec<_> = (0..self.rows.len())
            .filter(|&row| {
                needle.is_empty()
                    || self.rows[row]
                        .iter()
                        .any(|v| v.to_lowercase().contains(&needle))
            })
            .collect();
        if let Some((col, desc)) = sort.filter(|(c, _)| *c < self.columns.len()) {
            let keys: Vec<_> = self
                .rows
                .iter()
                .map(|line| line[col].to_lowercase())
                .collect();
            let number = |s: &str| s.parse::<f64>().ok().filter(|v| v.is_finite());
            rows.sort_by(|a, b| {
                let a = &keys[*a];
                let b = &keys[*b];
                let order = match (number(a), number(b)) {
                    (Some(x), Some(y)) => x.total_cmp(&y),
                    (Some(_), None) => std::cmp::Ordering::Less,
                    (None, Some(_)) => std::cmp::Ordering::Greater,
                    (None, None) => a.cmp(b),
                };
                if desc { order.reverse() } else { order }
            });
        }
        rows
    }
}

struct Sheet {
    window: HWND,
    filter: HWND,
    copy: HWND,
    list: HWND,
    data: Data,
    visible: RefCell<Vec<usize>>,
    sort: Cell<Option<(usize, bool)>>,
}

fn send(hwnd: HWND, msg: u32, a: usize, b: isize) -> isize {
    unsafe { SendMessageW(hwnd, msg, Some(WPARAM(a)), Some(LPARAM(b))).0 }
}

impl Sheet {
    fn layout(&self) {
        unsafe {
            let mut r = RECT::default();
            if GetClientRect(self.window, &mut r).is_err() {
                return;
            }
            let dpi = GetDpiForWindow(self.window) as i32;
            let px = |n| n * dpi / 96;
            let margin = px(10);
            let button = px(106).min(r.right / 2);
            let _ = MoveWindow(
                self.filter,
                margin,
                margin,
                (r.right - 3 * margin - button).max(1),
                px(27),
                true,
            );
            let _ = MoveWindow(
                self.copy,
                r.right - margin - button,
                margin,
                button,
                px(27),
                true,
            );
            let _ = MoveWindow(
                self.list,
                0,
                px(47),
                r.right,
                (r.bottom - px(47)).max(1),
                true,
            );
        }
    }

    fn column(&self, i: usize, init: bool) {
        let mut name = self.data.columns[i].clone();
        if let Some((c, desc)) = self.sort.get()
            && c == i
        {
            name.push_str(if desc { "  ▼" } else { "  ▲" });
        }
        let mut label: Vec<_> = name.encode_utf16().chain([0]).collect();
        let mut col = LVCOLUMNW {
            mask: LVCF_TEXT,
            pszText: PWSTR(label.as_mut_ptr()),
            ..Default::default()
        };
        if init {
            let width = match self.data.widths[i] {
                0 => 176,
                w => w,
            };
            col.mask |= LVCF_WIDTH | LVCF_SUBITEM | LVCF_FMT;
            col.iSubItem = i as i32;
            col.cx = width as i32 * unsafe { GetDpiForWindow(self.window) } as i32 / 96;
            col.fmt = match self.data.align[i] {
                1 => LVCFMT_CENTER,
                2 => LVCFMT_RIGHT,
                _ => LVCFMT_LEFT,
            };
        }
        send(
            self.list,
            if init {
                LVM_INSERTCOLUMNW
            } else {
                LVM_SETCOLUMNW
            },
            i,
            (&raw const col) as isize,
        );
    }

    fn refresh(&self) {
        let query = unsafe {
            let mut text = vec![0; GetWindowTextLengthW(self.filter) as usize + 1];
            let n = GetWindowTextW(self.filter, &mut text) as usize;
            String::from_utf16_lossy(&text[..n])
        };
        let order = self.data.visible(&query, self.sort.get());
        let count = order.len();
        self.select_all(false);
        self.visible.replace(order);
        send(self.list, LVM_SETITEMCOUNT, count, 0);
        let title = format!("{} · {count}/{} 行", self.data.title, self.data.rows.len());
        unsafe {
            let _ = SetWindowTextW(self.window, &HSTRING::from(title));
            let _ = InvalidateRect(Some(self.list), None, false);
        }
    }

    fn sort_column(&self, col: usize) {
        if col >= self.data.columns.len() {
            return;
        }
        let current = self.sort.get();
        self.sort.set(match current {
            Some((i, false)) if i == col => Some((col, true)),
            Some((i, true)) if i == col => None,
            _ => Some((col, false)),
        });
        if let Some((old, _)) = current
            && old != col
        {
            self.column(old, false);
        }
        self.column(col, false);
        self.refresh();
    }

    fn select_all(&self, all: bool) {
        let item = LVITEMW {
            stateMask: LVIS_SELECTED,
            state: if all {
                LVIS_SELECTED
            } else {
                Default::default()
            },
            ..Default::default()
        };
        send(
            self.list,
            LVM_SETITEMSTATE,
            usize::MAX,
            (&raw const item) as isize,
        );
    }

    fn selected(&self) -> String {
        let mut index = -1isize;
        let mut lines = vec![];
        loop {
            index = send(
                self.list,
                LVM_GETNEXTITEM,
                index as usize,
                LVNI_SELECTED as isize,
            );
            if index < 0 {
                break;
            }
            let Some(&row) = self.visible.borrow().get(index as usize) else {
                break;
            };
            lines.push(self.data.rows[row].join("\t"));
        }
        // With no selection, copy the visible result including the header.
        if lines.is_empty() {
            lines.push(self.data.columns.join("\t"));
            lines.extend(
                self.visible
                    .borrow()
                    .iter()
                    .map(|&row| self.data.rows[row].join("\t")),
            );
        }
        lines.join("\r\n")
    }

    fn copy_text(&self) {
        if let Err(e) = text::copy_source(self.window, &self.selected()) {
            alert(Some(self.window), &e.to_string());
        }
    }

    fn display(&self, item: &LVITEMW) {
        if !item.mask.contains(LVIF_TEXT) || item.pszText.is_null() || item.cchTextMax <= 0 {
            return;
        }
        let visible = self.visible.borrow();
        let text = visible
            .get(item.iItem as usize)
            .and_then(|&r| self.data.rows[r].get(item.iSubItem as usize))
            .map_or("", String::as_str);
        let cap = item.cchTextMax as usize;
        let mut len = 0;
        for ch in text.chars() {
            let mut pair = [0u16; 2];
            let encoded = ch.encode_utf16(&mut pair);
            if len + encoded.len() >= cap {
                break;
            }
            unsafe {
                item.pszText
                    .0
                    .add(len)
                    .copy_from_nonoverlapping(encoded.as_ptr(), encoded.len());
            }
            len += encoded.len();
        }
        unsafe {
            item.pszText.0.add(len).write(0);
        }
    }
}

unsafe extern "system" fn procedure(window: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        if msg == WM_NOTIFYFORMAT {
            return LRESULT(NFR_UNICODE as isize);
        }
        let current = ACTIVE.with_borrow(Clone::clone);
        let Some(v) = current.filter(|v| v.window == window) else {
            return DefWindowProcW(window, msg, wp, lp);
        };
        match msg {
            WM_SIZE => v.layout(),
            WM_DPICHANGED if lp.0 != 0 => {
                let r = *(lp.0 as *const RECT);
                let _ = SetWindowPos(
                    window,
                    None,
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    SWP_NOACTIVATE | SWP_NOZORDER,
                );
                v.layout();
            }
            WM_COMMAND if lp.0 == v.copy.0 as isize && wp.0 >> 16 == BN_CLICKED as usize => {
                v.copy_text()
            }
            WM_COMMAND if lp.0 == v.filter.0 as isize && wp.0 >> 16 == EN_CHANGE as usize => {
                SetTimer(Some(window), REFRESH, 100, None);
            }
            WM_TIMER if wp.0 == REFRESH => {
                let _ = KillTimer(Some(window), REFRESH);
                v.refresh();
            }
            WM_NOTIFY if lp.0 != 0 => {
                let header = (lp.0 as *const NMHDR).read_unaligned();
                if header.hwndFrom == v.list {
                    if header.code == LVN_GETDISPINFOW {
                        let info = (lp.0 as *const NMLVDISPINFOW).read_unaligned();
                        v.display(&info.item);
                    } else if header.code == LVN_COLUMNCLICK {
                        let info = (lp.0 as *const NMLISTVIEW).read_unaligned();
                        v.sort_column(info.iSubItem as usize);
                    }
                }
            }
            WM_NCDESTROY => {
                ACTIVE.set(None);
                return DefWindowProcW(window, msg, wp, lp);
            }
            _ => return DefWindowProcW(window, msg, wp, lp),
        }
        LRESULT(0)
    }
}

fn create(owner: HWND, data: Data, prefs: Preferences) -> Result<Rc<Sheet>> {
    unsafe {
        InitCommonControlsEx(&INITCOMMONCONTROLSEX {
            dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_LISTVIEW_CLASSES,
        })
        .ok()?;
        let class = w!("JustMDTableSnapshot");
        let instance = HINSTANCE(GetModuleHandleW(None)?.0);
        if GetClassInfoW(Some(instance), class, &mut WNDCLASSW::default()).is_err() {
            let wc = WNDCLASSW {
                lpfnWndProc: Some(procedure),
                hInstance: instance,
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                hbrBackground: GetSysColorBrush(COLOR_WINDOW),
                lpszClassName: class,
                ..Default::default()
            };
            if RegisterClassW(&wc) == 0 {
                return Err(Error::from_thread());
            }
        }
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        GetMonitorInfoW(
            MonitorFromWindow(owner, MONITOR_DEFAULTTONEAREST),
            &mut info,
        )
        .ok()?;
        let work = info.rcWork;
        let dpi = GetDpiForWindow(owner) as i32;
        let width = (880 * dpi / 96).min(work.right - work.left);
        let height = (520 * dpi / 96).min(work.bottom - work.top);
        let window = CreateWindowExW(
            WS_EX_CONTROLPARENT,
            class,
            &HSTRING::from(&data.title),
            WS_OVERLAPPEDWINDOW & !WS_MINIMIZEBOX,
            work.left + (work.right - work.left - width) / 2,
            work.top + (work.bottom - work.top - height) / 2,
            width,
            height,
            Some(owner),
            None,
            Some(instance),
            None,
        )?;
        let construct = || -> Result<Rc<Sheet>> {
            let child = |class, label, style| {
                CreateWindowExW(
                    WINDOW_EX_STYLE::default(),
                    class,
                    label,
                    WS_CHILD | WS_TABSTOP | WS_VISIBLE | style,
                    0,
                    0,
                    1,
                    1,
                    Some(window),
                    None,
                    Some(instance),
                    None,
                )
            };
            let filter = child(
                w!("EDIT"),
                w!(""),
                WS_BORDER | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
            )?;
            let copy = child(w!("BUTTON"), w!("复制行"), WINDOW_STYLE::default())?;
            let list = child(
                WC_LISTVIEWW,
                w!(""),
                WINDOW_STYLE(LVS_REPORT | LVS_OWNERDATA | LVS_SHOWSELALWAYS)
                    | WS_HSCROLL
                    | WS_VSCROLL,
            )?;
            if !SetWindowSubclass(filter, Some(input_proc), 3, 0).as_bool() {
                return Err(Error::from_thread());
            }
            send(filter, EM_LIMITTEXT, 2048, 0);
            send(
                filter,
                EM_SETCUEBANNER,
                1,
                w!("筛选当前表格 · 点击表头排序").as_ptr() as isize,
            );
            for child in [filter, copy, list] {
                send(
                    child,
                    WM_SETFONT,
                    GetStockObject(DEFAULT_GUI_FONT).0 as usize,
                    0,
                );
            }
            let style = LVS_EX_FULLROWSELECT | LVS_EX_DOUBLEBUFFER;
            send(
                list,
                LVM_SETEXTENDEDLISTVIEWSTYLE,
                style as usize,
                style as isize,
            );
            let dark = prefs.theme.is_dark(prefs.system_dark());
            let flag = i32::from(dark);
            let _ = DwmSetWindowAttribute(
                window,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                (&raw const flag).cast(),
                4,
            );
            let palette = prefs.theme.palette(prefs.system_dark());
            for (msg, color) in [
                (LVM_SETBKCOLOR, palette.background),
                (LVM_SETTEXTBKCOLOR, palette.background),
                (LVM_SETTEXTCOLOR, palette.foreground),
            ] {
                send(list, msg, 0, text::bgr(color).0 as isize);
            }
            let v = Rc::new(Sheet {
                window,
                filter,
                copy,
                list,
                data,
                visible: RefCell::new(Vec::new()),
                sort: Cell::new(None),
            });
            for i in 0..v.data.columns.len() {
                v.column(i, true);
            }
            Ok(v)
        };
        let v = match construct() {
            Ok(v) => v,
            Err(e) => {
                let _ = DestroyWindow(window);
                return Err(e);
            }
        };
        if let Some(prev) = ACTIVE.with_borrow(Clone::clone) {
            let _ = DestroyWindow(prev.window);
        }
        ACTIVE.set(Some(v.clone()));
        v.layout();
        v.refresh();
        Ok(v)
    }
}

pub(super) fn open(host: &Host, clicked: Option<usize>) -> Result<bool> {
    let (Some(view), Some(base)) = (&host.view, host.reader.current()) else {
        return Ok(false);
    };
    if view.composing() || host.dock.comparing {
        return Ok(false);
    }
    // Project an isolated copy for unsaved editor changes. Opening a viewer
    // never mutates the live draft, the selected path or the undo queue.
    let edited = if view.editable {
        Draft::default()
            .project(base, &view.content()?)
            .map_err(|s| Error::new(E_FAIL, s))?
    } else {
        None
    };
    let doc = edited.as_ref().unwrap_or(base);
    let pos = clicked.unwrap_or_else(|| {
        if edited.is_some() {
            crate::offsets::Offsets::encode(doc, true)
                .0
                .display(doc, view.selection().start)
        } else {
            view.display_position(doc)
        }
    });
    let all = &doc.elements.tables;
    let target = all.iter().position(|t| t.range.contains(&pos));
    let index = match target {
        Some(i) => i,
        None if clicked.is_some() => return Ok(false),
        None if all.len() == 1 => 0,
        None if all.is_empty() => return Err(Error::new(E_FAIL, "当前文档没有可查看的表格。")),
        None => {
            let choices = all
                .iter()
                .enumerate()
                .map(|(i, t)| {
                    (
                        format!(
                            "表格 {} · {} 列 · {} 行",
                            i + 1,
                            t.columns,
                            t.cells.len() / t.columns - 1
                        ),
                        false,
                    )
                })
                .collect::<Vec<_>>();
            let Some(i) = choose(host.window, &choices)? else {
                return Ok(true);
            };
            i
        }
    };
    let sheet = create(host.window, Data::snapshot(doc, index)?, host.prefs)?;
    unsafe {
        let _ = ShowWindow(sheet.window, SW_SHOW);
        let _ = SetForegroundWindow(sheet.window);
        let _ = SetFocus(Some(sheet.list));
    }
    Ok(true)
}

pub(super) fn dispatch(msg: &MSG) -> bool {
    let Some(v) = ACTIVE.with_borrow(Clone::clone) else {
        return false;
    };
    unsafe {
        if msg.hwnd != v.window && !IsChild(v.window, msg.hwnd).as_bool() {
            return false;
        }
        if msg.message == WM_KEYDOWN && GetWindowLongPtrW(v.filter, GWLP_USERDATA) == 0 {
            let ctrl = GetKeyState(VK_CONTROL.0 as i32) < 0 && GetKeyState(VK_MENU.0 as i32) >= 0;
            match VIRTUAL_KEY(msg.wParam.0 as u16) {
                VK_ESCAPE => {
                    let _ = DestroyWindow(v.window);
                    return true;
                }
                VK_F if ctrl => {
                    let _ = SetFocus(Some(v.filter));
                    send(v.filter, EM_SETSEL, 0, -1);
                    return true;
                }
                VK_C if ctrl && msg.hwnd == v.list => {
                    v.copy_text();
                    return true;
                }
                VK_A if ctrl && msg.hwnd == v.list => {
                    v.select_all(true);
                    return true;
                }
                VK_A if ctrl && msg.hwnd == v.filter => {
                    send(v.filter, EM_SETSEL, 0, -1);
                    return true;
                }
                VK_RETURN if msg.hwnd == v.filter => {
                    v.refresh();
                    let _ = SetFocus(Some(v.list));
                    return true;
                }
                VK_TAB if IsDialogMessageW(v.window, msg).as_bool() => return true,
                _ => {}
            }
        }
        let _ = TranslateMessage(msg);
        DispatchMessageW(msg);
        true
    }
}

#[cfg(test)]
pub(super) fn check(host: &Host) -> Result<()> {
    let doc = host.reader.current().unwrap();
    let table = Data::snapshot(doc, 0)?;
    assert_eq!(table.columns, ["观测站", "进度", "样本", "日期", "换算"]);
    assert_eq!(table.rows.len(), 4);
    let v = create(host.window, table, host.prefs)?;
    unsafe {
        assert!(!IsWindowVisible(v.window).as_bool());
        MoveWindow(v.window, 0, 0, 390, 320, false)?;
        let mut client = RECT::default();
        GetClientRect(v.list, &mut client)?;
        let total = (0..5)
            .map(|c| send(v.list, LVM_GETCOLUMNWIDTH, c, 0))
            .sum::<isize>();
        assert!(total > client.right as isize);
        assert_eq!(send(v.list, LVM_GETITEMCOUNT, 0, 0), 4);
        assert_ne!(send(v.list, LVM_SCROLL, 110, 0), 0);
        let mut horizontal = SCROLLINFO {
            cbSize: size_of::<SCROLLINFO>() as u32,
            fMask: SIF_POS,
            ..Default::default()
        };
        GetScrollInfo(v.list, SB_HORZ, &mut horizontal)?;
        assert!(horizontal.nPos > 0);
        SetWindowTextW(v.filter, w!("海水"))?;
        send(v.window, WM_TIMER, REFRESH, 0);
        assert_eq!(send(v.list, LVM_GETITEMCOUNT, 0, 0), 3);
        let mut click = NMLISTVIEW::default();
        click.hdr.hwndFrom = v.list;
        click.hdr.code = LVN_COLUMNCLICK;
        click.iSubItem = 3;
        let sort = || send(v.window, WM_NOTIFY, 0, (&raw const click) as isize);
        sort();
        assert_eq!(&*v.visible.borrow(), &[3, 0, 2]);
        let mut buf = [0u16; 12];
        let mut info = NMLVDISPINFOW::default();
        info.hdr.hwndFrom = v.list;
        info.hdr.code = LVN_GETDISPINFOW;
        info.item.iSubItem = 3;
        info.item.mask = LVIF_TEXT;
        info.item.pszText = PWSTR(buf.as_mut_ptr());
        info.item.cchTextMax = buf.len() as i32;
        send(v.window, WM_NOTIFY, 0, (&raw const info) as isize);
        assert_eq!(String::from_utf16(&buf[..10]).unwrap(), "2026-06-13");
        assert_eq!(v.selected().lines().count(), 4);
        v.select_all(true);
        let selected = v.selected();
        assert_eq!(selected.lines().count(), 3);
        assert!(selected.starts_with("西堤\t"));
        sort();
        assert_eq!(&*v.visible.borrow(), &[2, 0, 3]);
        sort();
        assert_eq!(&*v.visible.borrow(), &[0, 2, 3]);
        assert!(dispatch(&MSG {
            hwnd: v.list,
            message: WM_KEYDOWN,
            wParam: WPARAM(VK_ESCAPE.0 as usize),
            ..Default::default()
        }));
        assert!(!IsWindow(Some(v.window)).as_bool());
        assert!(ACTIVE.with_borrow(Option::is_none));
    }
    Ok(())
}
