//! Table commands apply to the active RichEdit Markdown, never stale preview
//! coordinates. The overlay edits a single value until Enter, Tab or blur;
//! Esc cancels it without adding a native undo record.
mod handles;
pub(super) mod selection;
mod viewer;
use super::*;
use justmd_native::{
    ColumnKind,
    table_edit::{self as grid, Action, Alignment},
};
use windows::Win32::{
    Graphics::Gdi::{
        ClientToScreen, CreateFontIndirectW, DC_BRUSH, DeleteObject, GetStockObject, HDC, HFONT,
        ScreenToClient, SetBkColor, SetDCBrushColor, SetTextColor,
    },
    System::{DataExchange::*, Memory::*, Ole::CF_UNICODETEXT, SystemInformation::GetLocalTime},
    UI::{
        Controls::{
            DATETIMEPICK_CLASSW, DTM_GETSYSTEMTIME, DTM_SETFORMATW, DTM_SETSYSTEMTIME,
            DTS_SHOWNONE, EM_LIMITTEXT, EM_SETCUEBANNER, EM_SETMARGINS, EM_SETSEL, GDT_NONE,
            GDT_VALID, ICC_DATE_CLASSES, INITCOMMONCONTROLSEX, InitCommonControlsEx,
        },
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
    },
};

const EDIT_CELL: u16 = 160;
pub(super) const COPY_CELLS: u16 = 161;
pub(super) const PASTE_CELLS: u16 = 162;
const VIEW_TABLE: u16 = 176;
pub(super) const INTERACTIVE: u16 = 177;
const WIDTH_CELL: u16 = 185;
const OPTIONS: u16 = 187;
const OPEN_URL: u16 = 188;
const CLEAR_VALUE: u16 = 189;
const FILTER_ROWS: u16 = 190;
const VIEW_ASC: u16 = 191;
const VIEW_DESC: u16 = 192;
const FILTER_TAGS: u16 = 193;
const TODAY: u16 = 194;
// RichEdit uses POINTL rather than the packed coordinates of an EDIT.
const POS_FROM_CHAR: u32 = WM_USER + 38;
const CHAR_FROM_POS: u32 = WM_USER + 39;

thread_local! {
    static CONFIG: Cell<Option<bool>>=const {Cell::new(None)};
    static INKS:Cell<Option<(HWND,u32,u32)>>=const{Cell::new(None)};
}

pub(super) fn interactive() -> bool {
    CONFIG.get().unwrap_or_else(|| {
        let value = registry::read(registry::KEY, w!("InteractiveTables")) == Some(1);
        CONFIG.set(Some(value));
        value
    })
}

fn checks(menu: HMENU, active: bool) {
    unsafe {
        let _ = CheckMenuItem(
            menu,
            INTERACTIVE.into(),
            if active { MF_CHECKED.0 } else { MF_UNCHECKED.0 },
        );
        for id in 178..=TODAY {
            let _ = EnableMenuItem(menu, id.into(), if active { MF_ENABLED } else { MF_GRAYED });
        }
    }
}

pub(super) fn install(edit: HMENU) -> Result<()> {
    unsafe {
        let menu = CreatePopupMenu()?;
        AppendMenuW(edit, MF_POPUP, menu.0 as usize, w!("表格"))?;
        for (id, label) in [
            (EDIT_CELL, "编辑单元格…\tF2"),
            (COPY_CELLS, "复制所选单元格"),
            (PASTE_CELLS, "粘贴到单元格"),
            (163, "在下方插入行"),
            (164, "删除当前行"),
            (165, "上移一行"),
            (166, "下移一行"),
            (167, "在右侧插入列"),
            (168, "删除当前列"),
            (169, "左移一列"),
            (170, "右移一列"),
            (171, "左对齐"),
            (172, "居中对齐"),
            (173, "右对齐"),
            (174, "下一格\tTab"),
            (175, "上一格\tShift+Tab"),
            (VIEW_TABLE, "在独立窗口查看表格…"),
            (INTERACTIVE, "启用交互表格编辑"),
            (FILTER_ROWS, "筛选并跳转…"),
            (VIEW_ASC, "临时升序查看…"),
            (VIEW_DESC, "临时降序查看…"),
            (178, "将正文行按此列升序排列"),
            (179, "将正文行按此列降序排列"),
            (180, "列类型 · 文本"),
            (181, "列类型 · 单选"),
            (182, "列类型 · 多选"),
            (183, "列类型 · 日期"),
            (184, "列类型 · 网址"),
            (WIDTH_CELL, "设置列宽（72–560 px）…"),
            (186, "恢复自动列宽"),
            (OPTIONS, "管理标签（逗号分隔）…"),
            (FILTER_TAGS, "搜索或添加标签…"),
            (TODAY, "日期设为今天（日历内按 T）"),
            (OPEN_URL, "打开当前网址"),
            (CLEAR_VALUE, "清空单元格"),
        ] {
            if matches!(id, 163 | 167 | 171 | 177 | 178 | 180 | 185) {
                AppendMenuW(menu, MF_SEPARATOR, 0, None)?;
            }
            AppendMenuW(menu, MF_STRING, id.into(), &HSTRING::from(label))?;
        }
        checks(menu, interactive());
        text::grid::extended(interactive());
    }
    Ok(())
}

pub(super) fn clipboard(owner: HWND) -> Result<String> {
    unsafe {
        OpenClipboard(Some(owner))?;
        let read = (|| {
            let memory = HGLOBAL(GetClipboardData(CF_UNICODETEXT.0.into())?.0);
            let length = GlobalSize(memory) / size_of::<u16>();
            if length == 0 || length > 16 * 1024 * 1024 + 1 {
                return Err(Error::new(E_FAIL, "剪贴板文字为空或超出可粘贴范围。"));
            }
            let ptr = GlobalLock(memory).cast::<u16>();
            if ptr.is_null() {
                return Err(Error::from_thread());
            }
            let units = std::slice::from_raw_parts(ptr, length);
            let result = units
                .iter()
                .position(|&u| u == 0)
                .and_then(|end| String::from_utf16(&units[..end]).ok());
            let _ = GlobalUnlock(memory);
            result.ok_or_else(|| Error::new(E_FAIL, "无法完整读取剪贴板文本。"))
        })();
        let _ = CloseClipboard();
        read
    }
}

fn invalid() -> Error {
    Error::new(
        E_FAIL,
        "当前表格操作无法安全执行，请检查选区、列名和 YAML 配置。",
    )
}

fn choose(window: HWND, items: &[(String, bool)]) -> Result<Option<usize>> {
    let mut point = POINT::default();
    unsafe {
        GetCursorPos(&mut point)?;
    }
    let mut start = 0;
    loop {
        let stop = items.len().min(start + 20);
        unsafe {
            let menu = CreatePopupMenu()?;
            let result: Result<usize> = (|| {
                if start > 0 {
                    AppendMenuW(menu, MF_STRING, 21, w!("上一页"))?;
                }
                if items.is_empty() {
                    AppendMenuW(menu, MF_STRING | MF_GRAYED, 1, w!("未找到匹配行"))?;
                }
                for (index, (label, checked)) in items[start..stop].iter().enumerate() {
                    let mut title = label.chars().take(96).collect::<String>();
                    if title.len() < label.len() {
                        title.push('…');
                    }
                    let flags = if *checked { MF_CHECKED } else { MF_UNCHECKED };
                    AppendMenuW(
                        menu,
                        MF_STRING | flags,
                        index + 1,
                        &HSTRING::from(title.replace('&', "&&")),
                    )?;
                }
                if stop < items.len() {
                    AppendMenuW(menu, MF_STRING, 22, w!("下一页"))?;
                }
                Ok(TrackPopupMenu(
                    menu,
                    TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON,
                    point.x,
                    point.y,
                    None,
                    window,
                    None,
                )
                .0 as usize)
            })();
            let _ = DestroyMenu(menu);
            match result? {
                21 => start = start.saturating_sub(20),
                22 => start = stop,
                n @ 1..=20 if start + n <= stop => return Ok(Some(start + n - 1)),
                _ => return Ok(None),
            }
        }
    }
}

fn browse(
    window: HWND,
    view: &text::View,
    source: &str,
    target: &grid::Cell,
    query: &str,
    sort: Option<bool>,
) -> Result<()> {
    let rows = grid::snapshot(
        source,
        target.table,
        query,
        sort.map(|desc| (target.column, desc)),
    )
    .ok_or_else(invalid)?;
    let items = rows
        .iter()
        .map(|(row, values)| {
            let label = format!("{row}    {}", values.join("  ·  "));
            (label, *row == target.row)
        })
        .collect::<Vec<_>>();
    if let Some(i) = choose(window, &items)? {
        let cell = grid::cell(source, target.table, rows[i].0, target.column)
            .or_else(|| grid::cell(source, target.table, rows[i].0, 0))
            .ok_or_else(invalid)?;
        text::grid::reveal(view.handle(), cell.range.start);
        view.select_match(cell.range);
    }
    Ok(())
}

// Tags are keyed by their Markdown value. The search box also creates a
// new tag; configuration and body edits are one native undo entry.
fn select_tag(
    window: HWND,
    view: &text::View,
    source: &str,
    target: &grid::Cell,
    search: Option<&str>,
) -> Result<bool> {
    let spec = grid::column(source, target.range.start).ok_or_else(invalid)?;
    if !matches!(spec.kind, ColumnKind::Single | ColumnKind::Multi) || target.row == 0 {
        return Err(Error::new(E_FAIL, "请先选择单选或多选列的正文单元格。"));
    }
    let query = search.unwrap_or_default().trim();
    let filter = query.to_lowercase();
    let mut selected = target
        .text
        .split(',')
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .collect::<Vec<_>>();
    let mut options = spec
        .options
        .iter()
        .map(String::as_str)
        .filter(|s| s.to_lowercase().contains(&filter))
        .collect::<Vec<_>>();
    for tag in &selected {
        if tag.to_lowercase().contains(&filter) && !options.contains(tag) {
            options.push(*tag);
        }
    }
    let mut items = options
        .iter()
        .map(|s| (s.to_string(), selected.contains(s)))
        .collect::<Vec<_>>();
    let direct = !query.is_empty() && (options.is_empty() || options.contains(&query));
    if !query.is_empty() && !options.contains(&query) {
        items.push((format!("新建「{query}」"), false));
        options.push(query);
    }
    items.push(("清空选择".into(), false));
    if search.is_none() {
        items.push(("搜索或新建标签…".into(), false));
    }
    let selected_index = if direct {
        options.iter().position(|item| *item == query)
    } else {
        choose(window, &items)?
    };
    let Some(i) = selected_index else {
        return Ok(false);
    };
    if view.content()? != source {
        return Err(Error::new(E_FAIL, "文档内容已改变，请重新选择标签。"));
    }
    if i > options.len() {
        return Ok(true);
    }
    if let Some(&tag) = options.get(i) {
        if let Some(index) = selected.iter().position(|s| *s == tag) {
            selected.remove(index);
        } else {
            if spec.kind == ColumnKind::Single {
                selected.clear();
            }
            selected.push(tag);
        }
    } else {
        selected.clear();
    }
    let op = Action::Choose(&selected.join(", "));
    view.apply_edit(grid::edit(source, target.range.start, op).ok_or_else(invalid)?)?;
    Ok(false)
}

fn date_value(input: HWND) -> Result<String> {
    let mut time = SYSTEMTIME::default();
    let state = unsafe {
        SendMessageW(
            input,
            DTM_GETSYSTEMTIME,
            None,
            Some(LPARAM((&raw mut time) as isize)),
        )
        .0 as u32
    };
    if state == GDT_NONE.0 {
        return Ok(String::new());
    }
    if state != GDT_VALID.0 {
        return Err(invalid());
    }
    Ok(date_string(time))
}

fn date_string(time: SYSTEMTIME) -> String {
    format!("{:04}-{:02}-{:02}", time.wYear, time.wMonth, time.wDay)
}

fn set_date(input: HWND, value: &str) -> Result<()> {
    let mut date = SYSTEMTIME::default();
    let state = if value.is_empty() {
        GDT_NONE
    } else {
        let s = grid::typed(ColumnKind::Date, value).ok_or_else(invalid)?;
        date.wYear = s[..4].parse().map_err(|_| invalid())?;
        date.wMonth = s[5..7].parse().map_err(|_| invalid())?;
        date.wDay = s[8..].parse().map_err(|_| invalid())?;
        GDT_VALID
    };
    unsafe {
        SendMessageW(
            input,
            DTM_SETFORMATW,
            None,
            Some(LPARAM(w!("yyyy-MM-dd").as_ptr() as isize)),
        );
        if SendMessageW(
            input,
            DTM_SETSYSTEMTIME,
            Some(WPARAM(state.0 as usize)),
            Some(LPARAM((&raw const date) as isize)),
        )
        .0 == 0
        {
            return Err(invalid());
        }
    }
    Ok(())
}

unsafe extern "system" fn input_colors(
    parent: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    unsafe {
        if msg == WM_CTLCOLOREDIT
            && l.0 as usize == id
            && let Some((input, ink, background)) = INKS.get()
            && input.0 as usize == id
        {
            let dc = HDC(w.0 as _);
            SetTextColor(dc, text::bgr(ink));
            SetBkColor(dc, text::bgr(background));
            SetDCBrushColor(dc, text::bgr(background));
            return LRESULT(GetStockObject(DC_BRUSH).0 as isize);
        }
        DefSubclassProc(parent, msg, w, l)
    }
}

unsafe extern "system" fn input_proc(
    hwnd: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    unsafe {
        match msg {
            WM_IME_STARTCOMPOSITION | WM_IME_ENDCOMPOSITION => {
                SetWindowLongPtrW(
                    hwnd,
                    GWLP_USERDATA,
                    isize::from(msg == WM_IME_STARTCOMPOSITION),
                );
            }
            WM_NCDESTROY => {
                let _ = RemoveWindowSubclass(hwnd, Some(input_proc), id);
            }
            _ => {}
        }
        DefSubclassProc(hwnd, msg, w, l)
    }
}

pub(super) struct Editor {
    window: HWND,
    input: HWND,
    control: HWND,
    source: String,
    target: grid::Cell,
    purpose: u16,
    kind: ColumnKind,
    calendar: bool,
    font: HFONT,
}

impl Drop for Editor {
    fn drop(&mut self) {
        unsafe {
            if !self.font.is_invalid() {
                let _ =
                    RemoveWindowSubclass(self.window, Some(input_colors), self.input.0 as usize);
                INKS.set(None);
                text::grid::editing(self.control, None);
            }
            let _ = DestroyWindow(self.input);
            if !self.font.is_invalid() {
                let _ = DeleteObject(self.font.into());
            }
        }
    }
}

impl Editor {
    fn open(
        window: HWND,
        view: &text::View,
        source: String,
        target: grid::Cell,
        purpose: u16,
        interactive: bool,
    ) -> Result<Self> {
        let at = target.range.start;
        let spec = if interactive {
            grid::column(&source, at).unwrap_or_default()
        } else {
            Default::default()
        };
        let initial = match purpose {
            WIDTH_CELL => spec.width.map(|v| v.to_string()).unwrap_or_default(),
            OPTIONS => spec.options.join(", "),
            FILTER_ROWS | FILTER_TAGS => String::new(),
            _ => target.text.clone(),
        };
        let kind = if target.row == 0 {
            ColumnKind::Text
        } else {
            spec.kind
        };
        let control = view.handle();
        text::grid::reveal(control, at);
        view.select_match(target.range.clone());
        unsafe {
            let mut point = POINTL::default();
            SendMessageW(
                control,
                POS_FROM_CHAR,
                Some(WPARAM((&raw mut point) as usize)),
                Some(LPARAM(at as isize)),
            );
            let bounds = text::grid::field(control, at);
            let inline = (purpose == EDIT_CELL && kind != ColumnKind::Date)
                .then(|| text::grid::input(control, at))
                .flatten();
            let mut point = bounds.map_or(
                POINT {
                    x: point.x,
                    y: point.y,
                },
                |r| POINT {
                    x: r.left + 4,
                    y: r.top + 5,
                },
            );
            if let Some(style) = &inline {
                point.x = style.rect.left;
                point.y = style.rect.top;
            }
            ClientToScreen(control, &mut point).ok()?;
            ScreenToClient(window, &mut point).ok()?;
            let mut rect = RECT::default();
            GetClientRect(window, &mut rect)?;
            let dpi = GetDpiForWindow(window) as i32;
            let width = bounds
                .filter(|_| purpose == EDIT_CELL && kind != ColumnKind::Date)
                .map_or(280 * dpi / 96, |r| (r.right - r.left).max(88 * dpi / 96))
                .min(rect.right.max(1));
            let height = (28 * dpi / 96).min(rect.bottom.max(1));
            let x = (point.x - 4).clamp(0, (rect.right - width).max(0));
            let y = (point.y - 3).clamp(0, (rect.bottom - height).max(0));
            let (x, y, width, height) = inline.as_ref().map_or((x, y, width, height), |s| {
                (
                    point.x,
                    point.y,
                    s.rect.right - s.rect.left,
                    s.rect.bottom - s.rect.top,
                )
            });
            let calendar = purpose == EDIT_CELL
                && kind == ColumnKind::Date
                && grid::typed(kind, &initial).is_some_and(|v| v.is_empty() || &v[..4] >= "1601")
                && InitCommonControlsEx(&INITCOMMONCONTROLSEX {
                    dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
                    dwICC: ICC_DATE_CLASSES,
                })
                .as_bool();
            let (class, style) = if calendar {
                (DATETIMEPICK_CLASSW, DTS_SHOWNONE)
            } else {
                let align = match inline.as_ref().map(|s| s.alignment) {
                    Some(Alignment::Right) => ES_RIGHT,
                    Some(Alignment::Center) => ES_CENTER,
                    _ => ES_LEFT,
                };
                (w!("EDIT"), (ES_AUTOHSCROLL | align) as u32)
            };
            let input = CreateWindowExW(
                if inline.is_some() {
                    WINDOW_EX_STYLE::default()
                } else {
                    WS_EX_CLIENTEDGE
                },
                class,
                &HSTRING::from(&initial),
                WS_CHILD | WINDOW_STYLE(style),
                x,
                y,
                width,
                height,
                Some(window),
                None,
                None,
                None,
            )?;
            let mut editor = Self {
                window,
                input,
                control,
                source,
                target,
                purpose,
                kind,
                calendar,
                font: HFONT::default(),
            };
            if !SetWindowSubclass(input, Some(input_proc), 1, 0).as_bool() {
                return Err(Error::from_thread());
            }
            if calendar {
                set_date(input, &initial)?;
            } else {
                if let Some(style) = inline {
                    editor.font = CreateFontIndirectW(&style.font);
                    if editor.font.is_invalid() {
                        return Err(Error::from_thread());
                    }
                    SetWindowSubclass(window, Some(input_colors), input.0 as usize, 0).ok()?;
                    INKS.set(Some((input, style.foreground, style.background)));
                    text::grid::editing(control, Some(at));
                    SendMessageW(
                        input,
                        WM_SETFONT,
                        Some(WPARAM(editor.font.0 as usize)),
                        None,
                    );
                    // EC_LEFTMARGIN | EC_RIGHTMARGIN with zero insets.
                    SendMessageW(input, EM_SETMARGINS, Some(WPARAM(3)), None);
                    SetWindowPos(
                        input,
                        Some(HWND_TOP),
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                    )?;
                }
                SendMessageW(input, EM_LIMITTEXT, Some(WPARAM(16 * 1024 * 1024)), None);
                SendMessageW(input, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
                let hint = match purpose {
                    FILTER_ROWS => w!("输入关键词，回车查看匹配行"),
                    FILTER_TAGS => w!("搜索标签，无匹配时按回车新建"),
                    WIDTH_CELL => w!("72–560 px，留空恢复自动列宽"),
                    OPTIONS => w!("以逗号分隔标签"),
                    _ => w!(""),
                };
                SendMessageW(
                    input,
                    EM_SETCUEBANNER,
                    Some(WPARAM(1)),
                    Some(LPARAM(hint.as_ptr() as isize)),
                );
            }
            let _ = ShowWindow(input, SW_SHOW);
            SetFocus(Some(input))?;
            Ok(editor)
        }
    }

    fn composing(&self) -> bool {
        unsafe { GetWindowLongPtrW(self.input, GWLP_USERDATA) != 0 }
    }

    fn commit(&self, view: &text::View, step: Option<Action>) -> Result<()> {
        if self.control != view.handle() || view.content()? != self.source {
            return Err(Error::new(
                E_FAIL,
                "文档内容已改变，不能覆盖。按 Esc 取消单元格编辑。",
            ));
        }
        let value = if self.calendar {
            date_value(self.input)?
        } else {
            unsafe {
                let mut buf = vec![0; GetWindowTextLengthW(self.input) as usize + 1];
                let n = GetWindowTextW(self.input, &mut buf) as usize;
                if n + 1 != buf.len() {
                    return Err(invalid());
                }
                String::from_utf16(&buf[..n]).map_err(|_| invalid())?
            }
        };
        let at = self.target.range.start;
        let options;
        let validated;
        let operation = match self.purpose {
            FILTER_ROWS => {
                return browse(self.window, view, &self.source, &self.target, &value, None);
            }
            FILTER_TAGS => {
                select_tag(self.window, view, &self.source, &self.target, Some(&value))?;
                return Ok(());
            }
            WIDTH_CELL => Action::Width(if value.trim().is_empty() {
                None
            } else {
                Some(
                    value
                        .trim()
                        .parse()
                        .map_err(|_| Error::new(E_FAIL, "请输入 72 到 560 的列宽。"))?,
                )
            }),
            OPTIONS => {
                options = value
                    .split([',', '，'])
                    .map(str::to_owned)
                    .collect::<Vec<_>>();
                Action::Options(&options)
            }
            _ if value == self.target.text => {
                if let Some(action) = step {
                    view.apply_edit(grid::edit(&self.source, at, action).ok_or_else(invalid)?)?;
                    text::grid::reveal(view.handle(), view.selection().start);
                }
                return Ok(());
            }
            _ => {
                validated = grid::typed(self.kind, &value).ok_or_else(|| {
                    Error::new(
                        E_FAIL,
                        match self.kind {
                            ColumnKind::Date => "日期格式应为 YYYY-MM-DD，可清空。",
                            ColumnKind::Url => "请填写有效的 http 或 https 网址。",
                            _ => "请检查单元格内容和标签数量。",
                        },
                    )
                })?;
                if matches!(self.kind, ColumnKind::Single | ColumnKind::Multi) {
                    Action::Choose(&validated)
                } else {
                    Action::Set(&validated)
                }
            }
        };
        let change = grid::edit(&self.source, at, operation).ok_or_else(invalid)?;
        let position = change.selection.start;
        view.apply_edit(change)?;
        if let Some(step) = step
            && let Some(nav) = grid::edit(&view.content()?, position, step)
        {
            view.apply_edit(nav)?;
            text::grid::reveal(view.handle(), view.selection().start);
        }
        Ok(())
    }
}

fn paste(view: &text::View, src: &str, at: usize, tsv: &str) -> Result<()> {
    let change = grid::edit(src, at, Action::Paste(tsv)).ok_or_else(invalid)?;
    view.apply_edit(change)
}

impl Host {
    fn finish_cell(&mut self, cancel: bool, step: Option<Action>) -> Result<()> {
        let Some(editor) = self.table_editor.as_ref() else {
            return Ok(());
        };
        if let Some(view) = &self.view {
            if !cancel {
                editor.commit(view, step)?;
            }
            unsafe {
                let _ = SetFocus(Some(view.handle()));
            }
        }
        self.table_editor = None;
        Ok(())
    }

    pub(super) fn table_command(&mut self, id: u16) -> Result<()> {
        if id == VIEW_TABLE {
            viewer::open(self, None)?;
            return Ok(());
        }
        if id == INTERACTIVE {
            let active = !interactive();
            CONFIG.set(Some(active));
            if !cfg!(test) {
                registry::write(w!("InteractiveTables"), active.into());
            }
            handles::configure(active);
            text::grid::extended(active);
            unsafe {
                let edit = GetSubMenu(self.menu, 1);
                for i in 0..GetMenuItemCount(Some(edit)) {
                    let table = GetSubMenu(edit, i);
                    if !table.is_invalid() && GetMenuItemID(table, 0) == EDIT_CELL as u32 {
                        checks(table, active);
                        break;
                    }
                }
            }
            return Ok(());
        }
        let Some(view) = &self.view else {
            return Ok(());
        };
        if !view.editable
            || view.composing()
            || self.dock.comparing
            || id > INTERACTIVE && !interactive()
        {
            return Ok(());
        }
        let source = view.content()?;
        let range = view.selection();
        let at = range.start;
        let target = grid::locate(&source, at)
            .ok_or_else(|| Error::new(E_FAIL, "请先将光标放在表格单元格内。"))?;
        let today;
        let operation = match id {
            EDIT_CELL | WIDTH_CELL | OPTIONS | FILTER_ROWS | FILTER_TAGS => {
                self.table_editor = Some(Editor::open(
                    self.window,
                    view,
                    source,
                    target,
                    id,
                    interactive(),
                )?);
                return Ok(());
            }
            COPY_CELLS => {
                if let Some(marked) = text::grid::selected(view.handle(), range.clone()) {
                    return selection::copy(self.window, marked);
                }
                let tsv = grid::copy(&source, at, range.end).ok_or_else(invalid)?;
                return text::copy_source(self.window, &tsv.replace('\n', "\r\n"));
            }
            PASTE_CELLS => {
                return selection::paste_clipboard(view, &source, at, &clipboard(self.window)?);
            }
            VIEW_ASC | VIEW_DESC => {
                return browse(
                    self.window,
                    view,
                    &source,
                    &target,
                    "",
                    Some(id == VIEW_DESC),
                );
            }
            163 => Action::InsertRow,
            164 => Action::DeleteRow,
            165 if target.row > 1 => Action::MoveRow(target.row - 1),
            166 if target.row + 1 < target.rows => Action::MoveRow(target.row + 1),
            167 => Action::InsertColumn,
            168 => Action::DeleteColumn,
            169 if target.column > 0 => Action::MoveColumn(target.column - 1),
            170 if target.column + 1 < target.columns => Action::MoveColumn(target.column + 1),
            171 => Action::Align(Alignment::Left),
            172 => Action::Align(Alignment::Center),
            173 => Action::Align(Alignment::Right),
            174 => Action::Next,
            175 => Action::Previous,
            178 | 179 => Action::Sort {
                descending: id == 179,
            },
            180 => Action::Kind(ColumnKind::Text),
            181 => Action::Kind(ColumnKind::Single),
            182 => Action::Kind(ColumnKind::Multi),
            183 => Action::Kind(ColumnKind::Date),
            184 => Action::Kind(ColumnKind::Url),
            186 => Action::Width(None),
            OPEN_URL => {
                let url = grid::typed(ColumnKind::Url, &target.text)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(invalid)?;
                return shell_open(self.window, &url);
            }
            CLEAR_VALUE if target.row > 0 => Action::Set(""),
            TODAY
                if target.row > 0
                    && grid::column(&source, at)
                        .is_some_and(|spec| spec.kind == ColumnKind::Date) =>
            {
                today = date_string(unsafe { GetLocalTime() });
                Action::Set(&today)
            }
            _ => return Ok(()),
        };
        view.apply_edit(grid::edit(&source, at, operation).ok_or_else(invalid)?)
    }

    pub(super) fn table_message(&mut self, msg: &MSG) -> Result<bool> {
        let down = |key: VIRTUAL_KEY| unsafe { GetKeyState(key.0 as i32) < 0 };
        self.table_input(msg, down(VK_CONTROL), down(VK_SHIFT), down(VK_MENU))
    }

    fn table_input(&mut self, msg: &MSG, ctrl: bool, shift: bool, alt: bool) -> Result<bool> {
        if viewer::dispatch(msg) {
            return Ok(true);
        }
        // F10 navigates the title bar without moving focus off RichEdit.
        // An active menu or panel must receive Tab before the selected cell.
        if msg.message == WM_KEYDOWN
            && !ctrl
            && !alt
            && msg.wParam.0 == usize::from(VK_TAB.0)
            && self.table_editor.is_none()
            && self.navigation_keyboard_active()
        {
            return Ok(false);
        }
        let painted = if matches!(
            msg.message,
            WM_LBUTTONDOWN | WM_LBUTTONUP | WM_LBUTTONDBLCLK
        ) {
            text::grid::hit(
                msg.hwnd,
                POINT {
                    x: msg.lParam.0 as i16 as i32,
                    y: (msg.lParam.0 >> 16) as i16 as i32,
                },
            )
        } else {
            None
        };
        if self.table_editor.is_none()
            && let Some(hit) = &painted
            && let Some(view) = self
                .view
                .as_ref()
                .filter(|v| v.handle() == msg.hwnd && !v.composing())
        {
            if msg.message == WM_LBUTTONDBLCLK && !view.source() {
                if hit.row == 0 {
                    return viewer::open(self, Some(hit.field.start));
                }
                return Ok(true);
            }
            if msg.message == WM_LBUTTONDOWN && hit.menu && view.instant() && !self.dock.comparing {
                view.set_selection(hit.field.clone());
                let commands = [
                    (EDIT_CELL, "修改列名…"),
                    (180, "文本"),
                    (181, "单选"),
                    (182, "多选"),
                    (183, "日期"),
                    (184, "网址"),
                    (OPTIONS, "管理标签…"),
                    (171, "左对齐"),
                    (172, "居中对齐"),
                    (173, "右对齐"),
                    (FILTER_ROWS, "筛选行…"),
                    (VIEW_TABLE, "在独立窗口筛选和排序…"),
                    (178, "升序"),
                    (179, "降序"),
                    (WIDTH_CELL, "设置列宽…"),
                    (186, "恢复自动列宽"),
                    (167, "在右侧插入列"),
                    (168, "删除列"),
                ];
                let items = commands
                    .iter()
                    .map(|(_, label)| (label.to_string(), false))
                    .collect::<Vec<_>>();
                if let Some(i) = choose(self.window, &items)? {
                    self.table_command(commands[i].0)?;
                }
                return Ok(true);
            }
            if msg.message == WM_LBUTTONUP
                && text::grid::pressed(msg.hwnd, hit)
                && view.selection() == hit.field
            {
                if !view.source()
                    && let Some(position) = hit.glyph
                    && self
                        .reader
                        .current()
                        .is_some_and(|doc| target_at(&doc.elements, position).is_some())
                {
                    unsafe {
                        let _ = ReleaseCapture();
                    }
                    self.activate(Some((msg.hwnd.0 as usize, position)))?;
                    return Ok(true);
                }
                if hit.url && view.instant() {
                    unsafe {
                        let _ = ReleaseCapture();
                    }
                    self.table_command(OPEN_URL)?;
                    return Ok(true);
                }
            }
        }
        if msg.message == WM_LBUTTONDBLCLK
            && self
                .view
                .as_ref()
                .is_some_and(|v| !v.source() && v.handle() == msg.hwnd)
        {
            let point = POINTL {
                x: msg.lParam.0 as i16 as i32,
                y: (msg.lParam.0 >> 16) as i16 as i32,
            };
            let at = unsafe {
                SendMessageW(
                    msg.hwnd,
                    CHAR_FROM_POS,
                    None,
                    Some(LPARAM((&raw const point) as isize)),
                )
                .0
            };
            if let Ok(pos) = usize::try_from(at)
                && self.reader.current().is_some_and(|doc| {
                    doc.elements
                        .tables
                        .iter()
                        .any(|t| t.cells.iter().take(t.columns).any(|r| r.contains(&pos)))
                })
            {
                return viewer::open(self, Some(pos));
            }
        }
        if handles::message(self, msg)? {
            return Ok(true);
        }
        let key = VIRTUAL_KEY(msg.wParam.0 as u16);
        if msg.message == WM_KEYDOWN
            && ctrl
            && !alt
            && key == VK_C
            && let Some(view) = self
                .view
                .as_ref()
                .filter(|v| v.handle() == msg.hwnd && !v.composing())
        {
            if let Some(marked) = text::grid::selected(msg.hwnd, view.selection()) {
                selection::copy(self.window, marked)?;
                return Ok(true);
            }
            if !view.source()
                && let Some(tsv) = text::grid::copy(msg.hwnd, view.selection())
            {
                text::copy_source(self.window, &tsv)?;
                return Ok(true);
            }
        }
        if let Some(editor) = &self.table_editor {
            if msg.hwnd == editor.input {
                if editor.calendar
                    && msg.message == WM_KEYDOWN
                    && !alt
                    && !ctrl
                    && !editor.composing()
                    && matches!(key, VK_T | VK_DELETE)
                {
                    if key == VK_T {
                        set_date(editor.input, &date_string(unsafe { GetLocalTime() }))?;
                    } else {
                        set_date(editor.input, "")?;
                    }
                    return Ok(true);
                }
                if msg.message == WM_KEYDOWN
                    && ctrl
                    && !alt
                    && !editor.composing()
                    && matches!(key, VK_S | VK_E | VK_TAB | VK_W | VK_O | VK_N)
                {
                    self.finish_cell(matches!(editor.purpose, FILTER_ROWS | FILTER_TAGS), None)?;
                    return Ok(false);
                }
                if msg.message == WM_KEYDOWN
                    && !editor.composing()
                    && !alt
                    && !ctrl
                    && matches!(key, VK_ESCAPE | VK_RETURN | VK_TAB)
                {
                    let step = (key == VK_TAB).then_some(if shift {
                        Action::Previous
                    } else {
                        Action::Next
                    });
                    self.finish_cell(key == VK_ESCAPE, step)?;
                } else {
                    // Candidate and editor keystrokes belong to the child.
                    unsafe {
                        let _ = TranslateMessage(msg);
                        DispatchMessageW(msg);
                    }
                }
                return Ok(true);
            }
            if (msg.hwnd == self.window || unsafe { IsChild(self.window, msg.hwnd).as_bool() })
                && matches!(
                    msg.message,
                    WM_LBUTTONDOWN
                        | WM_RBUTTONDOWN
                        | WM_NCLBUTTONDOWN
                        | WM_MOUSEWHEEL
                        | WM_DROPFILES
                        | WM_CLOSE
                        | LOADED
                )
                || msg.message == COMMAND
                    && !matches!(
                        msg.wParam.0 as u16,
                        CARET | STATS | MODIFIED | REFLOW | SYSTEM_CHANGED
                    )
            {
                if editor.composing() {
                    return Ok(true);
                }
                self.finish_cell(matches!(editor.purpose, FILTER_ROWS | FILTER_TAGS), None)?;
            }
            return Ok(false);
        }
        let Some(view) = &self.view else {
            return Ok(false);
        };
        if !view.editable
            || !view.instant()
            || msg.hwnd != view.handle()
            || view.composing()
            || self.dock.comparing
            || alt
        {
            return Ok(false);
        }
        let click = matches!(msg.message, WM_LBUTTONUP | WM_LBUTTONDBLCLK);
        let paste_key = ctrl && key == VK_V || !ctrl && shift && key == VK_INSERT;
        let copy_key = ctrl && key == VK_C;
        let clear_key = !ctrl
            && !shift
            && matches!(key, VK_DELETE | VK_BACK)
            && text::grid::field(view.handle(), view.selection().start).is_some();
        if !click
            && (msg.message != WM_KEYDOWN
                || !(paste_key || copy_key || clear_key || !ctrl && matches!(key, VK_TAB | VK_F2)))
        {
            return Ok(false);
        }
        let sel = view.selection();
        if click && (ctrl || shift || msg.message == WM_LBUTTONUP && !sel.is_empty()) {
            return Ok(false);
        }
        if click
            && painted.is_none()
            && view
                .selection_context()
                .is_some_and(|(s, _)| !s.contains('|'))
        {
            return Ok(false);
        }
        let source = view.content()?;
        let at = if let Some(ref hit) = painted {
            hit.field.start
        } else if click {
            let point = POINTL {
                x: msg.lParam.0 as i16 as i32,
                y: (msg.lParam.0 >> 16) as i16 as i32,
            };
            unsafe {
                SendMessageW(
                    view.handle(),
                    CHAR_FROM_POS,
                    None,
                    Some(LPARAM((&raw const point) as isize)),
                )
                .0 as usize
            }
        } else {
            sel.start
        };
        let Some(cell) = grid::locate(&source, at) else {
            return Ok(false);
        };
        if clear_key {
            if let Some(marked) = text::grid::selected(view.handle(), sel.clone()) {
                let change = selection::clear(&source, &marked.cells).ok_or_else(invalid)?;
                view.apply_edit(change)?;
                return Ok(true);
            }
            if cell.range.start != sel.start || cell.range.end >= sel.end {
                return Ok(false);
            }
            let Some(last) = grid::locate(&source, sel.end)
                .filter(|end| end.table == cell.table && end.range.end == sel.end)
            else {
                return Ok(false);
            };
            if cell.row == 0 {
                return Ok(true);
            }
            let start = grid::cell(&source, cell.table, cell.row, cell.column.min(last.column))
                .ok_or_else(invalid)?;
            let blanks = format!("{}\n", "\t".repeat(cell.column.abs_diff(last.column)))
                .repeat(last.row - cell.row + 1);
            paste(view, &source, start.range.start, &blanks)?;
            return Ok(true);
        }
        if msg.message == WM_LBUTTONUP {
            if painted.is_some() {
                return Ok(false);
            }
            view.set_selection(cell.range);
            return Ok(false);
        }
        if click || key == VK_F2 {
            let mut purpose = EDIT_CELL;
            if click
                && cell.row > 0
                && interactive()
                && grid::column(&source, at).is_some_and(|spec| {
                    matches!(spec.kind, ColumnKind::Single | ColumnKind::Multi)
                        && !spec.options.is_empty()
                })
            {
                if !select_tag(self.window, view, &source, &cell, None)? {
                    return Ok(true);
                }
                purpose = FILTER_TAGS;
            }
            self.table_editor = Some(Editor::open(
                self.window,
                view,
                source,
                cell,
                purpose,
                interactive(),
            )?);
            return Ok(true);
        }
        if key == VK_TAB {
            view.apply_edit(
                grid::edit(
                    &source,
                    at,
                    if shift {
                        Action::Previous
                    } else {
                        Action::Next
                    },
                )
                .ok_or_else(invalid)?,
            )?;
            text::grid::reveal(view.handle(), view.selection().start);
            return Ok(true);
        }
        if sel != cell.range && sel.end <= cell.range.end && !sel.is_empty() {
            return Ok(false);
        }
        if copy_key {
            if sel.is_empty() {
                return Ok(false);
            }
            let Some(tsv) = grid::copy(&source, at, sel.end) else {
                return Ok(false);
            };
            text::copy_source(self.window, &tsv.replace('\n', "\r\n"))?;
            return Ok(true);
        }
        if cell.row == 0 || grid::locate(&source, sel.end).is_none_or(|c| c.table != cell.table) {
            return Ok(false);
        }
        let tsv = clipboard(self.window)?;
        if sel.is_empty()
            && !tsv.contains(['\t', '\r', '\n'])
            && text::grid::selected(view.handle(), sel.clone()).is_none()
        {
            return Ok(false);
        }
        selection::paste_clipboard(view, &source, at, &tsv)?;
        Ok(true)
    }
}

/// Exercises real, hidden RichEdit and EDIT controls without using the system
/// clipboard or touching preview preferences.
#[cfg(test)]
pub(super) fn check(window: HWND, path: &std::path::Path) -> Result<()> {
    let path = path.with_file_name("水文表格.md");
    let example = include_str!("../../examples/advanced.md").replace("\r\n", "\n");
    let source = example.replace('\n', "\r");
    std::fs::write(&path, example.replace('\n', "\r\n")).unwrap();
    let doc = ReadingDocument::open(&path).unwrap();
    let mut host = Host::new(window)?;
    host.automatic = Mode::Off;
    let ticket = host.reader.begin_open();
    let view = text::View::prepare(window, &doc, true, host.prefs)?;
    view.show(window, &doc);
    host.reader.accept(ticket, doc);
    host.view = Some(view);
    host.tabs.push(Tab {
        path: path.clone(),
        parked: None,
        notice: Notice::default(),
        editor: None,
        draft: Draft::default(),
        protection: Protection::default(),
    });
    host.command(INSTANT, 0)?;
    let target = grid::cell(&source, 0, 1, 0).unwrap();
    let view = host.view.as_ref().unwrap();
    view.set_selection(target.range.clone());
    paste(
        view,
        &source,
        target.range.start,
        "北|岛\t复核中\r\n渔港\t待采集",
    )?;
    assert!(view.content()?.contains("北\\|岛 | 复核中"));
    view.undo(false);
    assert_eq!(view.content()?, source);
    view.set_selection(target.range.clone());
    host.command(EDIT_CELL, 0)?;
    let input = host.table_editor.as_ref().unwrap().input;
    unsafe {
        SetWindowTextW(input, w!("取消的修改"))?;
    }
    host.finish_cell(true, None)?;
    assert_eq!(host.view.as_ref().unwrap().content()?, source);
    host.command(EDIT_CELL, 0)?;
    let input = host.table_editor.as_ref().unwrap().input;
    unsafe {
        SetWindowTextW(input, w!("雨滴🌊"))?;
    }
    host.finish_cell(false, Some(Action::Next))?;
    let view = host.view.as_ref().unwrap();
    assert_eq!(view.content()?, source.replace("**北岸灯塔**", "雨滴🌊"));
    assert_eq!(
        grid::locate(&view.content()?, view.selection().start)
            .unwrap()
            .column,
        1
    );
    view.undo(false);
    assert_eq!(view.content()?, source);
    view.set_selection(target.range);
    host.command(170, 0)?;
    let view = host.view.as_ref().unwrap();
    let moved = view.content()?;
    assert!(moved.contains("| 进度 | 观测站 |"));
    assert!(moved.find("      进度:").unwrap() < moved.find("      观测站:").unwrap());
    view.undo(false);
    assert_eq!(view.content()?, source);
    let date = grid::cell(&source, 0, 1, 3).unwrap();
    let editor = Editor::open(window, view, source.clone(), date, EDIT_CELL, true)?;
    assert!(editor.calendar);
    assert_eq!(date_value(editor.input)?, "2026-06-15");
    set_date(editor.input, "")?;
    assert_eq!(date_value(editor.input)?, "");
    set_date(editor.input, "2028-02-29")?;
    editor.commit(view, None)?;
    drop(editor);
    assert_eq!(view.content()?, source.replace("2026-06-15", "2028-02-29"));
    view.undo(false);
    assert_eq!(view.content()?, source);
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        example.replace('\n', "\r\n")
    );
    handles::check(&host, &source)?;
    check_extended(&mut host, &source)?;
    viewer::check(&host)?;
    assert_eq!(host.view.as_ref().unwrap().content()?, source);
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        example.replace('\n', "\r\n")
    );
    Ok(())
}

#[cfg(test)]
impl Host {
    pub(super) fn check_table_tab(&mut self) -> Result<()> {
        let handle = self.view.as_ref().unwrap().handle();
        let msg = |hwnd, key: VIRTUAL_KEY| MSG {
            hwnd,
            message: WM_KEYDOWN,
            wParam: WPARAM(usize::from(key.0)),
            ..Default::default()
        };
        let assert_cell = |host: &Host, row: usize, col: usize| -> Result<()> {
            let view = host.view.as_ref().unwrap();
            let cell = grid::cell(&view.content()?, 0, row, col).unwrap();
            assert_eq!(view.selection(), cell.range);
            Ok(())
        };
        let tab = msg(handle, VK_TAB);
        assert_cell(self, 1, 0)?;
        assert!(!self.table_input(&tab, true, false, false)?);
        assert!(!self.table_input(&tab, false, false, true)?);
        assert!(self.table_input(&tab, false, true, false)?);
        assert_cell(self, 1, 0)?;
        assert!(self.editor_message(&msg(handle, VK_F2))?);
        let input = self.table_editor.as_ref().unwrap().input;
        unsafe {
            SetWindowTextW(input, w!("改后🌊"))?;
        }
        assert!(self.editor_message(&msg(input, VK_TAB))?);
        assert!(self.table_editor.is_none());
        self.edited(None)?;
        assert_cell(self, 1, 1)?;
        let view = self.view.as_ref().unwrap();
        assert_eq!(
            grid::cell(&view.content()?, 0, 1, 0).unwrap().text,
            "改后🌊"
        );
        assert!(self.editor_message(&msg(handle, VK_F2))?);
        let input = self.table_editor.as_ref().unwrap().input;
        assert!(self.table_input(&msg(input, VK_TAB), false, true, false)?);
        self.edited(None)?;
        assert_cell(self, 1, 0)?;
        for (row, col) in [(1, 1), (2, 0), (2, 1), (2, 1)] {
            assert!(self.editor_message(&tab)?);
            assert_cell(self, row, col)?;
        }
        for (row, col) in [(2, 0), (1, 1), (1, 0), (1, 0)] {
            assert!(self.table_input(&tab, false, true, false)?);
            assert_cell(self, row, col)?;
        }
        // Ctrl+E commits the text first and must still reach the accelerator.
        assert!(self.editor_message(&msg(handle, VK_F2))?);
        let input = self.table_editor.as_ref().unwrap().input;
        unsafe {
            SetWindowTextW(input, w!("确认🌊"))?;
        }
        assert!(!self.table_input(&msg(input, VK_E), true, false, false)?);
        assert!(self.table_editor.is_none());
        self.edited(None)?;
        assert!(self.view.as_ref().unwrap().content()?.contains("确认🌊"));
        Ok(())
    }
}

#[cfg(test)]
fn check_extended(host: &mut Host, source: &str) -> Result<()> {
    let old = interactive();
    let check_menus = |host: &Host, active| {
        let state = |item: u16| {
            let flags = unsafe { GetMenuState(host.menu, item.into(), MF_BYCOMMAND) };
            assert_ne!(flags, u32::MAX);
            flags
        };
        assert_eq!(interactive(), active);
        for id in [INTERACTIVE, settings::TABLES] {
            assert_eq!(state(id) & MF_CHECKED.0 != 0, active);
        }
        for id in [FILTER_TAGS, TODAY, OPTIONS, CLEAR_VALUE] {
            assert_eq!(state(id) & MF_GRAYED.0 == 0, active);
        }
        assert_eq!(state(EDIT_CELL) & MF_GRAYED.0, 0);
    };
    host.command(settings::TABLES, 0)?;
    check_menus(host, !old);
    host.command(INTERACTIVE, 0)?;
    check_menus(host, old);
    if !old {
        host.command(INTERACTIVE, 0)?;
    }
    let key = |host: &mut Host, key: VIRTUAL_KEY| -> Result<()> {
        let input = host.table_editor.as_ref().unwrap().input;
        assert!(host.table_message(&MSG {
            hwnd: input,
            message: WM_KEYDOWN,
            wParam: WPARAM(usize::from(key.0)),
            ..Default::default()
        })?);
        Ok(())
    };
    for (column, expected) in [(1, "贝壳🌊"), (2, "海水, 藻类, 贝壳🌊")] {
        let cell = grid::cell(source, 0, 1, column).unwrap();
        host.view.as_ref().unwrap().set_selection(cell.range);
        host.command(FILTER_TAGS, 0)?;
        unsafe {
            SetWindowTextW(host.table_editor.as_ref().unwrap().input, w!("贝壳🌊"))?;
        }
        key(host, VK_RETURN)?;
        assert!(host.table_editor.is_none());
        let view = host.view.as_ref().unwrap();
        let edited = view.content()?;
        let changed = grid::cell(&edited, 0, 1, column).unwrap();
        assert_eq!(changed.text, expected);
        let spec = grid::column(&edited, changed.range.start).unwrap();
        assert_eq!(spec.options.last().unwrap(), "贝壳🌊");
        assert_eq!(spec.options.len(), 4);
        view.undo(false);
        assert_eq!(view.content()?, source);
        view.undo(true);
        assert_eq!(view.content()?, edited);
        view.undo(false);
        assert_eq!(view.content()?, source);
    }

    let date = grid::cell(source, 0, 1, 3).unwrap();
    host.view.as_ref().unwrap().set_selection(date.range);
    host.command(EDIT_CELL, 0)?;
    let today = date_string(unsafe { GetLocalTime() });
    key(host, VK_T)?;
    let input = host.table_editor.as_ref().unwrap().input;
    let value = date_value(input)?;
    assert!(value == today || value == date_string(unsafe { GetLocalTime() }));
    key(host, VK_DELETE)?;
    assert_eq!(date_value(input)?, "");
    key(host, VK_RETURN)?;
    let view = host.view.as_ref().unwrap();
    assert_eq!(view.content()?, source.replace("2026-06-15", ""));
    view.undo(false);
    assert_eq!(view.content()?, source);

    // Two columns copied into the last column of another table. Clip extra
    // values at its edge, never extending into surrounding body text.
    let first = grid::cell(source, 0, 1, 0).unwrap();
    let last = grid::cell(source, 0, 2, 1).unwrap();
    let destination = grid::cell(source, 1, 1, 2).unwrap();
    let text = grid::copy(source, first.range.start, last.range.end).unwrap();
    assert!(grid::copy(source, first.range.start, destination.range.end).is_none());
    view.set_selection(destination.range.clone());
    paste(
        view,
        source,
        destination.range.start,
        &text.replace('\n', "\r\n"),
    )?;
    assert_eq!(
        view.content()?,
        source
            .replace("阅读器源码", &first.text)
            .replace("图表语法参考", &grid::cell(source, 0, 2, 0).unwrap().text)
    );
    view.undo(false);
    assert_eq!(view.content()?, source);
    if !old {
        host.command(INTERACTIVE, 0)?;
    }
    check_menus(host, old);
    Ok(())
}

#[cfg(test)]
pub(super) fn cancel_sample(host: &mut Host) -> Result<()> {
    host.finish_cell(true, None)
}

#[cfg(test)]
pub(super) fn selection_sample(host: &mut Host, edit: bool) -> Result<()> {
    let view = host.view.as_ref().unwrap();
    let hwnd = view.handle();
    let source = view.content()?;
    let gesture = |msg, row, col| {
        let c = grid::cell(&source, 0, row, col).unwrap();
        let r = text::grid::field(hwnd, c.range.start).unwrap();
        let l = ((((r.top + r.bottom) / 2) << 16) | (r.left + 18)) as isize;
        unsafe {
            SendMessageW(hwnd, msg, None, Some(LPARAM(l)));
        }
    };
    if edit {
        gesture(WM_LBUTTONDOWN, 2, 1);
        gesture(WM_LBUTTONUP, 2, 1);
        host.table_command(EDIT_CELL)?;
    } else {
        gesture(WM_LBUTTONDOWN, 1, 0);
        gesture(WM_MOUSEMOVE, 2, 1);
        gesture(WM_LBUTTONUP, 2, 1);
    }
    Ok(())
}
#[cfg(test)]
pub(super) fn scroll_sample(host: &Host) -> Result<()> {
    let view = host.view.as_ref().unwrap();
    let edit = view.handle();
    let doc = host.reader.current().unwrap();
    let table = &doc.elements.tables[0];
    let address = table.cells[table.columns].start;
    let before = text::grid::field(edit, address).expect("visible first row");
    let mut point = POINT {
        x: before.left + 12,
        y: (before.top + before.bottom) / 2,
    };
    let input = view.content()?;
    unsafe {
        ClientToScreen(edit, &mut point).ok()?;
        SendMessageW(
            edit,
            WM_MOUSEHWHEEL,
            Some(WPARAM(960 << 16)),
            Some(LPARAM(((point.y << 16) | (point.x & 65535)) as isize)),
        );
    }
    let after = text::grid::field(edit, address).expect("table after horizontal scroll");
    assert!(after.left < before.left);
    let end = text::grid::field(edit, table.cells[table.columns * 2 - 1].start).unwrap();
    let hit = text::grid::hit(
        edit,
        POINT {
            x: end.right - 15,
            y: (end.top + end.bottom) / 2,
        },
    )
    .unwrap();
    assert_eq!((hit.row, hit.column), (1, table.columns - 1));
    assert_eq!(view.content()?, input);
    Ok(())
}
