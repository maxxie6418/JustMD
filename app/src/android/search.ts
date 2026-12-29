// Keep counts and DOM offsets per window. Rebuild only the current page of
// ranges, even when a common character occurs millions of times.
type Part = { node: Text; at: number };
type Section = { parts: Part[]; length: number };
type Hits = { parts: Part[]; start: number; end: number; first: number; count: number };
const pageSize = 256;

function* sections(root: HTMLElement): Generator<Section> {
  const plain = root.dataset.format === "text";
  const walker = root.ownerDocument.createTreeWalker(root, NodeFilter.SHOW_TEXT | NodeFilter.SHOW_ELEMENT);
  let section: Section = { parts: [], length: 0 };
  let previous: Element | null = null;
  for (let node = walker.nextNode(); node; node = walker.nextNode()) {
    if (!(node instanceof Text)) {
      if (!plain && node.nodeName === "BR" && section.length) {
        yield section;
        section = { parts: [], length: 0 };
      }
      continue;
    }
    if (!node.length || !node.parentElement || node.parentElement.closest("style, script")) continue;
    // TXT divs only partition a stream. Markdown inline formatting can split
    // a word, but paragraphs, headings and table cells are separate text.
    const block = plain ? root : node.parentElement.closest("p,li,pre,div,h1,h2,h3,h4,h5,h6,th,td,summary,blockquote");
    if (block !== previous && section.length) {
      yield section;
      section = { parts: [], length: 0 };
    }
    previous = block;
    section.parts.push({ node, at: section.length });
    section.length += node.length;
  }
  if (section.length) yield section;
}

function partAt(parts: Part[], offset: number): number {
  let lo = 0, hi = parts.length;
  while (lo + 1 < hi) {
    const mid = (lo + hi) >>> 1;
    if (parts[mid].at <= offset) lo = mid;
    else hi = mid;
  }
  return lo;
}

function slice(parts: Part[], start: number, end: number): string {
  let value = "";
  for (let i = partAt(parts, start); i < parts.length && parts[i].at < end; i++) {
    const { node, at } = parts[i];
    value += node.data.slice(Math.max(0, start - at), end - at);
  }
  return value;
}

function range(parts: Part[], start: number, end: number): Range {
  const left = parts[partAt(parts, start)];
  const right = parts[partAt(parts, end - 1)];
  const result = left.node.ownerDocument.createRange();
  result.setStart(left.node, start - left.at);
  result.setEnd(right.node, end - right.at);
  return result;
}

export class TextMatches {
  count = 0;
  private readonly hits: Hits[] = [];
  private readonly pattern: RegExp;
  private first = -1;
  private ranges: Range[] = [];

  private constructor(query: string) {
    this.pattern = new RegExp(query.replace(/[|\\{}()[\]^$+*?.]/g, "\\$&"), "giu");
  }

  static async find(root: HTMLElement, query: string, signal: AbortSignal): Promise<TextMatches> {
    const results = new TextMatches(query);
    if (!query) return results;
    const size = Math.max(32768, query.length * 2);
    let resume = performance.now();
    for (const { parts, length } of sections(root)) {
      for (let start = 0; start < length;) {
        let end = Math.min(length, start + size);
        let text = slice(parts, start, end);
        if (end < length && /[\uD800-\uDBFF]$/.test(text)) {
          text = text.slice(0, -1);
          end--;
        }
        const first = results.count;
        let consumed = 0;
        results.pattern.lastIndex = 0;
        while (results.pattern.test(text)) {
          results.count++;
          consumed = results.pattern.lastIndex;
        }
        const count = results.count - first;
        if (count) results.hits.push({ parts, start, end, first, count });
        // Carry the unmatched suffix. Do not count an overlap with a match
        // already consumed at the end of the preceding window.
        if (end === length) start = end;
        else {
          let next = Math.max(consumed, text.length - query.length + 1);
          if (/[\uDC00-\uDFFF]/.test(text.charAt(next))) next++;
          start += next;
        }
        if (performance.now() - resume >= 8) {
          await new Promise<void>(resolve => requestAnimationFrame(() => resolve()));
          if (signal.aborted) return results;
          resume = performance.now();
        }
      }
    }
    return results;
  }

  page(index: number): { ranges: Range[]; selected: Range } {
    const first = Math.floor(index / pageSize) * pageSize;
    if (first !== this.first) {
      this.first = first;
      this.ranges = [];
      for (const hit of this.hits) {
        if (hit.first >= first + pageSize) break;
        if (hit.first + hit.count <= first) continue;
        const text = slice(hit.parts, hit.start, hit.end);
        this.pattern.lastIndex = 0;
        let current = hit.first;
        while (current < first + pageSize) {
          const match = this.pattern.exec(text);
          if (!match) break;
          if (current++ < first) continue;
          const end = hit.start + this.pattern.lastIndex;
          this.ranges.push(range(hit.parts, hit.start + match.index, end));
        }
      }
    }
    return { ranges: this.ranges, selected: this.ranges[index - first] };
  }
}
