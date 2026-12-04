import { invoke } from "@tauri-apps/api/core";
import type { DocumentSelection } from "../bridge/documents";

interface WorkspaceListing {
  generation: number;
  name: string;
  path: string;
  files: string[][];
  skippedDirectories: number;
}

interface Folder {
  name: string;
  folders: Map<string, Folder>;
  files: { name: string; index: number }[];
  expanded: boolean;
}

type Row = { folder: Folder; depth: number } | { file: Folder["files"][number]; depth: number };
const rowHeight = 26;
const collator = new Intl.Collator(undefined, { numeric: true, sensitivity: "base" });
const folder = (name: string): Folder => ({ name, folders: new Map(), files: [], expanded: true });

export class WorkspaceTree {
  private listing: WorkspaceListing | undefined;
  private root = folder("");
  private rows: Row[] = [];
  private matches = new Map<Folder, Folder["files"]>();
  private activeIndex = -1;
  private focusedRow = 0;
  private refreshFrame = 0;
  private readonly list = document.querySelector<HTMLElement>("#file-tree")!;
  private readonly filter = document.querySelector<HTMLInputElement>("#tree-filter")!;

  constructor(private readonly open: (generation: number, index: number) => void) {
    this.filter.addEventListener("input", () => this.rebuild(true));
    this.list.addEventListener("scroll", () => this.scheduleRender(), { passive: true });
    this.list.addEventListener("keydown", (event) => this.keydown(event));
    new ResizeObserver(() => this.scheduleRender()).observe(this.list);
  }

  load(listing: WorkspaceListing): void {
    this.listing = listing;
    this.root = folder("");
    this.filter.value = "";
    this.activeIndex = -1;
    listing.files.forEach((parts, index) => {
      let parent = this.root;
      for (const name of parts.slice(0, -1)) {
        let nested = parent.folders.get(name);
        if (!nested) {
          nested = folder(name);
          parent.folders.set(name, nested);
        }
        parent = nested;
      }
      parent.files.push({ name: parts.at(-1)!, index });
    });
    const title = document.querySelector<HTMLElement>("#workspace-name")!;
    title.textContent = listing.name;
    title.title = listing.path;
    document.querySelector<HTMLElement>("#workspace-count")!.textContent = listing.files.length + (listing.files.every((path) => /\.m(?:d|arkdown)$/i.test(path.at(-1)!)) ? " md" : " 项");
    this.rebuild(true);
  }

  setActive(path: string): void {
    const listing = this.listing;
    if (!listing) return;
    const normalized = normalizePath(path);
    const root = normalizePath(listing.path) + "/";
    this.activeIndex = normalized.startsWith(root)
      ? listing.files.findIndex((parts) => normalizePath(parts.join("/")) === normalized.slice(root.length)) : -1;
    this.scheduleRender();
  }

  private rebuild(reset: boolean): void {
    const query = this.filter.value.trim().toLocaleLowerCase();
    this.matches.clear();
    const collect = (branch: Folder): boolean => {
      const files = branch.files.filter((file) => !query || file.name.toLocaleLowerCase().includes(query));
      let keep = files.length > 0;
      for (const child of branch.folders.values()) if (collect(child)) keep = true;
      if (keep) this.matches.set(branch, files);
      return keep;
    };
    collect(this.root);
    this.rows = [];
    const walk = (branch: Folder, depth: number) => {
      const children = [...branch.folders.values()].filter((child) => this.matches.has(child));
      for (const child of children.sort((a, b) => collator.compare(a.name, b.name))) {
        this.rows.push({ folder: child, depth });
        if (query || child.expanded) walk(child, depth + 1);
      }
      const files = this.matches.get(branch) ?? [];
      for (const file of files.sort((a, b) => collator.compare(a.name, b.name))) this.rows.push({ file, depth });
    };
    walk(this.root, 0);
    if (reset) {
      this.list.scrollTop = 0;
      this.focusedRow = 0;
    }
    this.render();
  }

  private scheduleRender(): void {
    if (this.refreshFrame) return;
    this.refreshFrame = requestAnimationFrame(() => {
      this.refreshFrame = 0;
      this.render();
    });
  }

  private render(): void {
    if (!this.rows.length) {
      const empty = document.createElement("p");
      empty.className = "tree-empty";
      empty.textContent = this.listing?.files.length ? "没有匹配的文件" : "此文件夹没有 Markdown 文件";
      this.list.replaceChildren(empty);
      this.list.removeAttribute("aria-activedescendant");
      return;
    }
    const maxScroll = Math.max(0, this.rows.length * rowHeight - this.list.clientHeight);
    const first = Math.max(0, Math.floor(Math.min(this.list.scrollTop, maxScroll) / rowHeight) - 8);
    const last = Math.min(this.rows.length, first + Math.ceil(this.list.clientHeight / rowHeight) + 17);
    const fragment = document.createDocumentFragment();
    fragment.append(spacer(first));
    for (let index = first; index < last; index++) {
      const row = this.rows[index];
      const button = document.createElement("button");
      button.type = "button";
      button.id = "tree-row-" + index;
      button.tabIndex = -1;
      button.className = "tree-row";
      button.toggleAttribute("data-keyboard-current", index === this.focusedRow);
      button.setAttribute("role", "treeitem");
      button.setAttribute("aria-level", String(row.depth + 1));
      button.dataset.kind = "folder" in row ? "folder" : "file";
      button.style.paddingInlineStart = ("folder" in row ? 8 : 20) + Math.min(row.depth, 10) * 12 + "px";
      const icon = document.createElement("span");
      icon.className = "tree-icon";
      icon.setAttribute("aria-hidden", "true");
      const label = document.createElement("span");
      if ("folder" in row) {
        const expanded = Boolean(this.filter.value.trim()) || row.folder.expanded;
        button.setAttribute("aria-expanded", String(expanded));
        icon.classList.add("tree-chevron");
        icon.innerHTML = '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="m9 18 6-6-6-6"/></svg>';
        const folderIcon = document.createElement("span");
        folderIcon.className = "tree-icon";
        folderIcon.setAttribute("aria-hidden", "true");
        folderIcon.innerHTML = '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8"><path d="M22 19a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h5l2 3h9a2 2 0 0 1 2 2z"/></svg>';
        button.append(icon, folderIcon);
        label.textContent = row.folder.name;
      } else {
        icon.innerHTML = '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8zM14 2v6h6"/></svg>';
        label.textContent = row.file.name;
        if (row.file.index === this.activeIndex) button.setAttribute("aria-current", "page");
      }
      button.title = label.textContent;
      if (!("folder" in row)) button.append(icon);
      button.append(label);
      button.addEventListener("click", () => {
        this.focusedRow = index;
        this.list.focus({ preventScroll: true });
        this.activate(row);
      });
      fragment.append(button);
    }
    fragment.append(spacer(this.rows.length - last));
    const scroll = this.list.scrollTop;
    this.list.replaceChildren(fragment);
    this.list.scrollTop = Math.min(scroll, maxScroll);
    if (this.focusedRow >= first && this.focusedRow < last) this.list.setAttribute("aria-activedescendant", "tree-row-" + this.focusedRow);
    else this.list.removeAttribute("aria-activedescendant");
  }

  private activate(row: Row): void {
    if ("folder" in row) {
      row.folder.expanded = !row.folder.expanded;
      this.rebuild(false);
    } else if (this.listing) this.open(this.listing.generation, row.file.index);
  }

  private keydown(event: KeyboardEvent): void {
    const row = this.rows[this.focusedRow];
    if (!row) return;
    switch (event.key) {
      case "ArrowDown": this.focusedRow++; break;
      case "ArrowUp": this.focusedRow--; break;
      case "Home": this.focusedRow = 0; break;
      case "End": this.focusedRow = this.rows.length - 1; break;
      case "ArrowRight": if ("folder" in row && !row.folder.expanded) this.activate(row); break;
      case "ArrowLeft": if ("folder" in row && row.folder.expanded) this.activate(row); break;
      case "Enter": case " ": this.activate(row); break;
      default: return;
    }
    event.preventDefault();
    this.focusedRow = Math.min(this.rows.length - 1, Math.max(0, this.focusedRow));
    const top = this.focusedRow * rowHeight;
    if (top < this.list.scrollTop) this.list.scrollTop = top;
    else if (top + rowHeight > this.list.scrollTop + this.list.clientHeight) this.list.scrollTop = top + rowHeight - this.list.clientHeight;
    this.render();
  }
}

function spacer(rows: number): HTMLElement {
  const element = document.createElement("div");
  element.style.height = rows * rowHeight + "px";
  element.setAttribute("aria-hidden", "true");
  return element;
}

function normalizePath(path: string): string {
  const normalized = path.replaceAll("\\", "/").replace(/^\/\/\?\/UNC\//i, "//").replace(/^\/\/\?\//, "").replace(/\/$/, "");
  return /^[a-z]:|^\/\//i.test(normalized) ? normalized.toLowerCase() : normalized;
}

export function chooseWorkspace() {
  return invoke<WorkspaceListing | null>("open_workspace");
}

export function openWorkspaceFile(generation: number, index: number) {
  return invoke<DocumentSelection>("open_workspace_document", { generation, index });
}
