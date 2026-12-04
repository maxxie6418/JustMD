import { formatting, type Formatting } from "../editor/formatting";
import type { OutlineMode } from "./outline";

type Theme = "white" | "paper" | "dark";
type Dock = "top" | "bottom" | "hidden";
type Mode = "preview" | "instant" | "source";
type ResizeTarget = "reading" | "sidebar";

const element = <T extends HTMLElement = HTMLElement>(id: string) => document.getElementById(id)! as T;

function choice<T extends string>(key: string, options: T[], fallback: T): T {
  const value = localStorage.getItem("justmd." + key) as T | null;
  return value && options.includes(value) ? value : fallback;
}

function numeric(key: string, fallback: number, min: number, max: number): number {
  const value = localStorage.getItem("justmd." + key);
  const number = Number(value);
  return value && Number.isFinite(number) ? Math.max(min, Math.min(max, number)) : fallback;
}

function store(key: string, value: string | number | boolean): void {
  localStorage.setItem("justmd." + key, String(value));
}

export class Workbench {
  private readonly root = document.documentElement;
  private readonly sheet = element("document-sheet");
  private readonly drawer = element("workspace-sidebar");
  private readonly canvas = element("reading-canvas");
  private readonly extraFormatting = element("extra-formatting");
  private readonly region = element("reader-region");
  private readonly status = document.querySelector<HTMLElement>(".status-dock")!;
  private readonly topDock = element("top-dock");
  private readonly bottomDock = element("bottom-dock");
  private readonly widthOutput = element<HTMLOutputElement>("width-feedback");
  private readonly handles = [...document.querySelectorAll<HTMLElement>(".reading-resize")];
  private readonly toolbar = document.createElement("div");
  private readonly dockPlacement = document.createElement("button");
  private theme = choice<Theme>("theme", ["white", "paper", "dark"], "white");
  private outline = choice<OutlineMode>("outline", ["ruler", "outline", "hidden"], "ruler");
  private dock = choice<Dock>("dock", ["top", "bottom", "hidden"], "bottom");
  private paper = localStorage.getItem("justmd.paper") === "true";
  private glass = localStorage.getItem("justmd.glass") === "true";
  private sidebarWidth = numeric("sidebarWidth", 240, 180, 460);
  private readingWidth: number | "full" = localStorage.getItem("justmd.readingWidth") === "full" ? "full" : numeric("readingWidth", 760, 240, 2200);
  private showWords = localStorage.getItem("justmd.showWords") !== "false";
  private focusDock = localStorage.getItem("justmd.focusDock") === "true";
  private focusStatus = localStorage.getItem("justmd.focusStatus") === "true";
  private focusOutline = localStorage.getItem("justmd.focusOutline") === "true";
  private hasWorkspace = false;
  private sidebar = false;
  private hasDocument = false;
  private focused = false;
  private mode: Mode = "preview";
  private geometryFrame = 0;
  private widthTimer = 0;
  private resizeActive = false;

  constructor(private readonly actions: {
    outline: (mode: OutlineMode, shown: boolean) => void;
    format: (command: Formatting) => void;
    widthChanged: () => void;
  }) {
    this.toolbar.className = "format-toolbar";
    this.toolbar.setAttribute("role", "group");
    this.toolbar.setAttribute("aria-label", "编辑工具栏");
    for (const tool of formatting) {
      const control = document.createElement("button");
      control.type = "button";
      control.dataset.format = tool.id;
      if (["bold", "quote", "code"].includes(tool.id)) {
        const separator = document.createElement("span");
        separator.className = "format-separator";
        separator.setAttribute("aria-hidden", "true");
        this.toolbar.append(separator);
      }
      control.textContent = tool.label;
      control.title = tool.title;
      control.setAttribute("aria-label", tool.title);
      control.addEventListener("pointerdown", (event) => { if (event.pointerType === "mouse") event.preventDefault(); });
      const extra = ["ordered", "link", "undo", "redo"].includes(tool.id);
      control.addEventListener("click", () => {
        if (extra) this.closeMenus();
        actions.format(tool.id);
      });
      (extra ? this.extraFormatting : this.toolbar).append(control);
    }
    const placeDock = this.dockPlacement;
    placeDock.type = "button";
    placeDock.className = "dock-placement";
    placeDock.id = "dock-placement";
    placeDock.innerHTML = '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="4" y="4" width="16" height="16" rx="2"/><rect class="dock-glyph" x="7" y="7" width="10" height="3" rx="1" fill="currentColor" stroke="none"/></svg>';
    placeDock.onpointerdown = (event) => { if (event.pointerType === "mouse") event.preventDefault(); };
    placeDock.onclick = () => this.setDock(this.dock === "top" ? "bottom" : "top");
    this.bindChoices();
    this.bindFocus();
    this.bindResize(element("sidebar-resize"), "sidebar", 1);
    for (const handle of this.handles) this.bindResize(handle, "reading", handle.dataset.side === "left" ? -2 : 2);
    const observer = new ResizeObserver(() => this.geometry());
    for (const node of [this.region, this.sheet, this.topDock, this.bottomDock, element("notice-stack")]) observer.observe(node);
    this.render();
  }

  setWorkspace(): void {
    this.hasWorkspace = true;
    this.sidebar = true;
    this.render();
  }

  collapseWorkspace(): void {
    this.sidebar = false;
    this.render();
  }

  toggleWorkspace(): void {
    if (!this.hasWorkspace) return;
    this.sidebar = !this.sidebar;
    this.render();
  }

  setDocument(mode: Mode, visible: boolean): void {
    this.mode = mode;
    this.hasDocument = visible;
    if (!visible && this.focused) this.setFocus(false);
    else this.render();
  }

  setOutline(mode: OutlineMode): void {
    this.outline = mode;
    store("outline", mode);
    this.render();
  }

  documentWidth(): number {
    return this.sheet.offsetWidth;
  }

  closeMenus(): void {
    for (const details of document.querySelectorAll<HTMLDetailsElement>("details[open]")) details.open = false;
  }

  private bindChoices(): void {
    for (const button of document.querySelectorAll<HTMLButtonElement>("button[data-width]")) {
      button.addEventListener("click", () => this.setReadingWidth(button.dataset.width === "full" ? "full" : Number(button.dataset.width)));
    }
    for (const button of document.querySelectorAll<HTMLButtonElement>("button[data-theme]")) {
      button.addEventListener("click", () => {
        this.theme = button.dataset.theme as Theme;
        store("theme", this.theme);
        this.render();
      });
    }
    for (const button of document.querySelectorAll<HTMLButtonElement>("button[data-outline]")) {
      button.addEventListener("click", () => this.setOutline(button.dataset.outline as OutlineMode));
    }
    for (const button of document.querySelectorAll<HTMLButtonElement>("button[data-dock]")) {
      button.addEventListener("click", () => {
        this.setDock(button.dataset.dock as Dock);
      });
    }
    element<HTMLInputElement>("show-words").addEventListener("change", (event) => {
      this.showWords = (event.target as HTMLInputElement).checked;
      store("showWords", this.showWords);
      this.render();
    });
    for (const id of ["toggle-sidebar", "sidebar-shortcut"]) element(id).addEventListener("click", () => this.toggleWorkspace());
    element("toggle-paper").addEventListener("click", () => this.setPaper(!this.paper));
    element<HTMLInputElement>("paper-setting").addEventListener("change", (event) => this.setPaper((event.target as HTMLInputElement).checked));
    element<HTMLInputElement>("glass-setting").addEventListener("change", (event) => {
      this.glass = (event.target as HTMLInputElement).checked;
      store("glass", this.glass);
      this.render();
    });
    document.addEventListener("pointerdown", (event) => {
      const current = (event.target as Element).closest("details");
      for (const details of document.querySelectorAll<HTMLDetailsElement>("details[open]")) {
        if (details !== current) details.open = false;
      }
    });
  }

  private setDock(dock: Dock): void {
    this.dock = dock;
    store("dock", dock);
    this.render();
  }

  private bindFocus(): void {
    element("view-focus").addEventListener("click", () => this.setFocus(!this.focused));
    element("enter-focus").addEventListener("click", () => this.setFocus(!this.focused));
    element("exit-focus").addEventListener("click", () => this.setFocus(false));
    const options = {
      "focus-dock": (checked: boolean) => { this.focusDock = checked; store("focusDock", checked); },
      "focus-status": (checked: boolean) => { this.focusStatus = checked; store("focusStatus", checked); },
      "focus-outline": (checked: boolean) => { this.focusOutline = checked; store("focusOutline", checked); },
    };
    for (const [id, update] of Object.entries(options)) {
      element<HTMLInputElement>(id).addEventListener("change", (event) => { update((event.target as HTMLInputElement).checked); this.render(); });
    }
    document.addEventListener("pointermove", (event) => {
      if (!this.focused) return;
      const isMenu = event.target instanceof Element && event.target.closest("#title-bar details[open], #focus-controls");
      const peek = event.clientY <= 6 || (this.root.dataset.titlePeek === "true" && (event.clientY <= 40 || isMenu));
      if (this.root.dataset.titlePeek !== String(Boolean(peek))) this.root.dataset.titlePeek = String(Boolean(peek));
    }, { passive: true });
    document.addEventListener("keydown", (event) => {
      if (event.isComposing || document.querySelector("dialog[open], .table-menu:popover-open")) return;
      if (event.key === "F11" && this.hasDocument) {
        event.preventDefault();
        this.setFocus(!this.focused);
      } else if (event.key === "Escape") {
        if (this.focused) this.setFocus(false);
        else this.closeMenus();
      }
    });
  }

  private setFocus(value: boolean): void {
    this.focused = value;
    this.root.dataset.titlePeek = "false";
    this.closeMenus();
    this.render();
    element("reading-canvas").focus({ preventScroll: true });
  }

  private setPaper(value: boolean): void {
    this.paper = value;
    store("paper", value);
    this.render();
  }

  private setReadingWidth(width: number | "full"): void {
    this.readingWidth = width;
    store("readingWidth", width);
    this.render();
  }

  private availableWidth(): number {
    const style = getComputedStyle(this.canvas);
    return Math.max(1, this.canvas.clientWidth - parseFloat(style.paddingLeft) - parseFloat(style.paddingRight));
  }

  private maxSidebarWidth(): number {
    return Math.min(460, Math.max(180, innerWidth - 392));
  }

  private resize(target: ResizeTarget, width: number): void {
    if (target === "sidebar") {
      this.sidebarWidth = Math.round(Math.min(this.maxSidebarWidth(), Math.max(180, width)));
      this.root.style.setProperty("--sidebar-width", this.sidebarWidth + "px");
    } else {
      const available = this.availableWidth();
      const max = Math.max(1, Math.min(2200, Math.floor(available / 2) * 2));
      const min = Math.min(460, max);
      this.readingWidth = Math.max(min, Math.min(max, Math.round(width / 2) * 2));
      this.root.dataset.fullWidth = "false";
      this.root.style.setProperty("--reading-width", this.readingWidth + "px");
    }
    this.showWidth(target);
    this.geometry();
  }

  private showWidth(target: ResizeTarget): void {
    const width = target === "sidebar" ? this.drawer.offsetWidth : this.documentWidth();
    const limit = target === "reading" && width >= this.availableWidth() - 2;
    this.widthOutput.value = (target === "sidebar" ? "文档树 " : "") + width + " px" + (limit ? "（安全边界）" : "");
    this.widthOutput.hidden = false;
  }

  private rememberWidth(target: ResizeTarget): void {
    if (target === "sidebar") store("sidebarWidth", this.sidebarWidth);
    else {
      store("readingWidth", this.readingWidth);
      this.mark("width", String(this.readingWidth));
    }
  }

  private bindResize(handle: HTMLElement, target: ResizeTarget, scale: number): void {
    const measure = () => target === "sidebar" ? this.drawer.offsetWidth : this.documentWidth();
    let drag: { pointer: number; origin: number; width: number; current: number; moved: boolean } | undefined;
    let frame = 0;
    const update = () => {
      frame = 0;
      if (!drag) return;
      drag.moved ||= drag.current !== drag.origin;
      if (drag.moved) this.resize(target, drag.width + (drag.current - drag.origin) * scale);
    };
    const finish = (event: PointerEvent) => {
      if (drag?.pointer !== event.pointerId) return;
      cancelAnimationFrame(frame);
      if (event.type === "pointerup") drag.current = event.clientX;
      update();
      if (drag.moved) this.rememberWidth(target);
      drag = undefined;
      this.resizeActive = false;
      this.widthOutput.hidden = true;
      handle.removeAttribute("data-dragging");
      this.root.removeAttribute("data-resizing");
    };
    handle.addEventListener("pointerdown", (event) => {
      if (event.button !== 0 || this.resizeActive) return;
      event.preventDefault();
      handle.setPointerCapture(event.pointerId);
      clearTimeout(this.widthTimer);
      drag = { pointer: event.pointerId, origin: event.clientX, width: measure(), current: event.clientX, moved: false };
      this.resizeActive = true;
      handle.dataset.dragging = "";
      this.root.dataset.resizing = target;
      this.showWidth(target);
    });
    handle.addEventListener("pointermove", (event) => {
      if (drag?.pointer !== event.pointerId) return;
      drag.current = event.clientX;
      if (!frame) frame = requestAnimationFrame(update);
    });
    for (const name of ["pointerup", "pointercancel", "lostpointercapture"] as const) handle.addEventListener(name, finish);
    handle.addEventListener("keydown", (event) => {
      if (event.key !== "ArrowLeft" && event.key !== "ArrowRight") return;
      event.preventDefault();
      this.resize(target, measure() + (event.key === "ArrowRight" ? 10 : -10) * Math.sign(scale));
      this.rememberWidth(target);
      clearTimeout(this.widthTimer);
      this.widthTimer = window.setTimeout(() => { this.widthOutput.hidden = true; }, 750);
    });
  }

  private render(): void {
    const data = this.root.dataset;
    Object.assign(data, {
      theme: this.theme, paper: String(this.paper), glass: String(this.glass),
      focus: String(this.focused), hasDocument: String(this.hasDocument), fullWidth: String(this.readingWidth === "full"),
    });
    this.root.style.setProperty("--sidebar-width", this.sidebarWidth + "px");
    if (this.readingWidth !== "full") this.root.style.setProperty("--reading-width", this.readingWidth + "px");
    this.sheet.hidden = !this.hasDocument;
    const drawerOpen = this.sidebar && this.hasWorkspace && !this.focused;
    data.drawerOpen = String(drawerOpen);
    this.drawer.inert = !drawerOpen;
    element<HTMLButtonElement>("toggle-sidebar").disabled = !this.hasWorkspace;
    element("toggle-sidebar").setAttribute("aria-pressed", String(this.sidebar));
    element<HTMLButtonElement>("sidebar-shortcut").disabled = !this.hasWorkspace;
    element("sidebar-shortcut").setAttribute("aria-pressed", String(this.sidebar && !this.focused));
    element("toggle-paper").setAttribute("aria-pressed", String(this.paper));
    element("enter-focus").hidden = !this.hasDocument;
    element<HTMLButtonElement>("view-focus").disabled = !this.hasDocument;
    this.dockPlacement.hidden = this.focused;
    this.extraFormatting.hidden = !this.hasDocument || this.mode === "preview";
    element<HTMLInputElement>("show-words").checked = this.showWords;
    this.region.dataset.showWords = String(this.showWords || (this.focused && this.focusStatus));
    element("enter-focus").setAttribute("aria-pressed", String(this.focused));
    element("focus-edge").hidden = element("focus-controls").hidden = !this.focused;
    element<HTMLInputElement>("paper-setting").checked = this.paper;
    element<HTMLInputElement>("glass-setting").checked = this.glass;
    element<HTMLInputElement>("focus-dock").checked = this.focusDock;
    element<HTMLInputElement>("focus-status").checked = this.focusStatus;
    element<HTMLInputElement>("focus-outline").checked = this.focusOutline;
    this.mark("theme", this.theme);
    this.mark("outline", this.outline);
    this.mark("dock", this.dock);
    this.mark("width", String(this.readingWidth));
    const dock = !this.hasDocument || this.mode === "preview" ? "hidden" : this.focused ? (this.focusDock ? "bottom" : "hidden") : this.dock;
    this.dockPlacement.title = dock === "top" ? "切换为底部浮动工具栏" : "固定到顶部";
    this.dockPlacement.setAttribute("aria-label", this.dockPlacement.title);
    this.dockPlacement.querySelector(".dock-glyph")!.setAttribute("y", dock === "top" ? "14" : "7");
    this.topDock.hidden = dock !== "top";
    this.bottomDock.hidden = dock !== "bottom";
    if (dock !== "hidden") {
      const parent = dock === "top" ? this.topDock : this.bottomDock;
      if (this.toolbar.parentElement !== parent) parent.append(this.toolbar, this.dockPlacement);
    }
    this.status.hidden = this.focused && !this.focusStatus;
    this.actions.outline(this.outline, !this.focused || this.focusOutline);
    this.geometry();
  }

  private mark(group: string, selected: string): void {
    for (const chip of document.querySelectorAll<HTMLButtonElement>(`button[data-${group}]`)) {
      chip.setAttribute("aria-pressed", String(chip.dataset[group] === selected));
    }
  }

  private geometry(): void {
    if (this.geometryFrame) return;
    this.geometryFrame = requestAnimationFrame(() => {
      this.geometryFrame = 0;
      const region = this.region.getBoundingClientRect();
      this.region.style.setProperty("--canvas-scrollbar", (this.canvas.offsetWidth - this.canvas.clientWidth) + "px");
      const sheet = this.sheet.getBoundingClientRect();
      const toolbar = this.bottomDock.getBoundingClientRect();
      const inlineWidth = toolbar.left - region.left - 14;
      const statusWidth = element("status-capsule").offsetWidth;
      const inline = !this.bottomDock.hidden && inlineWidth - statusWidth - 16 >= 260;
      this.region.style.setProperty("--status-bottom", !this.bottomDock.hidden && !inline ? this.bottomDock.offsetHeight + 22 + "px" : "14px");
      this.region.style.setProperty("--status-right", inline ? region.width - inlineWidth + 20 + "px" : "10px");
      this.region.style.setProperty("--reading-bottom", !this.bottomDock.hidden && !inline ? this.bottomDock.offsetHeight + 70 + "px" : "76px");
      const column = this.sheet.querySelector<HTMLElement>(".document-column:not([hidden])");
      const innerGap = column ? parseFloat(getComputedStyle(column).paddingRight) : 0;
      const outlineSpace = this.hasDocument ? region.right - sheet.right + innerGap : 56;
      this.region.style.setProperty("--outline-gutter", Math.max(52, Math.min(184, outlineSpace)) + "px");
      const sidebarResize = element("sidebar-resize");
      sidebarResize.setAttribute("aria-valuemax", String(this.maxSidebarWidth()));
      sidebarResize.setAttribute("aria-valuenow", String(this.drawer.offsetWidth));
      for (const handle of this.handles) handle.setAttribute("aria-valuetext", this.documentWidth() + " px");
      this.actions.widthChanged();
    });
  }
}
