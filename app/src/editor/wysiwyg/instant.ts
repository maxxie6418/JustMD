import { baseKeymap, setBlockType, toggleMark, wrapIn } from "prosemirror-commands";
import { history, redo, undo } from "prosemirror-history";
import { inputRules, textblockTypeInputRule, undoInputRule, wrappingInputRule } from "prosemirror-inputrules";
import { keymap } from "prosemirror-keymap";
import type { Node as PMNode } from "prosemirror-model";
import { liftListItem, sinkListItem, splitListItem, wrapInList } from "prosemirror-schema-list";
import { EditorState, Plugin, Selection, type Transaction } from "prosemirror-state";
import { Decoration, DecorationSet, EditorView } from "prosemirror-view";
import type { InstantLayout, InstantPage, InstantPiece, TextEdit } from "../../bridge/documents";
import { estimateHeight, ViewportSections, type ReadingAnchor, type ReadingBlock } from "../viewport/sections";
import { isBlankParagraph, lineBreaks, makeReferences, MarkdownPage, schema } from "./markdown";
import { editLink } from "./link-editor";
import type { Formatting } from "../formatting";
import { newMarkdownTable } from "../table-data";
import { editableCodeBlock } from "../code-blocks";
import "prosemirror-view/style/prosemirror.css";

const documentTail = new Plugin({
  appendTransaction: (_transactions, _previous, next) => {
    if (isBlankParagraph(next.doc.lastChild)) return null;
    return next.tr.insert(next.doc.content.size, schema.nodes.paragraph.create()).setMeta("addToHistory", false);
  },
  props: {
    decorations: ({ doc }) => {
      const tail = doc.lastChild;
      if (!tail || !isBlankParagraph(tail)) return DecorationSet.empty;
      return DecorationSet.create(doc, [
        Decoration.node(doc.content.size - tail.nodeSize, doc.content.size, { class: "instant-tail-line" }),
      ]);
    },
  },
});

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

  constructor(
    root: HTMLElement,
    private readonly canvas: HTMLElement,
    layout: InstantLayout,
    private readonly fetchPage: (page: InstantPage) => Promise<InstantPiece[]>,
    private readonly onEdit: (edits: TextEdit[]) => void,
    private readonly onError: (message: string) => void,
    private readonly notify: (title: string, detail?: string) => void,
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

  async showLine(line: number, atEnd: boolean, focus = false, anchor?: ReadingAnchor): Promise<void> {
    const match = this.pages.findIndex(({ lastLine }) => lastLine >= line);
    const index = atEnd || match < 0 ? this.pages.length - 1 : match;
    const { firstLine, lastLine } = this.pages[index];
    const fraction = Math.max(0, Math.min(1, (line - firstLine) / Math.max(1, lastLine - firstLine)));
    await this.viewport.scrollTo(index, fraction, atEnd);
    if (!atEnd && anchor) this.viewport.restoreAnchor(this.readingBlocks(index), anchor);
    if (line === 1 && !atEnd && !anchor) this.canvas.scrollTop = 0;
    if (focus) this.focus(index, atEnd, line);
  }

  focusVisible(line: number, atEnd: boolean): void {
    const index = atEnd ? this.pages.length - 1 : this.viewport.visibleIndex();
    this.focus(index, atEnd, line);
  }

  async findBlock(line: number): Promise<HTMLElement | undefined> {
    const index = this.pages.findIndex((page) => page.lastLine >= line);
    if (index < 0) return;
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

  tableEdit(): { edit: TextEdit; line: number } | undefined {
    const view = this.activeView();
    if (!view || view.composing) return;
    const index = [...this.views].find(([, candidate]) => candidate === view)?.[0];
    if (index === undefined) return;
    const { model } = this.documents.get(index)!;
    const { from, to } = view.state.selection;
    const selected = view.state.doc.textBetween(from, to, "\n");
    const marker = "JustMDTable" + crypto.randomUUID().replaceAll("-", "");
    const command = this.insertBlock(view.state, schema.nodes.paragraph.create(null, schema.text(marker)));
    const candidate = model.previewUpdate(command.doc, this.pages[index].firstLine);
    const offset = candidate?.insert.indexOf(marker) ?? -1;
    if (!candidate || offset === -1) {
      this.onError("请在普通正文中选择要转换的文字。");
      return;
    }
    return {
      edit: { ...candidate, insert: candidate.insert.replace(marker, newMarkdownTable(selected)) },
      line: candidate.from.line + lineBreaks(candidate.insert.slice(0, offset)),
    };
  }

  private activeView(): EditorView | undefined {
    return this.views.get(this.lastFocused) ?? this.views.get(this.viewport.visibleIndex());
  }

  private insertBlock(state: EditorState, block: PMNode): Transaction {
    const { selection, tr } = state;
    if (!selection.empty) return tr.replaceSelectionWith(block);
    const { $head } = selection;
    const position = $head.depth ? $head.after(1) : $head.pos;
    const replace = $head.depth === 1 && isBlankParagraph($head.parent);
    const start = replace ? $head.before(1) : position;
    tr.replaceWith(start, position, block);
    return tr.setSelection(Selection.near(tr.doc.resolve(start + 1)));
  }

  format(command: Formatting): void {
    if (!this.editable || command === "table") return;
    const view = this.activeView();
    if (!view || view.composing) return;
    view.focus();
    if (command === "link") { editLink(view); return; }
    const { nodes, marks } = schema;
    const { selection } = view.state;
    if (command === "code" || command === "mermaid") {
      const text = view.state.doc.textBetween(selection.from, selection.to, "\n");
      const block = nodes.code_block.create({ params: command === "mermaid" ? "mermaid" : "" }, text ? schema.text(text) : null);
      view.dispatch(this.insertBlock(view.state, block).scrollIntoView());
      return;
    }
    if (selection.empty) {
      const paragraph = nodes.paragraph.create();
      const item = nodes.list_item.create(command === "task" ? { checked: false } : null, paragraph);
      const levels = { heading1: 1, heading2: 2, heading3: 3 } as const;
      const emptyBlocks = {
        heading1: nodes.heading.create({ level: levels.heading1 }),
        heading2: nodes.heading.create({ level: levels.heading2 }),
        heading3: nodes.heading.create({ level: levels.heading3 }),
        quote: nodes.blockquote.create(null, paragraph),
        bullet: nodes.bullet_list.create(null, item),
        ordered: nodes.ordered_list.create(null, item),
        task: nodes.bullet_list.create(null, item),
      };
      if (Object.hasOwn(emptyBlocks, command)) {
        view.dispatch(this.insertBlock(view.state, emptyBlocks[command as keyof typeof emptyBlocks]).scrollIntoView());
        return;
      }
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

  private async load(index: number) {
    let page = this.documents.get(index);
    if (!page) {
      const pieces = await this.fetchPage(this.pages[index]);
      const model = new MarkdownPage(pieces, this.references, index === this.pages.length - 1);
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
    const view = new EditorView(parent, {
      state: page.state,
      editable: () => this.editable,
      attributes: { "aria-label": "Markdown 即时编辑", spellcheck: "false" },
      nodeViews: { protected_block: protectedBlock, list_item: listItem, code_block: (node) => editableCodeBlock(node, this.notify) },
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
    return [
      ...(index === this.pages.length - 1 ? [documentTail] : []),
      new Plugin({
        props: {
          decorations: ({ selection, doc }) => {
            const { $head } = selection;
            if (!selection.empty || !$head.depth || !$head.parent.isTextblock) return DecorationSet.empty;
            const start = $head.before();
            return DecorationSet.create(doc, [Decoration.node(start, start + $head.parent.nodeSize, { "data-active-editing-block": "" })]);
          },
        },
      }),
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

function protectedBlock(node: PMNode) {
  const template = document.createElement("template");
  template.innerHTML = node.attrs.html;
  const table = node.attrs.table ? template.content.querySelector("table") : null;
  const dom = table ?? document.createElement("div");
  dom.contentEditable = "false";
  dom.className = "instant-readonly";
  dom.hidden = node.attrs.hidden;
  if (!dom.matches("table[data-md-table]") && !dom.querySelector("table[data-md-table]")) dom.title = "在源码模式中编辑此区块";
  if (!table) {
    if (node.attrs.html) dom.append(template.content);
    else dom.textContent = node.attrs.raw;
  }
  return { dom, stopEvent: (event: Event) => !!(event.target as Element).closest(".table-editor-ui") };
}
