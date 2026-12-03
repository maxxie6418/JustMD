import { defaultKeymap, history, historyKeymap } from "@codemirror/commands";
import { markdown } from "@codemirror/lang-markdown";
import { defaultHighlightStyle, syntaxHighlighting } from "@codemirror/language";
import { Compartment, EditorState } from "@codemirror/state";
import type { Text } from "@codemirror/state";
import { EditorView, keymap } from "@codemirror/view";
import type { TextEdit, TextPoint } from "../../bridge/documents";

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

  destroy(): void {
    this.view.destroy();
  }
}

function point(doc: Text, offset: number): TextPoint {
  const line = doc.lineAt(offset);
  return { line: line.number, column: offset - line.from };
}
