import { defaultKeymap, history, historyKeymap, redo, undo } from "@codemirror/commands";
import { markdown } from "@codemirror/lang-markdown";
import { defaultHighlightStyle, syntaxHighlighting, syntaxTree } from "@codemirror/language";
import { Compartment, EditorState } from "@codemirror/state";
import type { Text } from "@codemirror/state";
import { EditorView, keymap } from "@codemirror/view";
import type { TextEdit, TextPoint } from "../../bridge/documents";
import { fencedBlock, type Formatting } from "../formatting";
import { newMarkdownTable } from "../table-data";

const blockPrefix = {
  heading1: "# ", heading2: "## ", heading3: "### ", quote: "> ", bullet: "- ", ordered: "1. ", task: "- [ ] ",
};

const canvasTheme = EditorView.theme({
  "&": { fontSize: "14px", backgroundColor: "transparent" },
  "&.cm-focused": { outline: "none" },
  ".cm-scroller": { fontFamily: "var(--mono-font)", overflow: "visible", lineHeight: "1.7" },
  ".cm-content": { padding: 0 },
  ".cm-line": { padding: 0, overflowWrap: "anywhere" },
});

export class SourceEditor {
  private readonly view: EditorView;
  private readonly editability = new Compartment();
  private readonly tail = document.createElement("textarea");
  private editable = true;
  private tailComposing = false;

  constructor(parent: HTMLElement, source: string, onEdit: (edits: TextEdit[]) => void) {
    this.view = new EditorView({
      parent,
      state: EditorState.create({
        doc: source,
        extensions: [
          canvasTheme,
          EditorView.lineWrapping,
          EditorView.contentAttributes.of({ "aria-label": "Markdown 源码", spellcheck: "false" }),
          markdown(),
          syntaxHighlighting(defaultHighlightStyle),
          history(),
          keymap.of([...defaultKeymap, ...historyKeymap]),
          this.editability.of([]),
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

  async findRange(line: number, column: number, length: number): Promise<Range | undefined> {
    const view = this.view;
    if (line > view.state.doc.lines) return;
    const text = view.state.doc.line(line);
    const start = Math.min(text.from + column, text.to);
    const end = Math.min(start + length, text.to);
    if (start === end) return;
    view.dispatch({ effects: EditorView.scrollIntoView(start, { y: "center" }) });
    await new Promise(requestAnimationFrame);
    await new Promise(requestAnimationFrame);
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

  format(command: Formatting): void {
    if (!this.editable) return;
    this.view.focus();
    if (command === "undo" || command === "redo") {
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
      this.view.dispatch({ changes: { from, to, insert: mark + selected + mark }, selection: { anchor: from + mark.length, head: to + mark.length } });
      return;
    }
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
      const block = fencedBlock(selected, command === "mermaid" ? "mermaid" : "");
      this.insertBlock(block, block.indexOf("\n") + 1, selected.length);
      return;
    }
    if (command === "table") {
      const table = newMarkdownTable(selected);
      this.insertBlock(table, table.indexOf("\n", table.indexOf("\n") + 1) + 3);
      return;
    }
    const prefix = blockPrefix[command];
    if (from === to) {
      this.insertBlock(prefix, prefix.length);
      return;
    }
    const changes = [];
    for (let number = first.number; number <= last.number; number++) {
      const line = doc.line(number);
      const previous = command.startsWith("heading") ? line.text.match(/^#{1,6}\s+/)?.[0].length ?? 0 : 0;
      changes.push({ from: line.from, to: line.from + previous, insert: prefix });
    }
    this.view.dispatch({ changes });
  }

  private commitTail(): void {
    const text = this.tail.value;
    if (!text || !this.editable || this.tailComposing || !this.tail.isConnected) return;
    const { doc } = this.view.state;
    const last = doc.line(doc.lines);
    const beforeLast = doc.lines > 1 ? doc.line(doc.lines - 1).text : "";
    const gap = last.text ? "\n\n" : beforeLast ? "\n" : "";
    const anchor = doc.length + gap.length + this.tail.selectionStart;
    const head = doc.length + gap.length + this.tail.selectionEnd;
    this.tail.value = "";
    this.view.dispatch({
      changes: { from: doc.length, insert: gap + text },
      selection: { anchor, head },
      scrollIntoView: true,
    });
    this.view.focus();
  }

  private insertBlock(block: string, cursor: number, selectLength = 0): void {
    const { state } = this.view;
    const { doc, selection: { main: { from, to } } } = state;
    const line = doc.lineAt(to);
    const enclosing = this.enclosingBlockEnd(line);
    const emptyLine = !line.text.trim() && enclosing === line.to;
    const start = from !== to ? from : emptyLine ? line.from : enclosing;
    const end = from !== to ? to : emptyLine ? line.to : enclosing;
    const before = doc.sliceString(Math.max(0, start - 2), start);
    const after = doc.sliceString(end, Math.min(doc.length, end + 2));
    const gapBefore = !before || before.endsWith("\n\n") ? "" : before.endsWith("\n") ? "\n" : "\n\n";
    const gapAfter = !after || after.startsWith("\n\n") ? "" : after.startsWith("\n") ? "\n" : "\n\n";
    const anchor = start + gapBefore.length + cursor;
    this.view.dispatch({
      changes: { from: start, to: end, insert: gapBefore + block + gapAfter },
      selection: { anchor, head: anchor + selectLength },
      scrollIntoView: true,
    });
  }

  private enclosingBlockEnd(line: ReturnType<Text["line"]>): number {
    const { state } = this.view;
    const position = state.selection.main.head;
    const enclosing = new Set(["FencedCode", "CodeBlock", "Table", "HTMLBlock", "BulletList", "OrderedList", "Blockquote"]);
    let end = line.to;
    for (let node = syntaxTree(state).resolveInner(position, -1); node.parent; node = node.parent) {
      if (enclosing.has(node.name)) end = Math.max(end, state.doc.lineAt(node.to).to);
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
