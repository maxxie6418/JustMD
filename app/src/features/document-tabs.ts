import type { DocumentTab } from "../bridge/documents";

export class DocumentTabs {
  private readonly root = document.querySelector<HTMLElement>("#document-tabs")!;
  private readonly items = new Map<number, { name: string; button: HTMLButtonElement }>();
  private readonly review = document.querySelector<HTMLDialogElement>("#tab-close-review")!;
  private readonly message = document.querySelector<HTMLElement>("#tab-close-message")!;

  constructor(
    private readonly activate: (id: number) => void,
    private readonly close: (id: number) => void,
  ) {}

  render(tabs: DocumentTab[], activeId?: number): void {
    const content = document.createDocumentFragment();
    this.items.clear();
    for (const tab of tabs) {
      const row = document.createElement("div");
      row.className = "document-tab";
      const open = document.createElement("button");
      open.type = "button";
      open.className = "tab-open";
      open.title = tab.path;
      if (tab.id === activeId) open.setAttribute("aria-current", "page");
      const name = document.createElement("span");
      name.textContent = tab.name;
      open.append(name);
      open.addEventListener("click", () => this.activate(tab.id));
      const close = document.createElement("button");
      close.type = "button";
      close.className = "tab-close";
      close.textContent = "×";
      close.setAttribute("aria-label", "关闭 " + tab.name);
      close.title = "关闭 " + tab.name;
      close.addEventListener("click", () => this.close(tab.id));
      row.append(open, close);
      content.append(row);
      this.items.set(tab.id, { name: tab.name, button: open });
      this.markDirty(tab.id, tab.dirty);
    }
    this.root.replaceChildren(content);
    this.root.hidden = !tabs.length;
    this.items.get(activeId ?? -1)?.button.scrollIntoView({ block: "nearest", inline: "nearest" });
  }

  markDirty(id: number, dirty: boolean): void {
    const item = this.items.get(id);
    if (!item || item.button.dataset.dirty === String(dirty)) return;
    item.button.dataset.dirty = String(dirty);
    item.button.setAttribute("aria-label", item.name + (dirty ? "，有未保存的修改" : ""));
  }

  adjacent(id: number, backwards: boolean): number | undefined {
    const ids = [...this.items.keys()];
    const index = ids.indexOf(id);
    if (ids.length < 2 || index < 0) return undefined;
    return ids[(index + (backwards ? -1 : 1) + ids.length) % ids.length];
  }

  confirmDiscard(id: number): Promise<boolean> {
    this.message.textContent = `“${this.items.get(id)?.name ?? "当前文档"}”有未保存的修改。`;
    this.review.returnValue = "";
    return new Promise((resolve) => {
      this.review.addEventListener("close", () => resolve(this.review.returnValue === "discard"), { once: true });
      this.review.showModal();
    });
  }
}
