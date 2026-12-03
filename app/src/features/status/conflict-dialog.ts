import type { ComparisonSide, ConflictView, DocumentInfo } from "../../bridge/documents";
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
    for (const segment of compared.segments) {
      currentPanel.append(renderSide(segment.current, readable));
      diskPanel.append(renderSide(segment.disk, readable));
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

function renderSide(side: ComparisonSide, readable: boolean): HTMLElement {
  const block = document.createElement("div");
  block.className = "comparison-block";
  const heading = document.createElement("h4");
  heading.textContent = side.lastLine < side.firstLine ? "无对应行" : `第 ${side.firstLine}–${side.lastLine} 行`;
  const content = document.createElement(readable ? "div" : "pre");
  if (readable && side.content) {
    content.className = "markdown-preview";
    content.innerHTML = side.content;
  } else {
    content.textContent = side.content || "无对应内容";
  }
  block.append(heading, content);
  return block;
}
