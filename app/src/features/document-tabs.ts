import type { DocumentTab } from "../bridge/documents";

export class DocumentTabs {
  private readonly root = document.querySelector<HTMLElement>("#document-tabs")!;
  private readonly strip = document.querySelector<HTMLElement>("#document-tab-strip")!;
  private readonly menu = document.querySelector<HTMLDetailsElement>("#document-tab-menu")!;
  private readonly list = document.querySelector<HTMLElement>("#document-tab-list")!;
  private readonly summary = document.querySelector<HTMLElement>("#document-tab-summary")!;
  private readonly items = new Map<number, { name: string; buttons: HTMLButtonElement[] }>();
  private readonly review = document.querySelector<HTMLDialogElement>("#tab-close-review")!;
  private readonly message = document.querySelector<HTMLElement>("#tab-close-message")!;

  constructor(
    private readonly activate: (id: number) => void,
    private readonly close: (id: number) => void,
  ) {}

  render(tabs: DocumentTab[], activeId?: number): void {
    this.items.clear();
    const strip = document.createDocumentFragment();
    const list = document.createDocumentFragment();
    for (const tab of tabs) {
      const item = { name: tab.name, buttons: [] as HTMLButtonElement[] };
      strip.append(this.createTab(tab, activeId, item.buttons));
      list.append(this.createTab(tab, activeId, item.buttons));
      this.items.set(tab.id, item);
      this.markDirty(tab.id, tab.dirty);
    }
    this.strip.replaceChildren(strip);
    this.list.replaceChildren(list);
    this.menu.open = false;
    this.root.hidden = !tabs.length;
    this.summary.textContent = `${tabs.length} ▾`;
    this.summary.title = tabs.find(({ id }) => id === activeId)?.name ?? "打开的文档";
    this.summary.setAttribute("aria-label", `${tabs.length} 份打开的文档，当前为 ${this.summary.title}`);
    this.items.get(activeId ?? -1)?.buttons[0].scrollIntoView({ block: "nearest", inline: "nearest" });
  }

  private createTab(tab: DocumentTab, activeId: number | undefined, buttons: HTMLButtonElement[]): HTMLElement {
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
      open.addEventListener("click", () => { this.menu.open = false; this.activate(tab.id); });
      const close = document.createElement("button");
      close.type = "button";
      close.className = "tab-close";
      close.textContent = "×";
      close.setAttribute("aria-label", "关闭 " + tab.name);
      close.title = "关闭 " + tab.name;
      close.addEventListener("click", () => { this.menu.open = false; this.close(tab.id); });
      row.append(open, close);
      buttons.push(open);
      return row;
  }

  markDirty(id: number, dirty: boolean): void {
    const item = this.items.get(id);
    if (!item || item.buttons[0].dataset.dirty === String(dirty)) return;
    for (const button of item.buttons) {
      button.dataset.dirty = String(dirty);
      button.setAttribute("aria-label", item.name + (dirty ? "，有未保存的修改" : ""));
    }
  }

  adjacent(id: number, backwards: boolean): number | undefined {
    const ids = [...this.items.keys()];
    const index = ids.indexOf(id);
    if (ids.length < 2 || index < 0) return undefined;
    return ids[(index + (backwards ? -1 : 1) + ids.length) % ids.length];
  }

  confirmClose(id: number): Promise<string> {
    this.message.textContent = `“${this.items.get(id)?.name ?? "当前文档"}”尚未保存。`;
    this.review.returnValue = "";
    return new Promise((resolve) => {
      this.review.addEventListener("close", () => resolve(this.review.returnValue), { once: true });
      this.review.showModal();
    });
  }
}
