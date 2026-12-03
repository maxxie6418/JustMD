import { formatting, type Formatting } from "../editor/formatting";
import type { OutlineMode } from "./outline";

type Theme = "white" | "paper" | "dark";
type Dock = "top" | "bottom" | "hidden";
type Mode = "preview" | "instant" | "source";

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
  private readonly region = element("reader-region");
  private readonly canvas = element("reading-canvas");
  private readonly titleBar = element("title-bar");
  private readonly status = document.querySelector<HTMLElement>(".status-dock")!;
  private readonly tabs = element("document-tabs");
  private readonly topDock = element("top-dock");
  private readonly bottomDock = element("bottom-dock");
  private readonly widthOutput = element<HTMLOutputElement>("width-feedback");
  private readonly handles = [...document.querySelectorAll<HTMLElement>(".reading-resize")];
  private readonly toolbar = document.createElement("div");
  private theme = choice<Theme>("theme", ["white", "paper", "dark"], "white");
  private outline = choice<OutlineMode>("outline", ["ruler", "outline", "hidden"], "ruler");
  private dock = choice<Dock>("dock", ["top", "bottom", "hidden"], "bottom");
  private paper = localStorage.getItem("justmd.paper") === "true";
  private glass = localStorage.getItem("justmd.glass") === "true";
  private sidebarWidth = numeric("sidebarWidth", 240, 180, 460);
  private readingWidth: number | "full" = localStorage.getItem("justmd.readingWidth") === "full" ? "full" : numeric("readingWidth", 760, 240, 2200);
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
      if ("sourceOnly" in tool) control.dataset.sourceOnly = "true";
      control.textContent = tool.label;
      control.title = tool.title;
      control.setAttribute("aria-label", tool.title);
      control.addEventListener("pointerdown", (event) => { if (event.pointerType === "mouse") event.preventDefault(); });
      control.addEventListener("click", () => actions.format(tool.id));
      this.toolbar.append(control);
    }
    this.bindChoices();
    this.bindFocus();
    this.bindResize(element("sidebar-resize"), () => element("workspace-sidebar").clientWidth,
      (width) => this.setSidebarWidth(width), 1);
    for (const handle of this.handles) {
      this.bindResize(handle, () => this.sheet.offsetWidth - 48, (width) => this.setReadingWidth(width, true),
        handle.dataset.side === "left" ? -2 : 2);
    }
    const observer = new ResizeObserver(() => this.geometry());
    for (const node of [this.region, this.sheet, this.tabs, this.topDock, this.bottomDock, element("notice-stack")]) observer.observe(node);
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
    const column = this.sheet.querySelector<HTMLElement>(".document-column:not([hidden])");
    if (!column) return 0;
    const style = getComputedStyle(column);
    return Math.round(column.clientWidth - parseFloat(style.paddingLeft) - parseFloat(style.paddingRight));
  }

  closeMenus(): void {
    for (const details of document.querySelectorAll<HTMLDetailsElement>("details[open]")) details.open = false;
  }

  private bindChoices(): void {
    for (const button of document.querySelectorAll<HTMLButtonElement>("button[data-width]")) {
      button.addEventListener("click", () => this.setReadingWidth(button.dataset.width === "full" ? "full" : Number(button.dataset.width), false));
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
        this.dock = button.dataset.dock as Dock;
        store("dock", this.dock);
        this.render();
      });
    }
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

  private bindFocus(): void {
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
      const isMenu = (event.target as Element).closest("#title-bar details[open], #focus-controls");
      const peek = event.clientY <= 6 || (this.root.dataset.titlePeek === "true" && (event.clientY <= this.titleBar.offsetHeight || isMenu));
      if (this.root.dataset.titlePeek !== String(Boolean(peek))) this.root.dataset.titlePeek = String(Boolean(peek));
    }, { passive: true });
    document.addEventListener("keydown", (event) => {
      if (event.key !== "Escape" || event.isComposing || document.querySelector("dialog[open]")) return;
      if (this.focused) this.setFocus(false);
      else this.closeMenus();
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

  private setReadingWidth(width: number | "full", duringResize: boolean): void {
    if (typeof width === "number") {
      const style = getComputedStyle(this.canvas);
      const available = this.canvas.clientWidth - parseFloat(style.paddingLeft) - parseFloat(style.paddingRight) - 48;
      const cap = duringResize ? Math.max(240, Math.min(2200, Math.round(available))) : 2200;
      width = Math.min(cap, Math.max(240, Math.round(width)));
    }
    this.readingWidth = width;
    store("readingWidth", width);
    this.render();
    if (duringResize) this.showWidth("正文", this.documentWidth());
  }

  private setSidebarWidth(width: number): void {
    this.sidebarWidth = Math.min(460, Math.max(180, Math.round(width)));
    store("sidebarWidth", this.sidebarWidth);
    this.render();
    this.showWidth("侧栏", element("workspace-sidebar").offsetWidth);
  }

  private showWidth(label: string, width: number): void {
    this.widthOutput.value = label + " " + width + " px";
    this.widthOutput.hidden = false;
    clearTimeout(this.widthTimer);
    this.widthTimer = window.setTimeout(() => { this.widthOutput.hidden = true; }, 750);
  }

  private bindResize(handle: HTMLElement, measure: () => number, update: (width: number) => void, scale: number): void {
    let drag: { pointer: number; origin: number; width: number; next: number } | undefined;
    let frame = 0;
    const apply = () => {
      frame = 0;
      if (drag) update(drag.next);
    };
    handle.addEventListener("pointerdown", (event) => {
      if (event.button !== 0 || drag) return;
      event.preventDefault();
      const width = measure();
      handle.setPointerCapture(event.pointerId);
      drag = { pointer: event.pointerId, origin: event.clientX, width, next: width };
      handle.toggleAttribute("data-dragging", true);
    });
    handle.addEventListener("pointermove", (event) => {
      if (!drag || drag.pointer !== event.pointerId) return;
      drag.next = drag.width + (event.clientX - drag.origin) * scale;
      if (!frame) frame = requestAnimationFrame(apply);
    });
    handle.addEventListener("lostpointercapture", () => {
      if (frame) {
        cancelAnimationFrame(frame);
        apply();
      }
      drag = undefined;
      handle.removeAttribute("data-dragging");
    });
    handle.addEventListener("keydown", (event) => {
      if (event.key !== "ArrowLeft" && event.key !== "ArrowRight") return;
      event.preventDefault();
      update(measure() + (event.key === "ArrowRight" ? 10 : -10) * Math.sign(scale));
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
    element("document-sheet").hidden = element("reading-handles").hidden = !this.hasDocument;
    element("workspace-sidebar").hidden = this.focused || !this.sidebar || !this.hasWorkspace;
    element<HTMLButtonElement>("toggle-sidebar").disabled = !this.hasWorkspace;
    element("toggle-sidebar").setAttribute("aria-pressed", String(this.sidebar));
    element<HTMLButtonElement>("sidebar-shortcut").disabled = !this.hasWorkspace;
    element("sidebar-shortcut").setAttribute("aria-pressed", String(this.sidebar && !this.focused));
    element("toggle-paper").setAttribute("aria-pressed", String(this.paper));
    element("enter-focus").hidden = !this.hasDocument;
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
    this.toolbar.dataset.mode = this.mode;
    this.topDock.hidden = dock !== "top";
    this.bottomDock.hidden = dock !== "bottom";
    if (dock !== "hidden") {
      const parent = dock === "top" ? this.topDock : this.bottomDock;
      if (this.toolbar.parentElement !== parent) parent.append(this.toolbar);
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
      const sheet = this.sheet.getBoundingClientRect();
      const toolbar = this.bottomDock.getBoundingClientRect();
      const inlineWidth = toolbar.left - region.left - 13;
      const inline = !this.bottomDock.hidden && inlineWidth >= 375;
      this.region.style.setProperty("--reader-top", (this.tabs.offsetHeight + this.topDock.offsetHeight) + "px");
      this.region.style.setProperty("--status-bottom", !this.bottomDock.hidden && !inline ? this.bottomDock.offsetHeight + 22 + "px" : "13px");
      this.region.style.setProperty("--status-right", inline ? region.width - inlineWidth + "px" : "10px");
      this.region.style.setProperty("--reading-bottom", !this.bottomDock.hidden && !inline ? this.bottomDock.offsetHeight + 70 + "px" : "76px");
      this.handles[0].style.left = sheet.left - region.left + 7 + "px";
      this.handles[1].style.left = sheet.right - region.left - 7 + "px";
      element("sidebar-resize").setAttribute("aria-valuenow", String(this.sidebarWidth));
      for (const handle of this.handles) handle.setAttribute("aria-valuetext", this.documentWidth() + " px");
      this.actions.widthChanged();
    });
  }
}
