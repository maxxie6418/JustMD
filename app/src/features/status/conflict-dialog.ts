import type { ComparisonSide, ConflictView, DocumentInfo } from "../../bridge/documents";
import { compareText, markText, projectText } from "./comparison-marks";
import { setNoticeDot } from "./notices";

export type ConflictMode = "detail" | "save" | "reload";

export class ConflictDialog {
  readonly element = document.querySelector<HTMLDialogElement>("#conflict-dialog")!;
  mode: ConflictMode = "detail";
  reviewed: { id: number; token: number; version: number } | undefined;
  private sourceIssue = false;

  constructor() {
    byId("conflict-close").addEventListener("click", () => this.close());
    this.element.addEventListener("close", () => { this.reviewed = undefined; });
  }

  show(doc: DocumentInfo, view: ConflictView, mode: ConflictMode, readable: boolean): void {
    const compared = view.comparison;
    const conflict = view.status.conflict;
    if (!compared || !conflict) return;
    this.reviewed = { id: doc.id, token: conflict.token, version: view.status.version };
    this.sourceIssue = compared.sourceIssue !== null;
    byId("conflict-file").textContent = doc.name;
    byId("conflict-file").title = doc.name;
    const currentPanel = byId("comparison-current");
    const diskPanel = byId("comparison-disk");
    currentPanel.replaceChildren();
    diskPanel.replaceChildren();
    const showMarks = !compared.sourceIssue && compared.segments.length > 0;
    byId("comparison-legend-current").hidden = !showMarks;
    byId("comparison-legend-disk").hidden = !showMarks;
    const deadline = performance.now() + 120;
    for (const segment of compared.segments) {
      const current = renderSide(segment.current, readable);
      const disk = renderSide(segment.disk, readable);
      if (showMarks) markDifference(segment, current, disk, readable, deadline);
      currentPanel.append(current.block);
      diskPanel.append(disk.block);
    }
    if (compared.sourceIssue) diskPanel.prepend(paragraph(compared.sourceIssue));
    if (!compared.segments.length) {
      currentPanel.append(paragraph(compared.formatChanged ? "正文一致，文件格式发生变化。" : "无正文差异。"));
    }
    byId("comparison-scroll").scrollTop = 0;
    this.setMode(mode);
    this.update(doc);
    if (!this.element.open) this.element.showModal();
  }

  setMode(mode: ConflictMode): void {
    this.mode = mode;
    byId("conflict-review-actions").hidden = mode === "save";
    byId("conflict-save-actions").hidden = mode !== "save";
    byId("conflict-reload").textContent = mode === "reload" ? "确认更新" : "更新内容显示";
    byId("conflict-message").textContent = {
      detail: "选择如何处理源文件更新。",
      reload: "更新内容会抛弃当前未保存的修改。",
      save: "请选择保留哪个版本，或将当前内容另存为副本。",
    }[mode];
  }

  update(doc: DocumentInfo): void {
    const reviewed = this.reviewed;
    if (!reviewed) return;
    const conflict = doc.status.conflict;
    const stale = reviewed.id !== doc.id || reviewed.token !== conflict?.token || reviewed.version !== doc.version;
    byId("conflict-refresh-row").hidden = !stale;
    button("conflict-reload").disabled = stale || this.sourceIssue;
    button("conflict-discard").disabled = stale || this.sourceIssue;
    button("conflict-overwrite").disabled = stale;
    button("conflict-ignore").disabled = stale;
    setNoticeDot(byId("conflict-dot"), doc.version !== doc.status.savedVersion ? "important" : "warning");
  }

  message(message: string): void {
    byId("conflict-message").textContent = message;
  }

  close(): void {
    if (this.element.open) this.element.close();
  }
}

function byId(id: string): HTMLElement {
  return document.getElementById(id)!;
}

function button(id: string): HTMLButtonElement {
  return byId(id) as HTMLButtonElement;
}

function paragraph(text: string): HTMLParagraphElement {
  const node = document.createElement("p");
  node.textContent = text;
  return node;
}

function renderSide(side: ComparisonSide, readable: boolean): { block: HTMLElement; content: HTMLElement } {
  const block = document.createElement("div");
  block.className = "comparison-block";
  const heading = document.createElement("h4");
  heading.textContent = side.lastLine < side.firstLine ? "无对应行" : `第 ${side.firstLine}–${side.lastLine} 行`;
  const content = document.createElement(readable ? "div" : "pre");
  if (readable) {
    content.className = "markdown-preview";
    content.innerHTML = side.content;
  } else {
    content.textContent = side.content;
  }
  block.append(heading, side.content ? content : paragraph("此版本无对应内容"));
  return { block, content };
}

function markDifference(
  segment: { current: ComparisonSide; disk: ComparisonSide },
  current: { block: HTMLElement; content: HTMLElement },
  disk: { block: HTMLElement; content: HTMLElement },
  readable: boolean,
  deadline: number,
): void {
  const left = projectText(current.content, readable);
  const right = projectText(disk.content, readable);
  const structureChanged = readable && structure(current.content) !== structure(disk.content);
  const marks = compareText(left.text, right.text, deadline);
  const leftVisible = markText(left.runs, marks.current, "current", !readable);
  const rightVisible = markText(right.runs, marks.disk, "disk", !readable);
  const visible = leftVisible || rightVisible;
  const oldSource = segment.current.source;
  const newSource = segment.disk.source;
  if (!readable || oldSource === undefined || newSource === undefined || oldSource === newSource || (visible && !structureChanged)) return;

  const sourceMarks = compareText(oldSource, newSource, deadline);
  for (const side of ["current", "disk"] as const) {
    const text = side === "current" ? oldSource : newSource;
    if (!text) continue;
    const details = document.createElement("details");
    details.className = "comparison-source";
    details.open = !visible;
    const summary = document.createElement("summary");
    summary.textContent = "Markdown 源文差异";
    const pre = document.createElement("pre");
    pre.textContent = text;
    markText(projectText(pre, false).runs, sourceMarks[side], side, true);
    details.append(summary, pre);
    (side === "current" ? current.block : disk.block).append(details);
  }
}

function structure(content: HTMLElement): string {
  return Array.from(content.querySelectorAll("*"), (element) => {
    const attributes = Array.from(element.attributes, ({ name, value }) => [name, value]).filter(([name]) => name !== "id");
    return JSON.stringify([element.tagName, attributes]);
  }).join("\n");
}
