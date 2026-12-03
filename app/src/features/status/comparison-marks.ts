import { diffChars, diffLines } from "diff";

interface Range {
  start: number;
  end: number;
}

type Side = "current" | "disk";
type Marks = Record<Side, Range[]>;

export function compareText(current: string, disk: string, deadline: number): Marks {
  const ranges: Marks = { current: [], disk: [] };
  if (current === disk) return ranges;
  const time = Math.min(20, deadline - performance.now());
  const lines = time > 0 ? diffLines(current, disk, { timeout: time, maxEditLength: 1200 }) : undefined;
  if (!lines) {
    const [start, leftEnd, rightEnd] = differingSpan(current, disk);
    addRange(ranges.current, start, leftEnd);
    addRange(ranges.disk, start, rightEnd);
    return ranges;
  }

  let left = 0;
  let right = 0;
  for (let index = 0; index < lines.length;) {
    const line = lines[index];
    if (!line.added && !line.removed) {
      left += line.value.length;
      right += line.value.length;
      index++;
      continue;
    }
    const leftStart = left;
    const rightStart = right;
    while (index < lines.length && (lines[index].added || lines[index].removed)) {
      const change = lines[index++];
      if (change.removed) left += change.value.length;
      else right += change.value.length;
    }
    refine(current.slice(leftStart, left), disk.slice(rightStart, right), leftStart, rightStart, ranges, deadline);
  }
  return ranges;
}

function refine(current: string, disk: string, left: number, right: number, marks: Marks, deadline: number): void {
  const time = Math.min(12, deadline - performance.now());
  const changes = current && disk && current.length + disk.length <= 12_000 && time > 0
    ? diffChars(current, disk, { timeout: time, maxEditLength: 640 })
    : undefined;
  if (!changes) {
    const [start, leftEnd, rightEnd] = differingSpan(current, disk);
    addRange(marks.current, left + start, left + leftEnd);
    addRange(marks.disk, right + start, right + rightEnd);
    return;
  }
  for (const change of changes) {
    const size = change.value.length;
    if (change.removed) addRange(marks.current, left, left + size);
    if (change.added) addRange(marks.disk, right, right + size);
    if (!change.added) left += size;
    if (!change.removed) right += size;
  }
}

function addRange(ranges: Range[], start: number, end: number): void {
  if (end <= start) return;
  const previous = ranges.at(-1);
  if (previous?.end === start) previous.end = end;
  else ranges.push({ start, end });
}

function differingSpan(current: string, disk: string): [number, number, number] {
  let start = 0;
  let left = current.length;
  let right = disk.length;
  while (start < left && start < right && current[start] === disk[start]) start++;
  if (isLowSurrogate(current.charCodeAt(start)) || isLowSurrogate(disk.charCodeAt(start))) start--;
  while (left > start && right > start && current[left - 1] === disk[right - 1]) {
    left--;
    right--;
  }
  if (isLowSurrogate(current.charCodeAt(left)) || isLowSurrogate(disk.charCodeAt(right))) {
    left++;
    right++;
  }
  return [start, left, right];
}

function isLowSurrogate(value: number): boolean {
  return value >= 0xdc00 && value <= 0xdfff;
}

interface TextRun extends Range { node: Text }

export function projectText(root: HTMLElement, readable: boolean): { text: string; runs: TextRun[] } {
  let text = "";
  let previous: Element | null = null;
  const runs: TextRun[] = [];
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  while (walker.nextNode()) {
    const node = walker.currentNode as Text;
    if (!node.data) continue;
    if (readable) {
      const block = node.parentElement?.closest("p,h1,h2,h3,h4,h5,h6,li,td,th,pre,blockquote") ?? root;
      if (block === root && !node.data.trim()) continue;
      if (previous && previous !== block && !text.endsWith("\n")) text += "\n";
      previous = block;
    }
    const start = text.length;
    text += node.data;
    runs.push({ start, end: text.length, node });
  }
  return { text, runs };
}

export function markText(runs: TextRun[], ranges: Range[], side: Side, source = false): boolean {
  let index = 0;
  let visible = false;
  for (const { start, end, node } of runs) {
    while (index < ranges.length && ranges[index].end <= start) index++;
    if (!ranges[index] || ranges[index].start >= end) continue;
    const fragment = document.createDocumentFragment();
    let cursor = 0;
    for (let i = index; i < ranges.length && ranges[i].start < end; i++) {
      const from = Math.max(0, ranges[i].start - start);
      const to = Math.min(end, ranges[i].end) - start;
      if (from > cursor) fragment.append(node.data.slice(cursor, from));
      const value = node.data.slice(from, to);
      const mark = document.createElement(side === "current" ? "del" : "ins");
      mark.className = `comparison-mark comparison-mark-${side}`;
      mark.textContent = value;
      if (source && !value.trim() && value.includes("\n")) mark.dataset.lineBreak = "";
      if (value.trim()) visible = true;
      fragment.append(mark);
      cursor = to;
    }
    if (cursor < node.length) fragment.append(node.data.slice(cursor));
    node.replaceWith(fragment);
  }
  return visible;
}
