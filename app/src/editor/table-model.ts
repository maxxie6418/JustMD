import MarkdownIt from "markdown-it";
import { YAMLMap, isMap, isScalar, isSeq, parseDocument, stringify } from "yaml";
import type { TextEdit, TextPoint } from "../bridge/documents";

import { cellSource, cellValue, columnTypes, type ColumnType } from "./table-values";
export type Alignment = "" | "left" | "center" | "right";
export interface Column {
  name: string;
  key: string;
  type: ColumnType;
  options: string[];
  width?: number;
  align: Alignment;
}
export interface Table {
  index: number;
  first: number;
  end: number;
  columns: Column[];
  rows: string[][];
  prefixes: string[];
  body: string;
  support: boolean;
}

const markdown = MarkdownIt("commonmark", { html: true }).enable("table");
const metadataKey = "litemark_tables";
const containerPrefix = /^([ \t]*(?:>[ \t]*)*(?:(?:[-+*]|\d+[.)])[ \t]+)?)/;

function cells(line: string): string[] {
  const content = line.trim().replace(/^\|/, "");
  const parts: string[] = [];
  let start = 0;
  for (let index = 0; index < content.length; index++) {
    const char = content[index];
    if (char === "|" && content[index - 1] !== "\\") {
      parts.push(content.slice(start, index).trim());
      start = index + 1;
    }
  }
  if (start < content.length || !parts.length) parts.push(content.slice(start).trim());
  return parts;
}

function alignment(value: string): Alignment {
  if (value.startsWith(":")) return value.endsWith(":") ? "center" : "left";
  return value.endsWith(":") ? "right" : "";
}

function point(text: string, offset: number): TextPoint {
  const before = text.slice(0, offset);
  return { line: before.split("\n").length, column: offset - before.lastIndexOf("\n") - 1 };
}

export class TableDocument {
  private readonly lines: string[];
  private readonly closing: number;
  private readonly yaml: ReturnType<typeof parseDocument>;
  private readonly yamlText: string;
  private readonly byLine = new Map<number, Table>();
  readonly source: string;

  constructor(raw: string) {
    this.source = raw.replace(/\r\n|\r/g, "\n");
    this.lines = this.source.split("\n");
    this.closing = this.lines[0].trimEnd() === "---" ? this.lines.findIndex((line, i) => i > 0 && /^(---|\.\.\.)[ \t]*$/.test(line)) : -1;
    let content = this.source;
    if (this.closing > 0) {
      content = "\n".repeat(this.closing + 1) + this.lines.slice(this.closing + 1).join("\n");
    }
    this.yamlText = this.closing > 0 ? this.lines.slice(1, this.closing).join("\n") + "\n" : "";
    this.yaml = parseDocument(this.yamlText);
    const extension = this.yaml.get(metadataKey, true);
    const canEdit = !this.yaml.errors.length && (!this.yaml.contents || isMap(this.yaml.contents))
      && (extension == null || isMap(extension));
    const tables = markdown.parse(content, {}).filter((token) => token.type === "table_open" && token.map);
    for (const [index, token] of tables.entries()) {
      const [first, end] = token.map!;
      const lines = this.lines.slice(first, end);
      const prefixes = lines.map((line) => line.match(containerPrefix)![0]);
      const [head, delimiter, ...body] = lines.map((line, i) => cells(line.slice(prefixes[i].length)));
      if (head.length !== delimiter.length || delimiter.some((value) => !/^:?-+:?$/.test(value))) continue;
      const entry = isMap(extension) ? extension.get(index, true) ?? extension.get(String(index), true) : undefined;
      const schema = isMap(entry) ? entry.get("columns", true) : undefined;
      const columns = head.map((rawName, i): Column => {
        const name = cellValue(rawName);
        const info = isMap(schema) ? schema.get(name, true) : undefined;
        const type = isMap(info) ? info.get("type") : undefined;
        const width = isMap(info) ? info.get("width") : undefined;
        const values = isMap(info) ? info.get("options", true) : undefined;
        const options = isSeq(values) ? values.items.flatMap((item) => isScalar(item) ? [String(item.value)] : []) : [];
        return { name, key: name, type: columnTypes.includes(type as ColumnType) ? type as ColumnType : "text", options,
          width: typeof width === "number" && Number.isFinite(width) ? Math.max(72, Math.min(560, width)) : undefined, align: alignment(delimiter[i]) };
      });
      const rows = body.map((row) => columns.map((_, i) => row[i] ?? ""));
      const unique = new Set(columns.map(({ name }) => name));
      const support = canEdit && unique.size === columns.length && (entry == null || isMap(entry)) && (schema == null || isMap(schema));
      this.byLine.set(first + 1, { index, first, end, columns, rows, prefixes, body: lines.join("\n"), support });
    }
  }

  at(line: number): Table | undefined {
    return this.byLine.get(line);
  }

  schemaSource(): string {
    const node = this.yaml.get(metadataKey, true);
    if (!isMap(node)) return "";
    return "---\n" + stringify(new Map([[metadataKey, node]])) + "---\n\n";
  }

  edits(previous: Table, next: Table): TextEdit[] {
    const edits: TextEdit[] = [];
    const schemaChanged = JSON.stringify(previous.columns.map(({ align: _align, ...column }) => column))
      !== JSON.stringify(next.columns.map(({ align: _align, ...column }) => column));
    if (schemaChanged) {
      const yamlEdit = this.schemaEdit(previous, next);
      if (yamlEdit) edits.push(yamlEdit);
    }
    const alignments = { "": "---", left: ":---", center: ":---:", right: "---:" };
    const rowChanged = JSON.stringify(previous.rows) !== JSON.stringify(next.rows);
    const headingChanged = previous.columns.length !== next.columns.length ||
      next.columns.some((column, i) => column.name !== previous.columns[i].name || column.align !== previous.columns[i].align);
    if (!rowChanged && !headingChanged) return edits;
    const row = (items: string[]) => "| " + items.join(" | ") + " |";
    const lines = previous.body.split("\n");
    const first = previous.first + 1;
    if (headingChanged) {
      lines[0] = previous.prefixes[0] + row(next.columns.map(({ name }) => cellSource(name)));
      lines[1] = previous.prefixes[1] + row(next.columns.map(({ align }) => alignments[align]));
    }
    if (rowChanged) {
      const prefix = previous.prefixes[2] ?? previous.prefixes[1];
      lines.splice(2, Infinity, ...next.rows.map((items, i) => {
        const original = previous.rows[i];
        if (original && items.length === original.length && items.every((value, col) => value === original[col])) return lines[i + 2];
        return (previous.prefixes[i + 2] ?? prefix) + row(items);
      }));
    }
    let from = 0;
    const before = previous.body.split("\n");
    let to = before.length;
    let end = lines.length;
    while (from < to && from < end && before[from] === lines[from]) from++;
    while (to > from && end > from && before[to - 1] === lines[end - 1]) { to--; end--; }
    if (from === to && from === end) return edits;
    if (from === to && from === before.length) {
      const last = { line: first + from - 1, column: before[from - 1].length };
      edits.push({ from: last, to: last, insert: "\n" + lines.slice(from, end).join("\n") });
    } else if (to < before.length) {
      edits.push({ from: { line: first + from, column: 0 }, to: { line: first + to, column: 0 },
        insert: end === from ? "" : lines.slice(from, end).join("\n") + "\n" });
    } else {
      const start = end === from && from > 0 ? { line: first + from - 1, column: before[from - 1].length } : { line: first + from, column: 0 };
      edits.push({ from: start, to: { line: first + to - 1, column: before[to - 1].length }, insert: lines.slice(from, end).join("\n") });
    }
    return edits;
  }

  private schemaEdit(previous: Table, next: Table): TextEdit | undefined {
    const yaml = this.yaml.clone();
    let extension = yaml.get(metadataKey, true);
    const oldExtension = this.yaml.get(metadataKey, true);
    if (!isMap(extension)) {
      yaml.set(metadataKey, new Map());
      extension = yaml.get(metadataKey, true);
    }
    if (!isMap(extension)) return;
    const id = extension.has(String(next.index)) ? String(next.index) : next.index;
    const entry = extension.get(id, true);
    const oldColumns = isMap(entry) ? entry.get("columns", true) : undefined;
    const updated = new Map();
    for (const column of next.columns) {
      const old = isMap(oldColumns) ? oldColumns.get(column.key, true) : undefined;
      const cloned = isMap(old) ? old.clone() : undefined;
      const properties = isMap(cloned) ? cloned : new YAMLMap();
      if (column.type === "text") properties.delete("type");
      else properties.set("type", column.type);
      if (column.options.length && (column.type === "single_select" || column.type === "multi_select")) properties.set("options", column.options);
      else properties.delete("options");
      if (column.width) properties.set("width", column.width);
      else properties.delete("width");
      if (properties.items.length) updated.set(column.name, properties);
    }
    if (isMap(oldColumns)) {
      const known = new Set(previous.columns.map(({ name }) => name));
      for (const pair of oldColumns.items) {
        if (isScalar(pair.key) && !known.has(String(pair.key.value)) && !updated.has(String(pair.key.value))) {
          updated.set(String(pair.key.value), pair.value);
        }
      }
    }
    if (!updated.size && !isMap(entry)) return;
    if (isMap(entry)) entry.set("columns", updated);
    else extension.set(id, { columns: updated });
    const generated = stringify(new Map([[metadataKey, extension]]));
    if (this.closing < 0) {
      const from = { line: 1, column: 0 };
      return { from, to: from, insert: "---\n" + generated + "---\n\n" };
    }
    const pair = isMap(this.yaml.contents) ? this.yaml.contents.items.find(({ key }) => isScalar(key) && key.value === metadataKey) : undefined;
    if (isMap(this.yaml.contents) && this.yaml.contents.flow) {
      return { from: { line: 2, column: 0 }, to: { line: this.closing + 1, column: 0 }, insert: yaml.toString() };
    }
    if (pair && isScalar(pair.key) && pair.key.range && isMap(oldExtension) && oldExtension.range) {
      const start = point(this.yamlText, pair.key.range[0]);
      const end = point(this.yamlText, oldExtension.range[1]);
      const tail = this.yamlText.slice(oldExtension.range[1]).startsWith("\n") ? generated.trimEnd() : generated;
      return { from: { line: start.line + 1, column: start.column }, to: { line: end.line + 1, column: end.column }, insert: tail };
    }
    const from = { line: this.closing + 1, column: 0 };
    return { from, to: from, insert: generated };
  }
}
