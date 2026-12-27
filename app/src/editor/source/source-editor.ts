import { defaultKeymap, history, historyKeymap, redo, undo } from "@codemirror/commands";
import { markdown, markdownLanguage } from "@codemirror/lang-markdown";
import { defaultHighlightStyle, syntaxHighlighting, syntaxTree } from "@codemirror/language";
import { Compartment, EditorState } from "@codemirror/state";
import type { Text } from "@codemirror/state";
import { EditorView, keymap } from "@codemirror/view";
import type { TextEdit, TextPoint } from "../../bridge/documents";
import { fencedBlock, type Formatting } from "../formatting";
import { newMarkdownTable } from "../table-text";
import { slashPattern, type EditContext, type SlashContext } from "../edit-context";

const blockPrefix = {
  heading1: "# ", heading2: "## ", heading3: "### ", quote: "> ", bullet: "- ", ordered: "1. ", task: "- [ ] ",
};

const paragraphMarker = /^(\uFEFF?[\t ]*)(?:(?:#{1,6})[\t ]+|>[\t ]?|(?:[-*+]|\d+[.)])[\t ]+(?:\[([ xX])\][\t ]+)?)?/;

const canvasTheme = EditorView.theme({
  "&": { fontSize: "14px", backgroundColor: "transparent" },
  "&.cm-focused": { outline: "none" },
  ".cm-scroller": { fontFamily: "var(--document-code-font, var(--mono-font))", overflow: "visible", lineHeight: "1.7" },
  ".cm-content": { padding: 0 },
  ".cm-line": { padding: 0, overflowWrap: "anywhere" },
});

export class SourceEditor {
  private readonly view: EditorView;
  private readonly editability = new Compartment();
  private readonly tail = document.createElement("textarea");
  private editable = true;
  private tailComposing = false;
  private tailRows = 0;
  private pendingMarks = new Map<string, string>();
  private pendingPosition = -1;

  constructor(parent: HTMLElement, source: string, onEdit: (edits: TextEdit[]) => void, private readonly notify: (text: string) => void) {
    this.view = new EditorView({
      parent,
      state: EditorState.create({
        doc: source,
        extensions: [
          canvasTheme,
          EditorView.lineWrapping,
          EditorView.contentAttributes.of({ "aria-label": "Markdown 源码", spellcheck: "false" }),
          markdown({ base: markdownLanguage }),
          syntaxHighlighting(defaultHighlightStyle),
          history(),
          keymap.of([...defaultKeymap, ...historyKeymap]),
          this.editability.of([]),
          EditorView.inputHandler.of((view, from, to, text) => {
            if (!this.pendingMarks.size || from !== to || from !== this.pendingPosition || !text || text.includes("\n") || view.composing) return false;
            const list = [...this.pendingMarks.values()];
            const open = list.join("");
            const close = list.reverse().join("");
            this.pendingMarks.clear();
            view.dispatch({ changes: { from, to, insert: open + text + close }, selection: { anchor: from + open.length + text.length }, userEvent: "input.type" });
            return true;
          }),
          EditorView.updateListener.of((update) => {
            for (const transaction of update.transactions) {
              if (!transaction.docChanged) continue;
              const edits: TextEdit[] = [];
              const previous = transaction.startState.doc;
              transaction.changes.iterChanges((from, to, _newFrom, _newTo, inserted) => {
                edits.push({ from: point(previous, from), to: point(previous, to), insert: inserted.toString() });
              });
              onEdit(edits);
            }
          }),
        ],
      }),
    });
    this.tail.className = "source-tail-lines";
    this.tail.setAttribute("aria-label", "文末续写");
    this.tail.spellcheck = false;
    this.tail.rows = 2;
    this.tail.addEventListener("focus", () => {
      this.view.dispatch({ selection: { anchor: this.view.state.doc.length } });
    });
    this.tail.addEventListener("input", (event) => {
      if (!(event instanceof InputEvent) || !event.isComposing) this.commitTail();
    });
    this.tail.addEventListener("compositionstart", () => { this.tailComposing = true; });
    this.tail.addEventListener("compositionend", () => {
      this.tailComposing = false;
      this.commitTail();
    });
    parent.append(this.tail);
  }

  setEditable(editable: boolean): void {
    if (editable === this.editable) return;
    this.editable = editable;
    this.tail.readOnly = !editable;
    this.view.dispatch({ effects: this.editability.reconfigure([
      EditorState.readOnly.of(!editable),
      EditorView.editable.of(editable),
    ]) });
  }

  isComposing(): boolean {
    return this.view.composing || this.tailComposing;
  }

  focusTail(rows = this.tailRows): void {
    if (!this.editable || this.isComposing()) return;
    this.tailRows = rows;
    this.tail.style.setProperty("--blank-rows", String(rows));
    this.tail.focus({ preventScroll: true });
  }

  visibleLine(viewportTop: number): number {
    const height = Math.max(0, viewportTop - this.view.documentTop);
    return this.view.state.doc.lineAt(this.view.lineBlockAtHeight(height).from).number;
  }

  isEndVisible(viewportBottom: number): boolean {
    const lastLine = this.view.lineBlockAt(this.view.state.doc.length);
    return this.view.documentTop + lastLine.bottom <= viewportBottom + 3;
  }

  showLine(line: number, placeCursor: boolean, atEnd: boolean): void {
    const doc = this.view.state.doc;
    const position = atEnd ? doc.length : doc.line(Math.min(Math.max(1, line), doc.lines)).from;
    this.view.dispatch({
      selection: placeCursor || atEnd ? { anchor: position } : undefined,
      effects: EditorView.scrollIntoView(position, { y: atEnd ? "end" : "start", yMargin: 28 }),
    });
    this.view.requestMeasure();
  }

  selectSource(from: TextPoint, to: TextPoint): void {
    const { doc } = this.view.state;
    const offset = (point: TextPoint) => {
      const line = doc.line(Math.min(Math.max(1, point.line), doc.lines));
      return line.from + Math.min(Math.max(0, point.column), line.length);
    };
    this.view.dispatch({ selection: { anchor: offset(from), head: offset(to) }, scrollIntoView: true });
    this.view.focus();
  }

  async findRange(line: number, column: number, length: number, move = true): Promise<Range | undefined> {
    const view = this.view;
    if (line > view.state.doc.lines) return;
    const text = view.state.doc.line(line);
    const start = Math.min(text.from + column, text.to);
    const end = Math.min(start + length, text.to);
    if (start === end) return;
    if (move) {
      view.dispatch({ effects: EditorView.scrollIntoView(start, { y: "center" }) });
      await new Promise(requestAnimationFrame);
      await new Promise(requestAnimationFrame);
    }
    if (!view.dom.isConnected || start < view.viewport.from || end > view.viewport.to) return;
    const first = view.domAtPos(start);
    const last = view.domAtPos(end);
    const range = new Range();
    range.setStart(first.node, first.offset);
    range.setEnd(last.node, last.offset);
    return range;
  }

  focus(): void {
    if (document.activeElement !== this.tail) this.view.focus();
  }

  context(point?: { x: number; y: number; target?: Element }): EditContext | undefined {
    if (!this.editable || this.isComposing()) return;
    const view = this.view;
    const doc = view.state.doc;
    if (point?.target === this.tail || !point && document.activeElement === this.tail) {
      const valid = () => this.tail.isConnected && this.editable && view.state.doc === doc;
      return {
        text: "", canFormat: true, canCut: false, rect: this.tail.getBoundingClientRect(), valid,
        restore: () => { if (valid()) this.focusTail(); },
        replace: (text, select = false) => {
          if (!valid() || !text) return;
          this.tail.value = text.replace(/\r\n?/g, "\n");
          this.tail.setSelectionRange(select ? 0 : this.tail.value.length, this.tail.value.length);
          this.commitTail();
        },
        selectAll: () => {
          if (!valid()) return;
          view.dispatch({ selection: { anchor: 0, head: doc.length } });
          view.focus();
        },
      };
    }
    const selection = view.state.selection.main;
    const position = point ? view.posAtCoords(point) : null;
    const clicked = position !== null && (selection.empty || position < selection.from || position > selection.to) ? position : null;
    const from = clicked ?? selection.from;
    const to = clicked ?? selection.to;
    const valid = () => view.dom.isConnected && this.editable && view.state.doc === doc;
    const restore = () => {
      if (!valid()) return;
      view.dispatch({ selection: { anchor: from, head: to } });
      view.focus();
    };
    const bounds = view.coordsAtPos(from);
    return {
      text: doc.sliceString(from, to), rect: bounds ? DOMRect.fromRect({ x: bounds.left, y: bounds.top, height: bounds.bottom - bounds.top }) : undefined,
      canFormat: true, canCut: from !== to, valid, restore,
      replace: (text, select = false) => {
        if (!valid()) return;
        this.pendingMarks.clear();
        const insert = text.replace(/\r\n?/g, "\n");
        view.dispatch({ changes: { from, to, insert }, selection: { anchor: select ? from : from + insert.length, head: from + insert.length }, userEvent: "input.paste", scrollIntoView: true });
        view.focus();
      },
      selectAll: () => { if (valid()) { view.dispatch({ selection: { anchor: 0, head: doc.length } }); view.focus(); } },
    };
  }

  slashContext(): SlashContext | undefined {
    const view = this.view;
    const { doc, selection: { main } } = view.state;
    if (!view.hasFocus || this.isComposing() || !main.empty) return;
    const line = doc.lineAt(main.head);
    const match = slashPattern.exec(line.text);
    if (!match || main.head !== line.to) return;
    const bounds = view.coordsAtPos(main.head);
    if (!bounds) return;
    return {
      key: "source:" + line.from + ":" + line.text, query: match[1],
      rect: DOMRect.fromRect({ x: bounds.left, y: bounds.top, height: bounds.bottom - bounds.top }),
      remove: () => {
        if (view.state.doc !== doc) return;
        view.dispatch({ changes: { from: line.from, to: line.to }, selection: { anchor: line.from } });
        view.focus();
      },
    };
  }

  image(path: string, alt: string): void {
    this.insertMarkdownBlock("![" + alt.replace(/[\\[\]]/g, "\\$&") + "](" + path + ")");
  }

  format(command: Formatting, sample = ""): void {
    if (!this.editable) return;
    const atTail = document.activeElement === this.tail;
    if (command === "undo" || command === "redo") {
      this.view.focus();
      (command === "undo" ? undo : redo)(this.view);
      return;
    }
    const { doc, selection: { main: { from, to } } } = this.view.state;
    const selected = doc.sliceString(from, to);
    if (command === "bold" || command === "italic" || command === "strike" || command === "inlineCode") {
      let mark = { bold: "**", italic: "*", strike: "~~", inlineCode: "`" }[command];
      if (command === "inlineCode") {
        for (const run of selected.matchAll(/`+/g)) if (run[0].length >= mark.length) mark = "`".repeat(run[0].length + 1);
      }
      if (from === to) {
        if (!atTail) this.view.focus();
        if (this.pendingPosition !== from) this.pendingMarks.clear();
        this.pendingPosition = from;
        const following = doc.sliceString(from, Math.min(doc.length, from + mark.length));
        if (following === mark) this.view.dispatch({ selection: { anchor: from + mark.length } });
        else if (!this.pendingMarks.delete(command)) this.pendingMarks.set(command, mark);
        return;
      }
      this.view.focus();
      this.pendingMarks.clear();
      this.formatInline(from, to, mark);

      return;
    }
    this.view.focus();
    if (command === "link") {
      const label = selected || "链接";
      const url = "https://";
      const anchor = from + label.length + 3;
      this.view.dispatch({ changes: { from, to, insert: `[${label}](${url})` }, selection: { anchor, head: anchor + url.length } });
      return;
    }
    const first = doc.lineAt(from);
    const last = doc.lineAt(Math.max(from, to - 1));
    if (command === "code" || command === "mermaid") {
      const convert = command === "code";
      if (convert && selected && this.selectionIntersectsProtectedBlock(from, to)) {
        this.notify("请在代码块、表格或文档属性之外选择要转换的文字。");
        return;
      }
      const contents = convert ? selected || sample : "flowchart LR\n  A --> B";
      const block = fencedBlock(contents, command === "mermaid" ? "mermaid" : "js");
      this.insertBlock(block, block.indexOf("\n") + 1, contents.length, convert);
      return;
    }
    if (command === "table") return;
    if (this.selectionIntersectsProtectedBlock(first.from, last.to)) {
      this.notify("请在代码块、表格或文档属性之外应用段落格式。");
      return;
    }
    const changes = [];
    for (let number = first.number; number <= last.number; number++) {
      const line = doc.line(number);
      if (first.number !== last.number && !line.text.trim()) continue;
      const marker = paragraphMarker.exec(line.text)!;
      const prefix = command === "task" && /x/i.test(marker[2] ?? "") ? "- [x] " : blockPrefix[command];
      changes.push({ from: line.from + marker[1].length, to: line.from + marker[0].length, insert: prefix });
    }
    this.view.dispatch({ changes });
  }

  private formatInline(from: number, to: number, mark: string): void {
    const { state } = this.view;
    const { doc } = state;
    const edits: { from: number; to: number; insert: string; contentStart: number; contentEnd: number }[] = [];
    for (let number = doc.lineAt(from).number; number <= doc.lineAt(to - 1).number; number++) {
      const line = doc.line(number);
      const prefix = paragraphMarker.exec(line.text)![0].length;
      const start = Math.max(from, line.from + prefix);
      const end = Math.min(to, line.to);
      if (end <= start) continue;
      const selected = doc.sliceString(start, end);
      const text = selected.trim();
      if (!text) continue;
      const first = start + selected.length - selected.trimStart().length;
      const last = first + text.length;
      const preceding = first - mark.length;
      const remove = preceding >= line.from + prefix && last + mark.length <= line.to &&
        doc.sliceString(preceding, first) === mark && doc.sliceString(last, last + mark.length) === mark;
      const wrapped = text.length > 2 * mark.length && text.startsWith(mark) && text.endsWith(mark);
      if (remove) edits.push({ from: preceding, to: last + mark.length, insert: text, contentStart: 0, contentEnd: text.length });
      else if (wrapped) {
        const inner = text.slice(mark.length, -mark.length);
        edits.push({ from: first, to: last, insert: inner, contentStart: 0, contentEnd: inner.length });
      } else edits.push({ from: first, to: last, insert: mark + text + mark, contentStart: mark.length, contentEnd: mark.length + text.length });
    }
    if (!edits.length) return;
    const changes = state.changes(edits);
    const first = edits[0];
    const last = edits[edits.length - 1];
    const anchor = changes.mapPos(first.from, -1) + first.contentStart;
    const head = changes.mapPos(last.from, -1) + last.contentEnd;
    this.view.dispatch({ changes, selection: { anchor, head } });
  }

  private commitTail(): void {
    const text = this.tail.value;
    if (!text || !this.editable || this.tailComposing || !this.tail.isConnected) return;
    const { doc } = this.view.state;
    const gap = "\n".repeat(1 + this.tailRows);
    const marks = this.pendingPosition === doc.length && !text.includes("\n") ? [...this.pendingMarks.values()] : [];
    const open = marks.join("");
    const close = marks.reverse().join("");
    const anchor = doc.length + gap.length + open.length + this.tail.selectionStart;
    const head = doc.length + gap.length + open.length + this.tail.selectionEnd;
    this.pendingMarks.clear();
    this.tail.value = "";
    this.tailRows = 0;
    this.tail.style.removeProperty("--blank-rows");
    this.view.dispatch({
      changes: { from: doc.length, insert: gap + open + text + close },
      selection: { anchor, head },
      scrollIntoView: true,
    });
    this.view.focus();
  }

  insertMarkdownBlock(block: string): void {
    this.view.focus();
    this.insertBlock(block, block.length, 0, false);
  }

  tableEdit(): { edit: TextEdit; line: number; headerOffset: number } {
    const doc = this.view.state.doc;
    const { start, end, prefix, suffix } = this.blockPosition(false);
    return {
      edit: { from: point(doc, start), to: point(doc, end), insert: prefix + newMarkdownTable("内容\t内容") + suffix },
      line: doc.lineAt(start).number + prefix.length,
      headerOffset: prefix.length + 2,
    };
  }

  applyTable(edits: TextEdit[], headerOffset: number): void {
    const { state } = this.view;
    const position = ({ line, column }: TextPoint) => state.doc.line(line).from + column;
    const changes = state.changes(edits.map(({ from, to, insert }) => ({ from: position(from), to: position(to), insert })));
    const anchor = changes.mapPos(position(edits.at(-1)!.from), -1) + headerOffset;
    this.view.dispatch({ changes, selection: { anchor, head: anchor + 2 }, scrollIntoView: true });
  }

  private blockPosition(replace: boolean) {
    const { state } = this.view;
    const { doc, selection: { main: { from, to } } } = state;
    const line = doc.lineAt(to);
    const enclosing = this.enclosingBlockEnd(line, to);
    const emptyLine = !line.text.trim() && enclosing === line.to;
    const start = replace && from !== to ? from : emptyLine ? line.from : enclosing;
    const end = replace && from !== to ? to : emptyLine ? line.to : enclosing;
    const before = doc.sliceString(Math.max(0, start - 2), start);
    const after = doc.sliceString(end, Math.min(doc.length, end + 2));
    const gapBefore = !before || before.endsWith("\n\n") ? "" : before.endsWith("\n") ? "\n" : "\n\n";
    const gapAfter = !after || after.startsWith("\n\n") ? "" : after.startsWith("\n") ? "\n" : "\n\n";
    return { start, end, prefix: gapBefore, suffix: gapAfter };
  }

  private insertBlock(block: string, cursor: number, selectLength = 0, replace = true): void {
    const { start, end, prefix, suffix } = this.blockPosition(replace);
    const anchor = start + prefix.length + cursor;
    this.view.dispatch({
      changes: { from: start, to: end, insert: prefix + block + suffix },
      selection: { anchor, head: anchor + selectLength },
      scrollIntoView: true,
    });
  }

  private frontmatterEnd(): number | undefined {
    const { doc } = this.view.state;
    if (doc.line(1).text.replace(/^\uFEFF/, "").trimEnd() !== "---") return;
    for (let line = 2; line <= doc.lines; line++) {
      const marker = doc.line(line);
      if (/^(?:---|\.\.\.)[ \t]*$/.test(marker.text)) return marker.to;
    }
  }

  private selectionIntersectsProtectedBlock(from: number, to: number): boolean {
    const { state } = this.view;
    const frontmatter = this.frontmatterEnd();
    if (frontmatter !== undefined && from < frontmatter) return true;
    let protectedBlock = false;
    syntaxTree(state).iterate({
      from, to,
      enter: (node) => {
        if (node.to <= from || node.from >= to || protectedBlock) return false;
        if (node.name === "Table" || node.name === "FencedCode" || node.name === "CodeBlock") {
          protectedBlock = true;
          return false;
        }
      },
    });
    return protectedBlock;
  }

  private enclosingBlockEnd(line: ReturnType<Text["line"]>, position: number): number {
    const { state } = this.view;
    const frontmatter = this.frontmatterEnd();
    if (frontmatter !== undefined && position <= frontmatter) return frontmatter;
    const enclosing = new Set(["FencedCode", "CodeBlock", "Table", "HTMLBlock", "BulletList", "OrderedList", "Blockquote"]);
    let end = line.to;
    for (let node = syntaxTree(state).resolveInner(position, -1); node.parent; node = node.parent) {
      if (enclosing.has(node.name)) end = Math.max(end, state.doc.lineAt(Math.max(node.from, node.to - 1)).to);
    }
    if (!line.text.includes("|")) return end;
    const doc = state.doc;
    let first = line.number;
    let last = first;
    while (first > 1 && doc.line(first - 1).text.includes("|")) first--;
    while (last < doc.lines && doc.line(last + 1).text.includes("|")) last++;
    if (first < last && /^\s*\|?\s*:?-{3,}:?\s*(?:\|\s*:?-{3,}:?\s*)*\|?\s*$/.test(doc.line(first + 1).text)) {
      end = Math.max(end, doc.line(last).to);
    }
    return end;
  }

  destroy(): void {
    this.tail.remove();
    this.view.destroy();
  }
}

function point(doc: Text, offset: number): TextPoint {
  const line = doc.lineAt(offset);
  return { line: line.number, column: offset - line.from };
}
