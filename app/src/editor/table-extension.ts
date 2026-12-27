import type { TableEditSession, TableTextEditor } from "./table-editing";
import type { TableControls } from "./table-controls";
import { markdownTable } from "./table-frame";

export class TableExtension {
  private readonly discovery: MutationObserver;
  private controls: TableControls | undefined;
  private pending: Promise<void> | undefined;
  private frontmatter = "";
  private active = false;

  constructor(private readonly preview: HTMLElement, private readonly instant: HTMLElement,
    private readonly load: (index: number, inline?: boolean) => Promise<TableEditSession>,
    private readonly text: TableTextEditor, private readonly openLink: (url: string) => void,
    private readonly reportError: (error: unknown) => void) {
    this.discovery = new MutationObserver(() => this.discover());
  }

  get enabled(): boolean { return this.active; }

  setEnabled(enabled: boolean): void {
    if (enabled === this.active) return;
    this.active = enabled;
    if (enabled) {
      for (const root of [this.preview, this.instant]) {
        this.discovery.observe(root, { childList: true, subtree: true, attributeFilter: ["hidden"] });
      }
      this.discover();
    } else {
      this.discovery.disconnect();
      this.controls?.dispose();
      this.controls = undefined;
    }
  }

  setFrontmatter(raw: string, redraw = true): void {
    this.frontmatter = raw;
    this.controls?.setFrontmatter(raw, redraw);
  }

  private discover(): void {
    if (!this.active || this.pending || this.controls || !this.hasVisibleTable()) return;
    this.pending = import("./table-controls").then(({ TableControls }) => {
      if (!this.active || !this.hasVisibleTable()) return;
      this.controls = new TableControls(this.preview, this.instant, this.load, this.text, this.openLink, this.reportError);
      this.controls.setFrontmatter(this.frontmatter);
      this.discovery.disconnect();
    }).catch(this.reportError).finally(() => { this.pending = undefined; });
  }

  private hasVisibleTable(): boolean {
    return [this.preview, this.instant].some((root) => !root.hidden && root.querySelector(markdownTable));
  }
}
