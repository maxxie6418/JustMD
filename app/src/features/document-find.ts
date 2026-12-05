import { markPreviewLines } from "../editor/preview/preview";
import type { ReadingBlock } from "../editor/viewport/sections";

export type FindMatch = { line: number; column: number; length: number } | { line: number; occurrence: number };

const highlightName = "justmd-find";
const activeName = "justmd-find-active";
const textBlock = "p, h1, h2, h3, h4, h5, h6, td, th, pre, li, dt, dd, summary, .ob-callout-title, svg text";
const excluded = "button, input, textarea, [hidden], [aria-hidden='true'], .code-block-bar, .ob-raw, .ob-embed-body, .instant-tail-line";

function matcher(query: string): RegExp {
  return new RegExp(query.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"), "giu");
}

function renderedGroups(root: HTMLElement) {
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  const groups: { owner: Element; text: string; nodes: { node: Text; start: number }[] }[] = [];
  for (let node = walker.nextNode() as Text | null; node; node = walker.nextNode() as Text | null) {
    const parent = node.parentElement;
    if (!parent || parent.closest(excluded)) continue;
    const folded = parent.closest("details:not([open])");
    if (folded && !folded.firstElementChild?.contains(parent)) continue;
    const owner = parent.closest(textBlock) ?? root;
    let group = groups.at(-1);
    if (group?.owner !== owner) {
      group = { owner, text: "", nodes: [] };
      groups.push(group);
    }
    group.nodes.push({ node, start: group.text.length });
    group.text += node.data;
  }
  return groups;
}

function renderedRanges(root: HTMLElement, query: string): Range[] {
  const pattern = matcher(query);
  return renderedGroups(root).flatMap(({ text, nodes }) => {
    let index = 0;
    return Array.from(text.matchAll(pattern), (match) => {
      const end = match.index + match[0].length;
      while (nodes[index + 1]?.start <= match.index) index++;
      const first = nodes[index];
      while (nodes[index + 1]?.start < end) index++;
      const last = nodes[index];
      const range = document.createRange();
      range.setStart(first.node, match.index - first.start);
      range.setEnd(last.node, end - last.start);
      return range;
    });
  });
}

export function locateText(root: HTMLElement, query: string, occurrence: number): Range | undefined {
  return renderedRanges(root, query)[occurrence];
}

export function renderedFindIndex(html: string, decorate?: (root: HTMLElement) => void) {
  const template = document.createElement("template");
  template.innerHTML = html;
  const root = document.createElement("div");
  root.append(template.content);
  markPreviewLines(root);
  decorate?.(root);
  for (const code of root.querySelectorAll("pre > code.language-mermaid")) code.parentElement!.hidden = true;
  const blocks = [...root.querySelectorAll<HTMLElement>(":scope > [data-md-line]")].map((element) => ({
    line: Number(element.dataset.mdLine),
    text: renderedGroups(element).map((group) => group.text),
  }));
  return (query: string, mounted: ReadingBlock[]): FindMatch[] => {
    const pattern = matcher(query);
    const visible = new Map(mounted.map(({ line, element }) => [line, element]));
    return blocks.flatMap(({ line, text }) => {
      const element = visible.get(line);
      const groups = element ? renderedGroups(element).map((group) => group.text) : text;
      let occurrence = 0;
      return groups.flatMap((group) => Array.from(group.matchAll(pattern), () => ({ line, occurrence: occurrence++ })));
    });
  };
}

export function sourceFindMatches(source: string, query: string): FindMatch[] {
  const pattern = matcher(query);
  return source.split(/\r\n|\r|\n/).flatMap((text, index) =>
    Array.from(text.matchAll(pattern), (match) => ({ line: index + 1, column: match.index, length: match[0].length })));
}

export class DocumentFind {
  private readonly panel = document.querySelector<HTMLElement>("#document-find")!;
  private readonly trigger = document.querySelector<HTMLButtonElement>("#title-document-find")!;
  private readonly input = document.querySelector<HTMLInputElement>("#document-find-input")!;
  private readonly count = document.querySelector<HTMLOutputElement>("#document-find-count")!;
  private readonly previous = document.querySelector<HTMLButtonElement>("#document-find-prev")!;
  private readonly next = document.querySelector<HTMLButtonElement>("#document-find-next")!;
  private readonly observer = new MutationObserver((mutations) => {
    const displayChanged = mutations.some(({ attributeName, target }) => attributeName === "open" ||
      attributeName === "hidden" && target instanceof Element && target.closest("[data-mermaid]"));
    if (displayChanged) this.refresh();
    else this.scheduleHighlights();
  });
  private matches: FindMatch[] = [];
  private active = -1;
  private activeRange?: Range;
  private query = "";
  private generation = 0;
  private timer?: number;
  private frame = 0;
  private opener?: HTMLElement;
  private selection?: { anchor: Node; anchorOffset: number; focus: Node; focusOffset: number };

  constructor(
    private readonly searchDocument: (query: string) => Promise<FindMatch[]>,
    private readonly reveal: (match: FindMatch, query: string, move: boolean) => Promise<Range | undefined>,
    private readonly root: () => HTMLElement | undefined,
    private readonly selectionRoot: () => HTMLElement,
    private readonly returnFocus: () => void,
    private readonly reportError: (error: unknown) => void,
  ) {
    this.input.addEventListener("input", () => this.refresh(true));
    this.previous.addEventListener("click", () => this.navigate(-1));
    this.next.addEventListener("click", () => this.navigate(1));
    this.panel.addEventListener("keydown", (event) => {
      if (event.key !== "Enter" || event.target !== this.input || event.isComposing) return;
      event.preventDefault();
      this.navigate(event.shiftKey ? -1 : 1);
    });
    document.querySelector("#document-find-close")!.addEventListener("click", () => this.close(true));
    this.render();
  }

  open(): void {
    if (this.panel.hidden) {
      this.opener = document.activeElement instanceof HTMLElement ? document.activeElement : undefined;
      const selection = document.getSelection();
      if (selection?.anchorNode && selection.focusNode &&
          this.selectionRoot().contains(selection.anchorNode) && this.selectionRoot().contains(selection.focusNode)) {
        this.selection = { anchor: selection.anchorNode, anchorOffset: selection.anchorOffset, focus: selection.focusNode, focusOffset: selection.focusOffset };
        const text = selection.toString();
        if (text.trim() && !/[\r\n]/.test(text)) this.input.value = text;
      }
      this.panel.hidden = false;
      this.trigger.setAttribute("aria-expanded", "true");
      this.refresh(true);
    }
    this.input.focus({ preventScroll: true });
    this.input.select();
  }

  close(restoreFocus = false): boolean {
    if (this.panel.hidden) return false;
    this.panel.hidden = true;
    this.trigger.setAttribute("aria-expanded", "false");
    clearTimeout(this.timer);
    cancelAnimationFrame(this.frame);
    this.frame = 0;
    ++this.generation;
    this.observer.disconnect();
    this.activeRange = undefined;
    this.clearHighlights();
    if (restoreFocus) {
      if (this.opener?.checkVisibility()) this.opener.focus({ preventScroll: true });
      else this.returnFocus();
      const saved = this.selection;
      if (saved && this.selectionRoot().contains(saved.anchor) && this.selectionRoot().contains(saved.focus)) {
        const limit = (node: Node, offset: number) => Math.min(offset, node instanceof Text ? node.length : node.childNodes.length);
        document.getSelection()?.setBaseAndExtent(saved.anchor, limit(saved.anchor, saved.anchorOffset), saved.focus, limit(saved.focus, saved.focusOffset));
      }
    }
    this.opener = undefined;
    this.selection = undefined;
    return true;
  }

  refresh(move = false): void {
    if (this.panel.hidden) return;
    const ticket = ++this.generation;
    clearTimeout(this.timer);
    this.observer.disconnect();
    const root = this.root();
    if (root) this.observer.observe(root, { childList: true, subtree: true, characterData: true, attributes: true, attributeFilter: ["hidden", "open"] });
    this.query = this.input.value.trim();
    const query = this.query;
    const previousIndex = move ? 0 : this.active;
    this.activeRange = undefined;
    this.clearHighlights();
    this.matches = [];
    this.active = -1;
    this.render();
    if (!query) return;
    this.timer = window.setTimeout(() => {
      void this.searchDocument(query).then((matches) => {
        if (ticket !== this.generation) return;
        this.matches = matches;
        if (matches.length) this.active = Math.max(0, Math.min(previousIndex, matches.length - 1));
        this.render();
        this.paintHighlights();
        if (this.active >= 0) this.revealActive(move);
      }).catch((error: unknown) => { if (ticket === this.generation) this.reportError(error); });
    }, 90);
  }

  navigate(step: number): boolean {
    if (this.panel.hidden) return false;
    if (this.matches.length) {
      this.active = (this.active + step + this.matches.length) % this.matches.length;
      this.render();
      this.revealActive();
    }
    return true;
  }

  private revealActive(move = true): void {
    const ticket = ++this.generation;
    this.activeRange = undefined;
    CSS.highlights.delete(activeName);
    void this.reveal(this.matches[this.active], this.query, move).then((range) => {
      if (ticket !== this.generation) return;
      this.activeRange = range;
      this.paintHighlights();
    }).catch((error: unknown) => { if (ticket === this.generation) this.reportError(error); });
  }

  private scheduleHighlights(): void {
    if (!this.frame) this.frame = requestAnimationFrame(() => {
      this.frame = 0;
      this.paintHighlights();
    });
  }

  private paintHighlights(): void {
    this.clearHighlights();
    if (this.active < 0 || this.panel.hidden) return;
    const root = this.root();
    if (root) {
      const matches = new Highlight();
      for (const range of renderedRanges(root, this.query)) matches.add(range);
      CSS.highlights.set(highlightName, matches);
    }
    if (this.activeRange?.startContainer.isConnected) CSS.highlights.set(activeName, new Highlight(this.activeRange));
  }

  private clearHighlights(): void {
    CSS.highlights.delete(highlightName);
    CSS.highlights.delete(activeName);
  }

  private render(): void {
    this.count.value = this.matches.length ? (this.active + 1) + " / " + this.matches.length : this.query ? "无结果" : "";
    this.previous.disabled = this.next.disabled = !this.matches.length;
  }
}
