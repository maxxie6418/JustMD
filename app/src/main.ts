import { listen } from "@tauri-apps/api/event";
import { writeText } from "@tauri-apps/plugin-clipboard-manager";
import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { getDocumentCoreStatus } from "./bridge/document-core";
import {
  closeDocumentTab, compareExternal, ignoreExternal, openDroppedDocument, openDocument, openPreviewLink, readDiskStatus,
  readInstantLayout, readInstantPage, readPreview, readPreviewChunk, readSource, reloadExternal, saveConflictCopy,
  saveDocument, selectDocumentTab, setDocumentTabMode, submitEdits,
} from "./bridge/documents";
import type { DocumentInfo, DocumentSelection, DocumentStatus, DocumentTab, HtmlDocument, InstantPage, OpenedDocument, PreviewLayout, TextEdit } from "./bridge/documents";
import { PreviewView } from "./editor/preview/preview";
import type { SourceEditor } from "./editor/source/source-editor";
import type { InstantView } from "./editor/wysiwyg/instant";
import { ConflictDialog } from "./features/status/conflict-dialog";
import type { ConflictMode } from "./features/status/conflict-dialog";
import { Notices, setNoticeDot } from "./features/status/notices";
import { OutlineRail, type Anchor } from "./features/outline";
import { Workbench } from "./features/workbench";
import { bindReadingFonts } from "./features/reading-fonts";
import { DocumentTabs } from "./features/document-tabs";
import { OfflineHtml } from "./features/offline-html";
import { bindAppUpdates } from "./features/app-updates";
import { bindThemeStyle } from "./features/theme-style";
import type { Table, TableDocument } from "./editor/table-model";
import type { TableActions, TableCursor } from "./editor/tables";
import { WorkspaceTree, chooseWorkspace, openWorkspaceFile } from "./features/workspace";

type EditMode = "instant" | "source";
type Mode = "preview" | EditMode;

function element(id: string): HTMLElement {
  return document.getElementById(id)!;
}

function button(id: string): HTMLButtonElement {
  return element(id) as HTMLButtonElement;
}

const openButton = button("open-file");
const folderButton = button("open-folder");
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
const appWindow = getCurrentWindow();

let current: DocumentInfo | undefined;
let currentHtml: HtmlDocument | undefined;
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
let outlineTimer: number | undefined;
let outlineLayout: { version: number; layout: PreviewLayout } | undefined;
let outlineFrame = 0;
let pendingAnchor: { doc: DocumentInfo; anchor: Anchor; mode: Mode } | undefined;
let jumping = false;
let multipleDocuments = false;
let tableCursor: { document: DocumentInfo; placement: TableCursor } | undefined;
let tableCache: { document: DocumentInfo; version: number; value: Promise<TableDocument> } | undefined;

function tableActions(doc: DocumentInfo, version?: number): TableActions {
  return {
    load: () => loadTables(doc, version),
    change: (line, table, change, cursor) => changeTable(doc, line, table, change, cursor),
    restore: (index) => {
      if (tableCursor?.document !== doc || tableCursor.placement.index !== index) return undefined;
      const placement = tableCursor.placement;
      tableCursor = undefined;
      return placement;
    },
    openLink: (url) => { void openPreviewLink(url).catch(reportError); },
  };
}

async function loadTables(doc: DocumentInfo, expected?: number): Promise<TableDocument> {
  if (current !== doc || !await flushEdits()) throw new Error("文档已切换。");
  const version = expected ?? doc.version;
  if (tableCache?.document === doc && tableCache.version === version) return tableCache.value;
  const value = Promise.all([readSource({ ...doc, version }), import("./editor/table-model")])
    .then(([text, { TableDocument }]) => new TableDocument(text));
  const cache = { document: doc, version, value };
  tableCache = cache;
  void value.catch(() => { if (tableCache === cache) tableCache = undefined; });
  return value;
}

function changeTable(doc: DocumentInfo, line: () => number, expected: Table, change: (next: Table) => void, cursor?: TableCursor): void {
  if (current !== doc || mode !== "instant") return;
  void runAction(async () => {
    const model = await loadTables(doc);
    const previous = model.at(line());
    if (!previous?.support || previous.index !== expected.index || previous.body !== expected.body ||
      JSON.stringify(previous.columns) !== JSON.stringify(expected.columns)) throw new Error("表格内容已更新，请重新打开表格操作。");
    const next = structuredClone(previous);
    change(next);
    await updateInstantBlock(doc, model.edits(previous, next), cursor);
  });
}

async function updateInstantBlock(doc: DocumentInfo, edits: TextEdit[], cursor?: TableCursor): Promise<void> {
  if (!edits.length) return;
  const { line, atEnd } = currentPosition();
  const top = canvas.scrollTop;
  useStatus(doc, await submitEdits(doc, edits));
  tableCursor = cursor && { document: doc, placement: cursor };
  await mountInstant(doc, line, atEnd, false);
  canvas.scrollTop = top;
}

function insertInstantBlock(kind: "table" | "mermaid" | "task"): void {
  const doc = current;
  const placement = instant?.insertionLine();
  if (!doc || !placement) return;
  const sample = {
    mermaid: "```mermaid\nflowchart LR\n  A --> B\n```",
    table: "| 列一 | 列二 |\n| --- | --- |\n| 内容 | 内容 |",
    task: "- [ ] 待办事项",
  };
  void runAction(async () => {
    const lines = (await readSource(doc)).split(/\r\n|\r|\n/);
    const atEnd = placement > lines.length;
    const pos = atEnd ? { line: lines.length, column: lines.at(-1)!.length } : { line: placement, column: 0 };
    const prepend = lines.length === 1 && !lines[0] ? "" : "\n\n";
    const block = prepend + sample[kind] + (atEnd ? "\n" : "\n\n");
    await updateInstantBlock(doc, [{ from: pos, to: pos, insert: block }]);
  });
}
const documentModeKey = "justmd.documentOpenMode";
const documentViews = new Map<string, { mode: Mode; line: number; atEnd: boolean; failedVersion?: number }>();

const outline = new OutlineRail(jumpToAnchor, (value) => workbench.setOutline(value));
const workspace = new WorkspaceTree(chooseWorkspaceDocument);
const tabs = new DocumentTabs(switchDocumentTab, closeTab);
const htmlReader = new OfflineHtml(reportError);
const documentModeButtons = document.querySelectorAll<HTMLButtonElement>("button[data-document-mode]");
const workbench = new Workbench({
  outline: (value, shown) => outline.setVisibility(value, shown),
  format: (command) => {
    if (busy || dialog.element.open) return;
    if (mode === "source") source?.format(command);
    if (mode === "instant") {
      if (command === "table" || command === "mermaid" || command === "task") insertInstantBlock(command);
      else instant?.format(command);
    }
  },
  widthChanged: updateStatus,
});
bindReadingFonts(() => {
  preview.remeasureText();
  instant?.remeasureText();
});
bindThemeStyle(() => workbench.closeMenus(), () => {
  preview.remeasureText();
  instant?.remeasureText();
  notices.show("已保存并应用样式");
});
const documentModeReady = localStorage.getItem(documentModeKey) === "tabs"
  ? setDocumentTabMode(true).then((list) => showDocumentOpenMode(true, list)).catch(reportError)
  : Promise.resolve();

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
  saveButton.disabled = button("copy-markdown").disabled = busy || !doc;
  if (!doc) return;
  const { characters, conflict } = doc.status;
  const dirty = isDirty(doc);
  tabs.markDirty(doc.id, dirty);
  const encoding = doc.format.bom ? "UTF-8 BOM" : "UTF-8";
  const format = { none: "", lf: "LF", crlf: "CRLF", cr: "CR", mixed: "混合换行" }[doc.format.lineEnding];
  const width = workbench.documentWidth();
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

  element("save-indicator").hidden = false;
  saveState.dataset.level = editFailure || failedVersion === doc.version ? "important" : conflict ? "warning" : "";
  const text = editFailure ? "编辑尚未同步"
    : conflict ? "自动保存已暂停"
    : saveFlight ? "保存中…"
    : failedVersion === doc.version ? "保存失败"
    : dirty ? "有未保存的修改"
    : "已保存";
  if (saveState.textContent !== text) saveState.textContent = text;
  element("save-detail-state").textContent = text === "已保存" ? "已自动保存" : text;
  element("save-detail-format").textContent = [/\.markdown$/i.test(doc.name) ? ".markdown" : ".md", encoding, format].filter(Boolean).join(" · ");
  element("save-detail-mode").textContent = { preview: "预览", source: "编辑 · 源码", instant: "编辑 · 即时" }[mode];
  dialog.update(doc);
}

function useStatus(doc: DocumentInfo, status: DocumentStatus): void {
  if (current !== doc || status.sequence < doc.status.sequence) return;
  if (doc.version !== status.version) scheduleOutline(doc);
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
  workbench.setDocument(next, Boolean(current));
  updateStatus();
}

function renderPreview(doc: DocumentInfo, layout: PreviewLayout): void {
  const snapshot = { ...doc };
  previewVersion = snapshot.version;
  preview.render(layout, (chunk) => readPreviewChunk(snapshot, chunk), tableActions(doc, snapshot.version), (text, detail) => notices.show(text, detail));
}

function scheduleOutline(doc: DocumentInfo): void {
  clearTimeout(outlineTimer);
  outlineTimer = window.setTimeout(async () => {
    if (current !== doc || pending.length) return;
    const version = doc.version;
    try {
      const layout = await readPreview({ ...doc, version });
      if (current !== doc || doc.version !== version) return;
      outlineLayout = { version, layout };
      outline.setAnchors(layout.anchors);
      outline.showLine(currentPosition().line);
    } catch (error) {
      if (current === doc && doc.version === version && !pending.length) reportError(error);
    }
  }, 170);
}

function jumpToAnchor(anchor: Anchor): void {
  if (!current || busy || instant?.isComposing()) return;
  pendingAnchor = { doc: current, mode, anchor };
  if (jumping) return;
  jumping = true;
  void (async () => {
    while (pendingAnchor) {
      const { doc, mode: view, anchor: selected } = pendingAnchor;
      pendingAnchor = undefined;
      if (current !== doc || mode !== view || busy) continue;
      if (view === "preview") await preview.showAnchor(selected.id);
      else if (view === "instant") await instant?.showHeading(selected.line, selected.title);
      else source?.showLine(selected.line, true, false);
    }
  })().catch(reportError).finally(() => { jumping = false; });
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
  folderButton.disabled = openButton.disabled = previewButton.disabled = editButton.disabled = instantButton.disabled = sourceButton.disabled = true;
  source?.setEditable(false);
  instant?.setEditable(false);
  updateStatus();
  try {
    await documentModeReady;
    if (await flushEdits()) await action();
  } catch (error) {
    reportError(error);
  } finally {
    busy = false;
    folderButton.disabled = openButton.disabled = previewButton.disabled = editButton.disabled = instantButton.disabled = sourceButton.disabled = false;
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

async function mountInstant(doc: DocumentInfo, line: number, atEnd: boolean, focus = true): Promise<void> {
  if (!instant || instantVersion !== doc.version) {
    const [{ InstantView }, layout] = await Promise.all([import("./editor/wysiwyg/instant"), readInstantLayout(doc)]);
    instant?.suspend();
    instant = undefined;
    showMode("instant");
    instant = new InstantView(instantElement, canvas, layout, (page) => fetchInstantPage(doc, page), queueEdits,
      (text, detail) => notices.show(text, detail), tableActions(doc));
    instantVersion = doc.version;
  } else {
    showMode("instant");
  }
  const editor = instant;
  await editor.showLine(line, atEnd);
  if (focus) requestAnimationFrame(() => {
    if (!busy && mode === "instant" && instant === editor) editor.focusVisible(line, atEnd);
  });
}

function releaseDocumentEditors(): void {
  source?.destroy();
  source = undefined;
  sourceVersion = undefined;
  tableCache = tableCursor = undefined;
  instant?.suspend();
  instant = undefined;
  instantVersion = undefined;
}

async function showDocument(result: OpenedDocument, next: Mode, line = 1, atEnd = false): Promise<void> {
  releaseDocumentEditors();
  const { preview: layout, watchError, ...info } = result;
  current = info;
  failedVersion = documentViews.get(info.path)?.failedVersion;
  editFailure = false;
  lastReadError = "";
  clearTimeout(outlineTimer);
  outlineLayout = { version: info.version, layout };
  outline.setAnchors(layout.anchors, true);
  workspace.setActive(info.path);
  showFileName(info);
  canvas.hidden = false;
  element("html-state").hidden = true;
  element("welcome").hidden = true;
  element("view-modes").hidden = false;
  showMode("preview");
  renderPreview(info, layout);
  if (next !== "preview") preferredEditor = next;
  if (next === "source") await mountSource(info, line, atEnd);
  else if (next === "instant") await mountInstant(info, line, atEnd);
  else {
    await preview.showLine(line, atEnd);
    canvas.focus({ preventScroll: true });
  }
  if (watchError) notices.show("源文件监听未启动", watchError, true);
}

async function beforeDocumentSwitch(): Promise<void> {
  if (saveFlight) await saveFlight;
  const doc = current;
  if (!doc) return;
  if (multipleDocuments && isDirty(doc) && !doc.status.conflict && failedVersion !== doc.version) {
    await saveOnce(doc, false);
  }
  documentViews.set(doc.path, { mode, ...currentPosition(), failedVersion });
}

function clearMarkdownCanvas(): void {
  current = undefined;
  clearTimeout(outlineTimer);
  clearTimeout(refreshTimer);
  clearTimeout(saveTimer);
  pendingAnchor = undefined;
  outlineLayout = undefined;
  previewVersion = undefined;
  releaseDocumentEditors();
  preview.clear();
  instantElement.replaceChildren();
  outline.setAnchors([], true);
  showMode("preview");
  for (const id of ["view-modes", "save-indicator", "status-capsule", "external-notice"]) element(id).hidden = true;
  canvas.scrollTop = 0;
}

function showFileName(file: { name: string; path: string }): void {
  filename.hidden = false;
  filename.textContent = file.name;
  filename.title = file.path;
  document.title = file.name + " — JustMD";
}

function showEmptyDocument(): void {
  clearMarkdownCanvas();
  workspace.setActive("");
  filename.hidden = true;
  filename.textContent = filename.title = "";
  document.title = "JustMD";
  element("welcome").hidden = false;
  element("html-state").hidden = true;
  canvas.hidden = false;
  canvas.focus({ preventScroll: true });
}

async function showHtmlDocument(file: HtmlDocument): Promise<void> {
  clearMarkdownCanvas();
  currentHtml = file;
  showFileName(file);
  workspace.setActive(file.path);
  element("html-state").hidden = false;
  canvas.hidden = true;
  await htmlReader.show(file.id);
}

function activeDocumentId(): number | undefined {
  return current?.id ?? currentHtml?.id;
}

async function activateDocument(selection: DocumentSelection, reopen = false): Promise<void> {
  const result = selection.document;
  tabs.render(selection.tabs, result?.id);
  if (selection.errors?.length) notices.show("部分文件无法打开", selection.errors.join("\n"), true);
  if (currentHtml && result?.id === currentHtml.id && !reopen) return;
  if (currentHtml) {
    await htmlReader.hide();
    currentHtml = undefined;
  }
  if (!result) {
    showEmptyDocument();
    return;
  }
  if (result.kind === "html") {
    await showHtmlDocument(result);
    return;
  }
  if (result.id === current?.id) {
    useStatus(current, result.status);
    workspace.setActive(current.path);
  } else {
    const previous = documentViews.get(result.path);
    await showDocument(result, previous?.mode ?? "preview", previous?.line, previous?.atEnd);
  }
  scheduleDiskRefresh();
}

function showDocumentOpenMode(multiple: boolean, list: DocumentTab[]): void {
  multipleDocuments = multiple;
  document.documentElement.dataset.documentMode = multiple ? "tabs" : "single";
  for (const control of documentModeButtons) {
    control.setAttribute("aria-pressed", String((control.dataset.documentMode === "tabs") === multiple));
  }
  tabs.render(list, activeDocumentId());
}

function switchDocumentTab(id: number): void {
  if (id === activeDocumentId() || document.querySelector("dialog[open]")) return;
  void runAction(async () => {
    await beforeDocumentSwitch();
    await activateDocument(await selectDocumentTab(id));
  });
}

function closeTab(id: number): void {
  if (document.querySelector("dialog[open]")) return;
  void runAction(async () => {
    if (id === current?.id) await beforeDocumentSwitch();
    let result = await closeDocumentTab(id);
    if (!result && await tabs.confirmDiscard(id)) result = await closeDocumentTab(id, true);
    if (result) await activateDocument(result);
  });
}

function chooseFile(): void {
  workbench.closeMenus();
  void runAction(async () => {
    await beforeDocumentSwitch();
    const result = await openDocument();
    if (!result) return;
    workbench.collapseWorkspace();
    await activateDocument(result, true);
  });
}

function openDroppedFile(sequence: number): void {
  if (busy || instant?.isComposing() || document.querySelector("dialog[open]")) {
    notices.show("当前操作尚未结束", "请完成操作后重新拖入文件。");
    return;
  }
  workbench.closeMenus();
  void runAction(async () => {
    await beforeDocumentSwitch();
    const result = await openDroppedDocument(sequence);
    await activateDocument(result, true);
  });
}

function chooseFolder(): void {
  workbench.closeMenus();
  void runAction(async () => {
    await beforeDocumentSwitch();
    const listing = await chooseWorkspace();
    if (!listing) return;
    workspace.load(listing);
    workbench.setWorkspace();
    const active = current ?? currentHtml;
    if (active) workspace.setActive(active.path);
    else if (listing.files.length) await activateDocument(await openWorkspaceFile(listing.generation, 0));
    if (!listing.files.length) notices.show("此文件夹没有可阅读的文档", listing.path, true);
    if (listing.skippedDirectories) notices.show("部分文件夹无法读取", `已跳过 ${listing.skippedDirectories} 项。`, true);
  });
}

function chooseWorkspaceDocument(generation: number, index: number): void {
  void runAction(async () => {
    await beforeDocumentSwitch();
    await activateDocument(await openWorkspaceFile(generation, index), true);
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
      const cached = outlineLayout?.version === doc.version ? outlineLayout.layout : undefined;
      const layout = previewVersion !== doc.version ? cached ?? await readPreview(doc) : undefined;
      showMode(next);
      if (layout) {
        renderPreview(doc, layout);
        outlineLayout = { version: doc.version, layout };
        outline.setAnchors(layout.anchors);
      }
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

async function installAppUpdate(): Promise<void> {
  if (busy || instant?.isComposing() || !await flushEdits()) {
    throw new Error("请先完成当前编辑，再安装更新。");
  }
  if (saveFlight) await saveFlight;
  if (current && isDirty(current) && !current.status.conflict && failedVersion !== current.version) {
    await requestSave(false);
  }
  await invoke("install_app_update");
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
folderButton.addEventListener("click", chooseFolder);
button("copy-markdown").addEventListener("click", () => {
  workbench.closeMenus();
  void runAction(async () => {
    if (!current) return;
    await writeText(await readSource(current));
    notices.show("已复制全文 .md 源码");
  });
});
for (const control of documentModeButtons) {
  control.addEventListener("click", () => {
    const multiple = control.dataset.documentMode === "tabs";
    void runAction(async () => {
      if (multiple === multipleDocuments) return;
      const list = await setDocumentTabMode(multiple);
      showDocumentOpenMode(multiple, list);
      localStorage.setItem(documentModeKey, multiple ? "tabs" : "single");
    });
  });
}
button("change-folder").addEventListener("click", chooseFolder);
saveButton.addEventListener("click", () => { workbench.closeMenus(); void requestSave(true); });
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
void listen<number>("document-drop-hover", ({ payload }) => {
  canvas.toggleAttribute("data-file-hover", payload === 1 || (multipleDocuments && payload > 1));
}).catch(reportError);
void listen<number>("document-drop-ready", ({ payload }) => openDroppedFile(payload)).catch(reportError);
void listen<string>("document-drop-rejected", ({ payload }) => notices.show("无法打开拖入的文件", payload)).catch(reportError);
canvas.addEventListener("scroll", () => {
  if (outlineFrame || !current) return;
  outlineFrame = requestAnimationFrame(() => {
    outlineFrame = 0;
    if (current) outline.showLine(currentPosition().line);
  });
}, { passive: true });

const maximize = button("win-max");
async function updateWindowState(): Promise<void> {
  const expanded = await appWindow.isMaximized();
  maximize.dataset.maximized = String(expanded);
  maximize.title = expanded ? "还原窗口" : "最大化";
  maximize.setAttribute("aria-label", maximize.title);
}
maximize.addEventListener("click", () => { void appWindow.toggleMaximize().then(updateWindowState).catch(reportError); });
button("win-min").addEventListener("click", () => { void appWindow.minimize().catch(reportError); });
button("win-close").addEventListener("click", () => {
  void (async () => {
    if (busy || instant?.isComposing() || !await flushEdits()) return;
    if (saveFlight) await saveFlight;
    if (current && isDirty(current) && !current.status.conflict) await requestSave(false);
    await appWindow.close();
  })().catch(reportError);
});
void appWindow.onResized(() => { void updateWindowState().catch(reportError); }).catch(reportError);
void updateWindowState().catch(reportError);
const closeReview = element("close-review") as HTMLDialogElement;
void listen("document-close-review", () => {
  if (closeReview.open) return;
  closeReview.returnValue = "";
  closeReview.showModal();
}).catch(reportError);
closeReview.addEventListener("close", () => {
  if (closeReview.returnValue === "discard") void invoke("discard_and_close").catch(reportError);
});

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
    else if (event.shiftKey) chooseFolder();
    else chooseFile();
  } else if (multipleDocuments && (key === "tab" || (key === "w" && !event.shiftKey))) {
    const active = activeDocumentId();
    if (active === undefined) return;
    if (document.querySelector("dialog[open]")) return;
    event.preventDefault();
    if (key === "w") closeTab(active);
    else {
      const id = tabs.adjacent(active, event.shiftKey);
      if (id !== undefined) switchDocumentTab(id);
    }
  } else if (key === "\\" || key === "e" || key === "/") {
    if (event.shiftKey || document.querySelector("dialog[open]")) return;
    event.preventDefault();
    if (key === "\\") workbench.toggleWorkspace();
    else if (key === "e") switchMode(mode === "preview" ? preferredEditor : "preview");
    else switchMode((mode === "preview" ? preferredEditor : mode) === "instant" ? "source" : "instant");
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
void getDocumentCoreStatus().then(({ version, app_updates }) => {
  coreStatus.textContent = "打开文档开始阅读。";
  if (app_updates) bindAppUpdates(version, () => workbench.closeMenus(), installAppUpdate);
}).catch((error: unknown) => {
  coreStatus.textContent = "无法连接文档内核。";
  reportError(error);
});
