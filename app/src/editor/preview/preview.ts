import type { PreviewLayout } from "../../bridge/documents";

export class PreviewView {
  private sections: HTMLElement[] = [];
  private layout: PreviewLayout | undefined;
  private observer: IntersectionObserver | undefined;
  private loaded = new Map<number, Promise<void>>();
  private loadChunk: ((index: number) => Promise<string>) | undefined;

  constructor(private readonly root: HTMLElement, private readonly canvas: HTMLElement) {}

  render(layout: PreviewLayout, loadChunk: (index: number) => Promise<string>): void {
    this.observer?.disconnect();
    this.loaded = new Map();
    this.layout = layout;
    this.loadChunk = loadChunk;
    const fragment = document.createDocumentFragment();
    this.sections = layout.chunks.map(({ firstLine, lastLine }, index) => {
      const section = document.createElement("section");
      section.dataset.chunk = String(index);
      section.className = "preview-chunk";
      if (index === 0) {
        section.innerHTML = layout.firstHtml;
        this.loaded.set(index, Promise.resolve());
      } else {
        section.style.minHeight = `${(lastLine - firstLine + 1) * 22}px`;
      }
      fragment.append(section);
      return section;
    });
    if (this.sections.length === 0) {
      const empty = document.createElement("p");
      empty.className = "document-empty";
      empty.textContent = "此文档暂无正文。";
      fragment.append(empty);
    }
    this.root.replaceChildren(fragment);
    this.observer = new IntersectionObserver((entries, observer) => {
      for (const entry of entries) {
        if (!entry.isIntersecting) continue;
        observer.unobserve(entry.target);
        void this.ensure(Number((entry.target as HTMLElement).dataset.chunk));
      }
    }, { root: this.canvas, rootMargin: "650px 0px" });
    for (const section of this.sections.slice(1)) this.observer.observe(section);
  }

  visibleLine(): number {
    if (!this.layout || !this.sections.length) return 1;
    const top = this.canvas.getBoundingClientRect().top;
    let first = 0;
    let last = this.sections.length - 1;
    while (first < last) {
      const middle = (first + last) >> 1;
      if (this.sections[middle].getBoundingClientRect().bottom <= top) first = middle + 1;
      else last = middle;
    }
    const rect = this.sections[first].getBoundingClientRect();
    const { firstLine, lastLine } = this.layout.chunks[first];
    const fraction = Math.max(0, Math.min(1, (top - rect.top) / Math.max(rect.height, 1)));
    return firstLine + Math.round(fraction * (lastLine - firstLine));
  }

  async showLine(line: number, atEnd: boolean): Promise<void> {
    const layout = this.layout;
    if (!layout?.chunks.length || (line === 1 && !atEnd)) {
      this.canvas.scrollTop = 0;
      return;
    }
    const match = layout.chunks.findIndex(({ lastLine }) => lastLine >= line);
    const index = atEnd || match < 0 ? layout.chunks.length - 1 : match;
    await this.ensure(index);
    if (this.layout !== layout || this.root.hidden) return;
    if (atEnd) {
      this.canvas.scrollTop = this.canvas.scrollHeight;
      return;
    }
    const section = this.sections[index];
    const { firstLine, lastLine } = layout.chunks[index];
    const fraction = Math.max(0, Math.min(1, (line - firstLine) / Math.max(lastLine - firstLine, 1)));
    const rect = section.getBoundingClientRect();
    this.canvas.scrollTop += rect.top - this.canvas.getBoundingClientRect().top + fraction * rect.height - 24;
  }

  async showAnchor(id: string): Promise<boolean> {
    const layout = this.layout;
    const anchor = layout?.anchors.find((item) => item.id === id);
    if (!anchor) return false;
    await this.ensure(anchor.chunk);
    if (this.layout !== layout || this.root.hidden) return false;
    const target = this.sections[anchor.chunk].querySelector(`#${CSS.escape(id)}`);
    target?.scrollIntoView({ block: "start" });
    return target !== null;
  }

  private ensure(index: number): Promise<void> {
    const existing = this.loaded.get(index);
    const section = this.sections[index];
    if (existing) return existing;
    if (!section || !this.loadChunk) return Promise.resolve();
    const loads = this.loaded;
    const job = this.loadChunk(index).then((html) => {
      if (this.loaded !== loads) return;
      const { scrollTop, scrollHeight, clientHeight } = this.canvas;
      const keepEnd = !this.root.hidden && scrollTop > 0 && scrollHeight - scrollTop - clientHeight <= 2;
      section.innerHTML = html;
      section.style.removeProperty("min-height");
      if (keepEnd) this.canvas.scrollTop = this.canvas.scrollHeight;
    }).catch(() => {
      if (this.loaded !== loads) return;
      loads.delete(index);
      const retry = document.createElement("button");
      retry.type = "button";
      retry.textContent = "此段预览加载失败，重试";
      retry.addEventListener("click", () => void this.ensure(index), { once: true });
      section.replaceChildren(retry);
    });
    loads.set(index, job);
    return job;
  }
}
