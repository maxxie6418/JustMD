import { bindAppearance } from "./appearance";
export { themeChanged } from "./appearance";
import { bindFileExportMenu } from "./file-export-menu";
import { formatting, type DockAction } from "../editor/formatting";
import type { OutlineMode } from "./outline";
import { desktopWidth, dockSpace, placeDock, readingMax, readingWidth, sidebarDefault, sidebarLimit, sidebarMax, sidebarMin } from "./workbench-layout";

type Dock = "top" | "bottom" | "hidden";
type Mode = "preview" | "instant" | "source";
type WidthPreset = "600" | "760" | "960" | "full";

const element = <T extends HTMLElement = HTMLElement>(id: string) => document.getElementById(id)! as T;
const svgNS = "http://www.w3.org/2000/svg";

function formatIcon(path: string): SVGSVGElement {
  const svg = document.createElementNS(svgNS, "svg");
  const line = document.createElementNS(svgNS, "path");
  svg.setAttribute("viewBox", "0 0 24 24");
  svg.setAttribute("aria-hidden", "true");
  svg.setAttribute("fill", "none");
  svg.setAttribute("stroke", "currentColor");
  svg.setAttribute("stroke-width", "1.8");
  svg.setAttribute("stroke-linecap", "round");
  svg.setAttribute("stroke-linejoin", "round");
  line.setAttribute("d", path);
  svg.append(line);
  return svg;
}

export function positionAnchoredPopover(panel: HTMLElement, anchor: HTMLElement): void {
  const rect = anchor.getBoundingClientRect();
  const gap = 4;
  const margin = 8;
  const below = rect.bottom + gap;
  const maxTop = innerHeight - panel.offsetHeight - margin;
  const top = below <= maxTop ? below : Math.max(margin, rect.top - panel.offsetHeight - gap);
  const left = Math.max(margin, Math.min(rect.left, innerWidth - panel.offsetWidth - margin));
  panel.style.top = top + "px";
  panel.style.left = left + "px";
}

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
  private readonly sidebarNode = element("workspace-sidebar");
  private readonly status = document.querySelector<HTMLElement>(".status-dock")!;
  private readonly topDock = element("top-dock");
  private readonly bottomDock = element("bottom-dock");
  private readonly topSlot = element("top-format-slot");
  private readonly bottomSlot = element("bottom-format-slot");
  private readonly widthOutput = element<HTMLOutputElement>("width-feedback");
  private readonly handles = [...document.querySelectorAll<HTMLElement>(".reading-resize")];
  private readonly toolbar = document.createElement("div");
  private readonly extraFormats = element("extra-edit-commands");
  private outline = choice<OutlineMode>("outline", ["ruler", "outline", "hidden"], "ruler");
  private dock = choice<Dock>("dock", ["top", "bottom", "hidden"], "bottom");
  private paper = localStorage.getItem("justmd.paper") === "true";
  private glass = localStorage.getItem("justmd.glass") === "true";
  private sidebarWidth = numeric("sidebarWidth", sidebarDefault, sidebarMin, sidebarMax);
  private readingWidth: number | "full" = localStorage.getItem("justmd.readingWidth") === "full" ? "full" : numeric("readingWidth", 760, 240, readingMax);
  private readingPreset = choice<WidthPreset>("readingWidthPreset", ["600", "760", "960", "full"],
    this.readingWidth === "full" || [600, 760, 960].includes(this.readingWidth) ? String(this.readingWidth) as WidthPreset : "760");
  private showStatus = localStorage.getItem("justmd.showStatus") !== "false";
  private focusDock = localStorage.getItem("justmd.focusDock") === "true";
  private focusStatus = localStorage.getItem("justmd.focusStatus") === "true";
  private focusOutline = localStorage.getItem("justmd.focusOutline") === "true";
  private hasWorkspace = false;
  private sidebar = false;
  private narrowSidebar = false;
  private hasDocument = false;
  private focused = false;
  private mode: Mode = "preview";
  private geometryFrame = 0;
  private widthTimer = 0;
  private focusTimer = 0;
  private focusReadingBottom = "";

  constructor(private readonly actions: {
    outline: (mode: OutlineMode, shown: boolean) => void;
    startEditing: () => void;
    format: (command: DockAction, trigger: HTMLButtonElement) => void;
    widthChanged: () => void;
  }) {
    this.toolbar.className = "format-toolbar";
    this.toolbar.setAttribute("role", "group");
    this.toolbar.setAttribute("aria-label", "编辑工具栏");
    const commands = document.createElement("div");
    commands.className = "format-commands";
    for (const tool of formatting) {
      const control = document.createElement("button");
      control.type = "button";
      control.dataset.format = tool.id;
      const secondary = "secondary" in tool;
      if (tool.id === "code" || tool.id === "quote" || tool.id === "mermaid") {
        const divider = document.createElement("span");
        divider.className = "format-divider";
        divider.setAttribute("aria-hidden", "true");
        commands.append(divider);
      }
      control.append(formatIcon(tool.icon));
      if (secondary) control.append(tool.title);
      control.title = tool.title;
      control.setAttribute("aria-label", tool.title);
      if (tool.id === "emoji") {
        control.setAttribute("aria-haspopup", "dialog");
        control.setAttribute("aria-controls", "emoji-picker");
        control.setAttribute("aria-expanded", "false");
      }
      control.addEventListener("pointerdown", (event) => { if (event.pointerType === "mouse") event.preventDefault(); });
      control.addEventListener("click", () => {
        if (secondary) this.closeMenus();
        actions.format(tool.id, control);
      });
      (secondary ? element("extra-edit-actions") : commands).append(control);
    }
    this.toolbar.append(commands);
    for (const [id, dock] of [["dock-to-top", "top"], ["dock-to-bottom", "bottom"]] as const) {
      const button = element(id);
      button.addEventListener("pointerdown", (event) => { if (event.pointerType === "mouse") event.preventDefault(); });
      button.addEventListener("click", () => this.setDock(dock));
    }
    bindFileExportMenu(element<HTMLDetailsElement>("file-menu"));
    bindAppearance(() => this.closeMenus());
    this.bindChoices();
    this.bindFocus();
    this.bindResize(element("sidebar-resize"), () => this.sidebarNode.offsetWidth,
      (width) => this.setSidebarWidth(width), 1, (width) => `文档树 ${width} px`);
    for (const handle of this.handles) {
      this.bindResize(handle, () => this.documentWidth(), (width) => this.setReadingWidth(width, true),
        handle.dataset.side === "left" ? -2 : 2, (width) => `${width} px`);
      const restore = () => this.setReadingWidth(this.readingPreset === "full" ? "full" : Number(this.readingPreset), false);
      handle.addEventListener("dblclick", restore);
      handle.addEventListener("keydown", (event) => {
        if (event.key === "Enter") restore();
      });
    }
    const observer = new ResizeObserver(() => this.geometry());
    for (const node of [this.region, this.sheet, this.topDock, this.bottomDock, element("status-capsule")]) observer.observe(node);
    matchMedia(`(min-width: ${desktopWidth}px)`).addEventListener("change", () => this.render());
    this.render();
  }

  setWorkspace(): void {
    this.hasWorkspace = true;
    this.sidebar = true;
    this.narrowSidebar = innerWidth < desktopWidth;
    if (this.focused) this.setFocus(false);
    else this.render();
  }

  collapseWorkspace(): void {
    this.sidebar = false;
    this.narrowSidebar = false;
    this.render();
  }

  collapseNarrowWorkspace(): void {
    if (innerWidth >= desktopWidth || !this.narrowSidebar) return;
    this.narrowSidebar = false;
    this.render();
  }

  toggleWorkspace(): void {
    if (this.focused) {
      if (innerWidth < desktopWidth) this.narrowSidebar = true;
      else this.sidebar = true;
      this.setFocus(false);
      return;
    }
    if (innerWidth < desktopWidth) this.narrowSidebar = !this.narrowSidebar;
    else this.sidebar = !this.sidebar;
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
    for (const details of document.querySelectorAll<HTMLDetailsElement>("#title-bar details[open], #focus-controls details[open]")) details.open = false;
    for (const menu of document.querySelectorAll<HTMLElement>(":popover-open")) menu.hidePopover();
  }

  private bindChoices(): void {
    for (const button of document.querySelectorAll<HTMLButtonElement>("button[data-width]")) {
      button.addEventListener("click", () => {
        const preset = button.dataset.width as WidthPreset;
        this.readingPreset = preset;
        store("readingWidthPreset", preset);
        this.setReadingWidth(preset === "full" ? "full" : Number(preset), false);
      });
    }
    element("close-preferences").addEventListener("click", () => {
      const settings = element<HTMLDetailsElement>("settings-menu");
      settings.open = false;
      settings.querySelector("summary")?.focus({ preventScroll: true });
    });
    const outlineSelect = element<HTMLSelectElement>("view-outline");
    outlineSelect.addEventListener("change", () => this.setOutline(outlineSelect.value as OutlineMode));
    const dockSelect = element<HTMLSelectElement>("view-dock");
    dockSelect.addEventListener("change", () => this.setDock(dockSelect.value as Dock));
    for (const id of ["toggle-sidebar", "sidebar-shortcut"]) element(id).addEventListener("click", () => this.toggleWorkspace());
    element("toggle-paper").addEventListener("click", () => this.setPaper(!this.paper));
    element("toggle-status").addEventListener("click", () => {
      this.showStatus = !this.showStatus;
      store("showStatus", this.showStatus);
      this.render();
    });
    element<HTMLInputElement>("glass-setting").addEventListener("change", (event) => {
      this.glass = (event.target as HTMLInputElement).checked;
      store("glass", this.glass);
      this.render();
    });
    document.addEventListener("pointerdown", (event) => {
      for (const details of document.querySelectorAll<HTMLDetailsElement>("#title-bar details[open], #focus-controls details[open]")) {
        if (!details.contains(event.target as Node)) details.open = false;
      }
    });
  }

  private bindFocus(): void {
    element("enter-focus").addEventListener("click", () => this.setFocus(!this.focused));
    element("view-focus").addEventListener("click", () => this.setFocus(true));
    element("exit-focus").addEventListener("click", () => this.setFocus(false));
    const options = {
      "focus-dock": (checked: boolean) => {
        this.focusDock = checked;
        store("focusDock", checked);
        if (checked && this.mode === "preview") this.actions.startEditing();
      },
      "focus-status": (checked: boolean) => { this.focusStatus = checked; store("focusStatus", checked); },
      "focus-outline": (checked: boolean) => { this.focusOutline = checked; store("focusOutline", checked); },
    };
    for (const [id, update] of Object.entries(options)) {
      element<HTMLInputElement>(id).addEventListener("change", (event) => { update((event.target as HTMLInputElement).checked); this.render(); });
    }
    document.addEventListener("pointermove", (event) => {
      if (!this.focused) return;
      const isMenu = (event.target as Element).closest("#title-bar details[open], #focus-controls");
      if (event.clientY <= 12 || (this.root.dataset.titlePeek === "true" && (event.clientY <= this.titleBar.offsetHeight || isMenu))) {
        clearTimeout(this.focusTimer);
        this.focusTimer = 0;
        this.root.dataset.titlePeek = "true";
      } else if (this.root.dataset.titlePeek === "true" && !this.focusTimer) {
        this.focusTimer = window.setTimeout(() => {
          this.focusTimer = 0;
          if (!this.titleBar.querySelector("details[open]")) this.root.dataset.titlePeek = "false";
        }, 220);
      }
    }, { passive: true });
    document.addEventListener("click", (event) => {
      if (this.focused && !(event.target as Element).closest("#title-bar, #focus-controls")) this.root.dataset.titlePeek = "false";
    });
    document.addEventListener("keydown", (event) => {
      if (event.key !== "Escape" || event.isComposing || document.querySelector("dialog[open], :popover-open")) return;
      if (this.focused) this.setFocus(false);
      else this.closeMenus();
    });
  }

  private setFocus(value: boolean): void {
    clearTimeout(this.focusTimer);
    this.focusTimer = 0;
    this.focusReadingBottom = value ? this.region.style.getPropertyValue("--reading-bottom") : "";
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

  private setDock(value: Dock): void {
    this.closeMenus();
    this.dock = value;
    store("dock", value);
    this.render();
  }

  private setReadingWidth(width: number | "full", duringResize: boolean): void {
    if (typeof width === "number") width = readingWidth(width, duringResize ? this.canvasContentWidth() : undefined);
    this.readingWidth = width;
    store("readingWidth", width);
    this.render();
    if (duringResize) {
      const current = this.documentWidth();
      const maximum = Math.min(readingMax, Math.round(this.canvasContentWidth()));
      this.showWidth(`${current} px${current >= maximum - 2 ? "（安全边界）" : ""}`);
    }
  }

  private setSidebarWidth(width: number): void {
    const limit = this.sidebarLimit();
    this.sidebarWidth = Math.min(limit, Math.max(sidebarMin, Math.round(width)));
    store("sidebarWidth", this.sidebarWidth);
    this.render();
    this.showWidth(`文档树 ${this.sidebarWidth} px${Math.round(width) > limit ? "（已到上限）" : ""}`);
  }

  private sidebarLimit(): number {
    return sidebarLimit(innerWidth, this.hasDocument ? this.sheet.getBoundingClientRect().left : undefined);
  }

  private canvasContentWidth(): number {
    const style = getComputedStyle(this.canvas);
    return this.canvas.clientWidth - parseFloat(style.paddingLeft) - parseFloat(style.paddingRight);
  }

  private showWidth(value: string): void {
    this.widthOutput.value = value;
    this.widthOutput.hidden = false;
    clearTimeout(this.widthTimer);
    if (!this.root.hasAttribute("data-workbench-resizing")) {
      this.widthTimer = window.setTimeout(() => { this.widthOutput.hidden = true; }, 750);
    }
  }

  private bindResize(
    handle: HTMLElement,
    measure: () => number,
    update: (width: number) => void,
    scale: number,
    widthLabel: (width: number) => string,
  ): void {
    let listening = false;
    handle.addEventListener("pointerdown", (event) => {
      if (event.button !== 0 || !event.isPrimary || listening) return;
      event.preventDefault();
      listening = true;
      const listeners = new AbortController();
      const options = { capture: true, signal: listeners.signal };
      const pointer = event.pointerId;
      const origin = event.clientX;
      const width = measure();
      let applied = width;
      let next = width;
      let frame = 0;
      const apply = () => {
        frame = 0;
        if (applied === next) return;
        applied = next;
        update(next);
      };
      const finish = () => {
        listeners.abort();
        if (frame) {
          cancelAnimationFrame(frame);
          apply();
        }
        if (handle.hasPointerCapture(pointer)) handle.releasePointerCapture(pointer);
        handle.removeAttribute("data-dragging");
        this.root.removeAttribute("data-workbench-resizing");
        this.widthOutput.hidden = true;
        listening = false;
      };
      const endPointer = (ended: PointerEvent) => { if (ended.pointerId === pointer) finish(); };
      document.addEventListener("pointermove", (move) => {
        if (move.pointerId !== pointer) return;
        if (move.pointerType === "mouse" && !(move.buttons & 1)) {
          finish();
          return;
        }
        next = width + (move.clientX - origin) * scale;
        if (!frame) frame = requestAnimationFrame(apply);
      }, options);
      document.addEventListener("pointerup", endPointer, options);
      document.addEventListener("pointercancel", endPointer, options);
      handle.addEventListener("lostpointercapture", endPointer, options);
      window.addEventListener("blur", finish, options);
      handle.setPointerCapture(pointer);
      handle.setAttribute("data-dragging", "");
      this.root.setAttribute("data-workbench-resizing", "");
      this.showWidth(widthLabel(width));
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
      paper: String(this.paper), glass: String(this.glass),
      focus: String(this.focused), hasDocument: String(this.hasDocument), fullWidth: String(this.readingWidth === "full"),
    });
    if (this.readingWidth !== "full") this.root.style.setProperty("--reading-width", this.readingWidth + "px");
    element("document-sheet").hidden = element("reading-handles").hidden = !this.hasDocument;
    const desktop = innerWidth >= desktopWidth;
    const sidebarOpen = !this.focused && (desktop ? this.sidebar : this.narrowSidebar);
    data.hasWorkspace = String(this.hasWorkspace);
    data.sidebarOpen = String(sidebarOpen);
    this.sidebarNode.inert = !sidebarOpen;
    const sidebarLabel = sidebarOpen ? "收起文档树" : "展开文档树";
    const sidebarShortcut = element("sidebar-shortcut");
    sidebarShortcut.title = sidebarLabel;
    sidebarShortcut.setAttribute("aria-label", sidebarLabel);
    sidebarShortcut.setAttribute("aria-expanded", String(sidebarOpen));
    element("toggle-sidebar").setAttribute("aria-expanded", String(sidebarOpen));
    element("view-sidebar-state").textContent = sidebarOpen ? "显示中" : "已隐藏";
    element("toggle-paper").setAttribute("aria-pressed", String(this.paper));
    element("view-paper-state").textContent = this.paper ? "开启" : "关闭";
    element("enter-focus").hidden = !this.hasDocument;
    element("view-focus").hidden = !this.hasDocument;
    element("setting-body-layout").hidden = !this.hasDocument;
    element("enter-focus").setAttribute("aria-pressed", String(this.focused));
    element("focus-edge").hidden = element("focus-controls").hidden = !this.focused;
    element<HTMLInputElement>("glass-setting").checked = this.glass;
    element<HTMLInputElement>("focus-dock").checked = this.focusDock;
    element<HTMLInputElement>("focus-status").checked = this.focusStatus;
    element<HTMLInputElement>("focus-outline").checked = this.focusOutline;
    element<HTMLSelectElement>("view-outline").value = this.outline;
    element<HTMLSelectElement>("view-dock").value = this.dock;
    element("toggle-status").setAttribute("aria-pressed", String(this.showStatus));
    element("view-status-state").textContent = this.showStatus ? "显示中" : "已隐藏";
    data.showStatusCapsule = String(this.showStatus || this.focused);
    this.mark("width", this.readingPreset);
    this.extraFormats.hidden = !this.hasDocument || this.mode === "preview";
    const dock = !this.hasDocument || this.mode === "preview" ? "hidden" : this.focused ? (this.focusDock ? "bottom" : "hidden") : this.dock;
    this.region.toggleAttribute("data-reserve-top", this.hasDocument && this.dock === "top");
    this.toolbar.dataset.mode = this.mode;
    this.topDock.hidden = dock !== "top";
    this.bottomDock.hidden = dock !== "bottom";
    element("dock-to-top").hidden = this.focused;
    element("body-layout-source-hint").hidden = this.mode !== "source";
    if (!this.hasDocument) element("body-layout-panel").hidePopover();
    if (dock !== "hidden") {
      const parent = dock === "top" ? this.topSlot : this.bottomSlot;
      if (this.toolbar.parentElement !== parent) parent.append(this.toolbar);
    }
    this.status.hidden = this.focused && !this.focusStatus;
    const outlineMode = this.focused && this.focusOutline && this.outline === "hidden" ? "ruler" : this.outline;
    this.actions.outline(outlineMode, !this.focused || this.focusOutline);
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
      const open = this.root.dataset.sidebarOpen === "true";
      const desktop = innerWidth >= desktopWidth;
      const drawerWidth = desktop ? Math.min(this.sidebarWidth, sidebarLimit(innerWidth, this.hasDocument ? sheet.left : undefined)) : sidebarDefault;
      this.region.parentElement!.style.setProperty("--drawer-effective", `${drawerWidth}px`);
      const sidebarSpace = open && desktop ? drawerWidth : 0;
      const canvasStyle = getComputedStyle(this.canvas);
      const space = dockSpace(region.width, sidebarSpace, element("status-capsule").offsetWidth, this.canvas.clientWidth,
        parseFloat(canvasStyle.paddingLeft), parseFloat(canvasStyle.paddingRight), this.canvas.clientLeft);
      this.region.style.setProperty("--dock-width", space.width + "px");
      const placement = placeDock(space, this.bottomDock.offsetWidth, this.bottomDock.offsetHeight, !this.bottomDock.hidden);
      this.region.style.setProperty("--dock-center", placement.dockCenter + "px");
      this.region.style.setProperty("--status-left", space.statusLeft + "px");
      this.region.style.setProperty("--notice-lift", placement.noticeLift + "px");
      this.region.style.setProperty("--status-right", placement.statusRight + "px");
      this.region.style.setProperty("--reading-bottom", this.focusReadingBottom || placement.readingBottom + "px");
      this.handles[0].style.left = sheet.left - region.left + "px";
      this.handles[1].style.left = sheet.right - region.left + "px";
      element("sidebar-resize").setAttribute("aria-valuenow", String(this.sidebarWidth));
      for (const handle of this.handles) handle.setAttribute("aria-valuetext", this.documentWidth() + " px");
      element<HTMLOutputElement>("view-width").value = (this.readingWidth === "full" ? "铺满 " : "") + this.documentWidth() + " px";
      this.actions.widthChanged();
    });
  }
}
