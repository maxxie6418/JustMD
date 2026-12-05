import { emojiCategories } from "./emoji-catalog";
import { invoke } from "@tauri-apps/api/core";
import type { EditContext, SlashContext } from "../editor/edit-context";
import type { Formatting } from "../editor/formatting";

type Mode = "preview" | "instant" | "source";
type Point = { x: number; y: number; target: Element };
type ElementCommand = Formatting | "paragraph" | "divider";
interface ToolActions {
  mode(): Mode | undefined;
  context(point?: Point): EditContext | undefined;
  slash(): SlashContext | undefined;
  format(command: Formatting): void;
  insert(command: ElementCommand, sample: string): void;
  message(text: string): void;
}

const formats = [
  ["bold", "B", "加粗"], ["italic", "I", "斜体"], ["strike", "S", "删除线"], ["inlineCode", "<>", "行内代码"],
] as const;
const commands: readonly [ElementCommand, string, string, string][] = [
  ["paragraph", "正文", "text paragraph", "正文内容"], ["heading1", "一级标题", "h1 heading", "标题"],
  ["heading2", "二级标题", "h2 heading", "标题"], ["heading3", "三级标题", "h3 heading", "标题"],
  ["bullet", "无序列表", "list bullet", "列表项"], ["ordered", "有序列表", "ordered list", "列表项"],
  ["task", "待办事项", "task todo", "待办事项"], ["quote", "引用", "quote", "引用内容"],
  ["code", "代码块", "code", "// 在这里输入代码"], ["table", "表格", "table", ""], ["divider", "分割线", "divider hr", ""],
];

const el = <T extends HTMLElement = HTMLElement>(id: string) => document.getElementById(id)! as T;
const iconNS = "http://www.w3.org/2000/svg";

function icon(d: string): SVGSVGElement {
  const svg = document.createElementNS(iconNS, "svg");
  svg.setAttribute("viewBox", "0 0 24 24");
  svg.setAttribute("width", "15");
  svg.setAttribute("height", "15");
  svg.setAttribute("aria-hidden", "true");
  svg.setAttribute("fill", "none");
  svg.setAttribute("stroke", "currentColor");
  svg.setAttribute("stroke-width", "1.7");
  svg.setAttribute("stroke-linecap", "round");
  svg.setAttribute("stroke-linejoin", "round");
  const path = document.createElementNS(iconNS, "path");
  path.setAttribute("d", d);
  svg.append(path);
  return svg;
}

function menuItem(label: string, glyph: string, click: () => void): HTMLButtonElement {
  const button = document.createElement("button");
  button.type = "button";
  button.tabIndex = -1;
  button.setAttribute("role", "menuitem");
  const mark = document.createElement("span");
  mark.className = "context-menu-glyph";
  mark.setAttribute("aria-hidden", "true");
  if (glyph.startsWith("M")) mark.append(icon(glyph));
  else mark.textContent = glyph;
  button.append(mark, document.createTextNode(label));
  button.onclick = click;
  return button;
}

function place(panel: HTMLElement, rect: DOMRect, center = false): void {
  panel.hidden = false;
  const { offsetWidth: width, offsetHeight: height } = panel;
  const x = center ? rect.left + (rect.width - width) / 2 : rect.left;
  const below = rect.bottom + 7;
  const y = below + height <= innerHeight - 8 ? below : rect.top - height - 7;
  panel.style.left = Math.max(8, Math.min(x, innerWidth - width - 8)) + "px";
  panel.style.top = Math.max(8, Math.min(y, innerHeight - height - 8)) + "px";
}

const complexSelection = "table,pre,svg,.mermaid-diagram,.ob-embed";

function textSelectionRects(range: Range): DOMRect[] {
  const root = range.commonAncestorContainer;
  const element = root instanceof Element ? root : root.parentElement;
  if (!element || element.closest(complexSelection) ||
      [...element.querySelectorAll(complexSelection)].some((node) => range.intersectsNode(node))) return [];
  if (root instanceof Text) return [...range.getClientRects()];
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  const textRange = new Range();
  const rects: DOMRect[] = [];
  while (walker.nextNode()) {
    const node = walker.currentNode as Text;
    if (!node.length || !range.intersectsNode(node)) continue;
    textRange.setStart(node, node === range.startContainer ? range.startOffset : 0);
    textRange.setEnd(node, node === range.endContainer ? range.endOffset : node.length);
    rects.push(...textRange.getClientRects());
  }
  return rects;
}

function mergeSelectionRects(rects: DOMRect[]): DOMRect[] {
  const rows: { center: number; pieces: DOMRect[] }[] = [];
  const center = (rect: DOMRect) => (rect.top + rect.bottom) / 2;
  for (const rect of rects.filter(({ width, height }) => width >= .5 && height >= 1).sort((a, b) => center(a) - center(b))) {
    let row = rows.at(-1);
    if (!row || center(rect) - row.center > 5) {
      row = { center: center(rect), pieces: [] };
      rows.push(row);
    }
    row.pieces.push(rect);
  }
  return rows.flatMap(({ pieces }) => {
    const merged: DOMRect[] = [];
    for (const rect of pieces.sort((a, b) => a.left - b.left)) {
      const previous = merged.at(-1);
      if (previous && rect.left <= previous.right + 9) {
        const top = Math.min(previous.top, rect.top);
        merged[merged.length - 1] = new DOMRect(previous.left, top, Math.max(previous.right, rect.right) - previous.left,
          Math.max(previous.bottom, rect.bottom) - top);
      } else merged.push(rect);
    }
    return merged;
  });
}

export class EditorTools {
  private readonly contextMenu = el("selection-style-menu");
  private readonly insertMenu = el("insert-menu");
  private readonly emoji = el("emoji-picker");
  private readonly emojiGrid = el("emoji-picker-grid");
  private readonly emojiTabs = el("emoji-picker-tabs");
  private readonly clipboard = {
    cut: menuItem("剪切", "M8 8a3 3 0 1 0-6 0 3 3 0 0 0 6 0Zm0 8a3 3 0 1 0-6 0 3 3 0 0 0 6 0Zm-1-6 13 9M7 14 20 5", () => void this.clipboardAction("cut")),
    copy: menuItem("复制", "M8 8h12v12H8zM16 4H4v12", () => void this.clipboardAction("copy")),
    paste: menuItem("粘贴", "M8 5H5v15h14V5h-3M8 3h8v4H8z", () => void this.clipboardAction("paste")),
    all: menuItem("全选", "M3 3h18v18H3zM7 8h10M7 12h10m-10 4h7", () => this.closeContext()?.selectAll()),
  };
  private readonly styles = document.createElement("div");
  private activeContext?: EditContext;
  private slash?: SlashContext;
  private dismissedSlash = "";
  private insertIndex = 0;
  private emojiContext?: EditContext;
  private emojiTrigger?: HTMLButtonElement;
  private emojiCategory = 1;
  private recentEmoji: string[] = [];
  private frame = 0;

  constructor(private readonly canvas: HTMLElement, private readonly actions: ToolActions) {
    this.styles.className = "context-menu-styles";
    const divider = document.createElement("div");
    divider.setAttribute("role", "separator");
    this.styles.append(divider);
    for (const [key, glyph, label] of formats) {
      const button = menuItem(label, glyph, () => {
        const context = this.closeContext();
        if (!context?.valid()) return;
        context.restore();
        this.actions.format(key);
      });
      button.dataset.contextFormat = key;
      this.styles.append(button);
    }
    this.contextMenu.append(...Object.values(this.clipboard), this.styles);
    this.emojiTabs.replaceChildren(...emojiCategories.map((item, index) => {
      const button = document.createElement("button");
      button.type = "button";
      button.id = "emoji-category-" + item.id;
      button.setAttribute("role", "tab");
      button.setAttribute("aria-controls", "emoji-picker-panel");
      button.setAttribute("aria-label", item.label);
      button.title = item.label;
      button.append(icon(item.icon));
      button.onclick = () => this.renderEmoji(index);
      return button;
    }));
    try {
      const history: unknown = JSON.parse(localStorage.getItem("justmd.recentEmoji") ?? "[]");
      if (Array.isArray(history)) this.recentEmoji = [...new Set(history.filter((item): item is string => typeof item === "string" && item.length <= 24))].slice(0, 24);
    } catch { /* A malformed preference can be replaced on the next use. */ }

    canvas.addEventListener("contextmenu", (event) => {
      const target = event.target;
      if (event.shiftKey || !(target instanceof Element) || target.closest("input,textarea:not(.source-tail-lines),select,button,summary,a") ||
          !target.closest("#document-sheet")) return;
      const point = event.clientX || event.clientY ? { x: event.clientX, y: event.clientY, target } : undefined;
      if (this.openContext(point)) event.preventDefault();
    });
    canvas.addEventListener("input", () => this.schedule());
    document.addEventListener("selectionchange", () => this.schedule());
    const reposition = () => {
      this.closeContext();
      if (this.emojiTrigger?.getClientRects().length) place(this.emoji, this.emojiTrigger.getBoundingClientRect(), true);
      else this.closeEmoji();
      this.schedule();
    };
    canvas.addEventListener("scroll", reposition, { passive: true });
    window.addEventListener("resize", reposition);
    document.addEventListener("keydown", (event) => this.keydown(event), true);
    document.addEventListener("pointerdown", (event) => {
      const target = event.target as Node;
      if (!this.contextMenu.contains(target)) this.closeContext();
      if (!this.insertMenu.contains(target)) this.closeInsert(true);
      if (!this.emoji.contains(target) && !this.emojiTrigger?.contains(target)) this.closeEmoji();
    });
    this.insertMenu.addEventListener("pointerdown", (event) => event.preventDefault());
  }

  close(): void { this.closeContext(); this.closeInsert(true); this.closeEmoji(); }

  private openContext(point?: Point): boolean {
    const mode = this.actions.mode();
    if (!mode) return false;
    const selection = document.getSelection();
    const actual = mode === "preview" ? el("preview") : undefined;
    const previewRange = actual && selection?.rangeCount && actual.contains(selection.getRangeAt(0).commonAncestorContainer)
      ? selection.getRangeAt(0).cloneRange() : undefined;
    const hitRange = previewRange && (!point || [...previewRange.getClientRects()].some((rect) =>
      point.x >= rect.left - 2 && point.x <= rect.right + 2 && point.y >= rect.top - 2 && point.y <= rect.bottom + 2)) ? previewRange : undefined;
    const preview = actual && (point || previewRange) ? {
      text: hitRange?.toString() ?? "", canFormat: false, canCut: false, rect: hitRange?.getBoundingClientRect(),
      valid: () => !actual.hidden, restore: () => {
        if (hitRange?.startContainer.isConnected && selection) { selection.removeAllRanges(); selection.addRange(hitRange); }
      },
      replace: () => {}, selectAll: () => {
        const range = new Range(); range.selectNodeContents(actual);
        selection?.removeAllRanges(); selection?.addRange(range);
      },
    } : undefined;
    const editor = preview ?? this.actions.context(point);
    const rect = point ? new DOMRect(point.x, point.y) : editor?.rect;
    if (!editor || !rect) return false;
    this.closeInsert(true);
    this.closeEmoji();
    this.activeContext = editor;
    this.clipboard.copy.disabled = !editor.text;
    this.clipboard.cut.hidden = this.clipboard.paste.hidden = mode === "preview";
    this.clipboard.cut.disabled = !editor.text || !editor.canCut;
    this.styles.hidden = mode === "preview" || !editor.canFormat;
    this.clipboard.all.lastChild!.textContent = mode === "instant" ? "全选当前块" : mode === "preview" ? "全选正文" : "全选";
    place(this.contextMenu, rect);
    this.menuButtons(this.contextMenu)[0]?.focus({ preventScroll: true });
    return true;
  }

  private closeContext(restore = false): EditContext | undefined {
    const active = this.activeContext;
    this.contextMenu.hidden = true;
    this.activeContext = undefined;
    if (restore) active?.restore();
    return active;
  }

  private async clipboardAction(action: "cut" | "copy" | "paste"): Promise<void> {
    const context = this.closeContext(true);
    if (!context?.valid() || action === "cut" && !context.canCut) return;
    try {
      if (action === "paste") {
        const text = /Windows/i.test(navigator.userAgent) ? await invoke<string>("read_clipboard_text") : await navigator.clipboard.readText();
        if (text && context.valid()) context.replace(text);
      } else {
        await navigator.clipboard.writeText(context.text);
        if (action === "cut" && context.valid()) context.replace("");
        if (action === "copy") this.actions.message("已复制");
      }
    } catch {
      this.actions.message(action === "paste" ? "无法读取剪贴板，请使用粘贴快捷键。" : "无法访问剪贴板，请使用系统快捷键。");
    }
  }

  private schedule(): void {
    if (this.frame) return;
    this.frame = requestAnimationFrame(() => {
      this.frame = 0;
      this.roundSelection();
      if (this.activeContext || this.emojiTrigger || !el("document-find").hidden) return;
      const slash = this.actions.slash();
      if (!slash) { this.dismissedSlash = ""; this.closeInsert(false); return; }
      if (slash.key === this.dismissedSlash) return;
      if (slash.key === this.slash?.key) { place(this.insertMenu, slash.rect); return; }
      this.slash = slash;
      this.insertIndex = 0;
      const query = slash.query.trim().toLowerCase();
      const choices = commands.filter(([, label, aliases]) => !query || (label + " " + aliases).includes(query));
      this.insertMenu.replaceChildren(...choices.map(([command, label, , sample]) => {
        const button = document.createElement("button");
        button.type = "button";
        button.tabIndex = -1;
        button.setAttribute("role", "option");
        button.textContent = label;
        button.onclick = () => {
          const target = this.slash;
          this.closeInsert(false);
          target?.remove();
          if (target) this.actions.insert(command, sample);
        };
        return button;
      }));
      if (!choices.length) {
        const empty = document.createElement("span");
        empty.textContent = "没有匹配的元素";
        this.insertMenu.append(empty);
      }
      place(this.insertMenu, slash.rect);
      this.setInsertIndex(0);
    });
  }

  private closeInsert(dismiss: boolean): void {
    if (dismiss && this.slash) this.dismissedSlash = this.slash.key;
    this.slash = undefined;
    this.insertMenu.hidden = true;
  }

  private setInsertIndex(index: number): void {
    const buttons = this.menuButtons(this.insertMenu);
    if (!buttons.length) return;
    this.insertIndex = (index + buttons.length) % buttons.length;
    for (const [i, button] of buttons.entries()) button.setAttribute("aria-selected", String(i === this.insertIndex));
    const item = buttons[this.insertIndex];
    const itemRect = item.getBoundingClientRect();
    const panelRect = this.insertMenu.getBoundingClientRect();
    if (itemRect.bottom > panelRect.bottom - 1) this.insertMenu.scrollTop += itemRect.bottom - panelRect.bottom + 1;
    else if (itemRect.top < panelRect.top + 1) this.insertMenu.scrollTop -= panelRect.top - itemRect.top + 1;
  }

  openEmoji(trigger: HTMLButtonElement): void {
    if (this.emojiTrigger === trigger) { this.closeEmoji(); return; }
    const context = this.actions.context();
    if (!context?.valid()) return;
    this.close();
    this.emojiContext = context;
    this.emojiTrigger = trigger;
    trigger.setAttribute("aria-expanded", "true");
    this.renderEmoji(this.recentEmoji.length ? 0 : 1, true);
  }

  private renderEmoji(index: number, focus = false): void {
    this.emojiCategory = index;
    const category = emojiCategories[index];
    el("emoji-picker-title").textContent = category.label;
    el("emoji-picker-panel").setAttribute("aria-labelledby", "emoji-category-" + category.id);
    for (const [i, tab] of [...this.emojiTabs.children].entries()) {
      tab.setAttribute("aria-selected", String(i === index));
      (tab as HTMLButtonElement).tabIndex = i === index ? 0 : -1;
    }
    const labels = new Map(emojiCategories.flatMap((group) => "items" in group && group.items ? group.items.map(([character, name]) => [character, name] as const) : []));
    const list = category.items ?? this.recentEmoji.map((character) => [character, labels.get(character) ?? character]);
    this.emojiGrid.replaceChildren(...list.map(([character, label], i) => {
      const button = document.createElement("button");
      button.type = "button";
      button.tabIndex = i ? -1 : 0;
      button.title = label;
      button.setAttribute("aria-label", label);
      button.dataset.emojiCharacter = character;
      button.textContent = character;
      button.onclick = () => {
        const target = this.emojiContext;
        this.closeEmoji();
        if (!target?.valid()) return;
        target.replace(character);
        this.recentEmoji = [character, ...this.recentEmoji.filter((item) => item !== character)].slice(0, 24);
        localStorage.setItem("justmd.recentEmoji", JSON.stringify(this.recentEmoji));
      };
      return button;
    }));
    if (!list.length) {
      const empty = document.createElement("p");
      empty.className = "emoji-empty";
      empty.textContent = "还没有最近使用的 Emoji";
      this.emojiGrid.append(empty);
    }
    el("emoji-picker-panel").scrollTop = 0;
    if (this.emojiTrigger) place(this.emoji, this.emojiTrigger.getBoundingClientRect(), true);
    if (focus) (this.emojiGrid.querySelector<HTMLElement>("button") ?? this.emojiTabs.children[index] as HTMLElement).focus({ preventScroll: true });
  }

  private closeEmoji(restore = false): void {
    this.emoji.hidden = true;
    this.emojiTrigger?.setAttribute("aria-expanded", "false");
    if (restore && this.emojiTrigger?.getClientRects().length) this.emojiTrigger.focus({ preventScroll: true });
    this.emojiTrigger = undefined;
    this.emojiContext = undefined;
  }

  private menuButtons(panel: HTMLElement): HTMLButtonElement[] {
    return [...panel.querySelectorAll<HTMLButtonElement>("button:not(:disabled)")].filter((button) => button.getClientRects().length > 0);
  }

  private keydown(event: KeyboardEvent): void {
    if (event.isComposing || document.querySelector("dialog[open]")) return;
    if ((event.key === "ContextMenu" || (event.shiftKey && event.key === "F10")) && this.canvas.contains(document.activeElement)) {
      if (this.openContext()) event.preventDefault();
      return;
    }
    const panel = this.activeContext ? this.contextMenu : this.emojiTrigger ? this.emoji : this.slash ? this.insertMenu : undefined;
    if (!panel) return;
    if (event.key === "Escape") {
      event.preventDefault(); event.stopImmediatePropagation();
      this.closeContext(true); this.closeEmoji(true); this.closeInsert(true);
      return;
    }
    if (panel === this.insertMenu && event.key === "Enter") {
      const button = this.menuButtons(panel)[this.insertIndex];
      if (button) { event.preventDefault(); event.stopImmediatePropagation(); button.click(); }
      return;
    }
    if (panel === this.emoji && this.emojiTabs.contains(document.activeElement)) {
      if (event.key === "ArrowLeft" || event.key === "ArrowRight") {
        const next = (this.emojiCategory + emojiCategories.length + (event.key === "ArrowRight" ? 1 : -1)) % emojiCategories.length;
        event.preventDefault(); this.renderEmoji(next); (this.emojiTabs.children[next] as HTMLElement).focus();
      } else if (event.key === "ArrowUp" || event.key === "ArrowDown") {
        event.preventDefault(); this.menuButtons(this.emojiGrid)[0]?.focus();
      }
      return;
    }
    const direction = { ArrowDown: 1, ArrowUp: -1, ArrowRight: 1, ArrowLeft: -1 }[event.key];
    if (direction === undefined || (panel !== this.emoji && (event.key === "ArrowLeft" || event.key === "ArrowRight"))) return;
    event.preventDefault(); event.stopImmediatePropagation();
    if (panel === this.insertMenu) { this.setInsertIndex(this.insertIndex + direction); return; }
    const visible = this.menuButtons(panel === this.emoji ? this.emojiGrid : panel);
    const current = visible.indexOf(document.activeElement as HTMLButtonElement);
    const step = panel === this.emoji && ["ArrowUp", "ArrowDown"].includes(event.key) ? direction * 8 : direction;
    visible[(current + step + visible.length) % visible.length]?.focus();
  }

  private roundSelection(): void {
    const sheet = el("document-sheet");
    const layer = el("rounded-text-selection");
    const selection = document.getSelection();
    const range = selection?.rangeCount ? selection.getRangeAt(0) : undefined;
    const first = range?.startContainer;
    const last = range?.endContainer;
    const owner = (node?: Node) => node instanceof Element ? node : node?.parentElement;
    const allowed = range && !range.collapsed && first && last && sheet.contains(first) && sheet.contains(last) &&
      !matchMedia("(forced-colors: active)").matches && ![first, last].some((node) => owner(node)?.closest("table,pre,input,textarea"));
    if (!allowed) { if (layer.childElementCount) layer.replaceChildren(); sheet.removeAttribute("data-rounded-selection"); return; }
    const bounds = layer.getBoundingClientRect();
    const viewport = this.canvas.getBoundingClientRect();
    const marks = mergeSelectionRects(textSelectionRects(range)).filter(({ bottom, top }) => bottom > viewport.top && top < viewport.bottom).map((rect) => {
      const mark = document.createElement("span");
      mark.style.left = rect.left - bounds.left + "px";
      mark.style.top = Math.max(rect.top - 1, viewport.top) - bounds.top + "px";
      mark.style.width = rect.width + "px";
      mark.style.height = Math.min(rect.bottom + 1, viewport.bottom) - Math.max(rect.top - 1, viewport.top) + "px";
      return mark;
    });
    sheet.toggleAttribute("data-rounded-selection", marks.length > 0);
    layer.replaceChildren(...marks);
  }
}
