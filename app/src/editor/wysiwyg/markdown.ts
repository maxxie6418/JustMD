import { diffChars } from "diff";
import MarkdownIt, { type StateCore } from "markdown-it";
import { Schema } from "prosemirror-model";
import type { Node as PMNode } from "prosemirror-model";
import { MarkdownParser, MarkdownSerializer, defaultMarkdownParser, defaultMarkdownSerializer, schema as commonmark } from "prosemirror-markdown";
import type { InstantLayout, InstantPiece, TextEdit, TextPoint } from "../../bridge/documents";
import { callout } from "../obsidian";

export const schema = new Schema({
  nodes: commonmark.spec.nodes.update("list_item", {
    ...commonmark.nodes.list_item.spec,
    attrs: { checked: { default: null } },
    parseDOM: [{
      tag: "li[data-task]",
      contentElement: ".task-item-content",
      getAttrs: (node) => ({ checked: node.getAttribute("data-task") === "true" }),
    }, { tag: "li" }],
    toDOM(node) {
      if (node.attrs.checked === null) return ["li", 0];
      return ["li", { "data-task": String(node.attrs.checked) },
        ["input", { type: "checkbox", checked: node.attrs.checked ? "" : null, disabled: "" }],
        ["div", { class: "task-item-content" }, 0]];
    },
  }).append({
    callout_break: {
      inline: true,
      group: "inline",
      selectable: false,
      leafText: () => " ",
      parseDOM: [{ tag: "span[data-ob-callout-break]" }],
      toDOM: () => ["span", { "data-ob-callout-break": "", contenteditable: "false" }, " "],
    },
    rendered_inline: {
      inline: true,
      group: "inline",
      atom: true,
      attrs: { raw: {}, html: {} },
      leafText: (node) => node.attrs.raw,
      toDOM: (node) => ["span", { contenteditable: "false" }, node.attrs.raw],
    },
    protected_block: {
      group: "block",
      atom: true,
      selectable: false,
      isolating: true,
      attrs: { html: { default: "" }, hidden: { default: false }, raw: { default: "" }, table: { default: false } },
      toDOM: () => ["div", { contenteditable: "false" }],
    },
  }),
  marks: commonmark.spec.marks.addToEnd("strike", {
    parseDOM: [{ tag: "s" }, { tag: "del" }],
    toDOM: () => ["s", 0],
  }).update("link", {
    ...commonmark.marks.link.spec,
    parseDOM: [{ tag: "a[href]", getAttrs(node) {
      const href = safeHref(node.getAttribute("href") ?? "");
      return href ? { href, title: node.getAttribute("title") } : false;
    } }],
    toDOM(mark) {
      return ["a", { href: safeHref(mark.attrs.href) || null, title: mark.attrs.title }, 0];
    },
  }),
});

const tokenizer = MarkdownIt("commonmark", { html: false }).enable(["table", "strikethrough"]);
type RenderedInline = { raw: string; html: string };
tokenizer.inline.ruler.before("link", "rendered_inline", (state, silent) => {
  const start = state.src[state.pos];
  if (start !== "$" && start !== "[") return false;
  const entries = (state.env as { rendered?: RenderedInline[] }).rendered;
  const index = entries?.findIndex((item) => state.src.startsWith(item.raw, state.pos)
    && state.pos + item.raw.length <= state.posMax);
  if (!entries || index === undefined || index < 0) return false;
  const match = entries[index];
  if (!silent) state.push("rendered_inline", "", 0).meta = entries.splice(index, 1)[0];
  state.pos += match.raw.length;
  return true;
});
tokenizer.core.ruler.before("inline", "task_items", parseTasks);
tokenizer.core.ruler.after("text_join", "protected_tables", protectTables);
tokenizer.core.ruler.after("inline", "callout_line", keepCalloutLine);

const parser = new MarkdownParser(schema, tokenizer, {
  ...defaultMarkdownParser.tokens,
  list_item: { block: "list_item", getAttrs: (token) => token.meta },
  s: { mark: "strike" },
  callout_break: { node: "callout_break" },
  rendered_inline: { node: "rendered_inline", getAttrs: (token) => token.meta },
  protected_table: { node: "protected_block", getAttrs: (token) => token.meta },
});

const serializer = new MarkdownSerializer({
  ...defaultMarkdownSerializer.nodes,
  callout_break(state) { state.write("\n"); },
  rendered_inline(state, node) { state.text(node.attrs.raw, false); },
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
}, { ...defaultMarkdownSerializer.marks, strike: { open: "~~", close: "~~", mixable: true, expelEnclosingWhitespace: true } });

function keepCalloutLine(state: StateCore): void {
  const tokens = state.tokens;
  for (const [index, token] of tokens.entries()) {
    if (token.type !== "blockquote_open" || tokens[index + 1]?.type !== "paragraph_open") continue;
    const inline = tokens[index + 2];
    if (inline?.type !== "inline" || !callout.test(inline.content)) continue;
    const firstBreak = inline.children?.find((child) => child.type === "softbreak" || child.type === "hardbreak");
    if (firstBreak?.type === "softbreak") firstBreak.type = "callout_break";
  }
}

function parseTasks(state: StateCore): void {
  const taskLines = (state.env as { taskLines?: number[] }).taskLines;
  for (const [index, item] of state.tokens.entries()) {
    if (item.type !== "list_item_open" || state.tokens[index + 1]?.type !== "paragraph_open") continue;
    const inline = state.tokens[index + 2];
    if (inline?.type !== "inline") continue;
    const marker = /^\[([ xX])\](?:[ \t]+|(?=\n|$))/.exec(inline.content);
    if (!marker) continue;
    taskLines?.push(inline.map?.[0] ?? -1);
    item.meta = { checked: marker[1] !== " " };
    inline.content = inline.content.slice(marker[0].length);
    if (inline.content.startsWith("\n")) inline.content = inline.content.slice(1);
  }
}

function protectTables(state: StateCore): void {
  if (!state.tokens.some((token) => token.type === "table_open")) return;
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

function parse(raw: string, references: References, html: string | readonly string[] = ""): PMNode {
  if (!html) return parser.parse(raw, { references: { __proto__: null, ...references }, tableHtml: [] });
  const template = document.createElement("template");
  template.innerHTML = typeof html === "string" ? html : html.join("");
  const tableHtml = [...template.content.querySelectorAll("table")].map((table) => table.outerHTML);
  const rendered = [...template.content.querySelectorAll<HTMLElement>("[data-md-source]:not(table *)")]
    .map((node) => ({ raw: node.dataset.mdSource!.replace(/\r\n?/g, "\n"), html: node.outerHTML }));
  return parser.parse(raw, { references: { __proto__: null, ...references }, tableHtml, rendered });
}

export function safeHref(value: string): string {
  try {
    const url = new URL(value, "https://markdown.invalid/");
    return ["http:", "https:", "mailto:"].includes(url.protocol) ? value : "";
  } catch {
    return "";
  }
}

export function isBlankParagraph(node: PMNode | null): boolean {
  return node?.type === schema.nodes.paragraph && node.childCount === 0;
}

export class MarkdownPage {
  private records: Record[] = [];
  private tail = "";

  constructor(pieces: InstantPiece[], private readonly references: References, private readonly finalPage = false) {
    let prefix = "";
    for (const piece of pieces) {
      if (piece.kind === "space") {
        prefix += piece.raw;
        continue;
      }
      const raw = piece.raw.replace(/\n+$/, "");
      const parsed = piece.kind === "editable" ? parse(raw, references, piece.html ?? "") : undefined;
      const editable = parsed?.childCount === 1 && protectedTables(parsed).length === piece.nestedTables
        && protectedTables(parsed).every((table) => Boolean(table.attrs.html));
      const node = editable ? parsed.firstChild! : schema.nodes.protected_block.create({
        html: piece.html ?? "",
        hidden: piece.kind === "hidden",
        raw,
      });
      this.records.push({ node, raw, prefix });
      prefix = piece.raw.slice(raw.length);
    }
    if (!this.finalPage && !this.records.some(({ node }) => node.type !== schema.nodes.protected_block)) {
      this.records.push({ node: schema.nodes.paragraph.create(), raw: "", prefix });
      prefix = "";
    }
    this.tail = prefix;
  }

  get doc(): PMNode {
    const nodes = this.records.map(({ node }) => node);
    if (this.finalPage) nodes.push(schema.nodes.paragraph.create());
    return schema.topNodeType.create(null, nodes);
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

  blankRowsBefore(nodeIndex: number): number {
    const record = this.records[nodeIndex];
    return record ? Math.max(0, lineBreaks(record.prefix) - (nodeIndex ? 2 : 0)) : 0;
  }

  previewUpdate(doc: PMNode, firstLine: number): TextEdit | null | undefined {
    const records = this.records;
    const tail = this.tail;
    try {
      return this.update(doc, firstLine);
    } finally {
      this.records = records;
      this.tail = tail;
    }
  }

  update(doc: PMNode, firstLine: number, appendRows = 0): TextEdit | null | undefined {
    const nodes: PMNode[] = [];
    doc.forEach((node) => nodes.push(node));
    if (this.finalPage && isBlankParagraph(doc.lastChild)) nodes.pop();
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
        prefix = "\n".repeat((left.length ? 2 : 0) + appendRows);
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
      const markup = [...renderedNodes(previous.node), ...renderedNodes(next.node)];
      const combined = parse(previous.raw + next.prefix + next.raw, this.references, markup);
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

function renderedNodes(node: PMNode): string[] {
  const markup: string[] = [];
  node.descendants((child) => {
    if (child.type === schema.nodes.rendered_inline || child.type === schema.nodes.protected_block && child.attrs.table) {
      markup.push(child.attrs.html);
    }
  });
  return markup;
}

function serialize(node: PMNode): string {
  return serializer.serialize(schema.topNodeType.create(null, node));
}

function serializeChange(record: Record | undefined, node: PMNode, refs: References): string | undefined {
  const markup = renderedNodes(node);
  const protect = protectedTables(node).length > 0 || (record && protectedTables(record.node).length > 0);
  const next = serialize(node);
  const fallback = protect ? undefined : next;
  if (!record || record.node.type !== node.type) return fallback;
  const matches = (raw: string) => {
    const parsed = parse(raw, refs, markup);
    return parsed.childCount === 1 && parsed.firstChild?.eq(node) === true;
  };
  const previous = serialize(record.node);
  if (previous === record.raw) return !protect || matches(next) ? next : undefined;
  const change = difference(previous, next);
  const alignment = diffChars(record.raw, previous, { maxEditLength: 128 });
  if (!alignment) return preserveTaskMarkers(record, node, refs, matches) ?? fallback;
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
  return preserveTaskMarkers(record, node, refs, matches) ?? fallback;
}

function taskChecks(node: PMNode): boolean[] {
  const checks: boolean[] = [];
  node.descendants((child) => {
    if (child.type === schema.nodes.list_item && child.attrs.checked !== null) checks.push(child.attrs.checked);
  });
  return checks;
}

function preserveTaskMarkers(
  record: Record, node: PMNode, refs: References, matches: (raw: string) => boolean,
): string | undefined {
  const before = taskChecks(record.node);
  const after = taskChecks(node);
  if (before.length !== after.length || !before.some((checked, index) => checked !== after[index])) return;
  const taskLines: number[] = [];
  tokenizer.parse(record.raw, { references: Object.assign(Object.create(null), refs), tableHtml: [], taskLines });
  if (taskLines.length !== before.length) return;
  const lines = record.raw.split("\n");
  for (const [index, checked] of after.entries()) {
    if (checked === before[index]) continue;
    const line = taskLines[index];
    const offset = lines[line]?.search(before[index] ? /\[[xX]\]/ : /\[ \]/) ?? -1;
    if (offset < 0) return;
    lines[line] = lines[line].slice(0, offset + 1) + (checked ? "x" : " ") + lines[line].slice(offset + 2);
  }
  const candidate = lines.join("\n");
  return matches(candidate) ? candidate : undefined;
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
