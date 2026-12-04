import { baseKeymap, setBlockType, toggleMark, wrapIn } from "prosemirror-commands";
import { history, redo, undo } from "prosemirror-history";
import { inputRules, textblockTypeInputRule, undoInputRule, wrappingInputRule } from "prosemirror-inputrules";
import { keymap } from "prosemirror-keymap";
import type { Node as PMNode } from "prosemirror-model";
import { liftListItem, sinkListItem, splitListItem, wrapInList } from "prosemirror-schema-list";
import { EditorState, Selection } from "prosemirror-state";
import { EditorView } from "prosemirror-view";
import type { InstantLayout, InstantPage, InstantPiece, TextEdit } from "../../bridge/documents";
import { estimateHeight, ViewportSections } from "../viewport/sections";
import { lineBreaks, makeReferences, MarkdownPage, schema } from "./markdown";
import { editLink } from "./link-editor";
import type { Formatting } from "../formatting";
import { codeNode, decorateCode } from "../blocks";
import { decorateTables, type TableActions } from "../tables";
import "prosemirror-view/style/prosemirror.css";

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
  private editable = true;
  private lastFocused = 0;

  constructor(
    root: HTMLElement,
    private readonly canvas: HTMLElement,
    layout: InstantLayout,
    private readonly fetchPage: (page: InstantPage) => Promise<InstantPiece[]>,
    private readonly onEdit: (edits: TextEdit[]) => void,
    private readonly onError: (message: string, detail?: string) => void,
    private readonly tables: TableActions,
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
    return [...this.views.values()].some((view) => view.composing);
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

  async showLine(line: number, atEnd: boolean, focus = false): Promise<void> {
    const match = this.pages.findIndex(({ lastLine }) => lastLine >= line);
    const index = atEnd || match < 0 ? this.pages.length - 1 : match;
    const { firstLine, lastLine } = this.pages[index];
    const fraction = Math.max(0, Math.min(1, (line - firstLine) / Math.max(1, lastLine - firstLine)));
    await this.viewport.scrollTo(index, fraction, atEnd);
    if (line === 1 && !atEnd) this.canvas.scrollTop = 0;
    if (focus) this.focus(index, atEnd, line);
  }

  focusVisible(line: number, atEnd: boolean): void {
    const index = atEnd ? this.pages.length - 1 : this.viewport.visibleIndex();
    this.focus(index, atEnd, line);
  }

  async showHeading(line: number, title: string): Promise<void> {
    await this.showLine(line, false);
    const index = this.pages.findIndex(({ lastLine }) => lastLine >= line);
    const view = this.views.get(index);
    const page = this.documents.get(index);
    if (!view || !page) return;
    let heading: HTMLElement | undefined;
    let distance = Infinity;
    view.state.doc.forEach((node, offset, nodeIndex) => {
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

  insertionLine(): number {
    const index = this.views.has(this.lastFocused) ? this.lastFocused : this.viewport.visibleIndex();
    const view = this.views.get(index);
    const page = this.documents.get(index);
    if (!view || !page) return this.pages[index].lastLine + 1;
    const next = view.state.selection.$head.index(0) + 1;
    return next < view.state.doc.childCount ? page.model.lineAt(next, this.pages[index].firstLine) : this.pages[index].lastLine + 1;
  }

  format(command: Exclude<Formatting, "mermaid" | "table" | "task">): void {
    if (!this.editable) return;
    const view = this.views.get(this.lastFocused) ?? this.views.get(this.viewport.visibleIndex());
    if (!view || view.composing) return;
    view.focus();
    if (command === "link") { editLink(view); return; }
    const { nodes, marks } = schema;
    const actions = {
      undo, redo,
      bold: toggleMark(marks.strong), italic: toggleMark(marks.em), inlineCode: toggleMark(marks.code), strike: toggleMark(marks.strike),
      heading1: setBlockType(nodes.heading, { level: 1 }),
      heading2: setBlockType(nodes.heading, { level: 2 }),
      heading3: setBlockType(nodes.heading, { level: 3 }),
      bullet: wrapInList(nodes.bullet_list), ordered: wrapInList(nodes.ordered_list),
      quote: wrapIn(nodes.blockquote), code: setBlockType(nodes.code_block),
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

  private async load(index: number) {
    let page = this.documents.get(index);
    if (!page) {
      const pieces = await this.fetchPage(this.pages[index]);
      const model = new MarkdownPage(pieces, this.references);
      page = { model, state: EditorState.create({ doc: model.doc, plugins: this.plugins(index) }), preserve: false };
    }
    const document = page;
    return (element: HTMLElement) => this.mount(index, element, document);
  }

  private mount(index: number, parent: HTMLElement, page: Retained) {
    this.documents.set(index, page);
    const writeBack = (doc: PMNode): boolean => {
      const edit = page.model.update(doc, this.pages[index].firstLine);
      if (edit === null) {
        this.onError("此区块可在源码模式中编辑。");
        return false;
      }
      if (edit) {
        page.preserve = true;
        this.shiftLines(index, lineBreaks(edit.insert) - (edit.to.line - edit.from.line));
        this.onEdit([edit]);
      }
      return true;
    };
    const tableNodes = new WeakMap<HTMLTableElement, PMNode>();
    const blockCleanups: (() => void)[] = [];
    const view = new EditorView(parent, {
      state: page.state,
      editable: () => this.editable,
      attributes: { "aria-label": "Markdown 即时编辑", spellcheck: "false" },
      nodeViews: {
        protected_block: (node) => protectedBlock(node, tableNodes, blockCleanups, this.onError),
        code_block: (node, view, getPos) => codeNode(node, view, getPos, this.onError),
        list_item: (node, view, getPos) => taskItem(node, view, getPos),
      },
      handleClick(_view, _pos, event) {
        const link = (event.target as Element | null)?.closest("a[href]");
        if (link) event.preventDefault();
        return false;
      },
      handleDOMEvents: {
        focus: () => { this.lastFocused = index; page.preserve = true; return false; },
        blur: () => { queueMicrotask(() => this.viewport.release(index)); return false; },
        compositionend: () => {
          requestAnimationFrame(() => {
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
        page.state = next;
        view.updateState(next);
      },
    });
    this.views.set(index, view);
    const clearTables = decorateTables(parent, this.tables, true, (table) => {
      const marker = Number(table.dataset.tableLine);
      const node = tableNodes.get(table);
      return node ? page.model.tableLine(node, marker, this.pages[index].firstLine) : marker;
    });
    return {
      pinned: () => view.hasFocus() || view.composing,
      destroy: () => {
        clearTables();
        for (const cleanup of blockCleanups) cleanup();
        view.destroy();
        this.views.delete(index);
        if (!page.preserve) this.documents.delete(index);
      },
    };
  }

  private plugins(index: number) {
    const nodes = schema.nodes;
    return [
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
        Enter: splitListItem(nodes.list_item),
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

function taskItem(node: PMNode, view: EditorView, getPos: () => number | undefined) {
  const dom = document.createElement("li");
  if (node.attrs.checked === null) return { dom, contentDOM: dom };
  dom.dataset.taskItem = String(node.attrs.checked);
  const box = document.createElement("input");
  box.type = "checkbox";
  box.checked = node.attrs.checked;
  box.contentEditable = "false";
  box.setAttribute("aria-label", "完成待办事项");
  box.onchange = () => {
    const pos = getPos();
    if (pos === undefined || !view.editable) { box.checked = !box.checked; return; }
    view.dispatch(view.state.tr.setNodeAttribute(pos, "checked", box.checked));
  };
  const contentDOM = document.createElement("div");
  dom.append(box, contentDOM);
  return { dom, contentDOM, stopEvent: (event: Event) => event.target === box };
}

function protectedBlock(
  node: PMNode, tableNodes: WeakMap<HTMLTableElement, PMNode>,
  cleanups: (() => void)[], notice: (message: string, detail?: string) => void,
) {
  const template = document.createElement("template");
  template.innerHTML = node.attrs.html;
  const dom = document.createElement("div");
  dom.contentEditable = "false";
  dom.className = "instant-readonly";
  dom.hidden = node.attrs.hidden;
  if (node.attrs.html) dom.append(template.content);
  else dom.textContent = node.attrs.raw;
  for (const table of dom.querySelectorAll<HTMLTableElement>("table[data-table-line]")) tableNodes.set(table, node);
  cleanups.push(decorateCode(dom, notice));
  return { dom, stopEvent: () => true, ignoreMutation: () => true };
}
