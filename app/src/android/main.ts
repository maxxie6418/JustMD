import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import DOMPurify from "dompurify";
import { TextMatches } from "./search";
import "./reader.css";

type Attachment = {
  id: string;
  name: string;
  format: "markdown" | "text";
  content: string;
  count: number;
  session: number;
};

type Position = { block: number; fraction: number; ratio: number };
type Theme = "system" | "light" | "dark";
type View = {
  content: HTMLElement;
  scroll: HTMLElement;
  blocks: HTMLElement[];
  events: AbortController;
};

function element<T extends HTMLElement = HTMLElement>(id: string): T {
  const node = document.getElementById(id);
  if (!node) throw new Error("Missing Android reader element " + id);
  return node as T;
}

const home = element("home");
const reader = element("reader");
const readingArea = element("reading-area");
const textScroll = element("reading-scroll");
const article = element("document");
const filename = element("filename");
const progressTrack = element("progress-track");
const progressFill = element("progress-fill");
const progressValue = element("progress-value");
const openFile = element<HTMLButtonElement>("open-file");
const outline = element<HTMLButtonElement>("outline");
const find = element<HTMLButtonElement>("find");
const searchRow = element("search-row");
const search = element<HTMLInputElement>("search");
const matchPrev = element<HTMLButtonElement>("match-prev");
const matchNext = element<HTMLButtonElement>("match-next");
const matchCount = element("match-count");
const sheet = element<HTMLDialogElement>("sheet");
const outlineList = element("outline-list");
const preferences = element("preferences");
const notice = element("notice");
const platformTheme = matchMedia("(prefers-color-scheme: dark)");

const themeKey = "justmd.android.theme";
const fontKey = "justmd.android.font-size";
const defaultPosition: Position = { block: 0, fraction: 0, ratio: 0 };
const positionLimit = 250;
const imageDataUrl = /^data:image\/(png|gif|jpe?g|webp|avif|svg\+xml)[;,]/i;
const markdownSanitizer = DOMPurify(window);

markdownSanitizer.addHook("uponSanitizeAttribute", (_node, attribute) => {
  if (attribute.attrName === "src") attribute.keepAttr = imageDataUrl.test(attribute.attrValue);
  if (attribute.attrName === "href" || attribute.attrName === "xlink:href") {
    attribute.keepAttr = attribute.attrValue.startsWith("#") || imageDataUrl.test(attribute.attrValue);
  }
});

const positions = new Map<string, Position>();
const storedTheme = localStorage.getItem(themeKey);
let theme: Theme = storedTheme === "light" || storedTheme === "dark" ? storedTheme : "system";
let fontSize = Math.max(15, Math.min(22, Number(localStorage.getItem(fontKey)) || 17));
let current: { key: string; position: Position } | undefined;
let view: View | undefined;
let loading: { session: number; pendingAnchor?: string } | undefined;
let saveTimer: number | undefined;
let pendingPosition: { key: string; position: Position } | undefined;
let savingPosition = Promise.resolve();
let noticeTimer: number | undefined;
let request = 0;
let receives = Promise.resolve();
let matches: TextMatches | undefined;
let searching: AbortController | undefined;
let selectedMatch = -1;

function persistPositions(): void {
  window.clearTimeout(saveTimer);
  saveTimer = undefined;
  const pending = pendingPosition;
  pendingPosition = undefined;
  if (!pending) return;
  savingPosition = savingPosition.then(() => invoke<void>("store_reading_position", pending)).catch(() => {
    showNotice("无法保存阅读位置。");
  });
}

function showNotice(message: string, duration = 3000): void {
  window.clearTimeout(noticeTimer);
  notice.textContent = message;
  notice.hidden = false;
  noticeTimer = window.setTimeout(() => { notice.hidden = true; }, duration);
}

function scrollRange(scroll: HTMLElement): number {
  return Math.max(0, scroll.scrollHeight - scroll.clientHeight);
}

function setProgress(percentage: number): void {
  const value = percentage + "%";
  progressTrack.setAttribute("aria-valuenow", String(percentage));
  progressFill.style.width = value;
  progressValue.textContent = value;
}

function topOf(active: View): number {
  return active.scroll.getBoundingClientRect().top;
}

function blockSpan(active: View, index: number, bounds: DOMRect): number {
  const next = active.blocks[index + 1]?.getBoundingClientRect();
  return Math.max(1, next ? next.top - bounds.top : bounds.height);
}

function readPosition(active: View): Position {
  const { scroll, blocks } = active;
  const range = scrollRange(scroll);
  const ratio = range === 0 ? 0 : Math.min(1, Math.max(0, scroll.scrollTop / range));
  if (scroll.scrollTop <= 0 || !blocks.length) return { ...defaultPosition, ratio };
  const top = topOf(active);
  let low = 0;
  let high = blocks.length;
  while (low + 1 < high) {
    const middle = (low + high) >>> 1;
    if (blocks[middle].getBoundingClientRect().top <= top) low = middle;
    else high = middle;
  }
  const bounds = blocks[low].getBoundingClientRect();
  return { block: low, fraction: (top - bounds.top) / blockSpan(active, low, bounds), ratio };
}

function syncPosition(save = true): void {
  if (!current || !view || loading) return;
  const range = scrollRange(view.scroll);
  const position = readPosition(view);
  setProgress(range === 0 || range - view.scroll.scrollTop <= 1 ? 100 : Math.min(99, Math.floor(position.ratio * 100)));
  if (!save) return;
  current.position = position;
  positions.delete(current.key);
  positions.set(current.key, position);
  if (positions.size > positionLimit) {
    const oldest = positions.keys().next().value;
    if (oldest !== undefined) positions.delete(oldest);
  }
  pendingPosition = { key: current.key, position };
  saveTimer ??= window.setTimeout(persistPositions, 120);
}

function restorePosition(position: Position): void {
  if (!view) return;
  const { scroll, blocks } = view;
  scroll.scrollTop = 0;
  const block = blocks[position.block];
  if (position.ratio >= .999) {
    scroll.scrollTop = scrollRange(scroll);
  } else if (position.ratio > 0 && block) {
    const bounds = block.getBoundingClientRect();
    scroll.scrollTop = bounds.top - topOf(view) + position.fraction * blockSpan(view, position.block, bounds);
  } else if (position.ratio > 0) {
    scroll.scrollTop = position.ratio * scrollRange(scroll);
  }
  syncPosition(false);
}

function clearView(): void {
  if (loading) release(loading.session);
  loading = undefined;
  article.removeEventListener("click", followInternalLink);
  article.removeAttribute("aria-busy");
  view?.events.abort();
  view = undefined;
  article.replaceChildren();
}

function activateView(content: HTMLElement, scroll: HTMLElement): void {
  if (!current) return;
  const events = new AbortController();
  const blocks = Array.from(content.children)
    .filter((child): child is HTMLElement => child instanceof HTMLElement);
  view = { content, scroll, blocks, events };
  scroll.addEventListener("scroll", () => syncPosition(), { signal: events.signal, passive: true });
  scroll.addEventListener("scrollend", persistPositions, { signal: events.signal });
  content.addEventListener("toggle", () => syncPosition(), { signal: events.signal, capture: true });
  content.addEventListener("click", followInternalLink, { signal: events.signal });
  restorePosition(current.position);
  if (current.position.ratio > 0) showNotice("已回到上次阅读位置", 2200);
}

function appendText(text: string, finished: boolean): string {
  const fragment = document.createDocumentFragment();
  let start = 0;
  while (start < text.length) {
    // Preserve the previous reader's block numbers even when a transport
    // boundary lands inside the look-ahead window or a surrogate pair.
    if (!finished && text.length - start < 4096) break;
    const target = Math.min(start + 2048, text.length);
    const nextBreak = text.slice(target, target + 2048).indexOf("\n");
    let end = nextBreak >= 0 ? target + nextBreak + 1 : target;
    const lastCodeUnit = text.charCodeAt(end - 1);
    if (end < text.length && lastCodeUnit >= 0xd800 && lastCodeUnit <= 0xdbff) end += 1;
    const block = document.createElement("div");
    block.textContent = text.slice(start, end);
    fragment.append(block);
    start = end;
  }
  article.append(fragment);
  return text.slice(start);
}

function renderMarkdown(html: string): void {
  const part = markdownSanitizer.sanitize(html, {
    FORBID_TAGS: ["style", "form", "iframe"], RETURN_DOM_FRAGMENT: true,
  });
  if (!part) throw new Error("无法安全显示这段 Markdown。");
  for (const table of part.querySelectorAll("table")) {
    const wrapper = document.createElement("div");
    wrapper.className = "table-scroll";
    table.before(wrapper);
    wrapper.append(table);
  }
  article.append(part);
}

function release(session: number): void {
  if (session) void invoke("release_attachment", { session }).catch(() => {});
}

async function showAttachment(attachment: Attachment): Promise<void> {
  syncPosition();
  persistPositions();
  sheet.close();
  closeSearch(false);
  clearView();
  const key = attachment.name + ":" + attachment.id;
  const position = positions.get(key) ?? defaultPosition;
  current = { key, position };
  filename.textContent = attachment.name;
  home.hidden = true;
  reader.hidden = false;
  notice.hidden = true;
  setProgress(0);
  article.dataset.format = attachment.format;
  const { session, count } = attachment;
  const job: NonNullable<typeof loading> = { session };
  loading = job;
  article.setAttribute("aria-busy", "true");
  textScroll.scrollTop = 0;
  outline.hidden = true;
  let carry = "";
  try {
    for (let index = 0; index < count; index++) {
      const part = index === 0 ? attachment.content :
        await invoke<string>("attachment_chunk", { session, index });
      if (loading !== job) return;
      if (attachment.format === "markdown") renderMarkdown(part);
      else carry = appendText(carry + part, index + 1 === count);
      if (index === 0) {
        filename.focus({ preventScroll: true });
        article.addEventListener("click", followInternalLink);
      }
      if (index + 1 < count && (index === 0 || index % 8 === 0))
        await new Promise<void>(resolve => requestAnimationFrame(() => resolve()));
      if (loading !== job) return;
    }
    const top = textScroll.scrollTop;
    loading = undefined;
    release(session);
    article.removeAttribute("aria-busy");
    article.removeEventListener("click", followInternalLink);
    activateView(article, textScroll);
    if (job.pendingAnchor) followAnchor(job.pendingAnchor);
    else if (top > 0) textScroll.scrollTop = top;
    outline.hidden = !article.querySelector("h1, h2, h3, h4, h5, h6");
    if (!searchRow.hidden) runSearch();
  } catch (error) {
    if (loading === job) {
      back();
      showNotice(String(error), 5500);
    }
  }
}

function back(): void {
  request += 1;
  syncPosition();
  persistPositions();
  closeSearch(false);
  clearView();
  current = undefined;
  notice.hidden = true;
  reader.hidden = true;
  home.hidden = false;
  openFile.focus({ preventScroll: true });
}

function jump(viewTop: number): void {
  if (!view) return;
  view.scroll.scrollTop += viewTop - topOf(view) - 18;
  syncPosition();
}

function followInternalLink(event: MouseEvent): void {
  const target = event.target as Element | null;
  const link = target?.closest("a[href]");
  const href = link?.getAttribute("href");
  if (!href) return;
  event.preventDefault();
  if (!href.startsWith("#")) return;
  let id = href.slice(1);
  try {
    id = decodeURIComponent(id);
  } catch {}
  if (loading) loading.pendingAnchor = id;
  else followAnchor(id);
}

function followAnchor(id: string): void {
  if (!view) return;
  const destination = view.content.ownerDocument.getElementById(id);
  if (destination && view.content.contains(destination)) jump(destination.getBoundingClientRect().top);
}

function showSheet(title: string, panel: HTMLElement): void {
  element("sheet-title").textContent = title;
  outlineList.hidden = panel !== outlineList;
  preferences.hidden = panel !== preferences;
  sheet.showModal();
}

function updateAppearance(): void {
  const dark = theme === "dark" || (theme === "system" && platformTheme.matches);
  document.documentElement.dataset.theme = dark ? "dark" : "light";
  document.documentElement.style.setProperty("--body-size", fontSize + "px");
  element("font-size").textContent = String(fontSize);
  element<HTMLButtonElement>("font-smaller").disabled = fontSize <= 15;
  element<HTMLButtonElement>("font-larger").disabled = fontSize >= 22;
  const input = preferences.querySelector<HTMLInputElement>('input[value="' + theme + '"]');
  if (input) input.checked = true;
}

function changeFont(step: number): void {
  const position = view ? readPosition(view) : defaultPosition;
  fontSize = Math.min(22, Math.max(15, fontSize + step));
  localStorage.setItem(fontKey, String(fontSize));
  updateAppearance();
  restorePosition(position);
  syncPosition();
}

function paintMatches(selected?: Range, ranges: Range[] = []): void {
  const owner = view?.content.ownerDocument.defaultView;
  const total = matches?.count ?? 0;
  if (owner?.CSS.highlights && owner.Highlight) {
    const highlights = new owner.Highlight();
    for (const range of ranges) highlights.add(range);
    owner.CSS.highlights.set("justmd-matches", highlights);
    owner.CSS.highlights.set("justmd-current", new owner.Highlight(...(selected ? [selected] : [])));
  }
  matchCount.textContent = selected ? (selectedMatch + 1) + " / " + total :
    !search.value.trim() ? "" : (searching || loading) ? "查找中…" : "无结果";
  matchPrev.disabled = matchNext.disabled = total < 2;
}

function selectMatch(index: number): void {
  if (!matches?.count) return;
  selectedMatch = (index + matches.count) % matches.count;
  const { ranges, selected } = matches.page(selectedMatch);
  const details = selected.startContainer.parentElement?.closest("details");
  if (details) details.open = true;
  paintMatches(selected, ranges);
  jump(selected.getBoundingClientRect().top);
}

function clearSearch(): void {
  searching?.abort();
  searching = undefined;
  matches = undefined;
  selectedMatch = -1;
  paintMatches();
}

async function runSearch(): Promise<void> {
  clearSearch();
  const query = search.value.trim();
  if (!view || !query) return;
  const job = searching = new AbortController();
  paintMatches();
  try {
    const result = await TextMatches.find(view.content, query, job.signal);
    if (job.signal.aborted) return;
    searching = undefined;
    matches = result;
    if (result.count) selectMatch(0);
    else paintMatches();
  } catch {
    if (job.signal.aborted) return;
    clearSearch();
    showNotice("无法完成查找，请尝试更短的关键词。");
  }
}

function closeSearch(focus = true): void {
  const wasVisible = !searchRow.hidden;
  searchRow.hidden = true;
  find.setAttribute("aria-expanded", "false");
  search.value = "";
  clearSearch();
  if (wasVisible && focus) find.focus({ preventScroll: true });
}

function receiveAttachment(): void {
  receives = receives.then(async () => {
    try {
      const attachment = await invoke<Attachment | null>("receive_attachment");
      if (!attachment) return;
      request += 1;
      void showAttachment(attachment);
    } catch (error) {
      showNotice(String(error), 5500);
    }
  });
}

openFile.addEventListener("click", async () => {
  const token = ++request;
  openFile.disabled = true;
  try {
    const attachment = await invoke<Attachment | null>("pick_attachment");
    if (attachment && token === request) void showAttachment(attachment);
    else if (attachment) release(attachment.session);
  } catch (error) {
    if (token === request) showNotice(String(error), 5500);
  } finally {
    openFile.disabled = false;
  }
});

element("back").addEventListener("click", back);
find.addEventListener("click", () => {
  if (!searchRow.hidden) {
    closeSearch();
    return;
  }
  searchRow.hidden = false;
  find.setAttribute("aria-expanded", "true");
  search.focus();
});
search.addEventListener("input", runSearch);
search.addEventListener("keydown", event => {
  if (event.isComposing) return;
  if (event.key === "Enter") selectMatch(selectedMatch + (event.shiftKey ? -1 : 1));
  if (event.key === "Escape") closeSearch();
});
matchPrev.addEventListener("click", () => selectMatch(selectedMatch - 1));
matchNext.addEventListener("click", () => selectMatch(selectedMatch + 1));
outline.addEventListener("click", () => {
  outlineList.replaceChildren();
  for (const heading of article.querySelectorAll("h1, h2, h3, h4, h5, h6")) {
    const button = document.createElement("button");
    button.type = "button";
    button.textContent = heading.textContent;
    button.addEventListener("click", () => {
      sheet.close();
      jump(heading.getBoundingClientRect().top);
    });
    outlineList.append(button);
  }
  showSheet("目录", outlineList);
});
element("appearance").addEventListener("click", () => showSheet("阅读设置", preferences));
element("font-smaller").addEventListener("click", () => changeFont(-1));
element("font-larger").addEventListener("click", () => changeFont(1));
preferences.addEventListener("change", event => {
  const input = event.target as HTMLInputElement;
  if (input.name !== "theme") return;
  theme = input.value as Theme;
  localStorage.setItem(themeKey, theme);
  updateAppearance();
});
platformTheme.addEventListener("change", updateAppearance);
new ResizeObserver(() => {
  if (current && view) restorePosition(current.position);
}).observe(readingArea);
window.addEventListener("pagehide", () => {
  syncPosition();
  persistPositions();
});
document.addEventListener("visibilitychange", () => {
  if (!document.hidden) return;
  syncPosition();
  persistPositions();
});
updateAppearance();
const restoredPositions = invoke<[string, Position][]>("reading_positions").then(saved => {
  for (const [key, position] of saved) positions.set(key, position);
}).catch(() => {
  showNotice("无法读取阅读位置。");
});
openFile.disabled = true;
void restoredPositions.then(() => {
  openFile.disabled = false;
});
void Promise.all([restoredPositions, listen("attachment-opened", () => {
  void restoredPositions.then(receiveAttachment);
})]).then(receiveAttachment).catch(() => {
  showNotice("无法接收外部附件，请通过打开文件选择。", 5500);
});
