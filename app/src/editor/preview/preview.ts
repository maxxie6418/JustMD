import type { PreviewLayout } from "../../bridge/documents";
import { estimateHeight, ViewportSections } from "../viewport/sections";
import { decorateCode } from "../blocks";
import { decorateTables, type TableActions } from "../tables";

export class PreviewView {
  private layout: PreviewLayout | undefined;
  private viewport: ViewportSections | undefined;

  constructor(private readonly root: HTMLElement, private readonly canvas: HTMLElement) {}

  render(layout: PreviewLayout, loadChunk: (index: number) => Promise<string>, tables: TableActions, notice: (message: string, detail?: string) => void): void {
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
          const destroyCode = decorateCode(element, notice);
          const destroyTables = decorateTables(element, tables);
          return { destroy() { destroyCode(); destroyTables(); } };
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

  visibleLine(): number {
    if (!this.layout || !this.viewport) return 1;
    const index = this.viewport.visibleIndex();
    const rect = this.viewport.element(index).getBoundingClientRect();
    const { firstLine, lastLine } = this.layout.chunks[index];
    const position = this.canvas.getBoundingClientRect().top - rect.top;
    const fraction = Math.max(0, Math.min(1, position / Math.max(rect.height, 1)));
    return firstLine + Math.round(fraction * (lastLine - firstLine));
  }

  async showLine(line: number, atEnd: boolean): Promise<void> {
    const layout = this.layout;
    if (!layout || !this.viewport || (line === 1 && !atEnd)) {
      this.canvas.scrollTop = 0;
      return;
    }
    const match = layout.chunks.findIndex(({ lastLine }) => lastLine >= line);
    const index = atEnd || match < 0 ? layout.chunks.length - 1 : match;
    const { firstLine, lastLine } = layout.chunks[index];
    const fraction = Math.max(0, Math.min(1, (line - firstLine) / Math.max(lastLine - firstLine, 1)));
    await this.viewport.scrollTo(index, fraction, atEnd);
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
