import { defaultKeymap, history, historyKeymap, redo, undo } from "@codemirror/commands";
import { markdown } from "@codemirror/lang-markdown";
import { defaultHighlightStyle, syntaxHighlighting } from "@codemirror/language";
import { Compartment, EditorState } from "@codemirror/state";
import type { Text } from "@codemirror/state";
import { EditorView, keymap } from "@codemirror/view";
import type { TextEdit, TextPoint } from "../../bridge/documents";
import type { Formatting } from "../formatting";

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
  private editable = true;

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
  }

  setEditable(editable: boolean): void {
    if (editable === this.editable) return;
    this.editable = editable;
    this.view.dispatch({ effects: this.editability.reconfigure([
      EditorState.readOnly.of(!editable),
      EditorView.editable.of(editable),
    ]) });
  }

  isComposing(): boolean {
    return this.view.composing;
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

  focus(): void {
    this.view.focus();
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
    if (command === "mermaid" || command === "table") {
      const block = command === "mermaid" ? "```mermaid\nflowchart LR\n  A --> B\n```" : "| 列一 | 列二 |\n| --- | --- |\n| 内容 | 内容 |";
      this.view.dispatch({ changes: { from: last.to, insert: "\n\n" + block + "\n" }, selection: { anchor: last.to + 2 } });
      return;
    }
    if (command === "code") {
      const code = doc.sliceString(first.from, last.to);
      let fenceLength = 3;
      for (const run of code.matchAll(/`{3,}/g)) fenceLength = Math.max(fenceLength, run[0].length + 1);
      const fence = "`".repeat(fenceLength);
      this.view.dispatch({ changes: { from: first.from, to: last.to, insert: `${fence}\n${code}\n${fence}` }, selection: { anchor: from + fence.length + 1 } });
      return;
    }
    const prefix = { heading1: "# ", heading2: "## ", heading3: "### ", quote: "> ", bullet: "- ", ordered: "1. ", task: "- [ ] " }[command];
    const changes = [];
    for (let number = first.number; number <= last.number; number++) {
      const line = doc.line(number);
      const previous = command.startsWith("heading") ? line.text.match(/^#{1,6}\s+/)?.[0].length ?? 0 : 0;
      changes.push({ from: line.from, to: line.from + previous, insert: prefix });
    }
    this.view.dispatch({ changes });
  }

  destroy(): void {
    this.view.destroy();
  }
}

function point(doc: Text, offset: number): TextPoint {
  const line = doc.lineAt(offset);
  return { line: line.number, column: offset - line.from };
}
