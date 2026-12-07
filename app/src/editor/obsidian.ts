import { invoke } from "@tauri-apps/api/core";
import MarkdownIt from "markdown-it";
import type { Node as MarkdownNode } from "prosemirror-model";
import { TextSelection, type EditorState } from "prosemirror-state";
import { Decoration, DecorationSet, type EditorView, type NodeView } from "prosemirror-view";
import type { DocumentImages } from "./document-images";
import "../styles/obsidian.css";

interface WikiLink { file: string; anchor: string; alias: string; target: string; embed: boolean }
interface Note { path: string; text: string }
type Token = { from: number; to: number; raw: string };

const pattern = /(?<![\\!])!?\[\[(?:\\.|[^\]\\\r\n])+\]\]|(?<!\\)(?:%%[\s\S]*?%%|[ \t]*\^[a-zA-Z0-9-]+$)|(?<![\p{L}\p{N}_/\\])#[\p{L}\p{N}_\p{Extended_Pictographic}-][\p{L}\p{N}_\p{Extended_Pictographic}/-]*/gmu;
const blockId = /(?:^|[\t ])\^([a-zA-Z0-9-]+)$/;
export const callout = /^\[!([a-z][a-z0-9-]*)\]([+-])?(?:[\t ]+([^\n]*))?/i;
const imageExtension = /\.(?:png|jpe?g|gif|webp|bmp|avif)$/i;
const markdown = new MarkdownIt({ html: false });
const highlightColors = new Map([
  ["🔴", "#df635c"], ["🟠", "#eb8b45"], ["🟡", "#f2b535"], ["🟢", "#56b67e"], ["🔵", "#62a4e6"], ["🟣", "#b28aee"],
]);
const tones = new Map([
  ["info", "info abstract summary tldr todo"], ["success", "tip hint important success check done"],
  ["warning", "warning caution attention question help faq"], ["danger", "danger error failure fail missing bug"],
  ["special", "example quote cite"],
].flatMap(([tone, types]) => types.split(" ").map((type) => [type, tone])));
const alertTones = new Map([["note", "note"], ["tip", "success"], ["important", "special"], ["warning", "warning"], ["caution", "danger"]]);

function tokens(text: string): Token[] {
  return Array.from(text.matchAll(pattern), (match) => ({ from: match.index, to: match.index + match[0].length, raw: match[0] }));
}

function wiki(raw: string): WikiLink | undefined {
  const match = /^(!?)\[\[((?:\\.|[^\]\\\r\n])+)\]\]$/.exec(raw);
  if (!match) return;
  const text = match[2].replaceAll("\\|", "|");
  const divider = text.indexOf("|");
  const target = (divider === -1 ? text : text.slice(0, divider)).trim();
  const hash = target.indexOf("#");
  if (!target) return;
  return {
    target, embed: Boolean(match[1]), file: (hash === -1 ? target : target.slice(0, hash)).trim(),
    anchor: hash === -1 ? "" : target.slice(hash + 1).trim(),
    alias: divider === -1 ? "" : text.slice(divider + 1).trim(),
  };
}

export function findWikiAnchor(text: string, anchor: string): { first: number; last: number; lines: string[] } | undefined {
  const lines = text.replace(/^\uFEFF/, "").split(/\r\n|\n|\r/);
  const frontmatter = lines[0] === "---" ? lines.indexOf("---", 1) : -1;
  if (!anchor) return { first: frontmatter + 1, last: lines.length, lines };
  const parts = anchor.toLowerCase().split("#").map((part) => part.trim()).filter(Boolean);
  const parents: { depth: number; name: string }[] = [];
  let fence: string | undefined;
  let comment = false;
  let first = -1;
  let level = 0;
  for (let index = frontmatter + 1; index < lines.length; index++) {
    const line = lines[index];
    const fenceMatch = /^ {0,3}([\x60]{3,}|~{3,})(.*)$/.exec(line);
    if (fence) {
      if (fenceMatch?.[1][0] === fence[0] && fenceMatch[1].length >= fence.length && !fenceMatch[2].trim()) fence = undefined;
      continue;
    }
    if (comment || /^\s*%%/.test(line)) {
      if (Array.from(line.matchAll(/(?<!\\)%%/g)).length % 2) comment = !comment;
      continue;
    }
    if (fenceMatch) { fence = fenceMatch[1]; continue; }
    if (anchor.startsWith("^") && blockId.exec(line)?.[1] === anchor.slice(1)) {
      let start = index;
      if (line.trim() === anchor) while (start > 0 && (start === index || !lines[start].trim())) start--;
      return { first: start, last: start + 1, lines };
    }
    const heading = /^ {0,3}(#{1,6})\s+(.+?)\s*#*$/.exec(line);
    if (!heading) continue;
    const depth = heading[1].length;
    if (first !== -1 && depth <= level) return { first, last: index, lines };
    while (parents.length && parents[parents.length - 1].depth >= depth) parents.pop();
    parents.push({ depth, name: heading[2].trim().toLowerCase() });
    if (first === -1 && !anchor.startsWith("^") && parts.length && parts.join("#") === parents.slice(-parts.length).map(({ name }) => name).join("#")) {
      first = index;
      level = depth;
    }
  }
  if (first !== -1) return { first, last: lines.length, lines };
}


const highlightPattern = /(?<!\\)==([^\r\n]+?)==/gu;

function highlightColor(text: string): { markerLength: number; color?: string } {
  const first = Array.from(text)[0];
  const color = highlightColors.get(first);
  return { markerLength: color ? first.length : 0, color };
}

function decorateHighlights(root: HTMLElement): void {
  for (const block of root.querySelectorAll("p,h1,h2,h3,h4,h5,h6,li,td,th,.ob-callout-title")) {
    if (block.closest("pre,.ob-embed") || block.querySelector("p,li,table,blockquote")) continue;
    const walker = document.createTreeWalker(block, NodeFilter.SHOW_TEXT);
    const runs: { node: Text; from: number; to: number }[] = [];
    let text = "";
    while (walker.nextNode()) {
      const node = walker.currentNode as Text;
      if (!node.length) continue;
      runs.push({ node, from: text.length, to: text.length + node.length });
      text += node.data;
    }
    for (const match of Array.from(text.matchAll(highlightPattern)).reverse()) {
      const start = runs.find(({ to }) => to > match.index);
      const end = runs.find(({ to }) => to >= match.index + match[0].length);
      if (!start || !end || [start, end].some(({ node }) => node.parentElement?.closest("code,a"))) continue;
      const { markerLength, color } = highlightColor(match[1]);
      const innerStart = match.index + 2 + markerLength;
      const innerEnd = match.index + match[0].length - 2;
      if (innerStart >= innerEnd) continue;
      const first = runs.find(({ to }) => to > innerStart)!;
      const last = runs.find(({ to }) => to >= innerEnd)!;
      const body = new Range();
      body.setStart(first.node, innerStart - first.from);
      body.setEnd(last.node, innerEnd - last.from);
      const mark = document.createElement("mark");
      mark.className = "ob-highlight";
      if (color) mark.style.setProperty("--ob-highlight", color);
      mark.append(body.cloneContents());
      const delimiters = new Range();
      delimiters.setStart(start.node, match.index - start.from);
      delimiters.setEnd(end.node, match.index + match[0].length - end.from);
      delimiters.deleteContents();
      delimiters.insertNode(mark);
    }
  }
}

function decorateEditableHighlights(node: MarkdownNode, start: number, caret: number, decorations: Decoration[]): void {
  const text = node.textBetween(0, node.content.size, "\n", "\n");
  for (const match of text.matchAll(highlightPattern)) {
    const from = start + match.index;
    const to = from + match[0].length;
    if ([from, to - 1].some((edge) => node.childAfter(edge - start).node?.marks.some((mark) => mark.type.spec.code || mark.type.name === "link"))) continue;
    const { markerLength, color } = highlightColor(match[1]);
    const first = from + 2 + markerLength;
    const last = to - 2;
    if (first >= last) continue;
    const raw = { class: caret >= from && caret <= to ? "ob-raw ob-raw-active" : "ob-raw" };
    decorations.push(
      Decoration.inline(from, first, raw),
      Decoration.inline(first, last, { class: "ob-highlight", ...(color ? { style: "--ob-highlight:" + color } : {}) }),
      Decoration.inline(last, to, raw),
    );
  }
}

function calloutTitle(type: string, title?: string): string {
  return title || type[0].toUpperCase() + type.slice(1);
}

function calloutHeader(node: MarkdownNode, extended = true) {
  const first = node.firstChild;
  const match = first?.type.name === "paragraph" ? first.textBetween(0, first.content.size, "\n", "\n").match(callout) : null;
  return match && (extended || (!match[2] && alertTones.has(match[1].toLowerCase()))) ? match : null;
}

function removeTextPrefix(element: Element, length: number): void {
  const walker = document.createTreeWalker(element, NodeFilter.SHOW_TEXT);
  const remove = new Range();
  remove.setStart(element, 0);
  while (walker.nextNode()) {
    const text = walker.currentNode as Text;
    if (length <= text.length) {
      remove.setEnd(text, length);
      remove.deleteContents();
      return;
    }
    length -= text.length;
  }
}

export function editableQuote(node: MarkdownNode, view: EditorView, getPos: () => number | undefined, extended = true): NodeView {
  const initial = calloutHeader(node, extended);
  if (!initial) {
    const dom = document.createElement("blockquote");
    return { dom, contentDOM: dom, update: (next) => next.type === node.type && !calloutHeader(next, extended) };
  }

  const fold = initial[2];
  const dom = fold ? document.createElement("details") : document.createElement("aside");
  if (dom instanceof HTMLDetailsElement) dom.open = fold === "+";
  dom.className = "ob-callout";
  const title = document.createElement(fold ? "summary" : "div");
  title.className = "ob-callout-title";
  title.contentEditable = "false";
  if (fold) {
    title.tabIndex = 0;
    title.onkeydown = (event) => {
      if (event.key !== "Enter" && event.key !== " ") return;
      event.preventDefault();
      title.click();
    };
  }
  const contentDOM = document.createElement("div");
  contentDOM.className = "ob-callout-body";
  dom.append(title, contentDOM);

  const render = (header: RegExpMatchArray) => {
    title.textContent = calloutTitle(header[1], header[3]);
    const kind = header[1].toLowerCase();
    dom.dataset.obKind = kind;
    dom.dataset.obTone = alertTones.get(kind) ?? tones.get(kind) ?? "note";
  };
  render(initial);
  title.ondblclick = (event) => {
    if (!view.editable || view.composing) return;
    const pos = getPos();
    if (pos === undefined) return;
    event.preventDefault();
    if (dom instanceof HTMLDetailsElement) dom.open = true;
    view.dispatch(view.state.tr.setSelection(TextSelection.create(view.state.doc, pos + 2)));
    view.focus();
  };
  return {
    dom, contentDOM,
    update: (next) => {
      if (next.type !== node.type) return false;
      const header = calloutHeader(next, extended);
      if (!header || header[2] !== fold) return false;
      if (header[0] !== calloutHeader(node, extended)?.[0]) render(header);
      node = next;
      return true;
    },
    stopEvent: (event) => title.contains(event.target as Node),
    ignoreMutation: (mutation) => mutation.type !== "selection" && !contentDOM.contains(mutation.target),
  };
}

function markCallout(node: MarkdownNode, position: number, caret: number, found: Decoration[], extended: boolean): void {
  const header = calloutHeader(node, extended);
  if (!header) return;
  const paragraph = node.firstChild!;
  const start = position + 2;
  const end = start + header[0].length;
  const active = caret >= start && caret <= end;
  found.push(Decoration.inline(start, end, { class: active ? "ob-raw ob-raw-active" : "ob-raw" }));
  if (header[0].length === paragraph.content.size) {
    found.push(Decoration.node(position + 1, position + 1 + paragraph.nodeSize, {
      class: active ? "ob-callout-source ob-callout-source-active" : "ob-callout-source",
    }));
  }
}

export function standardAlertDecorations(state: EditorState): DecorationSet {
  const found: Decoration[] = [];
  state.doc.descendants((node, position) => {
    if (node.type.name === "blockquote") markCallout(node, position, state.selection.head, found, false);
  });
  return DecorationSet.create(state.doc, found);
}

export function decorateCallouts(root: HTMLElement, extended = false): void {
  for (const quote of [...root.querySelectorAll("blockquote")].reverse()) {
    const first = quote.firstElementChild;
    const match = first?.tagName === "P" ? first.textContent?.match(callout) : null;
    if (!match) continue;
    const [, type, fold, title] = match;
    const kind = type.toLowerCase();
    if (!extended && (fold || !alertTones.has(kind))) continue;
    const container = fold ? document.createElement("details") : document.createElement("aside");
    if (container instanceof HTMLDetailsElement) container.open = fold === "+";
    container.className = "ob-callout";
    container.dataset.obKind = kind;
    container.dataset.obTone = alertTones.get(kind) ?? tones.get(kind) ?? "note";
    if (quote.dataset.mdLine) container.dataset.mdLine = quote.dataset.mdLine;
    const header = document.createElement(fold ? "summary" : "div");
    header.className = "ob-callout-title";
    header.textContent = calloutTitle(type, title);
    const body = document.createElement("div");
    body.className = "ob-callout-body";
    removeTextPrefix(first!, match[0].length);
    if (!first!.textContent?.trim() && !first!.querySelector("img, math")) first!.remove();
    body.append(...quote.childNodes);
    container.append(header, body);
    quote.replaceWith(container);
  }
}

export class ObsidianView {
  constructor(private readonly id: number, private readonly path: string, private readonly images: DocumentImages) {}

  decorate(root: HTMLElement, ancestors: string[] = [this.path], loadResources = true): void {
    const source = ancestors[ancestors.length - 1];
    if (loadResources) this.images.decorate(root, source);
    decorateCallouts(root, true);

    decorateHighlights(root);
    const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
    const textNodes: Text[] = [];
    while (walker.nextNode()) {
      const text = walker.currentNode as Text;
      if (!text.parentElement?.closest("pre, code, a, .ob-embed")) textNodes.push(text);
    }
    let openComment = false;
    for (const text of textNodes) {
      let original = text.data;
      if (openComment) {
        const close = /(?<!\\)%%/.exec(original);
        original = close ? original.slice(close.index + 2) : "";
        openComment = !close;
      }
      const matches = tokens(original);
      const fragment = document.createDocumentFragment();
      let previous = 0;
      for (const match of matches) {
        fragment.append(original.slice(previous, match.from), this.render(match.raw, ancestors, loadResources));
        previous = match.to;
      }
      let rest = original.slice(previous);
      const start = /(?<!\\)%%/.exec(rest);
      if (start && !rest.slice(0, start.index).trim()) {
        rest = rest.slice(0, start.index);
        openComment = true;
      }
      fragment.append(rest);
      if (matches.length || original !== text.data || openComment) text.replaceWith(fragment);
    }
  }

  decorations(state: EditorState): DecorationSet {
    const found: Decoration[] = [];
    const caret = state.selection.head;
    let comment = false;
    state.doc.descendants((node, position) => {
      if (node.type.spec.code || node.type.name === "protected_block") return false;
      if (node.isTextblock) decorateEditableHighlights(node, position + 1, caret, found);
      if (node.type.name === "blockquote") markCallout(node, position, caret, found, true);
      if (!node.isText || node.marks.some((mark) => mark.type.spec.code || mark.type.name === "link")) return;
      const content = node.text ?? "";
      const matches = tokens(content);
      const unmatched = /(?<!\\)%%/.exec(content.slice(matches.at(-1)?.to ?? 0));
      if (comment || unmatched && !content.slice(0, unmatched.index).trim()) {
        const delimiter = /(?<!\\)%%/.exec(content);
        let start = 0;
        let end = content.length;
        if (!comment) start = delimiter?.index ?? 0;
        else if (delimiter) end = delimiter.index + 2;
        comment = !comment || !delimiter;
        if (end > start) found.push(Decoration.inline(position + start, position + end, {
          class: caret >= position + start && caret <= position + end ? "ob-raw ob-raw-active" : "ob-raw",
        }));
      }
      for (const { from, to, raw } of matches) {
        const start = position + from;
        const end = position + to;
        const active = caret >= start && caret <= end;
        found.push(Decoration.inline(start, end, { class: active ? "ob-raw ob-raw-active" : "ob-raw" }));
        found.push(Decoration.widget(start, () => {
          const widget = document.createElement("span");
          widget.className = active ? "ob-widget ob-widget-active" : "ob-widget";
          widget.append(this.render(raw, [this.path]));
          return widget;
        }, { key: String(active) + ":" + start + ":" + raw, stopEvent: () => true, side: -1 }));
      }
    });
    return DecorationSet.create(state.doc, found);
  }

  private render(raw: string, ancestors: string[], loadResources = true): Node {
    const link = wiki(raw);
    if (link) {
      const anchor = document.createElement("a");
      anchor.href = "#";
      anchor.className = "ob-link";
      anchor.dataset.obFile = link.file;
      anchor.dataset.obAnchor = link.anchor;
      const source = ancestors[ancestors.length - 1];
      anchor.dataset.obSource = source;
      anchor.textContent = link.alias || link.target;
      if (!link.embed) return anchor;
      if (imageExtension.test(link.file) && !link.anchor) {
        const image = document.createElement("img");
        image.className = "ob-image";
        image.alt = link.file;
        const dimensions = /^([1-9]\d{0,3})(?:x([1-9]\d{0,3}))?$/.exec(link.alias);
        if (dimensions) {
          image.width = Number(dimensions[1]);
          if (dimensions[2]) image.height = Number(dimensions[2]);
        }
        if (loadResources) this.images.set(image, link.file, source);
        return image;
      }
      if (!loadResources) return anchor;
      const embed = document.createElement("span");
      embed.className = "ob-embed";
      const body = document.createElement("span");
      body.className = "ob-embed-body ob-embed-unavailable";
      body.textContent = "嵌入内容不可用";
      embed.append(anchor, body);
      if (ancestors.length < 4) {
        void invoke<Note | null>("read_wiki_note", { id: this.id, file: link.file, source })
          .then((note) => {
            if (!note) return;
            if (ancestors.includes(note.path)) { body.textContent = "循环嵌入"; return; }
            const section = findWikiAnchor(note.text, link.anchor);
            if (!section) return;
            body.classList.remove("ob-embed-unavailable");
            const content = document.createElement("div");
            const template = document.createElement("template");
            template.innerHTML = markdown.render(section.lines.slice(section.first, section.last).join("\n"));
            content.append(template.content);
            this.decorate(content, [...ancestors, note.path]);
            body.replaceChildren(content);
          }).catch(() => {});
      }
      return embed;
    }
    const id = blockId.exec(raw)?.[1];
    if (raw.startsWith("%%") || id) {
      const marker = document.createElement("span");
      marker.hidden = true;
      if (id) marker.dataset.obBlock = id;
      return marker;
    }
    if (/^#\d+$/.test(raw)) return document.createTextNode(raw);
    const tag = document.createElement("span");
    tag.className = "ob-tag";
    tag.textContent = raw;
    return tag;
  }
}
