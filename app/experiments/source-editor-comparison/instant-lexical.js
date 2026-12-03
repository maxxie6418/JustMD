"use strict";

const lexical = window.JustMDLexical;

function createLexicalChunk(container, chunk, callbacks) {
  const root = document.createElement("div");
  root.className = "instant-lexical";
  root.contentEditable = "true";
  root.spellcheck = false;
  root.setAttribute("aria-label", "Lexical 即时编辑正文");
  container.append(root);

  const editor = lexical.createEditor({
    namespace: "JustMDComparison",
    nodes: [
      lexical.HeadingNode, lexical.QuoteNode, lexical.LinkNode, lexical.ListNode, lexical.ListItemNode,
      lexical.CodeNode, lexical.CodeHighlightNode, lexical.TableNode, lexical.TableRowNode, lexical.TableCellNode,
    ],
    onError(error) { throw error; },
    theme: { table: "lexical-table", tableCellSelected: "lexical-cell-selected" },
  });

  chunk.lexicalHistory ??= lexical.createEmptyHistoryState();
  const cleanups = [
    lexical.registerRichText(editor),
    lexical.registerList(editor),
    lexical.registerMarkdownShortcuts(editor, [lexical.HEADING, lexical.QUOTE, lexical.UNORDERED_LIST]),
    lexical.registerTablePlugin(editor),
    lexical.registerHistory(editor, chunk.lexicalHistory, 300),
  ];
  editor.setRootElement(root);
  cleanups.push(lexical.registerTableSelectionObserver(editor, true));

  if (chunk.lexicalState) {
    editor.setEditorState(chunk.lexicalState);
  } else {
    const input = document.createElement("div");
    input.append(pm.DOMSerializer.fromSchema(instantSchema).serializeFragment(parseInstantChunk(chunk).content));
    editor.update(() => {
      const nodes = lexical.$generateNodesFromDOM(editor, input);
      lexical.$getRoot().append(...(nodes.length ? nodes : [lexical.$createParagraphNode()]));
    }, { discrete: true });
  }

  let changed = false;
  cleanups.push(editor.registerUpdateListener(({ dirtyElements, dirtyLeaves }) => {
    if (dirtyElements.size || dirtyLeaves.size) {
      changed = true;
      callbacks.change();
    }
    if (root.contains(document.activeElement)) callbacks.focus();
  }));
  root.addEventListener("focusin", callbacks.focus);

  function inTable() {
    return editor.getEditorState().read(() => {
      const node = lexical.$getSelection()?.getNodes()[0];
      return Boolean(node && lexical.$getTableCellNodeFromLexicalNode(node));
    });
  }

  return {
    hasFocus: () => root.contains(document.activeElement),
    blockCount: () => editor.getEditorState().read(() => lexical.$getRoot().getChildrenSize()),
    canAction: name => name !== "row" && name !== "column" || inTable(),
    applyAction(name) {
      if (name === "bold") {
        editor.dispatchCommand(lexical.FORMAT_TEXT_COMMAND, "bold");
      } else if (name === "list") {
        editor.dispatchCommand(lexical.INSERT_UNORDERED_LIST_COMMAND, undefined);
      } else {
        editor.update(() => {
          if (name === "row") lexical.$insertTableRowAtSelection(true);
          if (name === "column") lexical.$insertTableColumnAtSelection(true);
          if (name === "heading") {
            const selection = lexical.$getSelection();
            if (lexical.$isRangeSelection(selection)) lexical.$setBlocksType(selection, () => lexical.$createHeadingNode("h2"));
          }
        }, { discrete: true });
      }
      editor.focus();
    },
    save() {
      chunk.lexicalState = editor.getEditorState();
      if (!changed) return;

      const html = chunk.lexicalState.read(() => lexical.$generateHtmlFromNodes(editor, null));
      const parsed = new DOMParser().parseFromString(html, "text/html");
      for (const table of parsed.querySelectorAll("table")) {
        table.querySelector("colgroup")?.remove();
      }
      chunk.node = pm.DOMParser.fromSchema(instantSchema).parse(parsed.body);
      changed = false;
    },
    destroy() {
      for (const cleanup of cleanups.reverse()) cleanup();
      root.removeEventListener("focusin", callbacks.focus);
      editor.setRootElement(null);
      root.remove();
    },
  };
}
