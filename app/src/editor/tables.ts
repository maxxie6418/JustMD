import type { Column, Table, TableDocument } from "./table-model";
import { cellSource, cellValue, columnTypes } from "./table-values";

export interface TableCursor { index: number; row: number; col: number; query: string }

export interface TableActions {
  load(): Promise<TableDocument>;
  change(line: () => number, expected: Table, mutate: (next: Table) => void, cursor?: TableCursor): void;
  restore(index: number): TableCursor | undefined;
  openLink(url: string): void;
}

const labels = { text: "文本", single_select: "单选标签", multi_select: "多选标签", date: "日期", url: "链接" };
const icons = { text: "Aa", single_select: "◉", multi_select: "☰", date: "◷", url: "↗" };

function button(text: string, label: string, click: () => void): HTMLButtonElement {
  const control = document.createElement("button");
  control.type = "button";
  control.textContent = text;
  control.title = label;
  control.setAttribute("aria-label", label);
  control.onclick = click;
  return control;
}

function svgIcon(path: string, viewBox: string): SVGSVGElement {
  const namespace = "http://www.w3.org/2000/svg";
  const svg = document.createElementNS(namespace, "svg");
  svg.setAttribute("viewBox", viewBox);
  svg.setAttribute("aria-hidden", "true");
  const drawing = document.createElementNS(namespace, "path");
  drawing.setAttribute("d", path);
  svg.append(drawing);
  return svg;
}

function input(label: string, value: string, type = "text"): HTMLInputElement {
  const field = document.createElement("input");
  field.type = type;
  field.spellcheck = false;
  field.value = value;
  field.setAttribute("aria-label", label);
  return field;
}

function move<T>(items: T[], from: number, to: number): void {
  items.splice(to, 0, items.splice(from, 1)[0]);
}

function newColumn(table: Table, position: number): void {
  let number = table.columns.length + 1;
  while (table.columns.some(({ name }) => name === "列 " + number)) number++;
  table.columns.splice(position, 0, { name: "列 " + number, key: "", type: "text", align: "", options: [] });
  for (const row of table.rows) row.splice(position, 0, "");
}

function tagLabels(value: string, column: Column): string[] {
  const text = cellValue(value).trim();
  if (!text) return [];
  return column.type === "single_select" ? [text] : text.split(/[,，]/).map((item) => item.trim()).filter(Boolean);
}

function tag(name: string): HTMLElement {
  const badge = document.createElement("span");
  badge.className = "table-tag";
  let hash = 0;
  for (let i = 0; i < name.length; i++) hash = (hash * 31 + name.charCodeAt(i)) | 0;
  badge.dataset.color = String(Math.abs(hash) % 5);
  badge.textContent = name;
  return badge;
}

function safeUrl(value: string): string | undefined {
  try {
    const url = new URL(/^[a-z][a-z\d+.-]*:/i.test(value) ? value : "https://" + value);
    return value && ["https:", "http:"].includes(url.protocol) ? url.href : undefined;
  } catch { return undefined; }
}

export function decorateTables(parent: HTMLElement, actions: TableActions, editable = false, lineAt?: (element: HTMLTableElement) => number) {
  const mounted = [...parent.querySelectorAll<HTMLTableElement>("table[data-table-line]")];
  if (!mounted.length) return () => {};
  const controller = new AbortController();
  const cleanup: (() => void)[] = [];
  void actions.load().then((documentModel) => {
    if (controller.signal.aborted) return;
    for (const tableNode of mounted) {
      const line = () => lineAt?.(tableNode) ?? Number(tableNode.dataset.tableLine);
      const table = documentModel.at(line());
      if (!table || tableNode.tHead?.rows[0]?.cells.length !== table.columns.length) continue;
      cleanup.push(render(tableNode, table, documentModel, actions, line, editable && table.support));
    }
  }).catch(() => {});
  return () => {
    controller.abort();
    for (const close of cleanup) close();
  };
}

function render(node: HTMLTableElement, model: Table, source: TableDocument, actions: TableActions, line: () => number, editable: boolean) {
  const wrapper = document.createElement("div");
  wrapper.className = "interactive-table";
  wrapper.contentEditable = "false";
  const frame = document.createElement("div");
  frame.className = "table-frame";
  node.replaceWith(wrapper);
  frame.append(node);
  wrapper.append(frame);
  const change = (mutate: (next: Table) => void, cursor?: TableCursor) => actions.change(line, model, mutate, cursor);
  const changeCell = (row: number, col: number, value: string) => {
    if (cellValue(model.rows[row][col]) !== value.trim()) change((next) => { next.rows[row][col] = cellSource(value); });
  };
  let menu: HTMLElement | undefined;
  const close = () => {
    if (menu?.matches(":popover-open")) menu.hidePopover();
    menu?.remove();
    menu = undefined;
  };
  function open(anchor: HTMLElement, label: string, fill: (panel: HTMLElement) => void) {
    close();
    const panel = document.createElement("div");
    menu = panel;
    panel.className = "table-menu";
    panel.popover = "auto";
    panel.setAttribute("role", "dialog");
    panel.setAttribute("aria-label", label);
    fill(panel);
    document.body.append(panel);
    panel.showPopover();
    const position = anchor.getBoundingClientRect();
    const left = Math.min(position.left, innerWidth - panel.offsetWidth - 8);
    const above = position.bottom + panel.offsetHeight + 5 > innerHeight && position.top > innerHeight - position.bottom;
    const top = above ? position.top - panel.offsetHeight - 5 : position.bottom + 5;
    Object.assign(panel.style, { left: Math.max(8, left) + "px", top: Math.max(8, Math.min(top, innerHeight - panel.offsetHeight - 8)) + "px" });
    panel.querySelector<HTMLElement>("input, select, button")?.focus({ preventScroll: true });
    panel.addEventListener("toggle", () => {
      if (!panel.matches(":popover-open")) {
        panel.remove();
        if (menu === panel) menu = undefined;
      }
    });
  }
  function form(panel: HTMLElement, field: HTMLInputElement, save: () => void) {
    const editor = document.createElement("form");
    const apply = button("应用", "应用", save);
    apply.type = "submit";
    apply.onclick = null;
    editor.onsubmit = (event) => { event.preventDefault(); save(); };
    editor.append(field, apply);
    panel.append(editor);
  }

  const cols = document.createElement("colgroup");
  const colElements = model.columns.map(({ width }) => {
    const col = document.createElement("col");
    if (width) col.style.width = width + "px";
    cols.append(col);
    return col;
  });
  node.prepend(cols);
  if (model.columns.some(({ width }) => width !== undefined)) {
    node.style.width = "max(100%, " + model.columns.reduce((sum, column) => sum + (column.width ?? 72), 0) + "px)";
    node.style.tableLayout = "fixed";
  }
  let moving: { kind: "row" | "column"; index: number } | undefined;
  const grip = (kind: "row" | "column", index: number): HTMLButtonElement => {
    const handle = button("", kind === "row" ? "拖动调整行顺序" : "拖动调整列顺序", () => {});
    handle.append(svgIcon("M2 2h2v2H2zm4 0h2v2H6zm4 0h2v2h-2zM2 6h2v2H2zm4 0h2v2H6zm4 0h2v2h-2z", "0 0 14 10"));
    handle.className = "table-grip " + kind;
    handle.draggable = true;
    handle.ondragstart = (event) => {
      moving = { kind, index };
      event.dataTransfer?.setData("text/plain", "");
      if (event.dataTransfer) event.dataTransfer.effectAllowed = "move";
      event.stopPropagation();
    };
    handle.ondragend = () => { moving = undefined; wrapper.querySelector("[data-drop]")?.removeAttribute("data-drop"); };
    handle.onkeydown = (event) => {
      const offset = { ArrowUp: -1, ArrowDown: 1, ArrowLeft: -1, ArrowRight: 1 }[event.key];
      if (!offset || !event.altKey) return;
      const end = kind === "row" ? model.rows.length : model.columns.length;
      if (index + offset < 0 || index + offset >= end) return;
      event.preventDefault();
      change((next) => reorder(next, kind, index, index + offset));
    };
    return handle;
  };
  function reorder(next: Table, kind: "row" | "column", from: number, to: number) {
    if (kind === "row") move(next.rows, from, to);
    else {
      move(next.columns, from, to);
      for (const row of next.rows) move(row, from, to);
    }
  }
  function drop(target: HTMLElement, kind: "row" | "column", index: number) {
    target.ondragover = (event) => {
      if (moving?.kind !== kind || moving.index === index) return;
      event.preventDefault();
      event.stopPropagation();
      target.toggleAttribute("data-drop", true);
    };
    target.ondragleave = (event) => {
      if (!(event.relatedTarget instanceof Node) || !target.contains(event.relatedTarget)) target.removeAttribute("data-drop");
    };
    target.ondrop = (event) => {
      if (moving?.kind !== kind) return;
      event.preventDefault();
      event.stopPropagation();
      const { index: from } = moving;
      if (from !== index) change((next) => reorder(next, kind, from, index));
      moving = undefined;
      target.removeAttribute("data-drop");
    };
  }

  function columnMenu(anchor: HTMLElement, column: Column, i: number) {
    open(anchor, "列属性与操作", (panel) => {
      const name = input("列名", column.name);
      name.required = true;
      form(panel, name, () => {
        const value = name.value.trim();
        name.setCustomValidity(!value || model.columns.some((item, index) => index !== i && item.name === value) ? "请输入未使用的列名。" : "");
        if (name.reportValidity()) change((next) => { next.columns[i].name = value; });
      });
      name.oninput = () => name.setCustomValidity("");
      const type = document.createElement("select");
      type.setAttribute("aria-label", "列类型");
      for (const value of columnTypes) type.add(new Option(labels[value], value));
      type.value = column.type;
      type.onchange = () => change((next) => { next.columns[i].type = type.value as Column["type"]; next.columns[i].options = []; });
      panel.append(type);
      if (column.type === "single_select" || column.type === "multi_select") {
        const options = input("可选标签", column.options.join(", "));
        options.placeholder = "以逗号分隔标签";
        form(panel, options, () => change((next) => {
          next.columns[i].options = [...new Set(options.value.split(/[,，]/).map((value) => value.trim()).filter(Boolean))];
        }));
      }
      const align = document.createElement("div");
      align.className = "table-action-row";
      for (const [value, label] of [["left", "左对齐"], ["center", "居中"], ["right", "右对齐"]] as const) {
        const control = button(label, label, () => change((next) => { next.columns[i].align = value; }));
        control.setAttribute("aria-pressed", String(value === (column.align || "left")));
        align.append(control);
      }
      panel.append(align);
      const collator = new Intl.Collator("zh-CN", { numeric: true });
      for (const [direction, name] of [[1, "升序排序"], [-1, "降序排序"]] as const) {
        panel.append(button(name, name, () => change((next) => {
          next.rows.sort((a, b) => direction * collator.compare(cellValue(a[i]), cellValue(b[i])));
        })));
      }
      panel.append(button("向右插入列", "向右插入列", () => change((next) => newColumn(next, i + 1))));
      const remove = button("删除列", "删除列", () => change((next) => {
        next.columns.splice(i, 1);
        for (const row of next.rows) row.splice(i, 1);
      }));
      remove.disabled = model.columns.length === 1;
      panel.append(remove);
    });
  }

  function resize(th: HTMLTableCellElement, i: number) {
    const handle = document.createElement("span");
    handle.className = "table-resize";
    handle.title = "拖动列宽，双击恢复自适应";
    handle.setAttribute("role", "separator");
    handle.setAttribute("aria-orientation", "vertical");
    handle.setAttribute("aria-label", "调整列宽");
    handle.tabIndex = 0;
    let drag: { origin: number; start: number; width: number; id: number } | undefined;
    const apply = (width?: number) => change((next) => { next.columns[i].width = width; });
    handle.onpointerdown = (event) => {
      if (event.button !== 0) return;
      event.preventDefault();
      const width = th.getBoundingClientRect().width;
      drag = { origin: event.clientX, start: width, width, id: event.pointerId };
      handle.setPointerCapture(event.pointerId);
    };
    handle.onpointermove = (event) => {
      if (!drag || drag.id !== event.pointerId) return;
      drag.width = Math.round(Math.max(72, Math.min(560, drag.start + event.clientX - drag.origin)));
      colElements[i].style.width = drag.width + "px";
      handle.dataset.dragging = "";
    };
    handle.onpointerup = () => {
      if (drag && Math.abs(drag.width - drag.start) > 1) apply(drag.width);
      drag = undefined;
      delete handle.dataset.dragging;
    };
    handle.onpointercancel = () => {
      drag = undefined;
      colElements[i].style.width = model.columns[i].width ? model.columns[i].width + "px" : "";
      delete handle.dataset.dragging;
    };
    handle.ondblclick = () => apply(undefined);
    handle.onkeydown = (event) => {
      if (event.key === "Enter") apply(undefined);
      else if (event.key === "ArrowLeft" || event.key === "ArrowRight") {
        event.preventDefault();
        apply(Math.round(Math.max(72, Math.min(560, th.clientWidth + (event.key === "ArrowRight" ? 10 : -10)))));
      }
    };
    th.append(handle);
  }

  const heading = node.tHead!.rows[0];
  model.columns.forEach((column, i) => {
    const th = heading.cells[i];
    th.style.textAlign = column.align || "left";
    const name = document.createElement("span");
    name.className = "table-column-label";
    name.append(...th.childNodes);
    name.title = column.name;
    const icon = document.createElement("span");
    icon.className = "table-column-type";
    icon.textContent = icons[column.type];
    icon.title = labels[column.type];
    const headingText = document.createElement("span");
    headingText.className = "table-heading-text";
    headingText.append(icon, name);
    const headContent = document.createElement("div");
    headContent.className = "table-head-content";
    headContent.append(headingText);
    th.append(headContent);
    if (column.width) th.dataset.fixedWidth = "";
    if (!editable) return;
    th.dataset.editable = "";
    const settings = button("⋯", "列属性与操作", () => columnMenu(settings, column, i));
    settings.className = "table-column-menu";
    headContent.append(settings);
    th.append(grip("column", i));
    drop(th, "column", i);
    resize(th, i);
  });

  function selectTags(anchor: HTMLElement, row: number, col: number, column: Column, query = "") {
    const multi = column.type === "multi_select";
    const selected = tagLabels(model.rows[row][col], column);
    open(anchor, "选择标签", (panel) => {
      const search = input("查找或新建标签", query);
      search.placeholder = "搜索或回车新建…";
      const options = document.createElement("div");
      options.className = "table-options";
      function select(name: string, create: boolean) {
        change((next) => {
          const values = multi
            ? selected.includes(name) ? selected.filter((value) => value !== name) : [...selected, name]
            : selected.includes(name) ? [] : [name];
          next.rows[row][col] = cellSource(values.join(", "));
          if (create && !next.columns[col].options.includes(name)) next.columns[col].options.push(name);
        }, multi ? { index: model.index, row, col, query: create ? "" : search.value } : undefined);
      }
      function filter() {
        options.replaceChildren();
        const query = search.value.trim();
        const items = [...new Set([...column.options, ...selected])];
        for (const name of items.filter((item) => item.toLowerCase().includes(query.toLowerCase()))) {
          const item = button("", name, () => select(name, false));
          item.append(tag(name), selected.includes(name) ? " ✓" : "");
          item.setAttribute("aria-pressed", String(selected.includes(name)));
          options.append(item);
        }
        if (query && !items.includes(query) && (!multi || !/[,，]/.test(query))) {
          options.append(button("新建 " + query, "新建 " + query, () => select(query, true)));
        }
      }
      search.oninput = filter;
      search.onkeydown = (event) => {
        if (event.key === "Enter") {
          event.preventDefault();
          options.querySelector("button")?.click();
        }
      };
      panel.append(search, options);
      filter();
    });
  }

  function chooseDate(anchor: HTMLElement, row: number, col: number) {
    open(anchor, "选择日期", (panel) => {
      const field = input("日期", cellValue(model.rows[row][col]), "date");
      form(panel, field, () => changeCell(row, col, field.value));
      const controls = document.createElement("div");
      controls.className = "table-action-row";
      controls.append(button("今天", "今天", () => {
        const date = new Date();
        const local = new Date(date.getTime() - date.getTimezoneOffset() * 60_000);
        changeCell(row, col, local.toISOString().slice(0, 10));
      }), button("清除", "清除日期", () => changeCell(row, col, "")));
      panel.append(controls);
    });
  }

  const restored = editable ? actions.restore(model.index) : undefined;
  let reopen: (() => void) | undefined;
  for (const [r, row] of [...(node.tBodies[0]?.rows ?? [])].entries()) {
    if (!model.rows[r]) continue;
    if (editable) drop(row, "row", r);
    model.columns.forEach((column, c) => {
      const td = row.cells[c];
      if (!td) return;
      td.style.textAlign = column.align || "left";
      const raw = model.rows[r][c];
      const value = cellValue(raw);
      if (column.type === "single_select" || column.type === "multi_select" || column.type === "date") {
        const display = document.createElement(editable ? "button" : "span");
        display.className = "table-value";
        if (column.type === "date") display.classList.add("table-date");
        const contents = column.type === "date" ? [value].filter(Boolean) : tagLabels(raw, column).map(tag);
        display.append(...(contents.length ? contents : [editable ? column.type === "date" ? "选日期…" : "选择…" : "—"]));
        if (display instanceof HTMLButtonElement) {
          display.type = "button";
          display.setAttribute("aria-label", column.name + " " + (value || (column.type === "date" ? "选日期" : "选择标签")));
          display.onclick = () => column.type === "date" ? chooseDate(display, r, c) : selectTags(display, r, c, column);
          if (restored?.row === r && restored.col === c) reopen = () => selectTags(display, r, c, column, restored.query);
        }
        td.replaceChildren(display);
      } else if (column.type === "url" || editable) {
        const display = document.createElement("div");
        display.className = "table-text";
        if (column.type === "url") {
          const url = safeUrl(value);
          if (url) {
            const link = button("", "打开链接 " + value, () => actions.openLink(url));
            link.className = "table-open-link";
            link.append(svgIcon("M18 13v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h6m4-3h6v6m-11 5L21 3", "0 0 24 24"));
            display.append(link);
          }
        }
        const contents = document.createElement("span");
        if (column.type === "url") {
          contents.textContent = value || (editable ? "输入链接…" : "—");
          contents.title = value;
        } else contents.append(...td.childNodes);
        if (editable) {
          contents.contentEditable = "plaintext-only";
          contents.spellcheck = false;
          contents.setAttribute("role", "textbox");
          contents.setAttribute("aria-label", "编辑 " + column.name);
          contents.dataset.placeholder = column.type === "url" ? "输入链接…" : "";
          if (!value) contents.textContent = "";
          const initial = [...contents.childNodes].map((child) => child.cloneNode(true));
          let original = value;
          contents.onfocus = () => {
            original = value;
            if (contents.textContent !== value) contents.textContent = value;
          };
          contents.onkeydown = (event) => {
            event.stopPropagation();
            if (event.isComposing) return;
            if (event.key === "Escape") contents.textContent = original;
            else if (event.key !== "Enter" && event.key !== "Tab") return;
            if (event.key !== "Tab") event.preventDefault();
            contents.blur();
          };
          contents.onblur = () => {
            const next = contents.textContent.trim();
            if (next !== original) changeCell(r, c, next);
            else contents.replaceChildren(...initial.map((child) => child.cloneNode(true)));
          };
        }
        display.append(contents);
        td.replaceChildren(display);
      }
      if (editable && c === 0) {
        const remove = button("×", "删除此行", () => change((next) => { next.rows.splice(r, 1); }));
        remove.className = "table-delete-row";
        td.append(grip("row", r), remove);
      }
    });
  }

  if (editable) {
    const addRow = button("＋", "新增一行", () => change((next) => next.rows.push(next.columns.map(() => ""))));
    const addColumn = button("＋", "新增一列", () => change((next) => newColumn(next, next.columns.length)));
    addRow.className = "table-add-row";
    addColumn.className = "table-add-column";
    const raw = document.createElement("pre");
    raw.textContent = source.schemaSource() + model.body;
    raw.hidden = true;
    const toggle = button("查看 YAML + .md", "查看 YAML + .md", () => {
      raw.hidden = !raw.hidden;
      frame.hidden = addRow.hidden = addColumn.hidden = !raw.hidden;
      toggle.textContent = raw.hidden ? "查看 YAML + .md" : "← 返回表格";
      toggle.setAttribute("aria-label", toggle.textContent);
    });
    toggle.className = "table-show-source";
    wrapper.prepend(toggle);
    wrapper.append(raw, addRow, addColumn);
  }
  reopen?.();
  return close;
}
