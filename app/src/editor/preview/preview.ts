import type { PreviewLayout } from "../../bridge/documents";
import { estimateHeight, ViewportSections, type ReadingAnchor, type ReadingBlock } from "../viewport/sections";
import { decoratePreviewCode, waitForMermaid } from "../code-blocks";
import { frameTables } from "../table-frame";

export function markPreviewLines(root: ParentNode): void {
  for (const node of [...root.childNodes]) {
    if (node.nodeType !== Node.COMMENT_NODE) continue;
    const match = /^justmd-line:(\d+)$/.exec(node.nodeValue ?? "");
    let target = node.nextSibling;
    while (target?.nodeType === Node.TEXT_NODE && !target.textContent?.trim()) target = target.nextSibling;
    if (match && target instanceof HTMLElement) target.dataset.mdLine = match[1];
    node.parentNode?.removeChild(node);
  }
}

export class PreviewView {
  private layout: PreviewLayout | undefined;
  private viewport: ViewportSections | undefined;

  constructor(private readonly root: HTMLElement, private readonly canvas: HTMLElement,
    private readonly notify: (title: string, detail?: string) => void) {}

  render(layout: PreviewLayout, loadChunk: (index: number) => Promise<string>, decorate: (root: HTMLElement) => void): void {
    this.suspend();
    this.layout = layout;
    this.viewport = undefined;
    if (!layout.chunks.length) {
      const empty = document.createElement("p");
      empty.className = "document-empty";
      empty.textContent = "此文档暂无正文。";
      this.root.replaceChildren(empty);
      return;
    }
    this.viewport = new ViewportSections(this.root, this.canvas, layout.chunks.length, "preview-chunk",
      (index, width) => {
        const { firstLine, lastLine } = layout.chunks[index];
        return estimateHeight(lastLine - firstLine + 1, width);
      },
      async (index) => {
        const html = index === 0 ? layout.firstHtml : await loadChunk(index);
        return (element) => {
          element.innerHTML = html;
          const destroy = decoratePreviewCode(element, this.notify);
          markPreviewLines(element);
          frameTables(element);
          decorate(element);
          return { destroy };
        };
      });
  }

  suspend(): void { this.viewport?.suspend(); }
  resume(): void { this.viewport?.resume(); }
  clear(): void {
    this.suspend();
    this.layout = this.viewport = undefined;
    this.root.replaceChildren();
  }
  atEnd(): boolean { return this.viewport?.endVisible() ?? false; }
  remeasureText(): void { this.viewport?.remeasureText(); }

  readingAnchor(): ReadingAnchor | undefined {
    const viewport = this.viewport;
    return viewport?.readingAnchor(this.readingBlocks(viewport.visibleIndex()));
  }

  mountedBlocks(): ReadingBlock[] {
    return [...this.root.querySelectorAll<HTMLElement>(":scope > .preview-chunk > [data-md-line]")].map((element) => ({
      element, line: Number(element.dataset.mdLine),
    }));
  }

  private readingBlocks(index: number): ReadingBlock[] {
    return [...this.viewport!.element(index).querySelectorAll<HTMLElement>(":scope > [data-md-line]")].map((element) => ({
      element, line: Number(element.dataset.mdLine),
    }));
  }

  visibleLine(): number {
    if (!this.layout || !this.viewport) return 1;
    const index = this.viewport.visibleIndex();
    const rect = this.viewport.element(index).getBoundingClientRect();
    const { firstLine, lastLine } = this.layout.chunks[index];
    const position = this.canvas.getBoundingClientRect().top - rect.top;
    const fraction = Math.max(0, Math.min(1, position / Math.max(rect.height, 1)));
    return firstLine + Math.round(fraction * (lastLine - firstLine));
  }

  lastVisibleLine(): number | undefined {
    return this.viewport && this.layout?.chunks[this.viewport.lastVisibleIndex()]?.lastLine;
  }

  prepareLine(line: number, atEnd: boolean, lastVisibleLine = line): Promise<(() => void) | undefined> {
    const viewport = this.viewport;
    return viewport ? viewport.prepare(this.indexAt(line, atEnd), this.indexAt(lastVisibleLine, atEnd), waitForMermaid)
      : Promise.resolve(undefined);
  }

  private indexAt(line: number, atEnd: boolean): number {
    const chunks = this.layout!.chunks;
    const match = chunks.findIndex(({ lastLine }) => lastLine >= line);
    return atEnd || match < 0 ? chunks.length - 1 : match;
  }

  async showLine(line: number, atEnd: boolean, anchor?: ReadingAnchor): Promise<void> {
    const layout = this.layout;
    if (!layout || !this.viewport || (line === 1 && !atEnd && !anchor)) {
      this.canvas.scrollTop = 0;
      return;
    }
    const index = this.indexAt(line, atEnd);
    const { firstLine, lastLine } = layout.chunks[index];
    const fraction = Math.max(0, Math.min(1, (line - firstLine) / Math.max(lastLine - firstLine, 1)));
    await this.viewport.scrollTo(index, fraction, atEnd);
    if (anchor && !atEnd) this.viewport.restoreAnchor(this.readingBlocks(index), anchor);
  }

  async findBlock(line: number, move = true): Promise<HTMLElement | undefined> {
    const viewport = this.viewport;
    const index = this.layout?.chunks.findIndex((chunk) => chunk.lastLine >= line) ?? -1;
    if (!viewport || index < 0) return;
    const mounted = this.readingBlocks(index).find((block) => block.line === line);
    if (mounted) return mounted.element;
    if (!move) return;
    await this.showLine(line, false, { line, offset: 35 });
    if (viewport !== this.viewport || this.root.hidden) return;
    return this.readingBlocks(index).reverse().find((block) => block.line <= line)?.element;
  }

  async showAnchor(id: string): Promise<boolean> {
    const viewport = this.viewport;
    const anchor = this.layout?.anchors.find((item) => item.id === id);
    if (!anchor || !viewport) return false;
    await viewport.ensure(anchor.chunk);
    if (viewport !== this.viewport || this.root.hidden) return false;
    const target = viewport.element(anchor.chunk).querySelector("#" + CSS.escape(id));
    target?.scrollIntoView({ block: "start" });
    return target !== null;
  }
}
