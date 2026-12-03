"use strict";

const tableDialog = document.querySelector("#table-dialog");
const tableHost = document.querySelector("#comparison-table");
const tableStatus = document.querySelector("#table-status");
const applyTable = document.querySelector("#apply-table");
const tableActions = [...tableDialog.querySelectorAll("[data-table-add]")];
const tableTypes = { text: "文本", single_select: "单选", multi_select: "多选", date: "日期", url: "链接" };
const defaultTypes = { 状态: "single_select", 标签: "multi_select", 日期: "date", 链接: "url" };
const defaultOptions = { 状态: ["待开始", "进行中", "已完成"], 标签: ["阅读", "整理", "排版", "编辑", "测试"] };
const tagColors = ["#e2eee4", "#e4eafa", "#f7ebce", "#f2e5f1", "#f4e3df", "#e0edf0"];
let dialogTable;
let dialogControls;

function splitFrontmatter(source) {
  const match = /^(---\r?\n)([\s\S]*?)(\r?\n---(?:\r?\n|$)(?:\r?\n)*)/.exec(source);
  return { prefix: match?.[0] ?? "", yaml: match?.[2] ?? "" };
}

function readCells(line) {
  return line.trim().slice(1, -1).split(/(?<!\\)\|/).map(value =>
    value.trim().replaceAll("\\|", "|").replaceAll("\\\\", "\\")
  );
}

function readComparisonTable(source) {
  const marker = source.indexOf(comparisonTableMarker);
  if (marker < 0) return null;

  const from = source.indexOf("\n", marker) + 1;
  const block = source.slice(from).match(/^(?: *\|[^\n]*\| *(?:\n|$))+/)?.[0];
  if (!block) return null;

  const [header, divider, ...body] = block.trimEnd().split("\n");
  if (!divider) return null;
  const rules = readCells(divider);
  if (!rules.every(cell => /^:?-{3,}:?$/.test(cell))) return null;

  const yamlDoc = window.JustMDLexical.parseYaml(splitFrontmatter(source).yaml);
  const columnsMap = !yamlDoc.errors.length
    ? yamlDoc.toJS()?.litemark_tables?.[0]?.columns
    : undefined;

  const columns = readCells(header).map((name, index) => {
    const config = columnsMap && Object.hasOwn(columnsMap, name) && columnsMap[name] &&
      typeof columnsMap[name] === "object" ? columnsMap[name] : {};
    const { type, options, width, ...extras } = config;
    return {
      name, type: Object.hasOwn(tableTypes, type) ? type : (defaultTypes[name] ?? "text"),
      options: Array.isArray(options) ? options.map(String) : [...(defaultOptions[name] ?? [])],
      width: Number.isFinite(width) ? Math.min(560, Math.max(72, width)) : null,
      align: rules[index]?.startsWith(":") && rules[index]?.endsWith(":") ? "center"
        : rules[index]?.endsWith(":") ? "right" : "left",
      extras,
    };
  });

  const rows = body.map(line => {
    const cells = readCells(line);
    return columns.map((_, index) => cells[index] ?? "");
  });
  return { marker, from, to: from + block.length, columns, rows, trailingNewline: block.endsWith("\n") };
}

function writeComparisonTable({ columns, rows, trailingNewline }) {
  const escape = value => value.replaceAll("\\", "\\\\").replaceAll("|", "\\|").replace(/\r?\n/g, " ");
  const line = cells => "| " + cells.map(escape).join(" | ") + " |";
  const dividers = { left: "---", center: ":---:", right: "---:" };
  return [
    line(columns.map(column => column.name)),
    line(columns.map(column => dividers[column.align] ?? "---")),
    ...rows.map(line),
  ].join("\n") + (trailingNewline ? "\n" : "");
}

function writeComparisonFrontmatter(prefix, columns) {
  const yaml = window.JustMDLexical.parseYaml(splitFrontmatter(prefix).yaml);
  if (yaml.errors.length) return prefix;

  const entries = [];
  for (const column of columns) {
    const data = { ...column.extras };
    if (column.type !== "text" || Object.hasOwn(defaultTypes, column.name)) data.type = column.type;
    if (column.type === "single_select" || column.type === "multi_select") data.options = column.options;
    if (column.width) data.width = column.width;
    if (Object.keys(data).length) entries.push([column.name, data]);
  }

  const id = yaml.hasIn(["litemark_tables", "0"]) ? "0" : 0;
  const path = ["litemark_tables", id, "columns"];
  if (entries.length) {
    if (!yaml.contents) yaml.contents = yaml.createNode({});
    if (!yaml.has("litemark_tables")) yaml.set("litemark_tables", yaml.createNode({}));
    if (!yaml.hasIn(["litemark_tables", id])) yaml.setIn(["litemark_tables", id], yaml.createNode({}));
    yaml.setIn(path, yaml.createNode(Object.fromEntries(entries)));
  } else if (yaml.hasIn(path)) {
    yaml.deleteIn(path);
  } else {
    return prefix;
  }

  return "---\n" + yaml.toString({ lineWidth: 0 }).trimEnd() + "\n---\n\n";
}

function tableElement(tag, className, content) {
  const element = document.createElement(tag);
  if (className) element.className = className;
  if (content) element.textContent = content;
  return element;
}

function tableButton(label, className, action) {
  const button = tableElement("button", className, label);
  button.type = "button";
  button.addEventListener("click", action);
  return button;
}

function tableSelect(choices, current, label, changed) {
  const select = tableElement("select");
  select.setAttribute("aria-label", label);
  for (const [value, text] of choices) {
    const option = tableElement("option", "", text);
    option.value = value;
    select.append(option);
  }
  select.value = current;
  select.addEventListener("change", () => changed(select.value));
  return select;
}

function moveItem(items, from, to) {
  const [item] = items.splice(from, 1);
  items.splice(to, 0, item);
}

function emptyColumn(columns) {
  let name = "新列";
  for (let number = 2; columns.some(column => column.name === name); number++) name = "新列 " + number;
  return { name, type: "text", options: [], width: null, align: "left", extras: {} };
}

function mountComparisonTable(container, draft, onChange = () => {}, inline = false) {
  let dragging = null;
  const now = () => performance.now();

  function change(action, draw = true) {
    const startedAt = now();
    action();
    if (draw) render();
    onChange(startedAt);
  }

  function addRow() {
    change(() => draft.rows.push(draft.columns.map(() => "")));
  }

  function addColumn(position = draft.columns.length) {
    change(() => {
      draft.columns.splice(position, 0, emptyColumn(draft.columns));
      for (const row of draft.rows) row.splice(position, 0, "");
    });
  }

  function handleDrop(target, kind, index) {
    target.addEventListener("dragover", event => {
      if (dragging?.kind !== kind) return;
      event.preventDefault();
      event.dataTransfer.dropEffect = "move";
      target.classList.add("drop-target");
    });
    target.addEventListener("dragleave", () => target.classList.remove("drop-target"));
    target.addEventListener("drop", event => {
      event.preventDefault();
      target.classList.remove("drop-target");
      if (dragging?.kind !== kind || dragging.index === index) return;

      const from = dragging.index;
      dragging = null;
      change(() => {
        if (kind === "row") {
          moveItem(draft.rows, from, index);
        } else {
          moveItem(draft.columns, from, index);
          for (const row of draft.rows) moveItem(row, from, index);
        }
      });
    });
  }

  function dragHandle(kind, index, label) {
    const handle = tableElement("span", "drag-handle", "⠿");
    handle.title = label;
    handle.draggable = true;
    handle.addEventListener("dragstart", event => {
      dragging = { kind, index };
      event.dataTransfer.effectAllowed = "move";
      event.dataTransfer.setData("text/plain", label);
    });
    handle.addEventListener("dragend", () => {
      dragging = null;
      container.querySelectorAll(".drop-target").forEach(target => target.classList.remove("drop-target"));
    });
    return handle;
  }

  function handleResize(handle, column, refreshWidths) {
    handle.addEventListener("pointerdown", event => {
      event.preventDefault();
      const startX = event.clientX;
      const startWidth = handle.closest("th").getBoundingClientRect().width;
      handle.setPointerCapture(event.pointerId);

      const resize = move => {
        column.width = Math.min(560, Math.max(72, Math.round(startWidth + move.clientX - startX)));
        refreshWidths();
      };
      handle.addEventListener("pointermove", resize);
      handle.addEventListener("lostpointercapture", () => {
        handle.removeEventListener("pointermove", resize);
        if (column.width !== null) onChange(now());
      }, { once: true });
    });
    handle.addEventListener("dblclick", () => change(() => {
      column.width = null;
      refreshWidths();
    }, false));
  }

  function colorTag(value, options) {
    const index = Math.max(0, options.indexOf(value)) % tagColors.length;
    const tag = tableElement("span", "tag", value);
    tag.style.backgroundColor = tagColors[index];
    return tag;
  }

  function optionInput(action) {
    const input = tableElement("input", "table-option-input");
    input.setAttribute("aria-label", "新增标签");
    input.placeholder = "新增标签，回车确认";
    input.addEventListener("keydown", event => {
      if (event.key !== "Enter" || !input.value.trim()) return;
      event.preventDefault();
      const value = input.value.trim();
      input.value = "";
      action(value);
    });
    return input;
  }

  function columnMenu(column, index) {
    const menu = tableElement("details", "column-menu");
    const toggle = tableElement("summary", "", "⋯");
    toggle.setAttribute("aria-label", column.name + "列设置");
    const options = tableElement("div", "column-options");
    options.append(tableSelect(Object.entries(tableTypes), column.type, column.name + "属性类型", value => {
      change(() => { column.type = value; });
    }));

    if (column.type === "single_select" || column.type === "multi_select") {
      for (const option of column.options) {
        options.append(tableButton(option + " ×", "option-remove", () => change(() => {
          column.options = column.options.filter(value => value !== option);
          for (const row of draft.rows) {
            row[index] = row[index].split(",").map(value => value.trim()).filter(value => value !== option).join(", ");
          }
        })));
      }
      options.append(optionInput(value => {
        if (!column.options.includes(value)) change(() => column.options.push(value));
      }));
    }

    for (const [direction, label] of [[1, "升序"], [-1, "降序"]]) {
      options.append(tableButton(label, "", () => change(() => {
        draft.rows.sort((first, second) => direction * first[index].localeCompare(second[index], "zh-CN", { numeric: true }));
      })));
    }

    options.append(tableButton(column.align === "center" ? "左对齐" : "居中对齐", "", () => change(() => {
      column.align = column.align === "center" ? "left" : "center";
    })));
    options.append(tableButton("向右插入列", "", () => addColumn(index + 1)));

    const remove = tableButton("删除列", "negative", () => change(() => {
      draft.columns.splice(index, 1);
      for (const row of draft.rows) row.splice(index, 1);
    }));
    remove.disabled = draft.columns.length === 1;
    options.append(remove);
    menu.append(toggle, options);
    return menu;
  }

  function tagEditor(column, row, index, label) {
    const menu = tableElement("details", "tag-editor");
    const summary = tableElement("summary");
    summary.setAttribute("aria-label", label);
    const options = tableElement("div", "tag-options");
    const multiple = column.type === "multi_select";
    const values = () => multiple ? row[index].split(",").map(value => value.trim()).filter(Boolean)
      : [row[index]].filter(Boolean);

    function refresh() {
      summary.replaceChildren(...values().map(value => colorTag(value, column.options)));
      if (!values().length) summary.textContent = "选标签";
      options.replaceChildren();
      for (const tag of new Set([...column.options, ...values()])) {
        const selected = values().includes(tag);
        const choice = tableButton("", "tag-choice", () => change(() => {
          row[index] = multiple
            ? (selected ? values().filter(value => value !== tag) : [...values(), tag]).join(", ")
            : (selected ? "" : tag);
          if (!multiple) menu.open = false;
          refresh();
        }, false));
        choice.append(colorTag(tag, column.options));
        if (selected) choice.append(" ✓");
        choice.setAttribute("aria-pressed", String(selected));
        options.append(choice);
      }
      options.append(optionInput(value => change(() => {
        if (!column.options.includes(value)) column.options.push(value);
        row[index] = multiple ? [...new Set([...values(), value])].join(", ") : value;
        refresh();
      }, false)));
    }

    refresh();
    menu.append(summary, options);
    return menu;
  }

  function makeCell(column, row, index, rowIndex) {
    const label = "第 " + (rowIndex + 1) + " 行 · " + column.name;
    if (column.type === "single_select" || column.type === "multi_select") {
      return tagEditor(column, row, index, label);
    }

    const input = tableElement("input");
    input.type = column.type === "date" || column.type === "url" ? column.type : "text";
    input.setAttribute("aria-label", label);
    input.value = row[index];

    if (column.type === "date") {
      const menu = tableElement("details", "date-editor");
      const summary = tableElement("summary", "", row[index] || "选日期");
      summary.setAttribute("aria-label", label + "日历");
      const panel = tableElement("div", "date-options");
      const setDate = value => change(() => {
        input.value = value;
        row[index] = value;
        summary.textContent = value || "选日期";
        menu.open = false;
      }, false);
      input.addEventListener("change", () => setDate(input.value));
      const today = () => {
        const date = new Date();
        const shift = date.getTimezoneOffset() * 60_000;
        return new Date(date.getTime() - shift).toISOString().slice(0, 10);
      };
      panel.append(input, tableButton("今天", "", () => setDate(today())), tableButton("清除", "", () => setDate("")));
      menu.append(summary, panel);
      return menu;
    }

    if (column.type === "url") {
      const cell = tableElement("div", "url-editor");
      const link = tableElement("a", "inline-link", "↗");
      link.target = "_blank";
      link.rel = "noopener noreferrer";
      link.setAttribute("aria-label", label + "打开链接");
      const setLink = value => {
        if (/^https?:\/\//i.test(value)) link.href = value;
        else link.removeAttribute("href");
      };
      setLink(input.value);
      input.addEventListener("input", () => change(() => {
        row[index] = input.value;
        setLink(input.value);
      }, false));
      cell.append(link, input);
      return cell;
    }

    input.addEventListener("input", () => change(() => { row[index] = input.value; }, false));
    return input;
  }

  function render() {
    const { columns, rows } = draft;
    const frame = tableElement("div", "interactive-table-frame");
    const table = tableElement("table", "interactive-table");
    const columnsElement = document.createElement("colgroup");
    const colElements = columns.map(() => document.createElement("col"));
    columnsElement.append(...colElements);

    const refreshWidths = () => {
      const width = columns.reduce((sum, column, index) => {
        const pixels = column.width ?? (column.type === "url" ? 164 : 132);
        colElements[index].style.width = column.width ? pixels + "px" : "";
        return sum + pixels;
      }, 0);
      frame.style.width = width + "px";
    };

    const head = table.createTHead().insertRow();
    for (const [index, column] of columns.entries()) {
      const header = tableElement("th");
      header.scope = "col";
      header.dataset.align = column.align;
      const group = tableElement("div", "column-heading");
      const name = tableElement("input");
      name.value = column.name;
      name.setAttribute("aria-label", "第 " + (index + 1) + " 列名称");
      name.addEventListener("change", () => change(() => {
        const newName = name.value.trim();
        if (!newName || columns.some(other => other !== column && other.name === newName)) {
          name.value = column.name;
          return;
        }
        column.name = newName;
      }));
      const resize = tableElement("span", "column-resize");
      resize.title = "拖动调整列宽，双击恢复";
      group.append(dragHandle("column", index, "拖动列"), name, columnMenu(column, index));
      header.append(group, resize);
      handleResize(resize, column, refreshWidths);
      handleDrop(header, "column", index);
      head.append(header);
    }

    const body = table.createTBody();
    for (const [rowIndex, row] of rows.entries()) {
      const bodyRow = body.insertRow();
      handleDrop(bodyRow, "row", rowIndex);
      for (const [index, column] of columns.entries()) {
        const cell = bodyRow.insertCell();
        cell.dataset.align = column.align;
        cell.append(makeCell(column, row, index, rowIndex));
        if (index !== 0) continue;
        const actions = tableElement("div", "row-actions");
        const remove = tableButton("×", "row-remove", () => change(() => rows.splice(rowIndex, 1)));
        remove.setAttribute("aria-label", "删除第 " + (rowIndex + 1) + " 行");
        actions.append(dragHandle("row", rowIndex, "拖动行"), remove);
        cell.append(actions);
      }
    }

    table.prepend(columnsElement);
    frame.append(table);
    if (inline) {
      const rowAdd = tableButton("+", "table-edge-add table-add-row", addRow);
      const colAdd = tableButton("+", "table-edge-add table-add-column", () => addColumn());
      rowAdd.setAttribute("aria-label", "添加行");
      colAdd.setAttribute("aria-label", "添加列");
      frame.append(rowAdd, colAdd);
    }
    container.replaceChildren(frame);
    refreshWidths();
  }

  render();
  return { addRow, addColumn };
}

function openComparisonTable() {
  if (!active || loading || active.mode !== "source") return;

  dialogTable = readComparisonTable(draftSource(active.draft, getComparisonSample(active.sample)));
  applyTable.disabled = !dialogTable;
  for (const button of tableActions) button.disabled = !dialogTable;
  tableStatus.hidden = Boolean(dialogTable);
  if (dialogTable) dialogControls = mountComparisonTable(tableHost, dialogTable);
  else {
    tableStatus.textContent = "当前源码中找不到交互样本表格。请检查表格，或恢复当前样本。";
    tableHost.replaceChildren();
  }
  tableDialog.showModal();
}

document.querySelector("#open-table").addEventListener("click", openComparisonTable);
document.querySelector("#close-table").addEventListener("click", () => tableDialog.close());
document.querySelector('[data-table-add="row"]').addEventListener("click", () => dialogControls?.addRow());
document.querySelector('[data-table-add="column"]').addEventListener("click", () => dialogControls?.addColumn());
applyTable.addEventListener("click", () => {
  if (!active || !dialogTable) return;
  const startedAt = performance.now();
  const editor = active;
  const original = draftSource(editor.draft, getComparisonSample(editor.sample));
  const { from, to, columns } = dialogTable;
  const { prefix } = splitFrontmatter(original);
  const body = original.slice(prefix.length, from) + writeComparisonTable(dialogTable) + original.slice(to);
  changeSource(editor, writeComparisonFrontmatter(prefix, columns) + body);
  tableDialog.close();
  recordTableTiming(editor, startedAt);
});
