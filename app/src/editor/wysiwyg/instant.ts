import { baseKeymap, setBlockType, toggleMark, wrapIn } from "prosemirror-commands";
import { history, redo, undo } from "prosemirror-history";
import { inputRules, textblockTypeInputRule, undoInputRule, wrappingInputRule } from "prosemirror-inputrules";
import { keymap } from "prosemirror-keymap";
import type { Node as PMNode } from "prosemirror-model";
import { liftListItem, sinkListItem, splitListItem, wrapInList } from "prosemirror-schema-list";
import { EditorState, Plugin, Selection, TextSelection, type Transaction } from "prosemirror-state";
import { Decoration, DecorationSet, EditorView, type NodeView } from "prosemirror-view";
import type { InstantLayout, InstantPage, InstantPiece, TextEdit } from "../../bridge/documents";
import { estimateHeight, ViewportSections, type ReadingAnchor, type ReadingBlock } from "../viewport/sections";
import { isBlankParagraph, lineBreaks, makeReferences, MarkdownPage, schema } from "./markdown";
import { editLink } from "./link-editor";
import type { Formatting } from "../formatting";
import { newMarkdownTable } from "../table-text";
import { frameTables, markdownTable } from "../table-frame";
import { slashPattern, type EditContext, type SlashContext } from "../edit-context";
import type { DocumentImages } from "../document-images";
import { editableQuote, standardAlertDecorations, type ObsidianView } from "../obsidian";
import { codeTokens } from "../code-tokens";
import { editableCodeBlock, waitForMermaid } from "../code-blocks";
import "prosemirror-view/style/prosemirror.css";

const documentTail = new Plugin({
  appendTransaction: (_transactions, _previous, next) => {
    if (isBlankParagraph(next.doc.lastChild)) return null;
    return next.tr.insert(next.doc.content.size, schema.nodes.paragraph.create()).setMeta("addToHistory", false);
  },
});

function isTailSelection(state: EditorState): boolean {
  return state.selection.empty && state.selection.$from.parent === state.doc.lastChild && isBlankParagraph(state.doc.lastChild);
}

function codeDecorations(doc: PMNode): DecorationSet {
  const decorations: Decoration[] = [];
  doc.descendants((node, position) => {
    if (node.type !== schema.nodes.code_block) return;
    const language = String(node.attrs.params ?? "").trim().split(/\s+/, 1)[0];
    for (const { from, to, className } of codeTokens(node.textContent, language)) {
      decorations.push(Decoration.inline(position + 1 + from, position + 1 + to, { class: className }));
    }
    return false;
  });
  return DecorationSet.create(doc, decorations);
}

interface Retained {
  model: MarkdownPage;
  state: EditorState;
  preserve: boolean;
}

export class InstantView {
  private readonly viewport: ViewportSections;
  private readonly pages: InstantPage[];
  private readonly references: ReturnType<typeof makeReferences>;
  private readonly documents = new Map<number, Retained>();
  private readonly views = new Map<number, EditorView>();
  private readonly finishingComposition = new Set<number>();
  private editable = true;
  private lastFocused = 0;
  private pageRevision = 0;
  private tailRows = 0;

  constructor(
    root: HTMLElement,
    private readonly canvas: HTMLElement,
    layout: InstantLayout,
    private readonly fetchPage: (page: InstantPage) => Promise<InstantPiece[]>,
    private readonly onEdit: (edits: TextEdit[]) => void,
    private readonly onError: (message: string) => void,
    private readonly notify: (title: string, detail?: string) => void,
    private readonly images: DocumentImages,
    private readonly obsidian?: ObsidianView,
  ) {
    this.pages = layout.pages.map((page) => ({ ...page }));
    this.references = makeReferences(layout.references);
    this.viewport = new ViewportSections(root, canvas, this.pages.length, "instant-chunk",
      (index, width) => estimateHeight(this.pages[index].lastLine - this.pages[index].firstLine + 1, width),
      (index) => this.load(index));
  }

  setEditable(editable: boolean): void {
    this.editable = editable;
    for (const view of this.views.values()) view.setProps({ editable: () => this.editable });
  }

  suspend(): void { this.viewport.suspend(); }
  resume(): void { this.viewport.resume(); }
  remeasureText(): void { this.viewport.remeasureText(); }

  isComposing(): boolean {
    return this.finishingComposition.size > 0 || [...this.views.values()].some((view) => view.composing);
  }

  readingAnchor(): ReadingAnchor | undefined {
    return this.viewport.readingAnchor(this.readingBlocks(this.viewport.visibleIndex()));
  }

  mountedBlocks(): ReadingBlock[] {
    return [...this.views.keys()].flatMap((index) => this.readingBlocks(index));
  }

  private readingBlocks(index: number): ReadingBlock[] {
    const view = this.views.get(index);
    const page = this.documents.get(index);
    if (!view || !page) return [];
    const blocks: ReadingBlock[] = [];
    view.state.doc.forEach((_node, offset, nodeIndex) => {
      const element = view.nodeDOM(offset);
      if (element instanceof HTMLElement) blocks.push({ element, line: page.model.lineAt(nodeIndex, this.pages[index].firstLine) });
    });
    return blocks;
  }

  visibleLine(): number {
    const index = this.viewport.visibleIndex();
    const { firstLine, lastLine } = this.pages[index];
    const rect = this.viewport.element(index).getBoundingClientRect();
    const top = this.canvas.getBoundingClientRect().top;
    const fraction = Math.max(0, Math.min(1, (top - rect.top) / Math.max(rect.height, 1)));
    return firstLine + Math.round(fraction * (lastLine - firstLine));
  }

  atEnd(): boolean {
    return this.viewport.endVisible();
  }

  lastVisibleLine(): number { return this.pages[this.viewport.lastVisibleIndex()].lastLine; }

  prepareLine(line: number, atEnd: boolean, lastVisibleLine = line): Promise<() => void> {
    return this.viewport.prepare(this.indexAt(line, atEnd), this.indexAt(lastVisibleLine, atEnd), waitForMermaid);
  }

  private indexAt(line: number, atEnd: boolean): number {
    const match = this.pages.findIndex(({ lastLine }) => lastLine >= line);
    return atEnd || match < 0 ? this.pages.length - 1 : match;
  }

  async showLine(line: number, atEnd: boolean, focus = false, anchor?: ReadingAnchor): Promise<void> {
    const index = this.indexAt(line, atEnd);
    const { firstLine, lastLine } = this.pages[index];
    const fraction = Math.max(0, Math.min(1, (line - firstLine) / Math.max(1, lastLine - firstLine)));
    await this.viewport.scrollTo(index, fraction, atEnd);
    if (!atEnd && anchor) this.viewport.restoreAnchor(this.readingBlocks(index), anchor);
    if (line === 1 && !atEnd && !anchor) this.canvas.scrollTop = 0;
    if (focus) this.focus(index, atEnd, line);
  }

  focusTail(rows: number): void {
    const index = this.pages.length - 1;
    const view = this.views.get(index);
    if (!view || !this.editable || this.isComposing()) return;
    this.tailRows = rows;
    view.dispatch(view.state.tr.setSelection(Selection.atEnd(view.state.doc)));
    view.focus();
  }

  focusVisible(line: number, atEnd: boolean): void {
    const index = atEnd ? this.pages.length - 1 : this.viewport.visibleIndex();
    this.focus(index, atEnd, line);
  }

  tableAtLine(line: number): HTMLTableElement | undefined {
    return this.readingBlocks(this.indexAt(line, false)).find((block) => block.line === line)
      ?.element.querySelector<HTMLTableElement>("table[data-md-table]") ?? undefined;
  }

  async findBlock(line: number, move = true): Promise<HTMLElement | undefined> {
    const index = this.pages.findIndex((page) => page.lastLine >= line);
    if (index < 0) return;
    const mounted = this.readingBlocks(index).find((block) => block.line === line);
    if (mounted) return mounted.element;
    if (!move) return;
    await this.showLine(line, false, false, { line, offset: 35 });
    return this.readingBlocks(index).reverse().find((block) => block.line <= line)?.element;
  }

  async showHeading(line: number, title: string): Promise<void> {
    await this.showLine(line, false);
    const index = this.pages.findIndex(({ lastLine }) => lastLine >= line);
    const view = this.views.get(index);
    const page = this.documents.get(index);
    if (!view || !page) return;
    let heading: HTMLElement | undefined;
    let distance = Infinity;
    view.state.doc.forEach((_node, offset, nodeIndex) => {
      const dom = view.nodeDOM(offset);
      if (!(dom instanceof HTMLElement)) return;
      const candidates = dom.matches("h1,h2,h3,h4,h5,h6") ? [dom] : [...dom.querySelectorAll<HTMLElement>("h1,h2,h3,h4,h5,h6")];
      for (const candidate of candidates) {
        if (candidate.textContent.replace(/\s+/g, " ").trim() !== title) continue;
        const candidateDistance = Math.abs(page.model.lineAt(nodeIndex, this.pages[index].firstLine) - line);
        if (candidateDistance >= distance) continue;
        heading = candidate;
        distance = candidateDistance;
      }
    });
    heading?.scrollIntoView({ block: "start", inline: "nearest" });
  }

  context(point?: { x: number; y: number; target: Element }): EditContext | undefined {
    const target = point && [...this.views.values()].find((view) => view.dom.contains(point.target));
    const view = target || this.activeView();
    if (!view || !this.editable || view.composing) return;
    const doc = view.state.doc;
    const active = view.state.selection;
    const hit = point ? view.posAtCoords({ left: point.x, top: point.y }) : undefined;
    const outside = hit && (active.empty || hit.pos < active.from || hit.pos > active.to);
    if (point?.target.closest("[contenteditable=false]") && (active.empty || outside)) return;
    const selection = hit && outside ? Selection.near(doc.resolve(hit.pos)) : active;
    const { from, to, $head, $from, $to } = selection;
    const valid = () => !view.isDestroyed && view.dom.isConnected && this.editable && view.state.doc === doc;
    const restore = () => {
      if (!valid()) return;
      view.dispatch(view.state.tr.setSelection(selection));
      view.focus();
    };
    const bounds = view.coordsAtPos(from);
    return {
      text: doc.textBetween(from, to, "\n"), rect: DOMRect.fromRect({ x: bounds.left, y: bounds.top, height: bounds.bottom - bounds.top }),
      canFormat: $head.parent.isTextblock && $head.parent.type !== schema.nodes.code_block,
      canCut: from !== to && $from.sameParent($to) && $from.parent.isTextblock, valid, restore,
      replace: (text, select = false) => {
        if (!valid()) return;
        restore();
        if (select && text) {
          const transaction = view.state.tr.insertText(text);
          view.dispatch(transaction.setSelection(TextSelection.create(transaction.doc, from, from + text.length)).scrollIntoView());
        } else if (text) view.pasteText(text);
        else view.dispatch(view.state.tr.deleteSelection().scrollIntoView());
      },
      selectAll: () => {
        if (!valid() || !$head.parent.isTextblock) return;
        view.dispatch(view.state.tr.setSelection(TextSelection.create(doc, $head.start(), $head.end())));
        view.focus();
      },
    };
  }

  slashContext(): SlashContext | undefined {
    const view = this.activeView();
    if (!view?.hasFocus() || view.composing) return;
    const { doc, selection } = view.state;
    const head = selection.$head;
    if (!selection.empty || head.parent.type !== schema.nodes.paragraph || head.parentOffset !== head.parent.content.size) return;
    const text = head.parent.textContent;
    const match = slashPattern.exec(text);
    if (!match) return;
    const start = head.start();
    const bounds = view.coordsAtPos(head.pos);
    return {
      key: "instant:" + this.lastFocused + ":" + start + ":" + text, query: match[1],
      rect: DOMRect.fromRect({ x: bounds.left, y: bounds.top, height: bounds.bottom - bounds.top }),
      remove: () => {
        if (view.state.doc !== doc) return;
        view.dispatch(view.state.tr.delete(start, head.pos));
        view.focus();
      },
    };
  }

  image(path: string, alt: string): void {
    const view = this.activeView();
    if (!view || !this.editable || view.composing) return;
    const paragraph = schema.nodes.paragraph.create(null, schema.nodes.image.create({ src: path, alt }));
    view.dispatch(this.insertBlock(view.state, paragraph, false).scrollIntoView());
    view.focus();
  }

  insertDivider(): void {
    const view = this.activeView();
    if (!view || !this.editable) return;
    view.dispatch(this.insertBlock(view.state, schema.nodes.horizontal_rule.create(), false).scrollIntoView());
  }

  tableEdit(): { edit: TextEdit; line: number } | undefined {
    const view = this.activeView();
    if (!view || view.composing) return;
    const index = [...this.views].find(([, candidate]) => candidate === view)?.[0];
    if (index === undefined) return;
    const { model } = this.documents.get(index)!;
    const marker = "JustMDTable" + crypto.randomUUID().replaceAll("-", "");
    const command = this.insertBlock(view.state, schema.nodes.paragraph.create(null, schema.text(marker)), false);
    const candidate = model.previewUpdate(command.doc, this.pages[index].firstLine);
    const offset = candidate?.insert.indexOf(marker) ?? -1;
    if (!candidate || offset === -1) {
      this.onError("请在普通正文中选择要转换的文字。");
      return;
    }
    return {
      edit: { ...candidate, insert: candidate.insert.replace(marker, newMarkdownTable("内容\t内容")) },
      line: candidate.from.line + lineBreaks(candidate.insert.slice(0, offset)),
    };
  }

  private activeView(): EditorView | undefined {
    return this.views.get(this.lastFocused) ?? this.views.get(this.viewport.visibleIndex());
  }

  private insertBlock(state: EditorState, block: PMNode, replaceSelection = true): Transaction {
    const { selection, tr } = state;
    if (!selection.empty && replaceSelection) return tr.replaceSelectionWith(block);
    const $head = selection.$to;
    const position = $head.depth ? $head.after(1) : $head.pos;
    const replace = $head.depth === 1 && isBlankParagraph($head.parent);
    const start = replace ? $head.before(1) : position;
    tr.replaceWith(start, position, block);
    return tr.setSelection(Selection.near(tr.doc.resolve(start + 1)));
  }

  format(command: Formatting, sample = ""): void {
    if (!this.editable || command === "table") return;
    const view = this.activeView();
    if (!view || view.composing) return;
    view.focus();
    if (command === "link") { editLink(view); return; }
    const { nodes, marks } = schema;
    const { selection } = view.state;
    if (command === "code" || command === "mermaid") {
      const text = command === "code" ? view.state.doc.textBetween(selection.from, selection.to, "\n") || sample : "flowchart LR\n  A --> B";
      const block = nodes.code_block.create({ params: command === "mermaid" ? "mermaid" : "js" }, text ? schema.text(text) : null);
      const transaction = this.insertBlock(view.state, block, command === "code");
      if (command === "code" && sample && selection.empty && transaction.selection.$from.parent.type === nodes.code_block) {
        const start = transaction.selection.$from.start();
        transaction.setSelection(TextSelection.create(transaction.doc, start, start + sample.length));
      }
      view.dispatch(transaction.scrollIntoView());
      return;
    }
    if (command === "task") {
      const markItem = (transaction: Transaction) => {
        const from = transaction.selection.$from;
        for (let depth = from.depth; depth > 0; depth--) {
          const item = from.node(depth);
          if (item.type !== nodes.list_item) continue;
          view.dispatch(transaction.setNodeMarkup(from.before(depth), null, { ...item.attrs, checked: false }));
          return true;
        }
        return false;
      };
      if (!markItem(view.state.tr)) wrapInList(nodes.bullet_list)(view.state, markItem, view);
      return;
    }
    const actions = {
      undo, redo,
      bold: toggleMark(marks.strong), italic: toggleMark(marks.em), inlineCode: toggleMark(marks.code),
      strike: toggleMark(marks.strike),
      heading1: setBlockType(nodes.heading, { level: 1 }),
      heading2: setBlockType(nodes.heading, { level: 2 }),
      heading3: setBlockType(nodes.heading, { level: 3 }),
      bullet: wrapInList(nodes.bullet_list), ordered: wrapInList(nodes.ordered_list),
      quote: wrapIn(nodes.blockquote),
    };
    actions[command](view.state, view.dispatch, view);
  }

  private focus(index: number, end: boolean, line: number): void {
    const view = this.views.get(index);
    const page = this.documents.get(index);
    if (!view || !page || !this.editable) return;
    let selection = end ? Selection.atEnd(view.state.doc) : Selection.atStart(view.state.doc);
    if (!end) {
      view.state.doc.forEach((node, offset, nodeIndex) => {
        if (node.type === schema.nodes.protected_block || page.model.lineAt(nodeIndex, this.pages[index].firstLine) > line) return;
        selection = Selection.near(view.state.doc.resolve(offset + 1), 1);
      });
    }
    view.dispatch(view.state.tr.setSelection(selection));
    view.focus();
  }

  async refreshTableEdits(edits: TextEdit[]): Promise<boolean> {
    const changed = new Map<number, number>();
    const anchor = this.readingAnchor();
    let anchorShift = 0;
    for (const edit of edits) {
      const index = this.pages.findIndex(({ firstLine, lastLine }) => edit.from.line >= firstLine && edit.from.line <= lastLine);
      const page = this.pages[index];
      if (!page || edit.to.line > page.lastLine) return false;
      const delta = lineBreaks(edit.insert) - (edit.to.line - edit.from.line);
      changed.set(index, (changed.get(index) ?? 0) + delta);
      if (anchor && (edit.to.line < anchor.line ||
          edit.to.line === anchor.line && edit.to.column === 0 && edit.from.line === edit.to.line)) anchorShift += delta;
    }

    // Keep the existing viewport sections and map their source ranges to the committed version.
    ++this.pageRevision;
    for (const [index, delta] of changed) this.shiftLines(index, delta);
    const revisions = await Promise.all([...changed.keys()].map(async (index) => {
      const page = this.documents.get(index);
      if (!page) return undefined;
      const pieces = await this.fetchPage(this.pages[index]);
      return { index, page, model: new MarkdownPage(pieces, this.references, index === this.pages.length - 1) };
    }));
    for (const revision of revisions) {
      if (!revision) continue;
      const { index, page, model } = revision;
      if (this.documents.get(index) !== page) continue;
      this.updatePage(index, page, model);
    }
    if (anchor) {
      const position = { line: anchor.line + anchorShift, offset: anchor.offset };
      const page = this.pages.findIndex(({ firstLine, lastLine }) => position.line >= firstLine && position.line <= lastLine);
      if (page >= 0) this.viewport.restoreAnchor(this.readingBlocks(page), position);
    }
    return true;
  }

  private updatePage(index: number, page: Retained, model: MarkdownPage): void {
    const previous = page.state.doc;
    const next = model.doc;
    page.model = model;
    if (previous.eq(next)) return;
    let left = 0;
    let leftSize = 0;
    let previousRight = previous.childCount;
    let nextRight = next.childCount;
    let rightSize = 0;
    while (left < previousRight && left < nextRight && previous.child(left).eq(next.child(left))) {
      leftSize += previous.child(left++).nodeSize;
    }
    while (previousRight > left && nextRight > left && previous.child(previousRight - 1).eq(next.child(nextRight - 1))) {
      rightSize += previous.child(--previousRight).nodeSize;
      --nextRight;
    }
    const replacement = next.content.cut(leftSize, next.content.size - rightSize);
    const transaction = page.state.tr.replaceWith(leftSize, previous.content.size - rightSize, replacement)
      .setMeta("addToHistory", false);
    page.state = page.state.apply(transaction);
    this.views.get(index)?.updateState(page.state);
  }

  private async load(index: number) {
    let page = this.documents.get(index);
    while (!page) {
      const revision = this.pageRevision;
      const pieces = await this.fetchPage(this.pages[index]);
      if (revision !== this.pageRevision) { page = this.documents.get(index); continue; }
      const model = new MarkdownPage(pieces, this.references, index === this.pages.length - 1);
      page = { model, state: EditorState.create({ doc: model.doc, plugins: this.plugins(index) }), preserve: false };
    }
    const document = page;
    return (element: HTMLElement) => this.mount(index, element, document);
  }

  private mount(index: number, parent: HTMLElement, page: Retained) {
    this.documents.set(index, page);
    const writeBack = (doc: PMNode): boolean => {
      const atLastPage = index === this.pages.length - 1;
      const edit = page.model.update(doc, this.pages[index].firstLine, atLastPage ? this.tailRows : 0);
      if (edit === null) {
        this.onError("此区块可在源码模式中编辑。");
        return false;
      }
      if (edit) {
        if (atLastPage) this.tailRows = 0;
        page.preserve = true;
        this.shiftLines(index, lineBreaks(edit.insert) - (edit.to.line - edit.from.line));
        this.onEdit([edit]);
      }
      return true;
    };
    const view = new EditorView(parent, {
      state: page.state,
      editable: () => this.editable,
      attributes: { "aria-label": "Markdown 即时编辑", spellcheck: "false" },
      nodeViews: {
        protected_block: protectedBlock, list_item: listItem, rendered_inline: renderedInline,
        blockquote: (node, view, getPos) => editableQuote(node, view, getPos, this.obsidian !== undefined),
        code_block: (node) => editableCodeBlock(node, this.notify),
        image: (node) => this.images.nodeView(node.attrs.src, node.attrs.alt, node.attrs.title),
      },
      handleClick(_view, _pos, event) {
        const link = (event.target as Element | null)?.closest("a[href]");
        if (link) event.preventDefault();
        return false;
      },
      handleDOMEvents: {
        focus: () => { this.lastFocused = index; page.preserve = true; return false; },
        compositionend: () => {
          this.finishingComposition.add(index);
          requestAnimationFrame(() => {
            this.finishingComposition.delete(index);
            if (view.isDestroyed || view.composing) return;
            writeBack(view.state.doc);
            this.viewport.release(index);
          });
          return false;
        },
      },
      dispatchTransaction: (transaction) => {
        const next = view.state.apply(transaction);
        if (!view.composing && !view.state.doc.eq(next.doc) && !writeBack(next.doc)) {
          view.updateState(view.state);
          return;
        }
        if (index === this.pages.length - 1 && !view.composing && !isTailSelection(next)) this.tailRows = 0;
        page.state = next;
        view.updateState(next);
      },
    });
    const releaseOnBlur = () => { queueMicrotask(() => this.viewport.release(index)); };
    parent.addEventListener("focusout", releaseOnBlur);
    this.views.set(index, view);
    return {
      pinned: () => parent.contains(document.activeElement) || view.composing || this.finishingComposition.has(index),
      destroy: () => {
        parent.removeEventListener("focusout", releaseOnBlur);
        view.destroy();
        this.views.delete(index);
        if (!page.preserve) this.documents.delete(index);
      },
    };
  }

  private plugins(index: number) {
    const nodes = schema.nodes;
    const lastPage = index === this.pages.length - 1;
    return [
      ...(lastPage ? [documentTail] : []),
      new Plugin({
        props: {
          decorations: ({ doc }) => {
            const decorations: Decoration[] = [];
            const model = this.documents.get(index)?.model;
            doc.forEach((node, offset, nodeIndex) => {
              const isTail = lastPage && nodeIndex === doc.childCount - 1 && isBlankParagraph(node);
              const rows = isTail ? this.tailRows : model?.blankRowsBefore(nodeIndex) ?? 0;
              if (!rows && !isTail) return;
              decorations.push(Decoration.node(offset, offset + node.nodeSize, {
                class: isTail ? "instant-tail-line" : "instant-spaced-block",
                style: `--blank-rows: ${rows}`,
              }));
            });
            return DecorationSet.create(doc, decorations);
          },
        },
      }),
      new Plugin({
        state: {
          init: (_config, state) => codeDecorations(state.doc),
          apply: (transaction, previous) => transaction.docChanged ? codeDecorations(transaction.doc) : previous,
        },
        props: { decorations(state) { return this.getState(state); } },
      }),
      new Plugin({ props: { decorations: (state) => this.obsidian?.decorations(state) ?? standardAlertDecorations(state) } }),
      inputRules({ rules: [
        textblockTypeInputRule(/^(#{1,6}) $/, nodes.heading, (match) => ({ level: match[1].length })),
        wrappingInputRule(/^\s*> $/, nodes.blockquote),
        wrappingInputRule(/^\s*[-+*] $/, nodes.bullet_list),
      ] }),
      keymap({
        "Mod-z": undo,
        "Shift-Mod-z": redo,
        "Mod-y": redo,
        "Mod-b": toggleMark(schema.marks.strong),
        "Mod-i": toggleMark(schema.marks.em),
        "Mod-k": (_state, _dispatch, view) => !!view && editLink(view),
        Backspace: undoInputRule,
        Enter: (state, dispatch) => {
          const parent = state.selection.$from;
          const inTask = parent.depth > 1 && parent.node(-1).type === nodes.list_item && parent.node(-1).attrs.checked !== null;
          return splitListItem(nodes.list_item, inTask ? { checked: false } : undefined)(state, dispatch);
        },
        Tab: sinkListItem(nodes.list_item),
        "Shift-Tab": liftListItem(nodes.list_item),
        "Mod-Home": () => { void this.showLine(1, false, true); return true; },
        "Mod-End": () => { void this.showLine(this.pages.at(-1)!.lastLine, true, true); return true; },
        ArrowDown: (state) => state.selection.empty && state.selection.head === Selection.atEnd(state.doc).head && this.movePage(index + 1, false),
        ArrowUp: (state) => state.selection.empty && state.selection.head === Selection.atStart(state.doc).head && this.movePage(index - 1, true),
      }),
      keymap(baseKeymap),
      history(),
    ];
  }

  private movePage(index: number, end: boolean): boolean {
    const page = this.pages[index];
    if (!page) return false;
    void this.viewport.scrollTo(index, end ? 1 : 0, false).then(() => this.focus(index, end, page.firstLine));
    return true;
  }

  private shiftLines(index: number, delta: number): void {
    if (!delta) return;
    this.pages[index].lastLine += delta;
    if (this.pages[index].endLine !== null) this.pages[index].endLine! += delta;
    for (const page of this.pages.slice(index + 1)) {
      page.firstLine += delta;
      page.lastLine += delta;
      if (page.endLine !== null) page.endLine += delta;
    }
  }
}

function listItem(node: PMNode, view: EditorView, getPos: () => number | undefined) {
  const dom = document.createElement("li");
  if (node.attrs.checked === null) {
    return { dom, contentDOM: dom, update: (next: PMNode) => next.type === node.type && next.attrs.checked === null };
  }
  const checkbox = document.createElement("input");
  checkbox.type = "checkbox";
  checkbox.contentEditable = "false";
  checkbox.setAttribute("aria-label", "标记待办完成");
  const contentDOM = document.createElement("div");
  contentDOM.className = "task-item-content";
  dom.append(checkbox, contentDOM);
  function update(next: PMNode): boolean {
    if (next.type !== node.type || next.attrs.checked === null) return false;
    node = next;
    checkbox.checked = node.attrs.checked;
    dom.dataset.task = String(checkbox.checked);
    return true;
  }
  update(node);
  checkbox.addEventListener("change", () => {
    const pos = getPos();
    if (pos !== undefined && view.editable && !view.composing) {
      view.dispatch(view.state.tr.setNodeAttribute(pos, "checked", checkbox.checked));
    }
    checkbox.checked = node.attrs.checked;
  });
  return { dom, contentDOM, update, stopEvent: (event: Event) => event.target === checkbox };
}

function protectedBlock(node: PMNode): NodeView {
  const template = document.createElement("template");
  template.innerHTML = node.attrs.html;
  const dom = document.createElement("div");
  dom.contentEditable = "false";
  dom.className = "instant-readonly";
  dom.hidden = node.attrs.hidden;
  if (node.attrs.html) dom.append(template.content);
  else dom.textContent = node.attrs.raw;
  labelFormulas(dom);
  const table = dom.querySelector<HTMLTableElement>(markdownTable);
  if (table) {
    frameTables(dom);
    const firstCell = table.tBodies[0]?.rows[0]?.cells[0];
    if (firstCell) firstCell.tabIndex = 0;
  } else dom.title = "在源码模式中编辑此区块";
  return {
    dom,
    stopEvent: (event: Event) => event.target instanceof Element && Boolean(event.target.closest(".table-editor-ui")),
    ignoreMutation: (mutation) => mutation.type !== "selection",
  };
}

function renderedInline(node: PMNode): NodeView {
  const dom = document.createElement("span");
  dom.contentEditable = "false";
  dom.innerHTML = node.attrs.html;
  labelFormulas(dom);
  return { dom, stopEvent: (event) => event.type !== "copy", ignoreMutation: () => true };
}

function labelFormulas(dom: HTMLElement): void {
  for (const formula of dom.querySelectorAll<HTMLElement>("[data-md-edit]")) {
    formula.tabIndex = 0;
    formula.setAttribute("role", "button");
    formula.setAttribute("aria-label", "编辑公式源码");
  }
}
