export interface MountedSection {
  destroy(): void;
  pinned?(): boolean;
}

export interface ReadingAnchor {
  line: number;
  offset: number;
}

export type ReadingBlock = { element: HTMLElement; line: number };

type Attach = (element: HTMLElement) => MountedSection;

interface Slot {
  element: HTMLElement;
  near: boolean;
  forced: boolean;
  preparing?: boolean;
  height?: number;
  measuredWidth?: number;
  job?: Promise<MountedSection | undefined>;
  mounted?: MountedSection;
}

const overscan = 440;

export class ViewportSections {
  private readonly slots: Slot[];
  private readonly intersection: IntersectionObserver;
  private readonly resize: ResizeObserver;
  private width = 0;
  private running = false;

  constructor(
    private readonly root: HTMLElement,
    private readonly canvas: HTMLElement,
    count: number,
    className: string,
    private readonly estimate: (index: number, width: number) => number,
    private readonly load: (index: number) => Promise<Attach>,
  ) {
    const fragment = document.createDocumentFragment();
    this.slots = Array.from({ length: count }, (_, index) => {
      const element = document.createElement("section");
      element.className = className;
      element.dataset.chunk = String(index);
      fragment.append(element);
      return { element, near: false, forced: false };
    });
    root.replaceChildren(fragment);
    this.intersection = new IntersectionObserver((entries) => {
      if (!this.running) return;
      for (const entry of entries) {
        const index = Number((entry.target as HTMLElement).dataset.chunk);
        this.slots[index].near = entry.isIntersecting;
        if (entry.isIntersecting) void this.ensure(index, false);
        else this.release(index);
      }
    }, { root: canvas, rootMargin: `${overscan}px 0px` });
    this.resize = new ResizeObserver(() => requestAnimationFrame(() => {
      if (this.running) this.updateWidth();
    }));
    this.resume();
  }

  element(index: number): HTMLElement {
    return this.slots[index].element;
  }

  visibleIndex(): number { return this.indexAt(this.canvas.getBoundingClientRect().top); }
  lastVisibleIndex(): number { return this.indexAt(this.canvas.getBoundingClientRect().bottom - 1); }

  private indexAt(y: number): number {
    let first = 0;
    let last = this.slots.length - 1;
    while (first < last) {
      const middle = (first + last) >> 1;
      if (this.element(middle).getBoundingClientRect().bottom <= y) first = middle + 1;
      else last = middle;
    }
    return first;
  }

  endVisible(): boolean {
    return !!this.slots.at(-1)?.mounted && this.atBottom();
  }

  readingAnchor(blocks: ReadingBlock[]): ReadingAnchor | undefined {
    if (!this.canvas.scrollTop) return undefined;
    const top = this.canvas.getBoundingClientRect().top;
    for (const { element, line } of blocks) {
      const rect = element.getBoundingClientRect();
      if (rect.height && rect.bottom > top) return { line, offset: rect.top - top };
    }
  }

  restoreAnchor(blocks: ReadingBlock[], anchor: ReadingAnchor): boolean {
    const block = blocks.find(({ line }) => line === anchor.line);
    if (!block) return false;
    const top = block.element.getBoundingClientRect().top - this.canvas.getBoundingClientRect().top;
    this.canvas.scrollTop += top - anchor.offset;
    return true;
  }

  remeasureText(): void {
    const anchor = this.running && !this.root.hidden && this.canvas.scrollTop > 0 && this.slots.length
      ? this.element(this.visibleIndex()) : undefined;
    const top = anchor?.getBoundingClientRect().top;
    const atEnd = this.endVisible();
    for (const [index, slot] of this.slots.entries()) {
      slot.height = undefined;
      slot.measuredWidth = undefined;
      if (!slot.mounted) this.reserve(index);
    }
    if (atEnd) this.canvas.scrollTop = this.canvas.scrollHeight;
    else if (anchor && top !== undefined) this.canvas.scrollTop += anchor.getBoundingClientRect().top - top;
  }

  async scrollTo(index: number, fraction: number, atEnd: boolean): Promise<MountedSection | undefined> {
    const mounted = await this.ensure(index);
    if (!this.running || this.root.hidden) return undefined;
    if (atEnd) {
      this.canvas.scrollTop = this.canvas.scrollHeight;
    } else {
      const rect = this.element(index).getBoundingClientRect();
      this.canvas.scrollTop += rect.top - this.canvas.getBoundingClientRect().top + fraction * rect.height - 24;
    }
    return mounted;
  }

  async prepare(index: number, last: number, ready: (section: HTMLElement) => Promise<void>): Promise<() => void> {
    const slots = this.slots.slice(index, Math.max(index, last) + 1);
    this.resume();
    for (const slot of slots) slot.preparing = true;
    const release = () => {
      for (const [offset, slot] of slots.entries()) {
        slot.preparing = false;
        this.release(index + offset);
      }
    };
    try {
      await Promise.all(slots.map(async (slot, offset) => {
        if (!await this.ensure(index + offset)) throw new Error("暂时无法加载目标视图。");
        await ready(slot.element);
      }));
      return release;
    } catch (error) {
      release();
      throw error;
    }
  }

  ensure(index: number, force = true): Promise<MountedSection | undefined> {
    const slot = this.slots[index];
    if (!slot || !this.running) return Promise.resolve(undefined);
    slot.forced ||= force;
    if (force) requestAnimationFrame(() => {
      if (!slot.job) {
        slot.forced = false;
        this.release(index);
      }
    });
    if (slot.mounted) return Promise.resolve(slot.mounted);
    if (slot.job) return slot.job;

    const job = this.load(index).then((attach) => {
      if (!this.running || (!slot.near && !slot.forced)) return undefined;
      const atBottom = !this.root.hidden && this.atBottom();
      slot.element.replaceChildren();
      slot.mounted = attach(slot.element);
      slot.element.style.removeProperty("min-height");
      if (atBottom) this.canvas.scrollTop = this.canvas.scrollHeight;
      return slot.mounted;
    }).catch(() => {
      if (!this.running || (!slot.near && !slot.forced)) return undefined;
      const retry = document.createElement("button");
      retry.type = "button";
      retry.textContent = "此段加载失败，重试";
      retry.addEventListener("click", () => void this.ensure(index), { once: true });
      slot.element.replaceChildren(retry);
      return undefined;
    }).finally(() => {
      slot.job = undefined;
      requestAnimationFrame(() => {
        slot.forced = false;
        this.release(index);
      });
    });
    slot.job = job;
    return job;
  }

  release(index: number): void {
    const slot = this.slots[index];
    if (slot.near || slot.forced || slot.preparing || slot.mounted?.pinned?.() || this.inBuffer(slot)) return;
    this.unmount(index);
  }

  suspend(): void {
    this.running = false;
    this.intersection.disconnect();
    this.resize.disconnect();
    for (const [index, slot] of this.slots.entries()) {
      slot.near = slot.forced = slot.preparing = false;
      this.unmount(index);
    }
  }

  resume(): void {
    if (this.running) return;
    this.running = true;
    this.updateWidth();
    this.resize.observe(this.root);
    for (const slot of this.slots) this.intersection.observe(slot.element);
  }

  private atBottom(): boolean {
    const { scrollHeight, scrollTop, clientHeight } = this.canvas;
    return scrollTop > 0 && scrollHeight - scrollTop - clientHeight <= 2;
  }

  private inBuffer(slot: Slot): boolean {
    if (!this.running || this.root.hidden) return false;
    const viewport = this.canvas.getBoundingClientRect();
    const rect = slot.element.getBoundingClientRect();
    return rect.bottom > viewport.top - overscan && rect.top < viewport.bottom + overscan;
  }

  private unmount(index: number): void {
    const slot = this.slots[index];
    if (slot.mounted) {
      const height = slot.element.getBoundingClientRect().height;
      if (height > 0) {
        slot.height = height;
        slot.measuredWidth = this.width;
      }
      slot.mounted.destroy();
      slot.mounted = undefined;
    }
    slot.element.replaceChildren();
    this.reserve(index);
  }

  private updateWidth(): void {
    const width = this.root.clientWidth;
    if (width && this.width === width) return;
    this.width = width || this.width || 808;
    for (const [index, slot] of this.slots.entries()) if (!slot.mounted) this.reserve(index);
  }

  private reserve(index: number): void {
    const slot = this.slots[index];
    const height = slot.measuredWidth === this.width ? slot.height : undefined;
    slot.element.style.minHeight = `${height ?? this.estimate(index, this.width)}px`;
  }
}

export function estimateHeight(lines: number, width: number): number {
  return Math.max(28, lines * 23 * Math.max(1, 650 / Math.max(120, width - 48)));
}
