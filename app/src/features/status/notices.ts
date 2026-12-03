const preference = "justmd.keepNotices";
const lifetime = 4_000;

interface Notice {
  element: HTMLElement;
  remaining: number;
  started?: number;
  timer?: number;
  hovered: boolean;
  focused: boolean;
}

export class Notices {
  private readonly entries = new Set<Notice>();
  private keep = localStorage.getItem(preference) === "yes";

  constructor(private readonly list: HTMLElement, check: HTMLInputElement) {
    check.checked = this.keep;
    check.addEventListener("change", () => {
      this.keep = check.checked;
      localStorage.setItem(preference, this.keep ? "yes" : "no");
      for (const entry of this.entries) this.updateTimer(entry);
    });
  }

  show(title: string, detail = "", important = false): void {
    const element = document.createElement("div");
    element.className = "dock-pill info-notice";
    element.tabIndex = 0;
    const content = document.createElement("div");
    const label = document.createElement("span");
    label.className = "info-notice-title";
    label.textContent = title;
    content.append(label);
    if (detail) {
      const explanation = document.createElement("span");
      explanation.className = "info-notice-detail";
      explanation.textContent = detail;
      content.append(explanation);
    }
    const dot = document.createElement("span");
    setNoticeDot(dot, important ? "important" : "info");
    const close = document.createElement("button");
    close.type = "button";
    close.textContent = "×";
    close.setAttribute("aria-label", `关闭${title}`);
    element.append(dot, content, close);

    const entry: Notice = { element, remaining: lifetime, hovered: false, focused: false };
    close.addEventListener("click", () => this.remove(entry));
    element.addEventListener("pointerenter", () => { entry.hovered = true; this.updateTimer(entry); });
    element.addEventListener("pointerleave", () => { entry.hovered = false; this.updateTimer(entry); });
    element.addEventListener("focusin", () => { entry.focused = true; this.updateTimer(entry); });
    element.addEventListener("focusout", (event) => {
      if (event.relatedTarget instanceof Node && element.contains(event.relatedTarget)) return;
      entry.focused = false;
      this.updateTimer(entry);
    });
    this.entries.add(entry);
    this.list.append(element);
    this.list.scrollTop = this.list.scrollHeight;
    this.updateTimer(entry);
  }

  private updateTimer(entry: Notice): void {
    const paused = this.keep || entry.hovered || entry.focused;
    if (paused && entry.started !== undefined) {
      clearTimeout(entry.timer);
      entry.remaining = Math.max(0, entry.remaining - (performance.now() - entry.started));
      entry.started = undefined;
    } else if (!paused && entry.started === undefined) {
      entry.started = performance.now();
      entry.timer = window.setTimeout(() => this.remove(entry), entry.remaining);
    }
  }

  private remove(entry: Notice): void {
    clearTimeout(entry.timer);
    this.entries.delete(entry);
    entry.element.remove();
  }
}

export function setNoticeDot(dot: HTMLElement, level: "info" | "warning" | "important"): void {
  const text = { info: "普通反馈", warning: "需留意", important: "重要" }[level];
  dot.className = `notice-dot ${level}`;
  dot.title = text;
  dot.setAttribute("role", "img");
  dot.setAttribute("aria-label", text);
}
