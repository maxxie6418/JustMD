import { isMap, isScalar, parseDocument, stringify } from "yaml";
import type { TableSource, TextEdit, TextPoint } from "../bridge/documents";

export const columnTypes = { text: "文本", single_select: "单选", multi_select: "多选", date: "日期", url: "链接" } as const;
export type ColumnType = keyof typeof columnTypes;
type Alignment = "left" | "center" | "right";
export type Column = { type?: ColumnType; options?: string[]; width?: number; [key: string]: unknown };
export type TableSchemas = Record<string, { columns?: Record<string, Column>; [key: string]: unknown }>;
const normal = (text: string) => text.replace(/\r\n?|\n/g, "\n");
const frontmatter = (text: string) => /^---[ \t]*\n([\s\S]*?)^(?:---|\.\.\.)[ \t]*(?=\n|$)/m.exec(normal(text));

export function readTableSchemas(text: string): TableSchemas {
  const match = frontmatter(text);
  if (!match || match.index !== 0) return {};
  try {
    const yaml = parseDocument(match[1]);
    if (yaml.errors.length) return {};
    const value = yaml.get("litemark_tables");
    if (!isMap(value)) return {};
    return value.toJSON() as TableSchemas;
  } catch { return {}; }
}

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

function splitLine(line: string): CellSource[] {
  const cells: CellSource[] = [];
  let start = 0;
  let slashes = 0;
  const addCell = (end: number) => {
    const source = line.slice(start, end);
    const value = source.trim();
    const from = start + (value ? source.length - source.trimStart().length : Math.floor(source.length / 2));
    cells.push({ from, to: from + value.length, value });
  };
  for (const [index, char] of line.split("").entries()) {
    if (char === "|" && slashes % 2 === 0) {
      addCell(index);
      start = index + 1;
    }
    slashes = char === "\\" ? slashes + 1 : 0;
  }
  addCell(line.length);
  if (cells.length > 1 && !cells[0].value) cells.shift();
  if (cells.length > 1 && !cells.at(-1)!.value && line.trimEnd().endsWith("|")) cells.pop();
  return cells;
}

function move<T>(values: T[], from: number, to: number): void {
  if (from !== to && from >= 0 && to >= 0 && from < values.length && to < values.length) values.splice(to, 0, ...values.splice(from, 1));
}

export class MarkdownTable {
  readonly headers: string[];
  readonly rows: string[][];
  readonly columns: Column[];
  readonly alignment: Alignment[];
  private readonly baselineColumns: string;
  private readonly baselineRows: string;
  private readonly originalLines: string[];
  private readonly prefixes: string[];
  private readonly schemas: TableSchemas;

  constructor(private readonly index: number, private readonly original: TableSource) {
    const lines = normal(original.source).split("\n");
    if (!lines.at(-1)) lines.pop();
    this.originalLines = lines;
    this.prefixes = lines.map((line) => /^[ \t]*(?:>[ \t]*)*(?:[-+*][ \t]+|\d+[.)][ \t]+)?/.exec(line)![0]);
    const rows = lines.map((line, index) => splitLine(line.slice(this.prefixes[index].length)).map(({ value }) => value));
    const [headers, delimiters, ...data] = rows;
    if (!headers?.length || headers.length !== delimiters?.length || !delimiters.every((value) => /^:?-+:?$/.test(value))) {
      throw new Error("无法解析此表格。请检查 Markdown 表头和分隔行。");
    }
    if (data.some((row) => row.length > headers.length)) throw new Error("请先在源码中处理多出的单元格。");
    this.headers = headers;
    this.rows = data.map((row) => headers.map((_, index) => row[index] ?? ""));
    this.schemas = readTableSchemas(original.frontmatter);
    this.columns = headers.map((header) => {
      const value = this.schemas[index]?.columns?.[cellText(header)];
      return value && typeof value === "object" ? { ...value } : {};
    });
    this.alignment = delimiters.map((value) => value.endsWith(":") ? value.startsWith(":") ? "center" : "right" : "left");
    this.baselineColumns = this.columnFingerprint();
    this.baselineRows = this.rowFingerprint();
  }

  textCellEdit(row: number, column: number, text: string): TextEdit[] {
    const value = cellValue(text.trim());
    if (value === this.rows[row][column]) return [];
    const index = row + 2;
    const prefix = this.prefixes[index].length;
    const source = this.originalLines[index].slice(prefix);
    const cells = splitLine(source);
    const cell = cells[column];
    const line = this.original.firstLine + index;
    const point = (offset: number) => ({ line, column: prefix + offset });
    if (cell) {
      // Leave the delimiters and padding outside the edited cell untouched.
      const needsSpace = source[cell.to] === "|" && (value.match(/\\+$/)?.[0].length ?? 0) % 2 === 1;
      const insert = !value && !source.includes("|") ? "| |" : value + (needsSpace ? " " : "");
      return [{ from: point(cell.from), to: point(cell.to), insert }];
    }
    // GFM fills short rows with empty cells. Add only the separators needed for this value.
    const end = source.trimEnd().length;
    const trailingSeparator = source[end - 1] === "|" && cells.at(-1)!.to < end;
    const insert = (trailingSeparator ? "" : " |") + "  |".repeat(column - cells.length) + " " + value + " |";
    return [{ from: point(end), to: point(end), insert }];
  }

  resize(column: number, width?: number): void {
    if (width === undefined) delete this.columns[column].width;
    else this.columns[column].width = Math.round(Math.max(72, Math.min(560, width)));
  }

  moveColumn(from: number, to: number): void {
    for (const row of [this.headers, this.alignment, this.columns, ...this.rows]) move<unknown>(row, from, to);
  }

  moveRow(from: number, to: number): void { move(this.rows, from, to); }

  insertColumn(index: number): void {
    let name = "新列";
    for (let suffix = 2; this.headers.includes(name); suffix++) name = `新列 ${suffix}`;
    this.headers.splice(index, 0, name);
    this.columns.splice(index, 0, {});
    this.alignment.splice(index, 0, "left");
    for (const row of this.rows) row.splice(index, 0, "");
  }

  removeColumn(index: number): void {
    if (this.headers.length === 1) return;
    for (const row of [this.headers, this.columns, this.alignment, ...this.rows]) row.splice(index, 1);
  }

  setAlignment(column: number, alignment: Alignment): void { this.alignment[column] = alignment; }

  sort(column: number, descending: boolean): void {
    const collator = new Intl.Collator(undefined, { numeric: true, sensitivity: "base" });
    this.rows.sort((a, b) => collator.compare(cellText(a[column]), cellText(b[column])) * (descending ? -1 : 1));
  }

  edits(): TextEdit[] {
    const edits: TextEdit[] = [];
    if (this.columnFingerprint() !== this.baselineColumns) {
      const columns: Record<string, Column> = Object.create(null);
      for (const [index, column] of this.columns.entries()) {
        const name = cellText(this.headers[index]);
        if (Object.keys(column).length === 0) continue;
        if (!name || this.headers.filter((header) => cellText(header) === name).length > 1) throw new Error("配置列属性前，请为各列设置不同的名称。");
        columns[name] = column;
      }
      this.schemas[this.index] = { ...this.schemas[this.index], columns };
      edits.push(schemaEdit(this.original.frontmatter, this.schemas));
    }
    if (this.rowFingerprint() !== this.baselineRows) {
      const delimiters = this.alignment.map((align) => ({ left: "---", center: ":---:", right: "---:" })[align]);
      const insert = [this.headers, delimiters, ...this.rows].map((cells, index) =>
        (this.prefixes[index] ?? this.prefixes[1] ?? "") + `| ${cells.join(" | ")} |`).join("\n");
      edits.push({ from: { line: this.original.firstLine, column: 0 }, to: { line: this.original.lastLine, column: this.originalLines.at(-1)!.length }, insert });
    }
    return edits;
  }

  private rowFingerprint(): string { return JSON.stringify([this.headers, this.alignment, this.rows]); }
  private columnFingerprint(): string {
    return JSON.stringify(this.columns.flatMap((column, index) => Object.keys(column).length ? [[cellText(this.headers[index]), column]] : []));
  }
}

function pointAt(source: string, index: number): TextPoint {
  const lines = source.slice(0, index).split("\n");
  return { line: lines.length, column: lines.at(-1)!.length };
}

export function shiftTableSchemas(raw: string, index: number): TextEdit[] {
  const source = normal(raw);
  const match = frontmatter(source);
  if (!match || match.index !== 0) return [];
  const yaml = parseDocument(match[1]);
  const tables = yaml.get("litemark_tables", true);
  if (yaml.errors.length || !isMap(tables)) return [];
  const offset = source.indexOf("\n") + 1;
  return tables.items.flatMap(({ key }) => {
    if (!isScalar(key) || !key.range || !/^(0|[1-9]\d*)$/.test(String(key.value))) return [];
    const previous = Number(key.value);
    if (!Number.isSafeInteger(previous) || previous < index) return [];
    const [start, end] = key.range;
    const token = match[1].slice(start, end);
    const quote = token[0] === "'" || token[0] === '"' ? token[0] : "";
    return [{ from: pointAt(source, offset + start), to: pointAt(source, offset + end), insert: quote + (BigInt(previous) + 1n) + quote }];
  });
}

function schemaEdit(raw: string, schemas: TableSchemas): TextEdit {
  const source = normal(raw);
  const match = frontmatter(source);
  const serialized = stringify({ litemark_tables: schemas }, { lineWidth: 0 }).trimEnd();
  if (!match || match.index !== 0) return { from: { line: 1, column: 0 }, to: { line: 1, column: 0 }, insert: `---\n${serialized}\n---\n\n` };
  const body = match[1];
  const yaml = parseDocument(body);
  if (yaml.errors.length || (yaml.contents && !isMap(yaml.contents))) throw new Error("现有 YAML 无法安全修改。请先在源码中检查 Frontmatter。");
  const start = source.indexOf("\n") + 1;
  const pair = isMap(yaml.contents) && yaml.contents.items.find(({ key }) => isScalar(key) && key.value === "litemark_tables");
  if (pair && isScalar(pair.key) && pair.key.range) {
    const value = yaml.get("litemark_tables", true);
    const end = value && typeof value === "object" && "range" in value ? value.range : undefined;
    const valueEnd = Array.isArray(end) ? Number(end[1]) : pair.key.range[1] + 1;
    const trailing = body[valueEnd - 1] === "\n" ? "\n" : "";
    return { from: pointAt(source, start + pair.key.range[0]), to: pointAt(source, start + valueEnd), insert: serialized + trailing };
  }
  const end = pointAt(source, start + body.length);
  return { from: end, to: end, insert: serialized + "\n" };
}
