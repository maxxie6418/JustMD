import type { DocumentInfo } from "../bridge/documents";

const delay = { change: 300, "3m": 180_000, "5m": 300_000 } as const;
type SaveMode = keyof typeof delay;
type Entry = {
  document: Pick<DocumentInfo, "id" | "name" | "path" | "version" | "draft">;
  first: number;
  last: number;
  retry: number;
};

export class AutoSave {
  private readonly entries = new Map<number, Entry>();
  private readonly enabled = document.querySelector<HTMLInputElement>("#auto-save-enabled")!;
  private readonly mode = document.querySelector<HTMLSelectElement>("#auto-save-mode")!;
  private timer = 0;
  private running = false;

  constructor(private readonly save: (document: Entry["document"]) => Promise<"done" | "retry">) {
    this.enabled.checked = localStorage.getItem("justmd.autoSave") === "yes";
    const saved = localStorage.getItem("justmd.autoSaveMode");
    this.mode.value = saved && Object.hasOwn(delay, saved) ? saved : "change";
    this.mode.disabled = !this.enabled.checked;
    this.enabled.addEventListener("change", () => {
      localStorage.setItem("justmd.autoSave", this.enabled.checked ? "yes" : "no");
      this.mode.disabled = !this.enabled.checked;
      const now = Date.now();
      for (const entry of this.entries.values()) entry.first = entry.last = now;
      this.arm();
    });
    this.mode.addEventListener("change", () => {
      localStorage.setItem("justmd.autoSaveMode", this.mode.value);
      this.arm();
    });
  }

  observe(document: DocumentInfo, eligible: boolean): void {
    if (!eligible) { this.forget(document.id); return; }
    const entry = this.entries.get(document.id);
    if (entry?.document.version === document.version) return;
    const now = Date.now();
    const { id, name, path, version, draft } = document;
    this.entries.set(id, { document: { id, name, path, version, draft }, first: entry?.first ?? now, last: now, retry: 0 });
    this.arm();
  }

  forget(id: number): void {
    if (this.entries.delete(id)) this.arm();
  }

  private arm(): void {
    clearTimeout(this.timer);
    if (this.running) return;
    let next: Entry | undefined;
    let due = Infinity;
    for (const entry of this.entries.values()) {
      if (!this.enabled.checked && !entry.document.draft) continue;
      const mode = entry.document.draft ? "change" : this.mode.value as SaveMode;
      const when = Math.max(entry.retry, (mode === "change" ? entry.last : entry.first) + delay[mode]);
      if (when < due) { due = when; next = entry; }
    }
    if (next) this.timer = window.setTimeout(() => void this.run(next!), Math.max(0, due - Date.now()));
  }

  private async run(entry: Entry): Promise<void> {
    if ((!this.enabled.checked && !entry.document.draft) || this.entries.get(entry.document.id) !== entry) return;
    this.running = true;
    try {
      const outcome = await this.save(entry.document);
      if (this.entries.get(entry.document.id) !== entry) return;
      if (outcome === "retry") entry.retry = Date.now() + 350;
      else this.entries.delete(entry.document.id);
    } finally {
      this.running = false;
      this.arm();
    }
  }
}
