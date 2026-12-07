import type { RecentDocument } from "../bridge/documents";

const homePreference = "justmd.showHomeRecents";

export class RecentDocuments {
  private readonly group = document.querySelector<HTMLElement>("#welcome-recents")!;
  private readonly homeTrigger = document.querySelector<HTMLButtonElement>("#welcome-recents-trigger")!;
  private readonly home = document.querySelector<HTMLUListElement>("#welcome-recent-list")!;
  private readonly preference = document.querySelector<HTMLInputElement>("#show-home-recents")!;
  private readonly branch = document.querySelector<HTMLElement>("#recent-file-branch")!;
  private readonly trigger = document.querySelector<HTMLButtonElement>("#recent-file-trigger")!;
  private readonly menu = document.querySelector<HTMLElement>("#recent-file-menu")!;
  private entries?: RecentDocument[];
  private loading?: Promise<void>;
  private loadFailed = false;
  private pinned = false;
  private hovered = false;

  constructor(private readonly open: (path: string) => void, private readonly load: () => Promise<RecentDocument[]>) {
    this.preference.checked = localStorage.getItem(homePreference) !== "false";
    this.preference.addEventListener("change", () => {
      localStorage.setItem(homePreference, String(this.preference.checked));
      this.updateVisibility();
    });
    this.group.addEventListener("pointerenter", (event) => {
      if (event.pointerType !== "mouse") return;
      this.hovered = true;
      this.updateHomeDisclosure();
    });
    this.group.addEventListener("pointerleave", () => {
      this.hovered = false;
      this.updateHomeDisclosure(this.home.contains(document.activeElement));
    });
    this.group.addEventListener("focusout", (event) => {
      if (!this.group.contains(event.relatedTarget as Node | null)) this.updateHomeDisclosure();
    });
    this.homeTrigger.addEventListener("click", () => {
      this.pinned = !this.pinned;
      if (!this.pinned) this.hovered = false;
      this.updateHomeDisclosure();
    });
    this.group.addEventListener("keydown", (event) => {
      if (this.home.hidden || event.key !== "Escape") return;
      event.stopPropagation();
      event.preventDefault();
      this.homeTrigger.focus();
      this.collapseHome();
    });
    this.branch.addEventListener("pointerenter", () => this.toggleMenu(true));
    this.branch.addEventListener("pointerleave", () => {
      if (!this.menu.contains(document.activeElement)) this.toggleMenu(false);
    });
    this.branch.addEventListener("focusout", (event) => {
      if (!this.branch.contains(event.relatedTarget as Node | null)) this.toggleMenu(false);
    });
    this.branch.closest("details")?.addEventListener("toggle", (event) => {
      if (!(event.currentTarget as HTMLDetailsElement).open) this.toggleMenu(false);
    });
    const enterMenu = () => {
      this.toggleMenu(true);
      const focusFirst = () => {
        if (!this.menu.hidden && document.activeElement === this.trigger) this.menu.querySelector("button")?.focus();
      };
      if (this.entries?.length) focusFirst();
      else void this.refresh().then(focusFirst);
    };
    this.trigger.addEventListener("click", enterMenu);
    this.trigger.addEventListener("keydown", (event) => {
      if (event.key !== "ArrowRight" && event.key !== "ArrowDown") return;
      event.preventDefault();
      enterMenu();
    });
    this.branch.addEventListener("keydown", (event) => {
      if (this.menu.hidden || (event.key !== "Escape" && event.key !== "ArrowLeft")) return;
      event.stopPropagation();
      event.preventDefault();
      this.trigger.focus();
      this.toggleMenu(false);
    });
    this.updateVisibility();
  }

  refresh(): Promise<void> {
    if (this.loading) return this.loading;
    const previous = this.entries;
    if (this.loadFailed) {
      this.loadFailed = false;
      this.renderVisible();
    }
    this.loading = this.load().then((entries) => {
      if (this.entries === previous) this.render(entries);
    }).catch(() => {
      if (this.entries) return;
      this.loadFailed = true;
      this.renderVisible();
    }).finally(() => { this.loading = undefined; });
    return this.loading;
  }

  refreshVisible(): void {
    if ((!this.group.hidden && !this.home.hidden) || !this.menu.hidden) void this.refresh();
  }

  collapseHome(): void {
    this.pinned = false;
    this.hovered = false;
    this.updateHomeDisclosure();
  }

  render(entries: RecentDocument[]): void {
    const previous = this.entries;
    this.entries = entries;
    if (previous?.length === entries.length && previous.every((entry, index) =>
      entry.path === entries[index].path && entry.name === entries[index].name)) return;
    this.renderVisible();
  }

  private renderVisible(): void {
    if (!this.home.hidden) this.renderHome();
    if (!this.menu.hidden) this.renderMenu();
  }

  private renderHome(): void {
    const entries = this.entries ?? [];
    if (!entries.length) {
      const empty = document.createElement("li");
      empty.className = "welcome-recent-empty";
      empty.setAttribute("role", "status");
      empty.textContent = this.message();
      this.home.replaceChildren(empty);
      return;
    }
    this.home.replaceChildren(...entries.map((entry) => {
      const item = document.createElement("li");
      item.append(this.button(entry, true));
      return item;
    }));
  }

  private renderMenu(): void {
    const entries = this.entries ?? [];
    this.menu.replaceChildren(...entries.map((entry) => this.button(entry, false)));
    if (!entries.length) {
      const empty = document.createElement("p");
      empty.className = "recent-file-empty";
      empty.setAttribute("role", "status");
      empty.textContent = this.message();
      this.menu.append(empty);
    }
  }

  private message(): string {
    if (this.entries) return "暂无最近打开的文档";
    return this.loadFailed ? "无法读取最近文档" : "正在读取最近文档…";
  }

  private button(entry: RecentDocument, includeFolder: boolean): HTMLButtonElement {
    const control = document.createElement("button");
    control.type = "button";
    control.className = "recent-document";
    control.title = entry.path;
    const name = document.createElement("span");
    name.className = "recent-document-name";
    name.textContent = entry.name;
    control.append(name);
    if (includeFolder) {
      const parent = entry.path.split(/[/\\]/).at(-2);
      if (parent) {
        const folder = document.createElement("span");
        folder.className = "recent-document-folder";
        folder.textContent = parent;
        control.append(folder);
      }
    }
    control.addEventListener("click", () => this.open(entry.path));
    return control;
  }

  private updateVisibility(): void {
    this.group.hidden = !this.preference.checked;
    if (this.group.hidden) this.collapseHome();
  }

  private updateHomeDisclosure(keepFocus = false): void {
    const open = !this.group.hidden && (this.pinned || this.hovered || keepFocus);
    const opening = open && this.home.hidden;
    this.home.hidden = !open;
    this.homeTrigger.setAttribute("aria-expanded", String(open));
    if (opening) {
      this.renderHome();
      if (!this.entries) void this.refresh();
    }
  }

  private toggleMenu(open: boolean): void {
    const opening = open && this.menu.hidden;
    this.menu.hidden = !open;
    this.trigger.setAttribute("aria-expanded", String(open));
    if (opening) {
      this.renderMenu();
      void this.refresh();
    }
  }
}
