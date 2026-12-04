import { diffChars } from "diff";
import MarkdownIt, { type StateCore } from "markdown-it";
import { Schema } from "prosemirror-model";
import type { Node as PMNode } from "prosemirror-model";
import { MarkdownParser, MarkdownSerializer, defaultMarkdownParser, defaultMarkdownSerializer, schema as commonmark } from "prosemirror-markdown";
import type { InstantLayout, InstantPiece, TextEdit, TextPoint } from "../../bridge/documents";

export const schema = new Schema({
  nodes: commonmark.spec.nodes.update("list_item", {
    ...commonmark.nodes.list_item.spec,
    attrs: { checked: { default: null } },
    toDOM(node) { return ["li", { "data-task-item": node.attrs.checked === null ? null : String(node.attrs.checked) }, 0]; },
  }).append({
    protected_block: {
      group: "block",
      atom: true,
      selectable: false,
      isolating: true,
      attrs: { html: { default: "" }, hidden: { default: false }, raw: { default: "" }, table: { default: false } },
      toDOM: () => ["div", { contenteditable: "false" }],
    },
  }),
  marks: commonmark.spec.marks.update("link", {
    ...commonmark.marks.link.spec,
    parseDOM: [{ tag: "a[href]", getAttrs(node) {
      const href = safeHref(node.getAttribute("href") ?? "");
      return href ? { href, title: node.getAttribute("title") } : false;
    } }],
    toDOM(mark) {
      return ["a", { href: safeHref(mark.attrs.href) || null, title: mark.attrs.title }, 0];
    },
  }).append({
    strike: { parseDOM: [{ tag: "s" }, { tag: "del" }], toDOM: () => ["s", 0] },
    underline: { parseDOM: [{ tag: "u" }], toDOM: () => ["u", 0] },
  }),
});

const tokenizer = MarkdownIt("commonmark", { html: true }).enable(["table", "strikethrough"]);
tokenizer.core.ruler.before("inline", "task_marker", (state) => {
  const tokens = state.tokens;
  for (const [i, token] of tokens.entries()) {
    if (token.type !== "list_item_open" || tokens[i + 1]?.type !== "paragraph_open" || tokens[i + 2]?.type !== "inline") continue;
    const inline = tokens[i + 2];
    const marker = inline.content.match(/^\[([ xX])\][ \t]+/);
    if (!marker) continue;
    token.meta = { checked: marker[1] !== " " };
    inline.content = inline.content.slice(marker[0].length);
  }
});
tokenizer.core.ruler.after("inline", "safe_underline", (state) => {
  for (const token of state.tokens) {
    const opened = [];
    for (const child of token.children ?? []) {
      if (child.type !== "html_inline") continue;
      if (/^<u>$/i.test(child.content)) opened.push(child);
      else if (/^<\/u>$/i.test(child.content) && opened.length) {
        const start = opened.pop()!;
        start.type = "u_open";
        child.type = "u_close";
      } else child.type = "text";
    }
    for (const child of opened) child.type = "text";
  }
});
tokenizer.core.ruler.after("text_join", "protected_tables", protectTables);

const parser = new MarkdownParser(schema, tokenizer, {
  ...defaultMarkdownParser.tokens,
  s: { mark: "strike" },
  u: { mark: "underline" },
  list_item: { block: "list_item", getAttrs: (token) => token.meta ?? {} },
  protected_table: { node: "protected_block", getAttrs: (token) => token.meta },
});

const serializer = new MarkdownSerializer({
  ...defaultMarkdownSerializer.nodes,
  list_item(state, node) {
    if (node.attrs.checked !== null) state.write(node.attrs.checked ? "[x] " : "[ ] ");
    state.renderContent(node);
  },
  protected_block(state, node) {
    const lines = (node.attrs.raw as string).split("\n");
    const prefix = lines[0].match(/^[ \t>]*/)?.[0] ?? "";
    state.text(lines.map((line) => line.startsWith(prefix) ? line.slice(prefix.length) : line).join("\n"), false);
    state.closeBlock(node);
  },
}, { ...defaultMarkdownSerializer.marks, strike: { open: "~~", close: "~~", mixable: true }, underline: { open: "<u>", close: "</u>", mixable: true } });

function protectTables(state: StateCore): void {
  if (state.env.kind === "location" || !state.tokens.some((token) => token.type === "table_open")) return;
  const { tableHtml } = state.env as { tableHtml: readonly string[] };
  const lines = state.src.split("\n");
  let tableIndex = 0;
  for (const [index, token] of state.tokens.entries()) {
    if (token.type !== "table_open" || !token.map) continue;
    const end = state.tokens.findIndex((item, position) => position > index && item.type === "table_close");
    const node = new state.Token("protected_table", "", 0);
    node.meta = {
      raw: lines.slice(...token.map).join("\n"),
      html: tableHtml[tableIndex++] ?? "",
      table: true,
    };
    state.tokens.splice(index, end - index + 1, node);
  }
}

interface Record {
  node: PMNode;
  prefix: string;
  raw: string;
}

type References = { [label: string]: { href: string; title: string } };

export function makeReferences(references: InstantLayout["references"]): References {
  const lookup: References = Object.create(null);
  for (const { label, href, title } of references) {
    if (!safeHref(href)) continue;
    const key = label.trim().replace(/\s+/g, " ").toLowerCase().toUpperCase();
    lookup[key] = { href, title };
  }
  return lookup;
}

function parse(raw: string, references: References, tableHtml: readonly string[] = []): PMNode {
  return parser.parse(raw, { references: { __proto__: null, ...references }, tableHtml });
}

function renderedTables(html: string): string[] {
  const template = document.createElement("template");
  template.innerHTML = html;
  return [...template.content.querySelectorAll("table")].map((table) => table.outerHTML);
}

export function safeHref(value: string): string {
  try {
    const url = new URL(value, "https://markdown.invalid/");
    return ["http:", "https:", "mailto:"].includes(url.protocol) ? value : "";
  } catch {
    return "";
  }
}

export class MarkdownPage {
  private records: Record[] = [];
  private tail = "";

  constructor(pieces: InstantPiece[], private readonly references: References) {
    let prefix = "";
    for (const piece of pieces) {
      if (piece.kind === "space") {
        prefix += piece.raw;
        continue;
      }
      const raw = piece.raw.replace(/\n+$/, "");
      const tables = piece.nestedTables && piece.html ? renderedTables(piece.html) : [];
      const parsed = piece.kind === "editable" ? parse(raw, references, tables) : undefined;
      const editable = parsed?.childCount === 1 && protectedTables(parsed).length === piece.nestedTables
        && tables.length === piece.nestedTables;
      const node = editable ? parsed.firstChild! : schema.nodes.protected_block.create({
        html: piece.html ?? "",
        hidden: piece.kind === "hidden",
        raw,
      });
      this.records.push({ node, raw, prefix });
      prefix = piece.raw.slice(raw.length);
    }
    if (!this.records.some(({ node }) => node.type !== schema.nodes.protected_block)) {
      this.records.push({ node: schema.nodes.paragraph.create(), raw: "", prefix });
      prefix = "";
    }
    this.tail = prefix;
  }

  get doc(): PMNode {
    return schema.topNodeType.create(null, this.records.map(({ node }) => node));
  }

  lineAt(nodeIndex: number, firstLine: number): number {
    let line = firstLine;
    for (const [index, record] of this.records.entries()) {
      line += lineBreaks(record.prefix);
      if (index === nodeIndex) break;
      line += lineBreaks(record.raw);
    }
    return line;
  }

  tableLine(node: PMNode, marker: number, firstLine: number): number {
    const index = this.records.findIndex((record) => record.node === node || protectedTables(record.node).includes(node));
    if (index < 0) return marker;
    const record = this.records[index];
    const line = this.lineAt(index, firstLine);
    if (record.node === node) {
      if (node.attrs.hidden || !node.attrs.html) return line;
      const markers = [...String(node.attrs.html).matchAll(/data-table-line="(\d+)"/g)].map((match) => Number(match[1]));
      return line + (marker - markers[0]);
    }
    const relative = protectedTables(record.node).indexOf(node);
    const tokens = tokenizer.parse(record.raw, { kind: "location" }).filter((token) => token.type === "table_open");
    return line + (tokens[relative]?.map?.[0] ?? 0);
  }

  update(doc: PMNode, firstLine: number): TextEdit | null | undefined {
    const nodes: PMNode[] = [];
    doc.forEach((node) => nodes.push(node));
    const old = this.records;
    let start = 0;
    while (start < old.length && start < nodes.length && old[start].node.eq(nodes[start])) start++;
    let end = old.length;
    let newEnd = nodes.length;
    while (end > start && newEnd > start && old[end - 1].node.eq(nodes[newEnd - 1])) {
      end--;
      newEnd--;
    }
    if (start === end && start === newEnd) return undefined;

    const removed = old.slice(start, end);
    const inserted = nodes.slice(start, newEnd);
    if (removed.some(isProtected) || inserted.some((node) => node.type === schema.nodes.protected_block)) return null;
    const previousTables = removed.flatMap(({ node }) => protectedTables(node));
    const nextTables = inserted.flatMap(protectedTables);
    if (previousTables.length !== nextTables.length || previousTables.some((table, index) => !table.eq(nextTables[index]))) return null;

    const before = this.text();
    const left = old.slice(0, start);
    const right = old.slice(end);
    let prefix = removed[0]?.prefix;
    if (prefix === undefined && inserted.length) {
      if (right.length) {
        prefix = right[0].prefix;
        right[0] = { ...right[0], prefix: "\n\n" };
      } else {
        prefix = left.length ? "\n\n" : "";
      }
    }
    const replacement: Record[] = [];
    for (const [index, node] of inserted.entries()) {
      const raw = serializeChange(removed[index], node, this.references);
      if (raw === undefined) return null;
      replacement.push({
        node,
        raw,
        prefix: index === 0 ? prefix ?? "" : removed.length === inserted.length ? removed[index].prefix : "\n\n",
      });
    }
    if (!replacement.length && prefix) {
      if (right.length) right[0] = { ...right[0], prefix: prefix + right[0].prefix };
      else this.tail = prefix + this.tail;
    }
    const records = [...left, ...replacement, ...right];
    for (let index = Math.max(1, start); index <= start + replacement.length && index < records.length; index++) {
      const previous = records[index - 1];
      const next = records[index];
      if (!previous.raw || !next.raw || lineBreaks(next.prefix) >= 2 || isProtected(previous) || isProtected(next)) continue;
      const tables = [...protectedTables(previous.node), ...protectedTables(next.node)].map((node) => node.attrs.html);
      const combined = parse(previous.raw + next.prefix + next.raw, this.references, tables);
      if (combined.childCount !== 2 || !combined.firstChild?.eq(previous.node) || !combined.lastChild?.eq(next.node)) {
        records[index] = { ...next, prefix: "\n".repeat(2 - lineBreaks(next.prefix)) + next.prefix };
      }
    }
    this.records = records;
    const after = this.text();
    if (before === after) return undefined;
    const delta = difference(before, after);
    return { from: pointAt(before, delta.from, firstLine), to: pointAt(before, delta.to, firstLine), insert: delta.insert };
  }

  private text(): string {
    return this.records.map(({ prefix, raw }) => prefix + raw).join("") + this.tail;
  }
}

function isProtected({ node }: Record): boolean {
  return node.type === schema.nodes.protected_block;
}

function protectedTables(node: PMNode): PMNode[] {
  const tables: PMNode[] = [];
  node.descendants((child) => {
    if (child.type === schema.nodes.protected_block && child.attrs.table) tables.push(child);
  });
  return tables;
}

function serialize(node: PMNode): string {
  return serializer.serialize(schema.topNodeType.create(null, node));
}

function serializeChange(record: Record | undefined, node: PMNode, refs: References): string | undefined {
  const tables = protectedTables(node).map((table) => table.attrs.html as string);
  const protect = tables.length > 0 || (record && protectedTables(record.node).length > 0);
  const next = serialize(node);
  const fallback = protect ? undefined : next;
  if (!record || record.node.type !== node.type) return fallback;
  const matches = (raw: string) => {
    const parsed = parse(raw, refs, tables);
    return parsed.childCount === 1 && parsed.firstChild?.eq(node);
  };
  const previous = serialize(record.node);
  if (previous === record.raw) return !protect || matches(next) ? next : undefined;
  const change = difference(previous, next);
  const alignment = diffChars(record.raw, previous, { maxEditLength: 128 });
  if (!alignment) return fallback;
  let rawAt = 0;
  let canonicalAt = 0;
  for (const part of alignment) {
    const size = part.value.length;
    if (!part.added && !part.removed && change.from >= canonicalAt && change.to <= canonicalAt + size) {
      const start = rawAt + change.from - canonicalAt;
      const end = rawAt + change.to - canonicalAt;
      const candidate = record.raw.slice(0, start) + change.insert + record.raw.slice(end);
      if (matches(candidate)) return candidate;
    }
    if (!part.added) rawAt += size;
    if (!part.removed) canonicalAt += size;
  }
  return fallback;
}

function pointAt(text: string, offset: number, firstLine: number): TextPoint {
  const before = text.slice(0, offset);
  return { line: firstLine + lineBreaks(before), column: offset - before.lastIndexOf("\n") - 1 };
}

export function lineBreaks(text: string): number {
  let count = 0;
  for (let offset = text.indexOf("\n"); offset !== -1; offset = text.indexOf("\n", offset + 1)) count++;
  return count;
}

function difference(before: string, after: string): { from: number; to: number; insert: string } {
  let from = 0;
  while (from < before.length && from < after.length && before[from] === after[from]) from++;
  if (from > 0 && (lowSurrogate(before.charCodeAt(from)) || lowSurrogate(after.charCodeAt(from)))) from--;
  let to = before.length;
  let afterEnd = after.length;
  while (to > from && afterEnd > from && before[to - 1] === after[afterEnd - 1]) {
    to--;
    afterEnd--;
  }
  if (lowSurrogate(before.charCodeAt(to)) || lowSurrogate(after.charCodeAt(afterEnd))) {
    to++;
    afterEnd++;
  }
  return { from, to, insert: after.slice(from, afterEnd) };
}

function lowSurrogate(value: number): boolean {
  return value >= 0xdc00 && value <= 0xdfff;
}
