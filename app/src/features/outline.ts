import type { PreviewLayout } from "../bridge/documents";

export type Anchor = PreviewLayout["anchors"][number];
export type OutlineMode = "ruler" | "outline" | "hidden";
const rowHeight = 21;

export class OutlineRail {
  private readonly root = document.querySelector<HTMLElement>("#outline")!;
  private readonly list = document.querySelector<HTMLElement>("#outline-list")!;
  private readonly tooltip = document.querySelector<HTMLElement>("#outline-tooltip")!;
  private readonly pin = document.querySelector<HTMLButtonElement>("#pin-outline")!;
  private anchors: Anchor[] = [];
  private mode: OutlineMode = "ruler";
  private shown = true;
  private peek = false;
  private active = -1;
  private start = -1;
  private end = -1;
  private gesture: { y: number; moved: boolean; index: number } | undefined;
  private suppressClick = false;

  constructor(private readonly jump: (anchor: Anchor) => void, setMode: (mode: OutlineMode) => void) {
    this.pin.addEventListener("click", () => setMode(this.mode === "outline" ? "ruler" : "outline"));
    this.list.addEventListener("scroll", () => this.render(), { passive: true });
    this.root.addEventListener("pointerleave", () => {
      this.clearHover();
      if (!this.gesture && this.peek) {
        this.peek = false;
        this.update();
      }
    });
    this.list.addEventListener("pointerdown", (event) => {
      if (event.button !== 0) return;
      this.suppressClick = false;
      this.gesture = { y: event.clientY, moved: false, index: -1 };
    });
    this.list.addEventListener("pointermove", (event) => this.onMove(event));
    window.addEventListener("pointerup", () => { this.gesture = undefined; });
    this.list.addEventListener("pointercancel", () => { this.gesture = undefined; });
    this.list.addEventListener("click", (event) => {
      if (this.suppressClick) { this.suppressClick = false; return; }
      const row = (event.target as Element).closest<HTMLElement>("[data-anchor]");
      if (!row) return;
      const anchor = this.anchors[Number(row.dataset.anchor)];
      if (!anchor) return;
      this.jump(anchor);
      if (this.mode === "ruler") {
        this.peek = true;
        this.update();
      }
    });
    new ResizeObserver(() => this.render()).observe(this.list);
  }

  setAnchors(anchors: Anchor[], reset = false): void {
    this.anchors = anchors;
    if (reset) {
      this.active = -1;
      this.peek = false;
      this.list.scrollTop = 0;
    }
    this.start = this.end = -1;
    this.update();
  }

  setVisibility(mode: OutlineMode, shown: boolean): void {
    if (this.mode !== mode || shown !== this.shown) this.peek = false;
    this.mode = mode;
    this.shown = shown;
    this.update();
  }

  showLine(line: number): void {
    let low = 0;
    let high = this.anchors.length;
    while (low < high) {
      const middle = (low + high) >>> 1;
      if (this.anchors[middle].line <= line) low = middle + 1;
      else high = middle;
    }
    const next = low - 1;
    if (next === this.active) return;
    this.active = next;
    this.markActive();
  }

  private update(): void {
    const expanded = this.mode === "outline" || this.peek;
    this.root.hidden = !this.shown || this.mode === "hidden" || !this.anchors.length;
    this.root.dataset.expanded = String(expanded);
    this.pin.setAttribute("aria-pressed", String(this.mode === "outline"));
    this.pin.title = this.mode === "outline" ? "自动收起为刻度尺" : "固定大纲";
    this.pin.setAttribute("aria-label", this.pin.title);
    document.querySelector<HTMLElement>("#outline-count")!.textContent = String(this.anchors.length);
    this.clearHover();
    this.render();
  }

  private render(): void {
    if (this.root.hidden) return;
    const scroll = this.list.scrollTop;
    const first = Math.max(0, Math.floor(scroll / rowHeight) - 6);
    const last = Math.min(this.anchors.length, first + Math.ceil(this.list.clientHeight / rowHeight) + 15);
    if (first === this.start && last === this.end) return;
    this.start = first;
    this.end = last;
    const fragment = document.createDocumentFragment();
    fragment.append(spacer(first));
    for (let index = first; index < last; index++) {
      const anchor = this.anchors[index];
      const button = document.createElement("button");
      button.type = "button";
      button.className = "outline-row";
      button.dataset.anchor = String(index);
      button.setAttribute("aria-label", anchor.title);
      button.style.setProperty("--tick-width", (anchor.level === 1 ? 12 : anchor.level === 2 ? 8 : 5) + "px");
      const title = document.createElement("span");
      title.className = "outline-label";
      title.textContent = anchor.title;
      title.style.paddingInlineStart = Math.min(anchor.level - 1, 4) * 5 + "px";
      const tick = document.createElement("span");
      tick.className = "tick";
      button.append(title, tick);
      fragment.append(button);
    }
    fragment.append(spacer(this.anchors.length - last));
    this.list.replaceChildren(fragment);
    this.list.scrollTop = scroll;
    this.markActive();
  }

  private onMove(event: PointerEvent): void {
    const gesture = this.gesture;
    if (gesture && (event.buttons & 1) && (gesture.moved || Math.abs(event.clientY - gesture.y) >= 4)) {
      if (!gesture.moved) this.list.setPointerCapture(event.pointerId);
      gesture.moved = this.suppressClick = true;
      this.clearHover();
      const rect = this.list.getBoundingClientRect();
      if (event.clientY < rect.top + 5) this.list.scrollTop -= rowHeight;
      else if (event.clientY > rect.bottom - 5) this.list.scrollTop += rowHeight;
      const y = Math.min(rect.height - 1, Math.max(0, event.clientY - rect.top));
      const index = Math.floor((y + this.list.scrollTop) / rowHeight);
      if (index !== gesture.index && this.anchors[index]) {
        gesture.index = index;
        this.jump(this.anchors[index]);
      }
      return;
    }
    if (this.mode !== "ruler" || this.peek) return;
    const row = (event.target as Element).closest<HTMLElement>("[data-anchor]");
    const index = Number(row?.dataset.anchor);
    if (!row || !this.anchors[index]) { this.clearHover(); return; }
    for (const item of this.list.querySelectorAll<HTMLElement>("[data-anchor]")) {
      const distance = Math.abs(Number(item.dataset.anchor) - index);
      if (distance === 1 || distance === 2) item.dataset.near = String(distance);
      else item.removeAttribute("data-near");
    }
    this.tooltip.textContent = this.anchors[index].title;
    this.tooltip.style.top = row.getBoundingClientRect().top - this.root.getBoundingClientRect().top + 3 + "px";
    this.tooltip.toggleAttribute("data-visible", true);
  }

  private clearHover(): void {
    this.tooltip.removeAttribute("data-visible");
    for (const row of this.list.querySelectorAll("[data-near]")) row.removeAttribute("data-near");
  }

  private markActive(): void {
    this.list.querySelector("[aria-current]")?.removeAttribute("aria-current");
    this.list.querySelector(`[data-anchor="${this.active}"]`)?.setAttribute("aria-current", "location");
  }
}

function spacer(rows: number): HTMLElement {
  const element = document.createElement("div");
  element.style.height = rows * rowHeight + "px";
  element.setAttribute("aria-hidden", "true");
  return element;
}
