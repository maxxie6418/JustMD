import type { RecentDocument } from "../bridge/documents";

const homePreference = "justmd.showHomeRecents";

export class RecentDocuments {
  private readonly group = document.querySelector<HTMLElement>("#welcome-recents")!;
  private readonly home = document.querySelector<HTMLUListElement>("#welcome-recent-list")!;
  private readonly preference = document.querySelector<HTMLInputElement>("#show-home-recents")!;
  private readonly branch = document.querySelector<HTMLElement>("#recent-file-branch")!;
  private readonly trigger = document.querySelector<HTMLButtonElement>("#recent-file-trigger")!;
  private readonly menu = document.querySelector<HTMLElement>("#recent-file-menu")!;
  private entries: RecentDocument[] = [];

  constructor(private readonly open: (path: string) => void) {
    this.preference.checked = localStorage.getItem(homePreference) !== "false";
    this.preference.addEventListener("change", () => {
      localStorage.setItem(homePreference, String(this.preference.checked));
      this.updateVisibility();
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
      this.menu.querySelector("button")?.focus();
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
    this.render([]);
  }

  render(entries: RecentDocument[]): void {
    this.entries = entries;
    this.home.replaceChildren(...entries.map((entry) => {
      const item = document.createElement("li");
      item.append(this.button(entry, true));
      return item;
    }));
    this.menu.replaceChildren(...entries.map((entry) => this.button(entry, false)));
    if (!entries.length) {
      const empty = document.createElement("p");
      empty.className = "recent-file-empty";
      empty.textContent = "暂无最近打开的文档";
      this.menu.append(empty);
    }
    this.updateVisibility();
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
    this.group.hidden = !this.preference.checked || this.entries.length === 0;
  }

  private toggleMenu(open: boolean): void {
    this.menu.hidden = !open;
    this.trigger.setAttribute("aria-expanded", String(open));
  }
}
