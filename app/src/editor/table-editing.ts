import type { TableSource, TextEdit } from "../bridge/documents";
import { markdownTable } from "./table-frame";
import { readTextCell } from "./table-text";

export type TableEditSession = { source: TableSource; commit: (edits: TextEdit[]) => Promise<void> };
type CellPosition = { table: string; row: number; column: number };
type EditingCell = {
  cell: HTMLTableCellElement;
  input: HTMLInputElement;
  display: HTMLElement;
  box: HTMLElement;
  composing: boolean;
  original?: string;
  commit?: (value: string) => Promise<void>;
};

const positionOf = (cell: HTMLTableCellElement, table: string): CellPosition => ({
  table, row: (cell.parentElement as HTMLTableRowElement).sectionRowIndex, column: cell.cellIndex,
});
const isTextCell = (cell: HTMLTableCellElement | undefined): cell is HTMLTableCellElement =>
  !!cell && (!cell.dataset.columnType || cell.dataset.columnType === "text");
const isTab = (event: KeyboardEvent): boolean =>
  event.key === "Tab" && !event.ctrlKey && !event.metaKey && !event.altKey;

export class TableTextEditor {
  private editor: EditingCell | undefined;
  private pending: Promise<boolean> | undefined;
  private activation = 0;

  constructor(private readonly root: HTMLElement, private readonly documentId: () => number | undefined,
    private readonly load: (index: number, inline: boolean) => Promise<TableEditSession>,
    private readonly reportError: (error: unknown) => void) {
    root.addEventListener("dblclick", (event) => {
      const position = this.eventCell(event);
      if (position) void this.open(position);
    });
    root.addEventListener("keydown", (event) => {
      const cell = event.target;
      if (event.defaultPrevented || event.isComposing || !(cell instanceof HTMLTableCellElement)) return;
      const position = this.cellPosition(cell);
      if (!position) return;
      if (isTab(event)) {
        event.preventDefault();
        this.move(position, cell, event.shiftKey);
      } else if ((event.key === "Enter" || event.key === "F2") && isTextCell(cell)) {
        event.preventDefault();
        void this.open(position);
      }
    });
  }

  get isComposing(): boolean { return this.editor?.composing === true; }

  keepFocus(event: PointerEvent): void {
    if (event.button === 0 && this.editor) event.preventDefault();
  }

  async editInsertedTable(table: HTMLTableElement): Promise<void> {
    if (!this.root.contains(table) || table.dataset.mdTable === undefined) return;
    table.tBodies[0]?.rows[0]?.cells[0]?.scrollIntoView({ block: "nearest", inline: "nearest" });
    await this.open({ table: table.dataset.mdTable, row: 0, column: 0 }, true);
  }

  finish(): Promise<boolean> {
    if (this.pending) return this.pending;
    const editor = this.editor;
    if (!editor) return Promise.resolve(true);
    if (editor.composing) return Promise.resolve(false);
    const value = editor.input.value;
    const commit = editor.commit;
    if (!commit || value === editor.original) {
      this.close(editor);
      return Promise.resolve(true);
    }
    editor.input.readOnly = true;
    this.pending = Promise.resolve().then(() => commit(value)).then(() => {
      this.close(editor);
      return true;
    }, (error: unknown) => {
      editor.input.readOnly = false;
      this.reportError(error);
      return false;
    }).finally(() => { this.pending = undefined; });
    return this.pending;
  }

  private eventCell(event: Event): CellPosition | undefined {
    if (!(event.target instanceof Element) || event.target.closest("button, input, a")) return;
    const cell = event.target.closest<HTMLTableCellElement>("td") ?? undefined;
    return isTextCell(cell) ? this.cellPosition(cell) : undefined;
  }

  private cellPosition(cell: HTMLTableCellElement): CellPosition | undefined {
    const table = cell.closest<HTMLTableElement>(markdownTable);
    if (this.root.hidden || !table || !this.root.contains(table) || cell.parentElement?.parentElement !== table.tBodies[0]) return;
    return positionOf(cell, table.dataset.mdTable!);
  }

  private findCell({ table, row, column }: CellPosition): HTMLTableCellElement | undefined {
    if (this.root.hidden) return undefined;
    return this.root.querySelector<HTMLTableElement>(`table[data-md-table="${CSS.escape(table)}"]`)?.tBodies[0]?.rows[row]?.cells[column];
  }

  private async open(position: CellPosition, selectContents = false): Promise<void> {
    const documentId = this.documentId();
    if (documentId === undefined || this.editor?.cell && this.editor.cell === this.findCell(position)) return;
    const request = ++this.activation;
    if (!await this.finish() || this.documentId() !== documentId || request !== this.activation) return;
    const cell = this.findCell(position);
    if (!isTextCell(cell)) return;
    const header = cell.closest("table")?.tHead?.rows[0]?.cells[position.column];
    const box = document.createElement("div");
    box.className = "table-cell-edit table-editor-ui";
    const display = document.createElement("span");
    display.className = "table-cell-value";
    display.append(...cell.childNodes);
    const input = document.createElement("input");
    input.type = "text";
    input.className = "table-editor-ui table-cell-input";
    input.setAttribute("aria-label", `编辑 ${header?.textContent.trim() || "单元格"}`);
    input.spellcheck = false;
    input.readOnly = true;
    input.value = display.textContent ?? "";
    cell.tabIndex = -1;
    const editor: EditingCell = { cell, input, display, box, composing: false };
    this.editor = editor;
    box.append(display, input);
    cell.append(box);
    document.getSelection()?.removeAllRanges();
    input.focus({ preventScroll: true });
    input.addEventListener("blur", () => { void this.finish(); });
    input.addEventListener("compositionstart", () => { editor.composing = true; });
    input.addEventListener("compositionend", () => {
      editor.composing = false;
      if (document.activeElement !== input) queueMicrotask(() => { void this.finish(); });
    });
    input.addEventListener("keydown", (event) => {
      if (event.isComposing || editor.composing) return;
      if (event.key === "Escape" && !this.pending) {
        event.preventDefault();
        event.stopPropagation();
        this.close(editor);
        cell.focus({ preventScroll: true });
        return;
      }
      if (isTab(event)) {
        event.preventDefault();
        this.move(position, cell, event.shiftKey);
      } else if (event.key === "Enter") {
        event.preventDefault();
        this.finishAndFocus(position);
      }
    });
    try {
      const { source, commit } = await this.load(Number(position.table), true);
      if (this.editor !== editor) return;
      const { original, edits } = readTextCell(source, position.row, position.column);
      editor.original = input.value = original;
      editor.commit = (value) => commit(edits(value));
      input.readOnly = false;
      input.setSelectionRange(selectContents ? 0 : input.value.length, input.value.length);
    } catch (error) {
      if (this.editor !== editor) return;
      this.close(editor);
      this.reportError(error);
    }
  }

  private move(position: CellPosition, cell: HTMLTableCellElement, backwards: boolean): void {
    const row = cell.parentElement as HTMLTableRowElement;
    const section = row.parentElement as HTMLTableSectionElement;
    const step = backwards ? -1 : 1;
    const nextRow = section.rows[position.row + step];
    const next = row.cells[position.column + step] ?? nextRow?.cells[backwards ? nextRow.cells.length - 1 : 0];
    const target = next ? positionOf(next, position.table) : position;
    if (isTextCell(next)) {
      void this.open(target).then(() => {
        if (this.editor?.input === document.activeElement && this.editor.cell === this.findCell(target)) {
          this.editor.cell.scrollIntoView({ block: "nearest", inline: "nearest" });
        }
      });
    } else this.finishAndFocus(target);
  }

  private finishAndFocus(position: CellPosition): void {
    const documentId = this.documentId();
    const request = ++this.activation;
    const previous = document.activeElement;
    void this.finish().then((finished) => {
      if (!finished || this.documentId() !== documentId || request !== this.activation ||
          (document.activeElement !== previous && document.activeElement !== document.body)) return;
      const destination = this.findCell(position);
      if (!destination) return;
      if (!destination.hasAttribute("tabindex")) destination.tabIndex = -1;
      destination.focus({ preventScroll: true });
      destination.scrollIntoView({ block: "nearest", inline: "nearest" });
    });
  }

  private close(editor: EditingCell): void {
    if (this.editor === editor) this.editor = undefined;
    editor.box.replaceWith(...editor.display.childNodes);
  }
}
