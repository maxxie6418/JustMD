import { invoke } from "@tauri-apps/api/core";

export class OfflineHtml {
  private readonly root = document.querySelector<HTMLElement>("#html-reader")!;
  private readonly readerRegion = document.querySelector<HTMLElement>("#reader-region")!;
  private readonly status = document.querySelector<HTMLElement>("#html-reader-status")!;
  private readonly chrome = document.querySelector<HTMLElement>("#title-bar")!;
  private readonly notices = document.querySelector<HTMLElement>("#info-notices")!;
  private shownId: number | undefined;
  private frame = 0;

  constructor(private readonly reportError: (error: unknown) => void) {
    new ResizeObserver(() => this.scheduleLayout()).observe(this.root);
    const layoutObserver = new MutationObserver(() => this.scheduleLayout());
    layoutObserver.observe(this.notices, { childList: true });
    layoutObserver.observe(this.readerRegion, { attributeFilter: ["data-file-hover"] });
    this.chrome.addEventListener("toggle", () => this.scheduleLayout(), true);
    document.addEventListener("toggle", (event) => {
      if (event.target instanceof HTMLDialogElement) this.scheduleLayout();
    }, true);
    window.addEventListener("resize", () => this.scheduleLayout());
  }

  async show(id: number): Promise<void> {
    this.root.hidden = false;
    this.status.textContent = "正在加载离线 HTML…";
    try {
      await invoke("show_offline_html", { id, bounds: this.bounds() });
      this.shownId = id;
      this.status.textContent = "";
      this.scheduleLayout();
    } catch (error) {
      this.status.textContent = String(error);
    }
  }

  async hide(): Promise<void> {
    if (this.root.hidden) return;
    const loaded = this.shownId !== undefined;
    this.shownId = undefined;
    this.root.hidden = true;
    if (loaded) await invoke("hide_offline_html");
  }

  private bounds() {
    const { x, y, width, height } = this.root.getBoundingClientRect();
    const room = this.notices.childElementCount ? this.notices.getBoundingClientRect().top - y - 6 : height;
    return { x, y, width, height: Math.min(height, Math.max(1, room)) };
  }

  private scheduleLayout(): void {
    if (this.shownId === undefined || this.frame) return;
    this.frame = requestAnimationFrame(() => {
      this.frame = 0;
      const id = this.shownId;
      if (id === undefined) return;
      const covered = this.readerRegion.hasAttribute("data-file-hover")
        || this.chrome.querySelector("details[open]") || document.querySelector("dialog[open]");
      void invoke("position_offline_html", { id, bounds: covered ? null : this.bounds() }).catch(this.reportError);
    });
  }
}
