import type { TableSource, TextEdit } from "../bridge/documents";

export const cellText = (raw: string) => raw.replace(/\\\|/g, "|").trim();
export function newMarkdownTable(text: string): string {
  const rows = text ? text.split(/\r\n?|\n/).map((line) => {
    const [first, ...rest] = line.split("\t");
    return `| ${cellValue(first)} | ${cellValue(rest.join(" "))} |`;
  }) : ["|  |  |"];
  return ["| 列1 | 列2 |", "| --- | --- |", ...rows].join("\n");
}

export const cellValue = (text: string) => text.replace(/\r?\n/g, " ").replace(/(\\*)\|/g, (_, slashes: string) => slashes + (slashes.length % 2 === 0 ? "\\|" : "|"));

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

export function readTextCell(table: TableSource, row: number, column: number) {
  const lines = table.source.split(/\r\n|\r|\n/);
  const index = row + 2;
  const rowText = lines[index];
  const headers = splitTableLine(lines[0].slice(tableIndent(lines[0]).length), table.obsidian);
  if (rowText === undefined || !headers[column]) throw new Error("当前单元格已不可用。");
  const prefix = tableIndent(rowText).length;
  const source = rowText.slice(prefix);
  const cells = splitTableLine(source, table.obsidian);
  if (cells.length > headers.length) throw new Error("请先在源码中处理多出的单元格。");
  const cell = cells[column];
  const original = cell?.value ?? "";
  const point = (offset: number) => ({ line: table.firstLine + index, column: prefix + offset });

  function edits(text: string): TextEdit[] {
    if (text.trim() === original) return [];
    const value = cellValue(text.trim());
    if (value === original) return [];
    if (cell) {
      // Keep delimiters and padding outside the edited cell intact.
      const needsSpace = source[cell.to] === "|" && (value.match(/\\+$/)?.[0].length ?? 0) % 2 === 1;
      const insert = !value && !source.includes("|") ? "| |" : value + (needsSpace ? " " : "");
      return [{ from: point(cell.from), to: point(cell.to), insert }];
    }
    const end = source.trimEnd().length;
    const trailingSeparator = source[end - 1] === "|" && cells.at(-1)!.to < end;
    const insert = (trailingSeparator ? "" : " |") + "  |".repeat(column - cells.length) + " " + value + " |";
    return [{ from: point(end), to: point(end), insert }];
  }
  return { original, edits };
}
