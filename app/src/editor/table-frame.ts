import "../styles/table-base.css";

export const markdownTable = "table[data-md-table]";

export function frameTable(table: HTMLTableElement): HTMLElement {
  const existing = table.parentElement;
  if (existing?.classList.contains("doc-table-frame")) return existing;
  const widget = document.createElement("div");
  widget.className = "table-widget";
  if (table.dataset.mdLine) widget.dataset.mdLine = table.dataset.mdLine;
  const frame = document.createElement("div");
  frame.className = "doc-table-frame";
  widget.append(frame);
  table.replaceWith(widget);
  frame.append(table);
  return frame;
}

export function frameTables(root: HTMLElement): void {
  for (const table of root.querySelectorAll<HTMLTableElement>(markdownTable)) frameTable(table);
}
