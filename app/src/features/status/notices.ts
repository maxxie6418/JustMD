const preference = "justmd.keepNotices";
const lifetime = 4_000;

interface Notice {
  element: HTMLElement;
  label: HTMLElement;
  panel: HTMLElement;
  detail: string;
  remaining: number;
  started?: number;
  timer?: number;
  hovered: boolean;
  focused: boolean;
}

export class Notices {
  private readonly entries = new Set<Notice>();
  private keep = localStorage.getItem(preference) === "yes";
  private nextId = 0;

  constructor(private readonly list: HTMLElement, check: HTMLInputElement) {
    check.checked = this.keep;
    check.addEventListener("change", () => {
      this.keep = check.checked;
      localStorage.setItem(preference, this.keep ? "yes" : "no");
      for (const entry of this.entries) this.updateTimer(entry);
    });
    const updatePopup = () => {
      for (const entry of this.entries) if (entry.panel.matches(":popover-open")) this.position(entry);
    };
    list.addEventListener("scroll", updatePopup, { passive: true });
    window.addEventListener("resize", updatePopup, { passive: true });
    new ResizeObserver(updatePopup).observe(list);
  }

  show(title: string, detail = "", important = false): void {
    const element = document.createElement("div");
    element.className = "dock-pill info-notice";
    element.tabIndex = 0;
    const label = document.createElement("span");
    label.className = "info-notice-title";
    label.textContent = title;
    const panel = document.createElement("div");
    panel.id = `info-detail-${++this.nextId}`;
    panel.className = "info-notice-detail";
    panel.popover = "manual";
    panel.setAttribute("role", "tooltip");
    panel.textContent = detail || title;
    if (detail) element.setAttribute("aria-describedby", panel.id);
    const dot = document.createElement("span");
    setNoticeDot(dot, important ? "important" : "info");
    const close = document.createElement("button");
    close.type = "button";
    close.textContent = "×";
    close.setAttribute("aria-label", `关闭${title}`);
    element.append(dot, label, close, panel);

    const entry: Notice = { element, label, panel, detail, remaining: lifetime, hovered: false, focused: false };
    close.addEventListener("click", () => this.remove(entry));
    element.addEventListener("pointerenter", (event) => { entry.hovered = event.pointerType !== "touch"; this.updateTimer(entry); });
    element.addEventListener("pointerleave", () => { entry.hovered = false; this.updateTimer(entry); });
    element.addEventListener("pointerdown", (event) => {
      if (event.pointerType === "touch" && event.target !== close) element.focus({ preventScroll: true });
    });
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
    const reading = entry.hovered || entry.focused;
    const expanded = entry.panel.matches(":popover-open");
    if (reading && (entry.detail || entry.label.scrollWidth > entry.label.clientWidth)) {
      this.position(entry);
      if (!expanded) entry.panel.showPopover();
    } else if (expanded) entry.panel.hidePopover();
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

  private position({ element, panel }: Notice): void {
    const anchor = element.getBoundingClientRect();
    panel.style.setProperty("--notice-left", `${Math.max(0, anchor.left)}px`);
    panel.style.setProperty("--notice-bottom", `${innerHeight - anchor.top + 4}px`);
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
