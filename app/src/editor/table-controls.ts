import { cellText, cellValue, columnTypes, MarkdownTable, readTableSchemas, type Column, type ColumnType } from "./table-data";
import type { TableSource, TextEdit } from "../bridge/documents";
import "../styles/tables.css";

type Change = (table: MarkdownTable) => void;
type EditSession = { source: TableSource; commit: (edits: TextEdit[]) => Promise<void> };
type Drag = { table: HTMLTableElement; kind: "row" | "column"; index: number };
type CellPosition = { table: string; row: number; column: number };
type TextCellEditor = {
  cell: HTMLTableCellElement;
  input: HTMLInputElement;
  composing: boolean;
  original?: string;
  commit?: (value: string) => Promise<void>;
};
const button = (text: string, label = text) => {
  const control = document.createElement("button");
  control.type = "button";
  control.textContent = text;
  control.setAttribute("aria-label", label);
  control.title = label;
  control.className = "table-editor-ui";
  return control;
};

export class TableControls {
  private schemas = readTableSchemas("");
  private readonly decorated = new WeakMap<HTMLTableElement, {
    source?: HTMLTableElement;
    schema: string;
    frame: HTMLElement;
    widget: HTMLElement;
  }>();
  private readonly popup = document.createElement("div");
  private drag: Drag | undefined;
  private documentId: number | undefined;
  private textEditor: TextCellEditor | undefined;
  private textCommit: Promise<boolean> | undefined;
  private activation = 0;

  constructor(private readonly preview: HTMLElement, private readonly instant: HTMLElement,
    private readonly load: (index: number, inline?: boolean) => Promise<EditSession>,
    private readonly openLink: (url: string) => void, private readonly reportError: (error: unknown) => void) {
    this.popup.className = "table-popover table-editor-ui";
    this.popup.popover = "auto";
    this.popup.setAttribute("role", "dialog");
    this.popup.setAttribute("aria-label", "表格设置");
    document.body.append(this.popup);
    const observer = new MutationObserver((records) => {
      for (const record of records) {
        for (const node of record.addedNodes) {
          if (!(node instanceof Element)) continue;
          if (node instanceof HTMLTableElement && node.matches("table[data-md-table]")) this.decorateTable(node);
          else for (const table of node.querySelectorAll<HTMLTableElement>("table[data-md-table]")) this.decorateTable(table);
        }
      }
    });
    for (const root of [preview, instant]) observer.observe(root, { childList: true, subtree: true });
  }

  setFrontmatter(raw: string, documentId: number, redraw = true): void {
    this.documentId = documentId;
    this.schemas = readTableSchemas(raw);
    if (!redraw) return;
    for (const root of [this.preview, this.instant]) {
      for (const table of root.querySelectorAll<HTMLTableElement>("table[data-md-table]")) this.decorateTable(table, true);
    }
  }

  get isComposing(): boolean { return this.textEditor?.composing === true; }

  async editInsertedTable(table: HTMLTableElement): Promise<void> {
    if (this.instant.hidden || !this.instant.contains(table)) return;
    this.decorateTable(table);
    const index = table.dataset.mdTable;
    if (index === undefined) return;
    table.tBodies[0]?.rows[0]?.cells[0]?.scrollIntoView({ block: "nearest", inline: "nearest" });
    await this.openTextEditor({ table: index, row: 0, column: 0 }, true);
  }

  tableScroll(index: number, position?: number): number {
    const table = this.findTable(String(index));
    if (!table) return 0;
    this.decorateTable(table);
    const frame = this.decorated.get(table)?.frame;
    if (!frame) return 0;
    if (position !== undefined) frame.scrollLeft = position;
    return frame.scrollLeft;
  }

  finishTextEdit(): Promise<boolean> {
    if (this.textCommit) return this.textCommit;
    const editor = this.textEditor;
    if (!editor) return Promise.resolve(true);
    if (editor.composing) return Promise.resolve(false);
    const value = editor.input.value;
    const commit = editor.commit;
    if (!commit || value === editor.original) {
      this.closeTextEditor(editor);
      return Promise.resolve(true);
    }
    editor.input.readOnly = true;
    this.textCommit = Promise.resolve().then(() => commit(value)).then(() => {
      this.closeTextEditor(editor);
      return true;
    }, (error: unknown) => {
      editor.input.readOnly = false;
      this.reportError(error);
      return false;
    }).finally(() => { this.textCommit = undefined; });
    return this.textCommit;
  }

  private decorateTable(table: HTMLTableElement, redraw = false): void {
    if (!this.preview.contains(table) && !this.instant.contains(table)) return;
    const editable = this.instant.contains(table);
    const schema = this.schemas[table.dataset.mdTable!]?.columns;
    const previous = this.decorated.get(table);
    const fingerprint = JSON.stringify(schema ?? {});
    if (!previous) {
      this.prepare(table, editable, schema);
    } else if (redraw && previous.source && previous.schema !== fingerprint) {
      const fresh = previous.source.cloneNode(true) as HTMLTableElement;
      const scroll = previous.frame.scrollLeft;
      previous.widget.replaceWith(fresh);
      this.prepare(fresh, editable, schema);
      const mounted = this.decorated.get(fresh);
      if (mounted) mounted.frame.scrollLeft = scroll;
    }
  }

  private prepare(table: HTMLTableElement, editable: boolean, schema?: Record<string, Column>): void {
    const headers = Array.from(table.tHead?.rows[0]?.cells ?? []);
    if (!headers.length) return;
    const source = editable ? table.cloneNode(true) as HTMLTableElement : undefined;
    const widget = document.createElement("div");
    widget.className = "table-widget";
    if (table.dataset.mdLine) widget.dataset.mdLine = table.dataset.mdLine;
    const frame = document.createElement("div");
    frame.className = "doc-table-frame";
    this.decorated.set(table, { source, schema: JSON.stringify(schema ?? {}), frame, widget });
    table.replaceWith(widget);
    widget.append(frame);
    frame.append(table);
    const rows = Array.from(table.tBodies[0]?.rows ?? []);
    const columns = document.createElement("colgroup");
    table.prepend(columns);
    for (const [index, head] of headers.entries()) {
      const name = head.textContent.trim();
      const spec: Column | undefined = schema && Object.hasOwn(schema, name) ? schema[name] : undefined;
      const kind = spec?.type && Object.hasOwn(columnTypes, spec.type) ? spec.type : "text";
      head.dataset.columnIcon = { text: "Aa", single_select: "◉", multi_select: "☰", date: "◷", url: "↗" }[kind];
      const column = document.createElement("col");
      columns.append(column);
      if (typeof spec?.width === "number") column.style.width = `${Math.min(560, Math.max(72, spec.width))}px`;
      if (editable) this.headerControls(table, head, index, column);
      for (const [rowIndex, row] of rows.entries()) {
        const cell = row.cells[index];
        if (!cell) continue;
        const value = cell.textContent.trim();
        cell.dataset.columnType = kind;
        if (kind === "single_select" || kind === "multi_select") {
          const tags = (kind === "multi_select" ? value.split(",") : [value]).map((tag) => tag.trim()).filter(Boolean);
          cell.replaceChildren(...tags.map((name) => {
            const tag = document.createElement("span");
            tag.className = "table-tag";
            let hash = 0;
            for (let i = 0; i < name.length; i++) hash = (hash * 31 + name.charCodeAt(i)) | 0;
            const tone = Math.abs(hash) % 5;
            tag.style.setProperty("--table-tag-bg", `var(--tag-${tone}-bg, var(--default-tag-bg))`);
            tag.style.setProperty("--table-tag-fg", `var(--tag-${tone}-fg, var(--foreground))`);
            tag.textContent = name;
            return tag;
          }));
        } else if (kind === "url" && value) {
          const url = cell.querySelector("a[href]")?.getAttribute("href") ?? value;
          const link = button("↗", "打开链接");
          link.classList.add("table-link");
          link.onclick = (event) => { event.stopPropagation(); this.openLink(url); };
          link.innerHTML = '<svg aria-hidden="true" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M18 13v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h6m4-3h6v6m0-6L10 14"/></svg>';
          cell.prepend(link);
        }
        if (!value && kind !== "text") {
          const hint = document.createElement("span");
          hint.className = "table-cell-placeholder";
          hint.textContent = !editable ? "—" : kind === "date" ? "选择日期…" : kind === "url" ? "输入链接…" : "选择…";
          cell.append(hint);
        }
        if (!editable) continue;
        cell.tabIndex = 0;
        const position = { table: table.dataset.mdTable!, row: rowIndex, column: index };
        if (kind === "text") {
          this.bindTextCell(cell, position, name);
          continue;
        }
        cell.addEventListener("pointerdown", (event) => {
          if (!(event.target as Element).closest("button")) this.keepTextFocus(event);
        });
        cell.addEventListener("click", (event) => {
          if (!(event.target as HTMLElement).closest("button")) void this.editCell(position).catch(this.reportError);
        });
        cell.addEventListener("keydown", (event) => {
          if (event.key === "Enter" && event.target === cell) {
            event.preventDefault();
            void this.editCell(position).catch(this.reportError);
          }
        });
      }
    }
    const manualWidth = Array.from(columns.children).some((column) => (column as HTMLElement).style.width);
    if (manualWidth) {
      table.dataset.manualWidth = "";
      this.sizeColumns(table, columns);
    }
    if (!editable) return;
    for (const [index, row] of rows.entries()) {
      const cell = row.cells[0];
      if (!cell) continue;
      const grip = this.grip(table, "row", index, cell);
      grip.onclick = (event) => {
        event.stopPropagation();
        const remove = button("删除此行");
        remove.onclick = () => this.change(table, (data) => data.rows.splice(index, 1));
        const insert = button("向下插入行");
        insert.onclick = () => this.change(table, (data) => data.rows.splice(index + 1, 0, data.headers.map(() => "")));
        this.showPopup(grip, remove, insert);
      };
    }
    const addColumn = button("+", "新增列");
    addColumn.classList.add("table-add-column");
    addColumn.onpointerdown = (event) => this.keepTextFocus(event);
    addColumn.onclick = () => this.change(table, (data) => data.insertColumn(data.headers.length));
    widget.append(addColumn);
    const addRow = button("+", "新增行");
    addRow.classList.add("table-add-row");
    addRow.onpointerdown = (event) => this.keepTextFocus(event);
    widget.append(addRow);
    addRow.onclick = () => this.change(table, (data) => data.rows.push(data.headers.map(() => "")));

  }

  private sizeColumns(table: HTMLTableElement, columns: HTMLElement): void {
    const sizes = [...columns.children].map((column) => Number.parseFloat((column as HTMLElement).style.width) || 72);
    table.style.minWidth = `${sizes.reduce((total, width) => total + width, 0)}px`;
  }

  private headerControls(table: HTMLTableElement, head: HTMLTableCellElement, index: number, column: HTMLElement): void {
    const menu = button("⋯", "列属性与操作");
    menu.classList.add("table-column-menu");
    menu.onpointerdown = (event) => this.keepTextFocus(event);
    menu.onclick = () => void this.editColumn(table.dataset.mdTable!, index).catch(this.reportError);
    head.append(menu);
    this.grip(table, "column", index, head);
    const resize = button("", "拖动调整列宽，双击恢复自适应");
    resize.classList.add("table-resize");
    let drag: { x: number; width: number; old: string } | undefined;
    resize.onpointerdown = (event) => {
      if (event.button !== 0) return;
      this.keepTextFocus(event);
      resize.setPointerCapture(event.pointerId);
      drag = { x: event.clientX, width: head.getBoundingClientRect().width, old: column.style.width };
    };
    resize.onpointermove = (event) => {
      if (!drag) return;
      column.style.width = `${Math.max(72, Math.min(560, drag.width + event.clientX - drag.x))}px`;
      this.sizeColumns(table, column.parentElement!);
    };
    resize.onlostpointercapture = () => {
      const initial = drag;
      drag = undefined;
      if (initial && initial.old !== column.style.width) this.change(table, (data) => data.resize(index, Number.parseFloat(column.style.width)));
    };
    resize.onpointercancel = () => {
      if (drag) {
        column.style.width = drag.old;
        if (table.hasAttribute("data-manual-width")) this.sizeColumns(table, column.parentElement!);
        else table.style.removeProperty("min-width");
      }
      drag = undefined;
    };
    resize.ondblclick = () => this.change(table, (data) => data.resize(index));
    head.append(resize);
  }

  private grip(table: HTMLTableElement, kind: Drag["kind"], index: number, cell: HTMLTableCellElement): HTMLButtonElement {
    const grip = button("", kind === "row" ? "拖动或管理该行" : "拖动调整列顺序");
    grip.classList.add(`table-${kind}-grip`);
    grip.draggable = true;
    grip.ondragstart = (event) => {
      this.drag = { table, kind, index };
      event.dataTransfer?.setData("text/plain", grip.title);
    };
    grip.ondragend = () => { this.drag = undefined; };
    const target = kind === "column" ? cell : cell.parentElement!;
    target.addEventListener("dragover", (event) => {
      if (this.drag?.table === table && this.drag.kind === kind) event.preventDefault();
    });
    target.addEventListener("drop", (event) => {
      const drag = this.drag;
      if (!drag || drag.table !== table || drag.kind !== kind) return;
      event.preventDefault();
      event.stopPropagation();
      this.drag = undefined;
      this.change(table, (data) => kind === "row" ? data.moveRow(drag.index, index) : data.moveColumn(drag.index, index));
    });
    cell.append(grip);
    return grip;
  }

  private change(table: HTMLTableElement, update: Change): void {
    if (this.popup.matches(":popover-open")) this.popup.hidePopover();
    void this.finishTextEdit().then(async (finished) => {
      if (!finished) return;
      const { data, commit } = await this.session(table);
      update(data);
      await commit(data.edits());
    }).catch(this.reportError);
  }

  private async session(table: HTMLTableElement, inline = false) {
    const index = Number(table.dataset.mdTable);
    const session = await this.load(index, inline);
    return { data: new MarkdownTable(index, session.source), commit: session.commit };
  }

  private bindTextCell(cell: HTMLTableCellElement, position: CellPosition, name: string): void {
    cell.dataset.textCell = name;
    const display = document.createElement("span");
    display.className = "table-cell-value";
    display.append(...cell.childNodes);
    cell.append(display);
    const open = () => { void this.openTextEditor(position); };
    cell.addEventListener("pointerdown", (event) => {
      if (event.button !== 0 || !this.textEditor || this.textEditor.cell === cell || (event.target as Element).closest("button")) return;
      // Capture the next cell before the current input blurs and its table is rendered again.
      event.preventDefault();
      open();
    });
    cell.addEventListener("click", (event) => {
      if (!(event.target as Element).closest("button, input")) open();
    });
    cell.addEventListener("keydown", (event) => {
      if (event.target !== cell || (event.key !== "Enter" && event.key !== "F2")) return;
      event.preventDefault();
      open();
    });
  }

  private keepTextFocus(event: PointerEvent): void {
    if (event.button === 0 && this.textEditor) event.preventDefault();
  }

  private findTable(index: string): HTMLTableElement | undefined {
    if (this.instant.hidden) return undefined;
    return this.instant.querySelector<HTMLTableElement>(`table[data-md-table="${CSS.escape(index)}"]`) ?? undefined;
  }

  private findCell({ table, row, column }: CellPosition): HTMLTableCellElement | undefined {
    return this.findTable(table)?.tBodies[0]?.rows[row]?.cells[column];
  }

  private async openTextEditor(position: CellPosition, selectContents = false): Promise<void> {
    const documentId = this.documentId;
    const request = ++this.activation;
    if (this.textEditor && this.textEditor.cell === this.findCell(position)) return;
    if (!await this.finishTextEdit() || this.documentId !== documentId || request !== this.activation) return;
    const cell = this.findCell(position);
    if (!cell?.hasAttribute("data-text-cell")) return;
    const input = document.createElement("input");
    input.type = "text";
    input.className = "table-editor-ui table-cell-input";
    input.setAttribute("aria-label", `编辑 ${cell.dataset.textCell}`);
    input.spellcheck = false;
    input.readOnly = true;
    input.value = cell.querySelector(".table-cell-value")?.textContent ?? "";
    const editor: TextCellEditor = { cell, input, composing: false };
    this.textEditor = editor;
    cell.append(input);
    input.focus({ preventScroll: true });
    input.addEventListener("blur", () => { void this.finishTextEdit(); });
    input.addEventListener("compositionstart", () => { editor.composing = true; });
    input.addEventListener("compositionend", () => {
      editor.composing = false;
      if (document.activeElement !== input) queueMicrotask(() => { void this.finishTextEdit(); });
    });
    input.addEventListener("keydown", (event) => {
      if (event.isComposing || editor.composing) return;
      if (event.key === "Escape" && !this.textCommit) {
        event.preventDefault();
        event.stopPropagation();
        this.closeTextEditor(editor);
        cell.focus({ preventScroll: true });
        return;
      }
      const next = event.key === "Tab" && !event.ctrlKey && !event.metaKey && !event.altKey
        ? this.adjacentCell(position, cell, event.shiftKey)
        : event.key === "Enter" ? position : undefined;
      if (!next) return;
      event.preventDefault();
      if (event.key === "Tab" && this.findCell(next)?.hasAttribute("data-text-cell")) void this.openTextEditor(next);
      else void this.finishTextEdit().then((finished) => {
        if (finished && this.documentId === documentId && document.activeElement === document.body) {
          this.findCell(next)?.focus({ preventScroll: true });
        }
      });
    });
    try {
      const { data, commit } = await this.session(cell.closest("table")!, true);
      if (this.textEditor !== editor) return;
      const { row, column } = position;
      editor.original = input.value = data.rows[row][column];
      editor.commit = (value) => commit(data.textCellEdit(row, column, value));
      input.readOnly = false;
      input.setSelectionRange(selectContents ? 0 : input.value.length, input.value.length);
    } catch (error) {
      if (this.textEditor !== editor) return;
      this.closeTextEditor(editor);
      this.reportError(error);
    }
  }

  private adjacentCell(position: CellPosition, cell: HTMLTableCellElement, backwards: boolean): CellPosition | undefined {
    const body = cell.parentElement?.parentElement as HTMLTableSectionElement | undefined;
    if (!body) return undefined;
    const cells = Array.from(body.rows).flatMap((row) => Array.from(row.cells));
    const next = cells[cells.indexOf(cell) + (backwards ? -1 : 1)];
    if (!next) return undefined;
    return { table: position.table, row: (next.parentElement as HTMLTableRowElement).sectionRowIndex, column: next.cellIndex };
  }

  private closeTextEditor(editor: TextCellEditor): void {
    if (this.textEditor === editor) this.textEditor = undefined;
    editor.input.remove();
  }

  private async editCell(position: CellPosition): Promise<void> {
    if (!await this.finishTextEdit()) return;
    const cell = this.findCell(position);
    if (!cell) return;
    const { row, column } = position;
    const table = cell.closest("table")!;
    const { data, commit } = await this.session(table);
    if (!cell.isConnected) return;
    const spec = data.columns[column];
    const type = spec.type ?? "text";
    const input = document.createElement("input");
    input.type = type === "date" ? "date" : "text";
    input.setAttribute("aria-label", `编辑 ${cellText(data.headers[column])}`);
    input.value = cellText(data.rows[row][column]);
    const actions: HTMLElement[] = [];
    let value = () => cellValue(input.value);
    if (type === "date") {
      const today = button("今天");
      today.onclick = () => {
        const now = new Date();
        input.value = new Date(now.getTime() - now.getTimezoneOffset() * 60_000).toISOString().slice(0, 10);
      };
      const clear = button("清除");
      clear.onclick = () => { input.value = ""; };
      actions.push(today, clear);
    } else if (type === "single_select" || type === "multi_select") {
      const multiple = type === "multi_select";
      const selected = new Set((multiple ? input.value.split(",") : [input.value]).map((tag) => tag.trim()).filter(Boolean));
      const options = [...new Set([...(Array.isArray(spec.options) ? spec.options.map(String) : []), ...selected])];
      const list = document.createElement("div");
      list.className = "table-option-list";
      input.placeholder = "搜索或新建标签";
      input.value = "";
      const render = () => {
        list.replaceChildren(...options.filter((option) => option.toLocaleLowerCase().includes(input.value.toLocaleLowerCase())).map((option) => {
          const choose = button(option);
          choose.setAttribute("aria-pressed", String(selected.has(option)));
          choose.onclick = () => { if (selected.has(option)) selected.delete(option); else { if (!multiple) selected.clear(); selected.add(option); } render(); };
          return choose;
        }));
      };
      const add = button("新建标签");
      const createTag = () => {
        const tag = input.value.trim();
        if (!tag || (multiple && tag.includes(","))) return;
        if (!options.includes(tag)) options.push(tag);
        if (!multiple) selected.clear();
        selected.add(tag);
        input.value = "";
        render();
      };
      add.onclick = createTag;
      input.oninput = render;
      input.onkeydown = (event) => { if (event.key === "Enter") { event.preventDefault(); createTag(); } };
      render();
      value = () => { spec.options = options; return cellValue([...selected].join(", ")); };
      actions.push(list, add);
    }
    const apply = button("保存");
    apply.onclick = () => {
      data.rows[row][column] = value();
      this.save(data, commit);
    };
    if (!input.onkeydown) input.onkeydown = (event) => { if (event.key === "Enter") { event.preventDefault(); apply.click(); } };
    this.showPopup(cell, input, ...actions, apply);
    input.focus({ preventScroll: true });
  }

  private async editColumn(tableIndex: string, index: number): Promise<void> {
    if (!await this.finishTextEdit()) return;
    const table = this.findTable(tableIndex);
    const anchor = table?.tHead?.rows[0]?.cells[index]?.querySelector<HTMLElement>(".table-column-menu");
    if (!table || !anchor) return;
    const { data, commit } = await this.session(table);
    if (!anchor.isConnected) return;
    const spec = data.columns[index];
    const name = document.createElement("input");
    name.value = cellText(data.headers[index]);
    name.setAttribute("aria-label", "列名");
    const choices = (values: Record<string, string>, label: string, active: string) => {
      const select = document.createElement("select");
      select.setAttribute("aria-label", label);
      for (const [value, text] of Object.entries(values)) select.add(new Option(text, value));
      select.value = active;
      return select;
    };
    const type = choices(columnTypes, "列类型", spec.type ?? "text");
    const align = choices({ left: "左对齐", center: "居中", right: "右对齐" }, "对齐", data.alignment[index]);
    const tags = document.createElement("input");
    tags.placeholder = "选项用逗号分隔";
    tags.setAttribute("aria-label", "可选项");
    tags.value = Array.isArray(spec.options) ? spec.options.join(", ") : "";
    const update = () => { tags.hidden = !["single_select", "multi_select"].includes(type.value); };
    type.onchange = update;
    update();
    const apply = button("应用列属性");
    apply.onclick = () => {
      if (!name.value.trim()) return;
      data.headers[index] = cellValue(name.value.trim());
      if (type.value === "text") delete spec.type;
      else spec.type = type.value as ColumnType;
      if (!tags.hidden) spec.options = [...new Set(tags.value.split(",").map((tag) => tag.trim()).filter(Boolean))];
      data.setAlignment(index, align.value as "left" | "center" | "right");
      this.save(data, commit);
    };
    const action = (label: string, mutate: Change) => {
      const control = button(label);
      control.onclick = () => { mutate(data); this.save(data, commit); };
      return control;
    };
    const remove = action("删除列", (model) => model.removeColumn(index));
    remove.disabled = data.headers.length < 2;
    this.showPopup(anchor, name, type, align, tags, apply, action("升序", (model) => model.sort(index, false)),
      action("降序", (model) => model.sort(index, true)), action("向右插入列", (model) => model.insertColumn(index + 1)), remove);
  }

  private save(data: MarkdownTable, commit: EditSession["commit"]): void {
    this.popup.hidePopover();
    void Promise.resolve().then(() => commit(data.edits())).catch(this.reportError);
  }

  private showPopup(anchor: HTMLElement, ...children: HTMLElement[]): void {
    if (this.popup.matches(":popover-open")) this.popup.hidePopover();
    this.popup.replaceChildren(...children);
    const rect = anchor.getBoundingClientRect();
    this.popup.showPopover();
    this.popup.style.left = `${Math.max(6, Math.min(rect.left, innerWidth - this.popup.offsetWidth - 6))}px`;
    this.popup.style.top = `${Math.max(6, Math.min(rect.bottom + 5, innerHeight - this.popup.offsetHeight - 6))}px`;
  }
}
