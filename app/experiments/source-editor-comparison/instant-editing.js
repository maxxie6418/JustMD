"use strict";

const pm = window.JustMDProseMirror;
const instantSchema = new pm.Schema({
  nodes: pm.markdownSchema.spec.nodes
    .update("doc", { content: "chunk+" })
    .append({
      chunk: {
        content: "block+",
        isolating: true,
        toDOM: () => ["section", { class: "instant-chunk" }, 0],
      },
    })
    .append(pm.tableNodes({ tableGroup: "block", cellContent: "paragraph+" })),
  marks: pm.markdownSchema.spec.marks,
  topNode: "chunk",
});

const instantMarkdown = pm.MarkdownIt("default", { html: false });
instantMarkdown.core.ruler.after("block", "table-cell-paragraphs", state => {
  state.tokens = state.tokens.flatMap(token => {
    if (token.type === "td_open" || token.type === "th_open") {
      return [token, new state.Token("paragraph_open", "p", 1)];
    }
    if (token.type === "td_close" || token.type === "th_close") {
      return [new state.Token("paragraph_close", "p", -1), token];
    }
    return [token];
  });
});

const instantParser = new pm.MarkdownParser(instantSchema, instantMarkdown, {
  ...pm.defaultMarkdownParser.tokens,
  table: { block: "table" },
  thead: { ignore: true },
  tbody: { ignore: true },
  tr: { block: "table_row" },
  th: { block: "table_header" },
  td: { block: "table_cell" },
});

const instantSerializer = new pm.MarkdownSerializer({
  ...pm.defaultMarkdownSerializer.nodes,
  table(state, tableNode) {
    tableNode.forEach((row, _offset, rowIndex) => {
      const cells = [];
      row.forEach(cell => {
        const text = instantSerializer.serialize(cell).trim().replace(/\r?\n/g, " ").replace(/(?<!\\)\|/g, "\\|");
        cells.push(text);
      });
      state.write("| " + cells.join(" | ") + " |");
      state.ensureNewLine();
      if (rowIndex === 0) {
        state.write("| " + cells.map(() => "---").join(" | ") + " |");
        state.ensureNewLine();
      }
    });
    state.closeBlock(tableNode);
  },
}, pm.defaultMarkdownSerializer.marks);

const pmActions = {
  heading: pm.setBlockType(instantSchema.nodes.heading, { level: 2 }),
  bold: pm.toggleMark(instantSchema.marks.strong),
  list: pm.wrapInList(instantSchema.nodes.bullet_list),
  row: pm.addRowAfter,
  column: pm.addColumnAfter,
};

function pmPlugins() {
  const nodes = instantSchema.nodes;
  return [
    pm.inputRules({
      rules: [
        pm.textblockTypeInputRule(/^(#{1,6}) $/, nodes.heading, match => ({ level: match[1].length })),
        pm.wrappingInputRule(/^\s*>\s$/, nodes.blockquote),
        pm.wrappingInputRule(/^\s*([-+*])\s$/, nodes.bullet_list),
      ],
    }),
    pm.keymap({
      "Mod-z": pm.undo,
      "Shift-Mod-z": pm.redo,
      "Mod-y": pm.redo,
      "Mod-b": pmActions.bold,
      Tab: pm.goToNextCell(1),
      "Shift-Tab": pm.goToNextCell(-1),
    }),
    pm.keymap(pm.baseKeymap),
    pm.history(),
    pm.columnResizing({ cellMinWidth: 72, defaultCellMinWidth: 110 }),
    pm.tableEditing(),
  ];
}

function newInstantDraft(source) {
  const frontmatter = splitFrontmatter(source).prefix;
  const table = readComparisonTable(source);
  const text = source.slice(frontmatter.length);
  const boundaries = new Set([0, text.length]);
  let count = 0;
  for (const marker of text.matchAll(/^## 工作记录 \d{6}\r?$/gm)) {
    if (count++ % 2 === 0) boundaries.add(marker.index);
  }
  if (table) {
    const from = table.marker - frontmatter.length;
    for (const offset of boundaries) {
      if (offset > from && offset < table.to - frontmatter.length) boundaries.delete(offset);
    }
    boundaries.add(from);
    boundaries.add(table.to - frontmatter.length);
  }
  const offsets = [...boundaries].sort((left, right) => left - right);
  if (offsets.length === 1) offsets.push(0);

  const chunks = offsets.slice(0, -1).map((offset, index) => {
    const raw = text.slice(offset, offsets[index + 1]);
    const visibleLines = raw.split("\n").filter(line => line.trim());
    return {
      id: index,
      raw,
      table: table && offset === table.marker - frontmatter.length ? table : null,
      visibleLines: visibleLines.length,
      characters: visibleLines.reduce((sum, line) => sum + line.length, 0),
    };
  });
  return { source, frontmatter, chunks };
}

function parseInstantChunk(chunk) {
  if (!chunk.node) {
    chunk.node = instantParser.parse(chunk.raw);
    chunk.originalNode = chunk.node;
  }
  return chunk.node;
}

function chunkToMarkdown(chunk) {
  if (chunk.table) {
    return chunk.table.dirty ? comparisonTableMarker + "\n" + writeComparisonTable(chunk.table) : chunk.raw;
  }
  if (!chunk.node || chunk.node === chunk.originalNode || chunk.node.eq(chunk.originalNode)) return chunk.raw;

  const leading = chunk.raw.match(/^(?:\r?\n)+/)?.[0] ?? "";
  const trailing = chunk.raw.match(/(?:\r?\n)+$/)?.[0] ?? "";
  return leading + instantSerializer.serialize(chunk.node) + trailing;
}

function createProseMirrorChunk(container, chunk, callbacks) {
  const state = chunk.pmState ?? pm.EditorState.create({
    doc: instantSchema.nodes.doc.create(null, [parseInstantChunk(chunk)]),
    plugins: pmPlugins(),
  });

  const view = new pm.EditorView(container, {
    state,
    attributes: { "aria-label": "ProseMirror 即时编辑正文", spellcheck: "false" },
    handleDOMEvents: {
      focus() {
        callbacks.focus();
        return false;
      },
    },
    dispatchTransaction(transaction) {
      this.updateState(this.state.apply(transaction));
      if (transaction.docChanged) callbacks.change();
      if (this.hasFocus()) callbacks.focus();
    },
  });

  return {
    hasFocus: () => view.hasFocus(),
    blockCount: () => view.state.doc.firstChild.childCount,
    canAction: name => Boolean(pmActions[name](view.state)),
    applyAction(name) {
      pmActions[name](view.state, view.dispatch, view);
      view.focus();
    },
    save() {
      chunk.pmState = view.state;
      chunk.node = view.state.doc.firstChild;
    },
    destroy: () => view.destroy(),
  };
}

function createInlineTableChunk(container, chunk, callbacks) {
  const region = document.createElement("div");
  region.className = "comparison-table interactive-table-region";
  region.addEventListener("focusin", callbacks.focus);
  container.append(region);

  const controls = mountComparisonTable(region, chunk.table, startedAt => {
    chunk.table.dirty = true;
    callbacks.tableChange(startedAt);
  }, true);

  return {
    hasFocus: () => region.contains(document.activeElement),
    blockCount: () => 1,
    canAction: name => name === "row" || name === "column",
    applyAction: name => (name === "row" ? controls.addRow() : controls.addColumn()),
    save() {},
    destroy: () => region.remove(),
  };
}

function mountInstantEditor({ model, framework, onTransaction, onFocus, onBlocks, onReady, onTable, onError }) {
  const visible = new Map();
  let focused;
  let disposed = false;
  let ready = false;
  let trackingFrame = 0;
  let width = host.clientWidth;
  const editorFactory = framework === "lexical" ? createLexicalChunk : createProseMirrorChunk;

  function recordBlocks() {
    if (disposed || trackingFrame) return;
    trackingFrame = requestAnimationFrame(() => {
      trackingFrame = 0;
      let count = 0;
      for (const adapter of visible.values()) count += adapter.blockCount();
      onBlocks(count);
    });
  }

  function estimate(chunk) {
    if (chunk.measuredWidth === width) return chunk.height;
    const available = Math.max(25, Math.floor(width / 10.5));
    return Math.max(34, chunk.visibleLines * 27 + Math.ceil(chunk.characters / available) * 15);
  }

  function saveChunk(chunk, adapter) {
    adapter.save();
    chunk.height = Math.max(34, Math.ceil(chunk.element.getBoundingClientRect().height));
    chunk.measuredWidth = width;
  }

  function removeChunk(chunk, adapter) {
    if (focused === adapter) focused = null;
    saveChunk(chunk, adapter);
    chunk.element.style.minHeight = chunk.height + "px";
    adapter.destroy();
    visible.delete(chunk.id);
  }

  const fragment = document.createDocumentFragment();
  for (const chunk of model.chunks) {
    const element = document.createElement("div");
    element.className = "instant-slot";
    element.dataset.chunk = chunk.id;
    element.style.minHeight = estimate(chunk) + "px";
    chunk.element = element;
    fragment.append(element);
  }
  host.append(fragment);

  const intersection = new IntersectionObserver(entries => {
    if (disposed) return;

    try {
      const oldTop = canvas.scrollTop;
      const atEnd = oldTop > 0 && canvas.scrollHeight - canvas.clientHeight - oldTop < 5;
      for (const entry of entries) {
        const chunk = model.chunks[Number(entry.target.dataset.chunk)];
        const adapter = visible.get(chunk.id);
        if (entry.isIntersecting && !adapter) {
          const useFactory = chunk.table ? createInlineTableChunk : editorFactory;
          const mounted = useFactory(chunk.element, chunk, {
            focus() {
              focused = visible.get(chunk.id);
              onFocus();
            },
            change() {
              onTransaction();
              recordBlocks();
            },
            tableChange: onTable,
          });
          visible.set(chunk.id, mounted);
          chunk.element.style.minHeight = "0px";
        } else if (!entry.isIntersecting && adapter && !adapter.hasFocus()) {
          removeChunk(chunk, adapter);
        }
      }

      if (atEnd) canvas.scrollTop = canvas.scrollHeight;
      if (!ready && visible.size) {
        ready = true;
        onReady();
      }
      recordBlocks();
    } catch (error) {
      intersection.disconnect();
      onError(error);
    }
  }, { root: canvas, rootMargin: "700px 0px" });

  for (const chunk of model.chunks) intersection.observe(chunk.element);

  function retireBlurredChunk(event) {
    const previous = event.target.closest(".instant-slot");
    if (!previous) return;
    const chunk = model.chunks[Number(previous.dataset.chunk)];
    requestAnimationFrame(() => {
      if (disposed) return;
      const adapter = visible.get(chunk.id);
      if (!adapter || adapter.hasFocus()) return;
      const rect = chunk.element.getBoundingClientRect();
      const bounds = canvas.getBoundingClientRect();
      if (rect.bottom < bounds.top - 700 || rect.top > bounds.bottom + 700) {
        removeChunk(chunk, adapter);
        recordBlocks();
      }
    });
  }
  host.addEventListener("focusout", retireBlurredChunk);

  const widthObserver = new ResizeObserver(() => {
    if (disposed || width === host.clientWidth) return;
    width = host.clientWidth;
    for (const chunk of model.chunks) {
      if (!visible.has(chunk.id)) chunk.element.style.minHeight = estimate(chunk) + "px";
    }
  });
  widthObserver.observe(host);

  function stop() {
    disposed = true;
    if (trackingFrame) cancelAnimationFrame(trackingFrame);
    intersection.disconnect();
    widthObserver.disconnect();
    host.removeEventListener("focusout", retireBlurredChunk);
    for (const [id, adapter] of visible) {
      saveChunk(model.chunks[id], adapter);
      adapter.destroy();
    }
    for (const chunk of model.chunks) delete chunk.element;
    const editedTable = model.chunks.find(chunk => chunk.table?.dirty)?.table;
    if (editedTable) model.frontmatter = writeComparisonFrontmatter(model.frontmatter, editedTable.columns);
    model.source = model.frontmatter + model.chunks.map(chunkToMarkdown).join("");
    return model.source;
  }

  const getView = () => focused ?? visible.values().next().value;
  return {
    getView,
    findTable: () => host.querySelector(".interactive-table-region, .tableWrapper, .instant-lexical table"),
    stop,
  };
}
