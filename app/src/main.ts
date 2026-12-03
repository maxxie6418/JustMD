import { listen } from "@tauri-apps/api/event";
import { getDocumentCoreStatus } from "./bridge/document-core";
import {
  compareExternal, ignoreExternal, openMarkdown, openPreviewLink, readDiskStatus, readInstantLayout, readInstantPage, readPreview,
  readPreviewChunk, readSource, reloadExternal, saveConflictCopy, saveDocument, submitEdits,
} from "./bridge/documents";
import type { DocumentInfo, DocumentStatus, InstantPage, OpenedDocument, PreviewLayout, TextEdit } from "./bridge/documents";
import { PreviewView } from "./editor/preview/preview";
import type { SourceEditor } from "./editor/source/source-editor";
import type { InstantView } from "./editor/wysiwyg/instant";
import { ConflictDialog } from "./features/status/conflict-dialog";
import type { ConflictMode } from "./features/status/conflict-dialog";
import { Notices, setNoticeDot } from "./features/status/notices";

type EditMode = "instant" | "source";
type Mode = "preview" | EditMode;

function element(id: string): HTMLElement {
  return document.getElementById(id)!;
}

function button(id: string): HTMLButtonElement {
  return element(id) as HTMLButtonElement;
}

const openButton = button("open-file");
const saveButton = button("save-file");
const previewButton = button("preview-mode");
const editButton = button("edit-mode");
const instantButton = button("instant-mode");
const sourceButton = button("source-mode");
const editorModes = element("editor-modes") as HTMLDetailsElement;
const canvas = element("reading-canvas");
const previewElement = element("preview");
const instantElement = element("instant");
const sourceElement = element("source");
const filename = element("file-name");
const saveState = element("save-state");
const preview = new PreviewView(previewElement, canvas);
const notices = new Notices(element("info-notices"), element("keep-notices") as HTMLInputElement);
const dialog = new ConflictDialog();

let current: DocumentInfo | undefined;
let source: SourceEditor | undefined;
let sourceVersion: number | undefined;
let instant: InstantView | undefined;
let instantVersion: number | undefined;
let preferredEditor: EditMode = "instant";
let mode: Mode = "preview";
let previewVersion: number | undefined;
let busy = false;
let saveTimer: number | undefined;
let refreshTimer: number | undefined;
let saveFlight: Promise<void> | undefined;
let failedVersion: number | undefined;
let editFailure = false;
let lastReadError = "";
const pending: TextEdit[][] = [];
let committing: Promise<boolean> | undefined;

function reportError(error: unknown): void {
  const message = String(error);
  if (dialog.element.open) dialog.message(message);
  else notices.show("操作失败", message, true);
}

function isDirty(doc: DocumentInfo): boolean {
  return pending.length > 0 || doc.version !== doc.status.savedVersion;
}

function updateStatus(): void {
  const doc = current;
  saveButton.disabled = busy || !doc;
  if (!doc) return;
  const { characters, conflict } = doc.status;
  const dirty = isDirty(doc);
  const encoding = doc.format.bom ? "UTF-8 BOM" : "UTF-8";
  const format = { none: "", lf: "LF", crlf: "CRLF", cr: "CR", mixed: "混合换行" }[doc.format.lineEnding];
  const width = Math.round(Math.min(canvas.clientWidth, 808) - 48);
  element("status-capsule").hidden = false;
  element("document-status").textContent = characters.toLocaleString("zh-CN") + " 字";
  element("document-details").textContent = [
    "预计阅读　" + (characters > 0 ? "约 " + Math.ceil(characters / 400) + " 分钟" : "不足 1 分钟"),
    "当前模式　" + { source: "源码", instant: "即时", preview: "预览" }[mode],
    "文档宽度　" + width + " px",
    "编码格式　" + [encoding, format].filter(Boolean).join(" · "),
  ].join("\n");
  element("external-notice").hidden = !conflict || conflict.ignored;
  setNoticeDot(element("external-dot"), dirty ? "important" : "warning");

  saveState.hidden = false;
  saveState.dataset.level = editFailure || failedVersion === doc.version ? "important" : conflict ? "warning" : "";
  const text = editFailure ? "编辑尚未同步"
    : conflict ? "自动保存已暂停"
    : saveFlight ? "保存中…"
    : failedVersion === doc.version ? "保存失败"
    : dirty ? "有未保存的修改"
    : "已保存";
  if (saveState.textContent !== text) saveState.textContent = text;
  saveState.title = [encoding, format].filter(Boolean).join(" · ");
  dialog.update(doc);
}

function useStatus(doc: DocumentInfo, status: DocumentStatus): void {
  if (current !== doc || status.sequence < doc.status.sequence) return;
  doc.status = status;
  doc.version = status.version;
  updateStatus();
}

function showMode(next: Mode): void {
  if (mode !== next && mode === "preview") preview.suspend();
  if (mode !== next && mode === "instant") instant?.suspend();
  mode = next;
  previewElement.hidden = next !== "preview";
  instantElement.hidden = next !== "instant";
  sourceElement.hidden = next !== "source";
  previewButton.setAttribute("aria-pressed", String(next === "preview"));
  editButton.setAttribute("aria-pressed", String(next !== "preview"));
  instantButton.setAttribute("aria-pressed", String(next === "instant"));
  sourceButton.setAttribute("aria-pressed", String(next === "source"));
  if (next === "preview") preview.resume();
  if (next === "instant") instant?.resume();
  updateStatus();
}

function renderPreview(doc: DocumentInfo, layout: PreviewLayout): void {
  const snapshot = { ...doc };
  previewVersion = snapshot.version;
  preview.render(layout, (chunk) => readPreviewChunk(snapshot, chunk));
}

async function commitEdits(doc: DocumentInfo): Promise<boolean> {
  try {
    while (pending.length) {
      const status = await submitEdits(doc, pending[0]);
      pending.shift();
      editFailure = false;
      useStatus(doc, status);
    }
    return true;
  } catch (error) {
    editFailure = true;
    updateStatus();
    reportError(error);
    return false;
  }
}

function flushEdits(): Promise<boolean> {
  if (!current || !pending.length) return Promise.resolve(true);
  committing ??= commitEdits(current).finally(() => { committing = undefined; });
  return committing;
}

function scheduleSave(): void {
  clearTimeout(saveTimer);
  if (!current || current.status.conflict || !isDirty(current) || editFailure) return;
  if (failedVersion === current.version && !pending.length) return;
  saveTimer = window.setTimeout(() => void requestSave(false), 300);
}

function queueEdits(edits: TextEdit[]): void {
  pending.push(edits);
  editFailure = false;
  updateStatus();
  void flushEdits();
  scheduleSave();
}

async function runAction(action: () => Promise<void>): Promise<void> {
  if (busy || instant?.isComposing()) return;
  busy = true;
  openButton.disabled = previewButton.disabled = editButton.disabled = instantButton.disabled = sourceButton.disabled = true;
  source?.setEditable(false);
  instant?.setEditable(false);
  updateStatus();
  try {
    if (await flushEdits()) await action();
  } catch (error) {
    reportError(error);
  } finally {
    busy = false;
    openButton.disabled = previewButton.disabled = editButton.disabled = instantButton.disabled = sourceButton.disabled = false;
    source?.setEditable(true);
    instant?.setEditable(true);
    updateStatus();
    scheduleSave();
  }
}

function focusEditor(editor: SourceEditor): void {
  requestAnimationFrame(() => {
    if (!busy && mode === "source" && source === editor) editor.focus();
  });
}

async function mountSource(doc: DocumentInfo, line: number, atEnd = false): Promise<void> {
  if (source && sourceVersion !== doc.version) {
    source.destroy();
    source = undefined;
  }
  const isNew = !source;
  if (!source) {
    const [{ SourceEditor }, text] = await Promise.all([import("./editor/source/source-editor"), readSource(doc)]);
    showMode("source");
    source = new SourceEditor(sourceElement, text, queueEdits);
    sourceVersion = doc.version;
  } else {
    showMode("source");
  }
  source.showLine(line, isNew, atEnd);
  focusEditor(source);
}

async function fetchInstantPage(doc: DocumentInfo, page: InstantPage) {
  while (current === doc && mode === "instant") {
    if (!await flushEdits()) throw new Error("当前编辑尚未同步。");
    const version = doc.version;
    try {
      const result = await readInstantPage(doc, { ...page });
      if (!pending.length && doc.version === version) return result;
    } catch (error) {
      if (!pending.length && doc.version === version) throw error;
    }
  }
  throw new Error("当前文件或编辑模式已切换。");
}

async function mountInstant(doc: DocumentInfo, line: number, atEnd: boolean): Promise<void> {
  if (!instant || instantVersion !== doc.version) {
    const [{ InstantView }, layout] = await Promise.all([import("./editor/wysiwyg/instant"), readInstantLayout(doc)]);
    instant?.suspend();
    instant = undefined;
    showMode("instant");
    instant = new InstantView(instantElement, canvas, layout, (page) => fetchInstantPage(doc, page), queueEdits,
      (text) => notices.show(text));
    instantVersion = doc.version;
  } else {
    showMode("instant");
  }
  const editor = instant;
  await editor.showLine(line, atEnd);
  requestAnimationFrame(() => {
    if (!busy && mode === "instant" && instant === editor) editor.focusVisible(line, atEnd);
  });
}

async function showDocument(result: OpenedDocument, next: Mode, line = 1): Promise<void> {
  source?.destroy();
  source = undefined;
  sourceVersion = undefined;
  instant?.suspend();
  instant = undefined;
  instantVersion = undefined;
  const { preview: layout, watchError, ...info } = result;
  current = info;
  failedVersion = undefined;
  editFailure = false;
  lastReadError = "";
  filename.hidden = false;
  filename.textContent = info.name;
  filename.title = info.path;
  document.title = info.name + " — JustMD";
  element("welcome").hidden = true;
  element("view-modes").hidden = false;
  showMode("preview");
  renderPreview(info, layout);
  if (next === "source") await mountSource(info, line);
  else if (next === "instant") await mountInstant(info, line, false);
  else {
    await preview.showLine(line, false);
    canvas.focus({ preventScroll: true });
  }
  if (watchError) notices.show("源文件监听未启动", watchError, true);
}

function chooseFile(): void {
  void runAction(async () => {
    const result = await openMarkdown();
    if (!result) return;
    if (result.id === current?.id) useStatus(current, result.status);
    else await showDocument(result, "preview");
    scheduleDiskRefresh();
  });
}

function switchMode(next: Mode): void {
  editorModes.open = false;
  if (!current || mode === next) return;
  const { line, atEnd } = currentPosition();
  void runAction(async () => {
    const doc = current!;
    if (mode === "instant") instantVersion = doc.version;
    if (mode === "source") sourceVersion = doc.version;
    if (next !== "preview") preferredEditor = next;
    if (next === "source") {
      await mountSource(doc, line, atEnd);
    } else if (next === "instant") {
      await mountInstant(doc, line, atEnd);
    } else {
      const layout = previewVersion !== doc.version ? await readPreview(doc) : undefined;
      showMode(next);
      if (layout) renderPreview(doc, layout);
      await preview.showLine(line, atEnd);
      canvas.focus({ preventScroll: true });
    }
  });
}

function currentPosition(): { line: number; atEnd: boolean } {
  if (mode === "source") {
    const viewport = canvas.getBoundingClientRect();
    return { line: source?.visibleLine(viewport.top) ?? 1, atEnd: canvas.scrollTop > 0 && source?.isEndVisible(viewport.bottom) === true };
  }
  if (mode === "instant") return { line: instant?.visibleLine() ?? 1, atEnd: instant?.atEnd() ?? false };
  return { line: preview.visibleLine(), atEnd: preview.atEnd() };
}

async function saveOnce(doc: DocumentInfo, manual: boolean): Promise<void> {
  if (!await flushEdits() || current !== doc) return;
  const version = doc.version;
  try {
    const result = await saveDocument(doc);
    if (current !== doc) return;
    failedVersion = undefined;
    useStatus(doc, result.status);
    if (manual && result.outcome === "conflict") {
      await runAction(() => showComparison("save"));
    } else if (manual && (result.outcome === "saved" || result.outcome === "unchanged")) {
      notices.show("文件已保存");
    }
  } catch (error) {
    if (current !== doc) return;
    failedVersion = version;
    reportError(error);
  }
}

async function requestSave(manual: boolean): Promise<void> {
  if (!current || busy || dialog.element.open) return;
  if (saveFlight) {
    if (!manual) return;
    await saveFlight;
  }
  if (!current || busy || saveFlight || dialog.element.open) return;
  if (!manual && !isDirty(current)) return;
  clearTimeout(saveTimer);
  const task = saveOnce(current, manual);
  saveFlight = task;
  updateStatus();
  try {
    await task;
  } finally {
    saveFlight = undefined;
    updateStatus();
    scheduleSave();
  }
}

async function refreshDiskState(): Promise<void> {
  const doc = current;
  if (!doc) return;
  try {
    const status = await readDiskStatus(doc.id);
    lastReadError = "";
    useStatus(doc, status);
  } catch (error) {
    if (current === doc && String(error) !== lastReadError) {
      lastReadError = String(error);
      notices.show("暂时无法读取源文件", lastReadError, true);
    }
  }
}

function scheduleDiskRefresh(): void {
  clearTimeout(refreshTimer);
  refreshTimer = window.setTimeout(() => void refreshDiskState(), 100);
}

async function showComparison(next: ConflictMode): Promise<void> {
  const doc = current;
  if (!doc) return;
  const readable = mode !== "source";
  const view = await compareExternal(doc.id, readable);
  useStatus(doc, view.status);
  if (view.comparison) dialog.show(doc, view, next, readable);
  else dialog.close();
}

function updateFromDisk(fromDialog: boolean): void {
  const doc = current;
  const conflict = doc?.status.conflict;
  if (!doc || !conflict) return;
  if (isDirty(doc) && (!fromDialog || dialog.mode === "detail")) {
    if (!fromDialog) void runAction(() => showComparison("reload"));
    else dialog.setMode("reload");
    return;
  }
  const review = fromDialog ? dialog.reviewed : { token: conflict.token, version: doc.version };
  if (!review) return;
  void runAction(async () => {
    const { line } = currentPosition();
    const result = await reloadExternal(doc.id, review.version, review.token);
    useStatus(doc, result.status);
    if (result.document) {
      dialog.close();
      await showDocument(result.document, mode, line);
      notices.show("已更新源文件内容");
    } else if (!fromDialog) {
      await showComparison("detail");
    } else {
      dialog.message("源文件版本已变化，请刷新对比。");
    }
  });
}

function ignoreChange(fromDialog: boolean): void {
  const doc = current;
  const token = fromDialog ? dialog.reviewed?.token : doc?.status.conflict?.token;
  if (!doc || token === undefined) return;
  void runAction(async () => {
    const status = await ignoreExternal(doc.id, token);
    useStatus(doc, status);
    if (status.conflict?.ignored) dialog.close();
  });
}

function overwriteChange(): void {
  const doc = current;
  const review = dialog.reviewed;
  if (!doc || !review) return;
  void runAction(async () => {
    const result = await saveDocument({ ...doc, version: review.version }, review.token);
    useStatus(doc, result.status);
    if (result.outcome === "saved") {
      failedVersion = undefined;
      dialog.close();
      notices.show("文件已覆盖更新");
    } else {
      dialog.message("版本已变化，请刷新对比。");
    }
  });
}

function saveCopy(): void {
  const doc = current;
  if (!doc) return;
  void runAction(async () => {
    const copy = await saveConflictCopy(doc);
    if (!copy) return;
    dialog.close();
    notices.show("副本已保存", copy);
    scheduleDiskRefresh();
  });
}

openButton.addEventListener("click", chooseFile);
saveButton.addEventListener("click", () => { void requestSave(true); });
previewButton.addEventListener("click", () => switchMode("preview"));
editButton.addEventListener("click", () => switchMode(preferredEditor));
instantButton.addEventListener("click", () => switchMode("instant"));
sourceButton.addEventListener("click", () => switchMode("source"));
button("external-update").addEventListener("click", () => updateFromDisk(false));
button("external-ignore").addEventListener("click", () => ignoreChange(false));
button("external-detail").addEventListener("click", () => { void runAction(() => showComparison("detail")); });
button("conflict-refresh").addEventListener("click", () => { void runAction(() => showComparison(dialog.mode)); });
button("conflict-reload").addEventListener("click", () => updateFromDisk(true));
button("conflict-discard").addEventListener("click", () => updateFromDisk(true));
button("conflict-ignore").addEventListener("click", () => ignoreChange(true));
button("conflict-overwrite").addEventListener("click", overwriteChange);
button("conflict-copy").addEventListener("click", saveCopy);
window.addEventListener("focus", scheduleDiskRefresh);
window.addEventListener("resize", updateStatus);
void listen("document-disk-changed", scheduleDiskRefresh).catch(reportError);

const gutters = element("instant-gutters") as HTMLInputElement;
gutters.checked = localStorage.getItem("justmd.instantGutters") !== "no";
instantElement.dataset.gutters = String(gutters.checked);
gutters.addEventListener("change", () => {
  instantElement.dataset.gutters = String(gutters.checked);
  localStorage.setItem("justmd.instantGutters", gutters.checked ? "yes" : "no");
});

document.addEventListener("keydown", (event) => {
  if (event.isComposing || (!event.ctrlKey && !event.metaKey) || event.altKey) return;
  const key = event.key.toLowerCase();
  if (key === "s" || key === "o") {
    event.preventDefault();
    if (document.querySelector("dialog[open]")) return;
    if (key === "s") void requestSave(true);
    else chooseFile();
  } else if (current && mode === "preview" && event.key === "End" && !event.shiftKey) {
    event.preventDefault();
    void preview.showLine(1, true);
  }
});

previewElement.addEventListener("click", (event) => {
  const link = (event.target as Element | null)?.closest<HTMLAnchorElement>("a[href]");
  if (!link) return;
  event.preventDefault();
  const href = link.getAttribute("href");
  if (!href) return;
  if (href.startsWith("#")) {
    void Promise.resolve().then(() => preview.showAnchor(decodeURIComponent(href.slice(1)))).catch(reportError);
  } else {
    void openPreviewLink(href).catch(reportError);
  }
});

instantElement.addEventListener("click", (event) => {
  const link = (event.target as Element | null)?.closest<HTMLAnchorElement>("a[href]");
  if (!link) return;
  event.preventDefault();
  const href = link.getAttribute("href");
  if (href && (event.ctrlKey || event.metaKey) && /^(https?|mailto):/i.test(href)) {
    void openPreviewLink(href).catch(reportError);
  }
});

dialog.element.addEventListener("click", (event) => {
  if ((event.target as Element | null)?.closest("a[href]")) event.preventDefault();
});

const coreStatus = element("core-status");
void getDocumentCoreStatus().then(() => {
  coreStatus.textContent = "打开 Markdown 文件开始阅读。";
}).catch((error: unknown) => {
  coreStatus.textContent = "无法连接文档内核。";
  reportError(error);
});
