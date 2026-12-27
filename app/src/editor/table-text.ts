import type { TableSource, TextEdit } from "../bridge/documents";
import type { CellChange } from "./table-selection";

export const cellText = (raw: string) => raw.replace(/\\\|/g, "|").trim();
export function newMarkdownTable(text: string): string {
  const rows = text ? text.split(/\r\n?|\n/).map((line) => {
    const [first, ...rest] = line.split("\t");
    return `| ${cellValue(first)} | ${cellValue(rest.join(" "))} |`;
  }) : ["|  |  |"];
  return ["| 列1 | 列2 |", "| --- | --- |", ...rows].join("\n");
}

export const cellValue = (text: string) => text.replace(/\r\n?|\n/g, " ").replace(/(\\*)\|/g, (_, slashes: string) => slashes + (slashes.length % 2 === 0 ? "\\|" : "|"));

type CellSource = { from: number; to: number; value: string };

export function splitTableLine(line: string, obsidian = false): CellSource[] {
  const cells: CellSource[] = [];
  let start = 0;
  const addCell = (end: number) => {
    const source = line.slice(start, end);
    const value = source.trim();
    const from = start + (value ? source.length - source.trimStart().length : Math.floor(source.length / 2));
    cells.push({ from, to: from + value.length, value });
  };
  const separators = obsidian ? /\[\[(?:\\.|[^\]\\\r\n])+\]\]|\\.|\|/g : /\\.|\|/g;
  for (const token of line.matchAll(separators)) {
    if (token[0] !== "|") continue;
    addCell(token.index);
    start = token.index + 1;
  }
  addCell(line.length);
  if (cells.length > 1 && !cells[0].value) cells.shift();
  if (cells.length > 1 && !cells.at(-1)!.value && line.trimEnd().endsWith("|")) cells.pop();
  return cells;
}

export const tableIndent = (line: string) => /^[ \t]*(?:>[ \t]*)*(?:[-+*][ \t]+|\d+[.)][ \t]+)?/.exec(line)![0];

function readRow(table: TableSource, lines: string[], headerCount: number, row: number) {
  const index = row + 2;
  const rowText = lines[index];
  if (rowText === undefined) throw new Error("当前单元格已不可用。");
  const prefix = tableIndent(rowText).length;
  const source = rowText.slice(prefix);
  const cells = splitTableLine(source, table.obsidian);
  if (cells.length > headerCount) throw new Error("请先在源码中处理多出的单元格。");
  const point = (offset: number) => ({ line: table.firstLine + index, column: prefix + offset });

  function edits(values: ReadonlyMap<number, string>): TextEdit[] {
    const edits: TextEdit[] = [];
    const missing = new Map<number, string>();
    const extendsRow = [...values].some(([column, value]) => column >= cells.length && value.trim());
    for (const [column, text] of [...values].sort(([a], [b]) => a - b)) {
      if (column >= headerCount) throw new Error("当前单元格已不可用。");
      const cell = cells[column];
      const original = cell?.value ?? "";
      if (text.trim() === original) continue;
      const value = cellValue(text.trim());
      if (value === original) continue;
      if (!cell) {
        missing.set(column, value);
        continue;
      }
      const needsSpace = source[cell.to] === "|" && (value.match(/\\+$/)?.[0].length ?? 0) % 2 === 1;
      const insert = !value && !source.includes("|") && !extendsRow ? "| |" : value + (needsSpace ? " " : "");
      edits.push({ from: point(cell.from), to: point(cell.to), insert });
    }
    if (missing.size) {
      const end = source.trimEnd().length;
      const trailingSeparator = source[end - 1] === "|" && cells.at(-1)!.to < end;
      let insert = trailingSeparator ? "" : " |";
      const lastMissing = [...missing.keys()].at(-1)!;
      for (let column = cells.length; column <= lastMissing; column++) {
        insert += ` ${missing.get(column) ?? ""} |`;
      }
      edits.push({ from: point(end), to: point(end), insert });
    }
    return edits;
  }
  return { cells, edits };
}

export function readTextCell(table: TableSource, row: number, column: number) {
  const lines = table.source.split(/\r\n|\r|\n/);
  const headerCount = splitTableLine(lines[0].slice(tableIndent(lines[0]).length), table.obsidian).length;
  if (column >= headerCount) throw new Error("当前单元格已不可用。");
  const { cells, edits } = readRow(table, lines, headerCount, row);
  return { original: cells[column]?.value ?? "", edits: (value: string) => edits(new Map([[column, value]])) };
}

export function pasteTableCells(table: TableSource, changes: CellChange[]): TextEdit[] {
  const lines = table.source.split(/\r\n|\r|\n/);
  const headerCount = splitTableLine(lines[0].slice(tableIndent(lines[0]).length), table.obsidian).length;
  const rows = new Map<number, Map<number, string>>();
  for (const { row, column, value } of changes) {
    let values = rows.get(row);
    if (!values) rows.set(row, values = new Map());
    values.set(column, value);
  }
  return [...rows].sort(([a], [b]) => a - b).flatMap(([row, values]) =>
    readRow(table, lines, headerCount, row).edits(values));
}
