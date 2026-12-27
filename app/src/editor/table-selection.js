// Shared by the desktop renderer and the standalone prototype.
globalThis.bindJustMDTableSelection = function bindTableSelection(root, tableSelector, { canPaste, paste, readCell }) {
  const controls = 'button, a, input, textarea, select, [draggable="true"]';
  const gestureAttribute = "data-dragging-table-selection";
  let drag;
  let groups = [];
  let marked = new Set();

  const tables = () => [...root.querySelectorAll(tableSelector)].filter((table) =>
    table.tBodies[0]?.rows.length && table.getClientRects().length);
  const tableOf = (cell) => cell.closest(tableSelector);
  const cellAt = (target) => {
    const cell = target?.closest?.("tbody td");
    const table = cell && tableOf(cell);
    return table && root.contains(table) && cell.parentElement.parentElement === table.tBodies[0] ? cell : null;
  };
  const rowOf = (cell) => cell.parentElement.sectionRowIndex;
  const rowsOf = (table) => [...table.tBodies[0].rows];
  const stopDrag = () => {
    drag = undefined;
    root.removeAttribute(gestureAttribute);
  };

  function paint(next) {
    const cells = new Set(next.flat(2));
    for (const cell of marked) if (!cells.has(cell)) cell.removeAttribute("data-table-selected");
    for (const cell of cells) if (!marked.has(cell)) cell.setAttribute("data-table-selected", "");
    groups = next;
    marked = cells;
  }

  function range(start, end) {
    const first = tableOf(start);
    const last = tableOf(end);
    if (first === last) {
      const left = Math.min(start.cellIndex, end.cellIndex);
      const right = Math.max(start.cellIndex, end.cellIndex);
      return [rowsOf(first).slice(Math.min(rowOf(start), rowOf(end)), Math.max(rowOf(start), rowOf(end)) + 1)
        .map((row) => [...row.cells].slice(left, right + 1))];
    }
    const visible = tables();
    const from = visible.indexOf(first);
    const to = visible.indexOf(last);
    if (from < 0 || to < 0) return [[[end]]];
    if (from > to) return range(end, start);
    return visible.slice(from, to + 1).map((table) => {
      const rows = rowsOf(table);
      if (table === first) return rows.slice(rowOf(start)).map((row, i) => [...row.cells].slice(i ? 0 : start.cellIndex));
      if (table === last) return rows.slice(0, rowOf(end) + 1).map((row, i) =>
        [...row.cells].slice(0, i === rowOf(end) ? end.cellIndex + 1 : undefined));
      return rows.map((row) => [...row.cells]);
    });
  }

  function clear() {
    stopDrag();
    if (marked.size) paint([]);
  }

  function textPoint(cell, x, y) {
    const caret = document.caretPositionFromPoint?.(x, y);
    const range = caret ? undefined : document.caretRangeFromPoint?.(x, y);
    const node = caret?.offsetNode ?? range?.startContainer;
    const offset = caret?.offset ?? range?.startOffset;
    if (node?.nodeType === Node.TEXT_NODE && cell.contains(node)) return { node, offset };
  }

  function selectCellText(gesture, x, y, finish = false) {
    const anchor = gesture.textAnchor;
    const end = textPoint(gesture.start, x, y);
    if (!anchor || !end || anchor.node === end.node && anchor.offset === end.offset) return false;
    if (finish) {
      if (!gesture.start.hasAttribute("tabindex")) gesture.start.tabIndex = -1;
      gesture.start.focus({ preventScroll: true });
    }
    document.getSelection()?.setBaseAndExtent(anchor.node, anchor.offset, end.node, end.offset);
    return true;
  }

  function start(event) {
    if (event.button !== 0 || !event.isPrimary) return;
    clear();
    const cell = cellAt(event.target);
    if (!cell || event.target.isContentEditable || event.target.closest?.(controls)) return;
    const { clientX: x, clientY: y } = event;
    drag = { pointer: event.pointerId, start: cell, end: cell, x, y, selecting: false,
      textAnchor: textPoint(cell, x, y), textSelecting: false };
  }

  function move(event) {
    if (!drag || drag.pointer !== event.pointerId || !event.buttons) return;
    const cell = cellAt(document.elementFromPoint(event.clientX, event.clientY));
    if (!cell || cell === drag.end && drag.selecting || !drag.start.isConnected) return;
    if (!drag.selecting) {
      if (Math.hypot(event.clientX - drag.x, event.clientY - drag.y) < 4) return;
      if (cell === drag.start) {
        drag.textSelecting = selectCellText(drag, event.clientX, event.clientY);
        return;
      }
    }
    drag.end = cell;
    drag.selecting = true;
    root.setAttribute(gestureAttribute, "");
    paint(range(drag.start, cell));
    document.getSelection()?.removeAllRanges();
  }

  function finish(event) {
    if (!drag || drag.pointer !== event.pointerId) return;
    const gesture = drag;
    const { start, end, selecting, x, y } = gesture;
    stopDrag();
    if (!start.isConnected || !end.isConnected) return;
    if (!selecting) {
      if (cellAt(document.elementFromPoint(event.clientX, event.clientY)) !== start) return;
      if (Math.hypot(event.clientX - x, event.clientY - y) >= 4) {
        if (selectCellText(gesture, event.clientX, event.clientY, true) || !document.getSelection()?.isCollapsed) return;
      }
      paint([[[start]]]);
    }
    document.getSelection()?.removeAllRanges();
    if (!end.hasAttribute("tabindex")) end.tabIndex = -1;
    end.focus({ preventScroll: true });
  }

  function active() {
    const cell = cellAt(document.activeElement);
    if (!cell || !marked.has(cell) || document.activeElement.isContentEditable || document.activeElement.closest("input, textarea")) return false;
    return groups.every((block) => block[0]?.[0]?.isConnected && tableOf(block[0][0])?.getClientRects().length);
  }

  function values() {
    return groups.map((block) => block.map((row) => row.map(readCell)));
  }

  function plainText(blocks) {
    return blocks.map((block) => block.map((row) =>
      row.map((value) => value.replace(/[\t\r\n]+/g, " ")).join("\t")).join("\n")).join("\n\n");
  }

  function htmlText(blocks) {
    const content = document.createElement("div");
    for (const block of blocks) {
      const body = content.appendChild(document.createElement("table")).createTBody();
      for (const row of block) {
        const output = body.insertRow();
        for (const value of row) output.insertCell().textContent = value;
      }
    }
    return content.innerHTML;
  }

  function readClipboard(clipboard) {
    const html = clipboard.getData("text/html");
    if (html) {
      const template = document.createElement("template");
      template.innerHTML = html;
      const blocks = [...template.content.querySelectorAll("table")]
        .filter((table) => !table.parentElement?.closest("table"))
        .map((table) => [...table.rows].map((row) => [...row.cells].map((cell) => cell.textContent ?? "")));
      if (blocks.some((block) => block.length)) return blocks.filter((block) => block.length);
    }
    const text = clipboard.getData("text/plain");
    return text ? [text.replace(/\r\n?/g, "\n").replace(/\n$/, "").split("\n").map((line) => line.split("\t"))] : [];
  }

  function apply(blocks) {
    const anchor = groups[0][0][0];
    const available = tables();
    const first = available.indexOf(tableOf(anchor));
    const targets = blocks.slice(0, available.length - first).map((block, i) => {
      const table = available[first + i];
      const selected = groups.find((group) => tableOf(group[0][0]) === table)?.[0][0];
      const row = selected ? rowOf(selected) : 0;
      const column = selected?.cellIndex ?? 0;
      const changes = [];
      for (const [r, values] of block.entries()) {
        const cells = table.tBodies[0].rows[row + r]?.cells;
        if (!cells) break;
        for (const [c, value] of values.entries()) {
          if (column + c >= cells.length) break;
          changes.push({ row: row + r, column: column + c, value });
        }
      }
      return { table, changes };
    }).filter(({ changes }) => changes.length);
    if (targets.length) paste(targets);
  }

  document.addEventListener("pointerdown", start, true);
  document.addEventListener("pointermove", move);
  document.addEventListener("pointerup", finish);
  document.addEventListener("pointercancel", stopDrag);
  document.addEventListener("mousemove", (event) => {
    if (drag?.selecting || drag?.textSelecting) event.preventDefault();
  }, true);
  document.addEventListener("selectstart", (event) => {
    if (drag?.selecting) event.preventDefault();
  }, true);
  root.addEventListener("dblclick", (event) => { if (cellAt(event.target)) clear(); }, true);
  root.addEventListener("keydown", (event) => {
    if (["Tab", "Escape", "Enter", "F2"].includes(event.key) && marked.size) clear();
  }, true);
  document.addEventListener("copy", (event) => {
    if (!event.clipboardData || !active() || !document.getSelection()?.isCollapsed) return;
    const blocks = values();
    event.clipboardData.setData("text/plain", plainText(blocks));
    event.clipboardData.setData("text/html", htmlText(blocks));
    event.preventDefault();
    event.stopImmediatePropagation();
  }, true);
  document.addEventListener("paste", (event) => {
    if (!event.clipboardData || !active() || !canPaste()) return;
    const blocks = readClipboard(event.clipboardData);
    if (!blocks.length) return;
    event.preventDefault();
    event.stopImmediatePropagation();
    apply(blocks);
  }, true);

  return { clear };
};
