export interface FindMatch {
  line: number;
  column: number;
  length: number;
  occurrence: number;
}

function matcher(query: string): RegExp {
  return new RegExp(query.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"), "gi");
}

export function locateText(root: HTMLElement, query: string, occurrence: number): Range | undefined {
  const iterator = document.createTreeWalker(root, NodeFilter.SHOW_TEXT, {
    acceptNode: (node) => node.parentElement?.closest("button, [hidden], .code-block-bar")
      ? NodeFilter.FILTER_REJECT : NodeFilter.FILTER_ACCEPT,
  });
  const parts: { node: Node; start: number; end: number }[] = [];
  let text = "";
  for (let node = iterator.nextNode(); node; node = iterator.nextNode()) {
    const start = text.length;
    text += node.textContent ?? "";
    parts.push({ node, start, end: text.length });
  }
  const matches = [...text.matchAll(matcher(query))];
  const match = matches[occurrence] ?? matches[0];
  if (!match) return;
  const end = match.index + match[0].length;
  const first = parts.find((part) => part.end > match.index);
  const last = parts.find((part) => part.end >= end && part.start < end);
  if (!first || !last) return;
  const range = new Range();
  range.setStart(first.node, match.index - first.start);
  range.setEnd(last.node, end - last.start);
  return range;
}

export class DocumentFind {
  private readonly panel = document.querySelector<HTMLElement>("#document-find")!;
  private readonly trigger = document.querySelector<HTMLButtonElement>("#title-document-find")!;
  private readonly input = document.querySelector<HTMLInputElement>("#document-find-input")!;
  private readonly count = document.querySelector<HTMLOutputElement>("#document-find-count")!;
  private readonly previous = document.querySelector<HTMLButtonElement>("#document-find-prev")!;
  private readonly next = document.querySelector<HTMLButtonElement>("#document-find-next")!;
  private matches: FindMatch[] = [];
  private active = -1;
  private generation = 0;
  private timer: number | undefined;
  private opener: HTMLElement | undefined;

  constructor(
    private readonly readDocument: () => Promise<string | undefined>,
    private readonly reveal: (match: FindMatch, query: string) => Promise<Range | undefined>,
    private readonly returnFocus: () => void,
    private readonly reportError: (error: unknown) => void,
  ) {
    this.input.addEventListener("input", () => this.refresh());
    this.previous.addEventListener("click", () => this.step(-1));
    this.next.addEventListener("click", () => this.step(1));
    this.panel.addEventListener("keydown", (event) => {
      if (event.key !== "Enter" || event.target !== this.input || event.isComposing) return;
      event.preventDefault();
      this.step(event.shiftKey ? -1 : 1);
    });
    document.querySelector("#document-find-close")!.addEventListener("click", () => this.close(true));
    this.render();
  }

  open(opener?: HTMLElement): void {
    this.opener = opener;
    const opening = this.panel.hidden;
    this.panel.hidden = false;
    this.trigger.setAttribute("aria-expanded", "true");
    this.input.focus();
    this.input.select();
    if (opening) this.refresh();
  }

  close(restoreFocus = false): boolean {
    if (this.panel.hidden) return false;
    this.panel.hidden = true;
    this.trigger.setAttribute("aria-expanded", "false");
    clearTimeout(this.timer);
    ++this.generation;
    CSS.highlights.delete("justmd-find");
    if (restoreFocus) {
      if (this.opener?.checkVisibility()) this.opener.focus({ preventScroll: true });
      else this.returnFocus();
    }
    this.opener = undefined;
    return true;
  }

  refresh(): void {
    if (this.panel.hidden) return;
    const ticket = ++this.generation;
    clearTimeout(this.timer);
    CSS.highlights.delete("justmd-find");
    const query = this.input.value;
    this.matches = [];
    this.active = -1;
    this.render();
    if (!query) return;
    this.timer = window.setTimeout(() => {
      void this.search(query, ticket).catch((error: unknown) => {
        if (ticket === this.generation) this.reportError(error);
      });
    }, 90);
  }

  private async search(query: string, ticket: number): Promise<void> {
    const source = await this.readDocument();
    if (ticket !== this.generation || source === undefined) return;
    const pattern = matcher(query);
    this.matches = source.split(/\r\n|\r|\n/).flatMap((text, index) => {
      return [...text.matchAll(pattern)].map((match, occurrence) => ({
        line: index + 1, column: match.index, length: match[0].length, occurrence,
      }));
    });
    this.step(1);
  }

  private step(direction: number): void {
    if (!this.matches.length) return;
    this.active = (this.active + direction + this.matches.length) % this.matches.length;
    this.render();
    const ticket = ++this.generation;
    void this.reveal(this.matches[this.active], this.input.value).then((range) => {
      if (ticket !== this.generation) return;
      CSS.highlights.delete("justmd-find");
      if (range?.startContainer.isConnected) CSS.highlights.set("justmd-find", new Highlight(range));
    }).catch((error: unknown) => { if (ticket === this.generation) this.reportError(error); });
  }

  private render(): void {
    this.count.value = this.matches.length ? `${this.active + 1} / ${this.matches.length}` : this.input.value ? "0 / 0" : "";
    this.previous.disabled = this.next.disabled = !this.matches.length;
  }
}
