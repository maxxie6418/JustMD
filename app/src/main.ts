import { listen } from "@tauri-apps/api/event";
import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { getDocumentCoreStatus } from "./bridge/document-core";
import {
  closeDocumentTab, compareExternal, completeWindowClose, exportDocument, ignoreExternal, listRecentDocuments, listUnsavedDocuments, newDocument, openDroppedDocument, openDocument,
  openInitialDrop, openPreviewLink, openRecentDocument, readDiskStatus, readTableSource,
  readInstantLayout, readInstantPage, readOutline, readPreview, readPreviewChunk, readSource, reloadExternal, saveConflictCopy,
  saveDraft, selectDocumentTab, setDocumentTabMode, submitEdits,
} from "./bridge/documents";
import type { DocumentInfo, DocumentSelection, DocumentStatus, DocumentTab, ExportFormat, HtmlDocument, InstantPage, OpenedDocument, PreviewLayout, TextEdit, UnsavedDocument } from "./bridge/documents";
import { PreviewView } from "./editor/preview/preview";
import type { SourceEditor } from "./editor/source/source-editor";
import type { InstantView } from "./editor/wysiwyg/instant";
import { ConflictDialog } from "./features/status/conflict-dialog";
import type { ConflictMode } from "./features/status/conflict-dialog";
import { Notices, setNoticeDot } from "./features/status/notices";
import { OutlineRail, type Anchor } from "./features/outline";
import { Workbench } from "./features/workbench";
import { bindReadingFonts } from "./features/reading-fonts";
import { DocumentFind, locateText } from "./features/document-find";
import { DocumentTabs } from "./features/document-tabs";
import { OfflineHtml } from "./features/offline-html";
import { bindAppUpdates } from "./features/app-updates";
import { RecentDocuments } from "./features/recent-documents";
import { WorkspaceTree, chooseWorkspace, openWorkspaceFile } from "./features/workspace";
import type { TableControls } from "./editor/table-controls";
import { AutoSave } from "./features/auto-save";
import { DocumentPersistence } from "./features/document-persistence";
import type { ReadingAnchor } from "./editor/viewport/sections";

type EditMode = "instant" | "source";
type Mode = "preview" | EditMode;
type ViewPosition = { line: number; atEnd: boolean; anchor?: ReadingAnchor };

const viewPreferenceKey = "justmd.readingView";
const editPreferenceKey = "justmd.readingEditor";
const documentViewKey = (path: string) => "justmd.readingView:" + path;
const isMode = (value: unknown): value is Mode => value === "preview" || value === "instant" || value === "source";

function savedMode(key: string): Mode | undefined {
  const value = localStorage.getItem(key);
  return isMode(value) ? value : undefined;
}

function element(id: string): HTMLElement {
  return document.getElementById(id)!;
}

function button(id: string): HTMLButtonElement {
  return element(id) as HTMLButtonElement;
}

const openButton = button("open-file");
const newButton = button("new-file");
const welcomeOpen = button("welcome-open");
const welcomeNew = button("welcome-new");
const folderButton = button("open-folder");
const treeNewButton = button("tree-new-file");
const saveButton = button("save-file");
const copyMarkdown = button("copy-markdown");
const findButton = button("find-document");
const titleFindButton = button("title-document-find");
const exports = [...document.querySelectorAll<HTMLButtonElement>("button[data-export]")];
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
const notices = new Notices(element("info-notices"), element("keep-notices") as HTMLInputElement);
const preview = new PreviewView(previewElement, canvas, (title, detail) => notices.show(title, detail));
const dialog = new ConflictDialog();
const appWindow = getCurrentWindow();

let current: DocumentInfo | undefined;
let currentHtml: HtmlDocument | undefined;
let source: SourceEditor | undefined;
let sourceVersion: number | undefined;
let instant: InstantView | undefined;
let instantVersion: number | undefined;
let preferredEditor: EditMode = localStorage.getItem(editPreferenceKey) === "source" ? "source" : "instant";
let mode: Mode = "preview";
let previewVersion: number | undefined;
let selectedCount = 0;
let busy = false;
let exporting = false;
let refreshTimer: number | undefined;
let lastReadError = "";
let outlineTimer: number | undefined;
let outlineFrame = 0;
let pendingAnchor: { doc: DocumentInfo; anchor: Anchor; mode: Mode } | undefined;
let jumping = false;
let multipleDocuments = false;
let tableControls: TableControls | undefined;
let tableControlsReady: Promise<TableControls> | undefined;
const documentModeKey = "justmd.documentOpenMode";
const documentViews = new Map<string, ViewPosition & { mode: Mode }>();
const persistence = new DocumentPersistence(useStatus, updateStatus, reportError);
const autoSave = new AutoSave(saveAutomatically);

const outline = new OutlineRail(jumpToAnchor, (value) => workbench.setOutline(value));
const workspace = new WorkspaceTree(chooseWorkspaceDocument);
const tabs = new DocumentTabs(switchDocumentTab, closeTab);
const htmlReader = new OfflineHtml(reportError);
const recent = new RecentDocuments(chooseRecent);
const recentReady = listRecentDocuments().then((entries) => recent.render(entries)).catch(reportError);
const documentModeSelect = element("document-open-mode") as HTMLSelectElement;
const workbench = new Workbench({
  outline: (value, shown) => outline.setVisibility(value, shown),
  chooseWorkspace: chooseFolder,
  startEditing: () => switchMode(preferredEditor),
  format: (command) => {
    if (busy || dialog.element.open) return;
    if (mode === "source") source?.format(command);
    if (mode === "instant") {
      if (command === "table") insertInstantTable();
      else instant?.format(command);
    }
  },
  widthChanged: updateStatus,
});
const documentFind = new DocumentFind(
  async () => {
    const doc = current;
    if (!doc || !await persistence.flush() || doc !== current) return;
    return readSource(doc);
  },
  async (match, query) => {
    const currentMode = mode;
    if (currentMode === "source") return source?.findRange(match.line, match.column, match.length);
    const block = currentMode === "instant" ? await instant?.findBlock(match.line) : await preview.findBlock(match.line);
    if (!block?.isConnected || currentMode !== mode) return;
    const range = locateText(block, query, match.occurrence);
    if (range) block.scrollIntoView({ block: "nearest" });
    return range;
  },
  () => canvas.focus({ preventScroll: true }),
  reportError,
);
bindReadingFonts(() => {
  preview.remeasureText();
  instant?.remeasureText();
});
void import("./features/reading-styles").then(({ bindReadingStyles }) => {
  bindReadingStyles(() => workbench.closeMenus(), () => {
    preview.remeasureText();
    instant?.remeasureText();
  });
}).catch(reportError);
const documentModeReady = localStorage.getItem(documentModeKey) === "tabs"
  ? setDocumentTabMode(true).then((list) => showDocumentOpenMode(true, list)).catch(reportError)
  : Promise.resolve();

function reportError(error: unknown): void {
  const message = String(error);
  if (dialog.element.open) dialog.message(message);
  else notices.show("操作失败", message, true);
}

function updateDocumentCount(total: number): void {
  const capsule = element("document-status");
  const text = selectedCount ? `选中 ${selectedCount.toLocaleString("zh-CN")} 字` : total.toLocaleString("zh-CN") + " 字";
  if (capsule.textContent !== text) capsule.textContent = text;
}
document.addEventListener("selectionchange", () => {
  if (!current) return;
  const selection = document.getSelection();
  const range = selection?.rangeCount ? selection.getRangeAt(0) : undefined;
  const containsSelection = range && !range.collapsed && canvas.contains(range.commonAncestorContainer);
  let count = 0;
  if (containsSelection) for (const character of String(selection)) if (!/\s/u.test(character)) count++;
  if (count === selectedCount) return;
  selectedCount = count;
  updateDocumentCount(current.status.characters);
});

function updateStatus(): void {
  const doc = current;
  saveButton.disabled = busy || !doc;
  copyMarkdown.disabled = busy || !doc;
  findButton.disabled = titleFindButton.disabled = busy || !doc;
  for (const control of exports) control.disabled = busy || !doc || exporting;
  if (!doc) return;
  const { characters, conflict } = doc.status;
  const dirty = persistence.isDirty(doc);
  const editFailure = persistence.hasEditFailure(doc);
  const saveFailure = persistence.hasSaveFailure(doc);
  tabs.markDirty(doc.id, dirty || doc.draft);
  const encoding = doc.format.bom ? "UTF-8 BOM" : "UTF-8";
  const format = { none: "", lf: "LF", crlf: "CRLF", cr: "CR", mixed: "混合换行" }[doc.format.lineEnding];
  const width = workbench.documentWidth();
  element("status-capsule").hidden = false;
  updateDocumentCount(characters);
  const modeLabel = { source: "编辑 · 源码", instant: "编辑 · 即时", preview: "预览模式" }[mode];
  const formatLabel = [encoding, format].filter(Boolean).join(" · ");
  element("document-reading-time").textContent = `约 ${Math.max(1, Math.ceil(characters / 350))} 分钟`;
  element("document-mode-detail").textContent = modeLabel;
  element("document-width-detail").textContent = width + " px";
  element("document-format-detail").textContent = formatLabel;
  element("external-notice").hidden = !conflict || conflict.ignored;
  setNoticeDot(element("external-dot"), dirty ? "important" : "warning");

  element("save-indicator").hidden = false;
  saveState.dataset.level = editFailure || saveFailure ? "important" : conflict ? "warning" : "";
  const text = editFailure ? "编辑尚未同步"
    : conflict ? "自动保存已暂停"
    : persistence.isSavingDocument(doc.id) ? (doc.draft ? "缓存中…" : "保存中…")
    : saveFailure ? "保存失败"
    : doc.draft ? (dirty ? "未命名草稿" : "草稿已缓存")
    : dirty ? "有未保存的修改"
    : "已保存";
  if (saveState.textContent !== text) saveState.textContent = text;
  element("save-detail-state").textContent = doc.draft && !conflict ? "未选择正式保存位置" : text;
  element("save-detail-format").textContent = formatLabel;
  element("save-detail-mode").textContent = modeLabel;
  dialog.update(doc);
}

function useStatus(doc: DocumentInfo, status: DocumentStatus): void {
  if (current !== doc || status.sequence < doc.status.sequence) return;
  if (doc.version !== status.version) scheduleOutline(doc);
  doc.status = status;
  doc.version = status.version;
  updateStatus();
  scheduleSave();
}

function showMode(next: Mode): void {
  if (mode !== next) selectedCount = 0;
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
  if (!current) documentFind.close();
  else documentFind.refresh();
  updateStatus();
}

function renderPreview(doc: DocumentInfo, layout: PreviewLayout): void {
  const snapshot = { ...doc };
  previewVersion = snapshot.version;
  preview.render(layout, (chunk) => readPreviewChunk(snapshot, chunk));
  tableControlsReady ??= import("./editor/table-controls").then(({ TableControls }) => tableControls = new TableControls(
    previewElement, instantElement, loadTable, (url) => { void openPreviewLink(url).catch(reportError); }, reportError,
  ));
  void tableControlsReady.then((controls) => {
    if (current === doc) controls.setFrontmatter(layout.tableFrontmatter, doc.id);
  }).catch(reportError);
}

async function loadTable(index: number, inline = false) {
  const doc = current;
  if (!doc || busy || mode !== "instant" || instant?.isComposing() || !await persistence.flush() || current !== doc) {
    throw new Error("当前表格暂不可编辑。");
  }
  const version = doc.version;
  const source = await readTableSource(doc, index);
  const write = async (edits: TextEdit[]) => {
    if (!edits.length) return;
    if (current !== doc || doc.version !== version || mode !== "instant") throw new Error("文档已更新，请重新打开表格操作。");
    if (!inline) {
      await applyInstantStructure(doc, edits, currentPosition().line);
      return;
    }
    const { line, atEnd, anchor } = currentPosition();
    instant?.setEditable(false);
    try {
      useStatus(doc, await submitEdits(doc, edits));
      await mountInstant(doc, line, atEnd, anchor, false);
    } finally {
      instant?.setEditable(!busy);
      scheduleSave();
    }
  };
  return { source, commit: (edits: TextEdit[]) => inline ? write(edits) : runAction(() => write(edits)) };
}

async function applyInstantStructure(doc: DocumentInfo, edits: TextEdit[], line: number): Promise<void> {
  const status = await submitEdits(doc, edits);
  useStatus(doc, status);
  const preview = await readPreview(doc);
  await showDocument({ ...doc, kind: "markdown", preview, watchError: null }, "instant", line);
}

async function exportCurrent(format: ExportFormat): Promise<void> {
  const doc = current;
  if (!doc || busy || exporting || editorIsComposing()) return;
  workbench.closeMenus();
  exporting = true;
  updateStatus();
  try {
    if (!await flushDocumentEdits() || current !== doc) return;
    const name = await exportDocument(doc, format);
    if (name) notices.show("导出完成", name);
  } catch (error) { reportError(error); }
  finally { exporting = false; updateStatus(); }
}

function insertInstantTable(): void {
  void runAction(async () => {
    const doc = current;
    if (!doc || mode !== "instant") return;
    const patch = instant?.tableEdit();
    if (patch) await applyInstantStructure(doc, [patch.edit], patch.line);
  });
}

function scheduleOutline(doc: DocumentInfo): void {
  clearTimeout(outlineTimer);
  outlineTimer = window.setTimeout(async () => {
    if (current !== doc || persistence.hasPending) return;
    const version = doc.version;
    try {
      const anchors = await readOutline({ ...doc, version });
      if (current !== doc || doc.version !== version) return;
      outline.setAnchors(anchors);
      outline.showLine(currentPosition().line);
    } catch (error) {
      if (current === doc && doc.version === version && !persistence.hasPending) reportError(error);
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

function scheduleSave(): void {
  const doc = current;
  if (doc) autoSave.observe(doc, persistence.canAutoSave(doc));
}

function queueEdits(edits: TextEdit[]): void {
  if (current) persistence.enqueue(current, edits);
  scheduleSave();
}

async function flushDocumentEdits(): Promise<boolean> {
  if (tableControls && !await tableControls.finishTextEdit()) return false;
  return persistence.flush();
}

async function runAction(action: () => Promise<void>): Promise<void> {
  if (busy || editorIsComposing()) return;
  busy = true;
  folderButton.disabled = openButton.disabled = newButton.disabled = treeNewButton.disabled = welcomeOpen.disabled = welcomeNew.disabled =
    previewButton.disabled = editButton.disabled = instantButton.disabled = sourceButton.disabled = true;
  source?.setEditable(false);
  instant?.setEditable(false);
  updateStatus();
  try {
    await Promise.all([documentModeReady, recentReady]);
    if (await flushDocumentEdits()) await action();
  } catch (error) {
    reportError(error);
  } finally {
    busy = false;
    folderButton.disabled = openButton.disabled = newButton.disabled = treeNewButton.disabled = welcomeOpen.disabled = welcomeNew.disabled =
      previewButton.disabled = editButton.disabled = instantButton.disabled = sourceButton.disabled = false;
    source?.setEditable(true);
    instant?.setEditable(true);
    updateStatus();
    scheduleSave();
  }
}

function editorIsComposing(): boolean {
  return source?.isComposing() === true || instant?.isComposing() === true || tableControls?.isComposing === true;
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
    if (!await persistence.flush()) throw new Error("当前编辑尚未同步。");
    const version = doc.version;
    try {
      const result = await readInstantPage(doc, { ...page });
      if (!persistence.hasPending && doc.version === version) return result;
    } catch (error) {
      if (!persistence.hasPending && doc.version === version) throw error;
    }
  }
  throw new Error("当前文件或编辑模式已切换。");
}

async function mountInstant(doc: DocumentInfo, line: number, atEnd: boolean, anchor?: ReadingAnchor, focus = true): Promise<void> {
  if (!instant || instantVersion !== doc.version) {
    const [{ InstantView }, layout] = await Promise.all([import("./editor/wysiwyg/instant"), readInstantLayout(doc)]);
    instant?.suspend();
    instant = undefined;
    showMode("instant");
    instant = new InstantView(instantElement, canvas, layout, (page) => fetchInstantPage(doc, page), queueEdits,
      (text) => notices.show(text), (title, detail) => notices.show(title, detail));
    instantVersion = doc.version;
  } else {
    showMode("instant");
  }
  const editor = instant;
  await editor.showLine(line, atEnd, false, anchor);
  if (focus) requestAnimationFrame(() => {
    if (!busy && mode === "instant" && instant === editor) editor.focusVisible(line, atEnd);
  });
}

function releaseDocumentEditors(): void {
  source?.destroy();
  source = undefined;
  sourceVersion = undefined;
  instant?.suspend();
  instant = undefined;
  instantVersion = undefined;
}

async function showDocument(result: OpenedDocument, next: Mode, line = 1, atEnd = false, anchor?: ReadingAnchor): Promise<void> {
  releaseDocumentEditors();
  const { preview: layout, watchError, ...info } = result;
  current = info;
  lastReadError = "";
  clearTimeout(outlineTimer);
  outline.setAnchors(layout.anchors, true);
  workspace.setActive(info.path);
  showFileName(info);
  canvas.hidden = false;
  element("html-state").hidden = true;
  element("welcome").hidden = true;
  element("view-modes").hidden = false;
  showMode("preview");
  renderPreview(info, layout);
  const sheet = element("document-sheet");
  sheet.removeAttribute("data-entering");
  requestAnimationFrame(() => { if (current === info) sheet.toggleAttribute("data-entering", true); });
  if (next !== "preview") preferredEditor = next;
  if (next === "source") await mountSource(info, line, atEnd);
  else if (next === "instant") await mountInstant(info, line, atEnd, anchor);
  else {
    await preview.showLine(line, atEnd, anchor);
    canvas.focus({ preventScroll: true });
  }
  if (watchError) notices.show("源文件监听未启动", watchError, true);
  scheduleSave();
}

async function beforeDocumentSwitch(): Promise<void> {
  await persistence.waitForSave();
  const doc = current;
  if (!doc) return;
  documentViews.set(doc.path, { mode, ...currentPosition() });
}

function clearMarkdownCanvas(): void {
  current = undefined;
  clearTimeout(outlineTimer);
  clearTimeout(refreshTimer);
  pendingAnchor = undefined;
  previewVersion = undefined;
  releaseDocumentEditors();
  preview.clear();
  instantElement.replaceChildren();
  outline.setAnchors([], true);
  showMode("preview");
  for (const id of ["view-modes", "save-indicator", "status-capsule", "external-notice"]) element(id).hidden = true;
  canvas.scrollTop = 0;
}

function showFileName(file: { name: string; path: string; draft?: boolean }): void {
  document.documentElement.dataset.home = "false";
  element("show-home").hidden = false;
  button("file-home").disabled = false;
  selectedCount = 0;
  documentFind.close();
  filename.hidden = false;
  filename.textContent = file.name;
  filename.title = file.draft ? "未命名草稿" : file.path;
  document.title = file.name + " — JustMD";
}

function showEmptyDocument(): void {
  document.documentElement.dataset.home = "true";
  element("show-home").hidden = true;
  button("file-home").disabled = true;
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

async function activateDocument(selection: DocumentSelection, reopen = false, initialMode?: Mode): Promise<void> {
  if (selection.errors?.length) notices.show("部分文件无法打开", selection.errors.join("\n"), true);
  if (selection.focusedExisting) return;
  const result = selection.document;
  tabs.render(selection.tabs, result?.id);
  if (selection.recent) recent.render(selection.recent);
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
  if (result.id === current?.id && result.path === current.path) {
    useStatus(current, result.status);
    workspace.setActive(current.path);
  } else {
    const previous = documentViews.get(result.path);
    const next = previous?.mode ?? savedMode(documentViewKey(result.path)) ?? initialMode ?? savedMode(viewPreferenceKey) ?? "preview";
    await showDocument(result, next, previous?.line, previous?.atEnd, previous?.anchor);
  }
  scheduleDiskRefresh();
}

function showDocumentOpenMode(multiple: boolean, list: DocumentTab[]): void {
  multipleDocuments = multiple;
  document.documentElement.dataset.documentMode = multiple ? "tabs" : "single";
  documentModeSelect.value = multiple ? "tabs" : "single";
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
    if (!result) {
      const decision = await tabs.confirmClose(id);
      if (decision === "discard") result = await closeDocumentTab(id, true);
      if (decision === "save") {
        const target = (await listUnsavedDocuments()).find((item) => item.id === id);
        if (target && await saveForClose(target)) result = await closeDocumentTab(id);
      }
    }
    if (result) {
      autoSave.forget(id);
      persistence.forget(id);
      await activateDocument(result);
    }
  });
}

function chooseDocument(pick: () => Promise<DocumentSelection | null>, initialMode?: Mode, keepWorkspace = false): void {
  workbench.closeMenus();
  void runAction(async () => {
    await beforeDocumentSwitch();
    const result = await pick();
    if (!result) return;
    if (!result.focusedExisting) {
      if (keepWorkspace) workbench.collapseNarrowWorkspace();
      else workbench.collapseWorkspace();
    }
    await activateDocument(result, true, initialMode);
  });
}

function chooseFile(): void {
  chooseDocument(openDocument);
}

function createFile(): void {
  chooseDocument(newDocument, preferredEditor);
}

function chooseRecent(path: string): void {
  chooseDocument(async () => {
    try {
      return await openRecentDocument(path);
    } catch (error) {
      await listRecentDocuments().then((entries) => recent.render(entries)).catch(reportError);
      throw error;
    }
  });
}

function openDroppedFile(sequence: number): void {
  if ((current || currentHtml) && !document.querySelector("dialog[open]")) {
    void openDroppedDocument(sequence, true).catch(reportError);
    return;
  }
  if (busy || instant?.isComposing() || document.querySelector("dialog[open]")) {
    notices.show("当前操作尚未结束", "请完成操作后重新拖入文件。");
    return;
  }
  workbench.closeMenus();
  void runAction(async () => {
    const result = await openDroppedDocument(sequence, false);
    if (result) await activateDocument(result, true);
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
    workbench.collapseNarrowWorkspace();
  });
}

function switchMode(next: Mode): void {
  editorModes.open = false;
  if (!current || mode === next) return;
  const { line, atEnd, anchor } = currentPosition();
  void runAction(async () => {
    const doc = current!;
    if (mode === "instant") instantVersion = doc.version;
    if (mode === "source") sourceVersion = doc.version;
    if (next === "source") {
      await mountSource(doc, line, atEnd);
    } else if (next === "instant") {
      await mountInstant(doc, line, atEnd, anchor);
    } else {
      const layout = previewVersion !== doc.version ? await readPreview(doc) : undefined;
      showMode(next);
      if (layout) {
        renderPreview(doc, layout);
        outline.setAnchors(layout.anchors);
      }
      await preview.showLine(line, atEnd, anchor);
      canvas.focus({ preventScroll: true });
    }
    if (next !== "preview") {
      preferredEditor = next;
      localStorage.setItem(editPreferenceKey, next);
    }
    localStorage.setItem(viewPreferenceKey, next);
    localStorage.setItem(documentViewKey(doc.path), next);
  });
}

function currentPosition(): ViewPosition {
  if (mode === "source") {
    const viewport = canvas.getBoundingClientRect();
    return { line: source?.visibleLine(viewport.top) ?? 1, atEnd: canvas.scrollTop > 0 && source?.isEndVisible(viewport.bottom) === true };
  }
  const view = mode === "instant" ? instant : preview;
  const atEnd = view?.atEnd() ?? false;
  const anchor = atEnd ? undefined : view?.readingAnchor();
  return { line: anchor?.line ?? view?.visibleLine() ?? 1, atEnd, anchor };
}

async function saveKnownVersion(doc: Pick<DocumentInfo, "id" | "version" | "draft">, options?: { background?: boolean; overwrite?: number }) {
  const { status, outcome } = await persistence.save(doc, options);
  if (current?.id === doc.id) useStatus(current, status);
  else tabs.markDirty(doc.id, doc.draft || status.version !== status.savedVersion);
  return outcome;
}

async function requestSave(manual: boolean): Promise<void> {
  if (!current || busy || dialog.element.open || editorIsComposing()) return;
  if (persistence.isSaving) {
    if (!manual) return;
    await persistence.waitForSave();
  }
  const doc = current;
  if (!doc || busy || persistence.isSaving || dialog.element.open || editorIsComposing()) return;
  if (manual && doc.draft) {
    await runAction(async () => { await persistDraft(doc); });
    return;
  }
  if (!manual && !persistence.isDirty(doc)) return;
  try {
    if (!await flushDocumentEdits() || current !== doc || busy || persistence.isSaving) return;
    const outcome = await saveKnownVersion(doc);
    if (!manual || current !== doc) return;
    if (outcome === "conflict") await runAction(() => showComparison("save"));
    else if (outcome === "saved" || outcome === "unchanged") notices.show("文件已保存");
  } catch (error) {
    reportError(error);
  } finally {
    scheduleSave();
  }
}

async function persistDraft(doc: Pick<DocumentInfo, "id" | "version">): Promise<boolean> {
  const previous = current?.id === doc.id ? { mode, ...currentPosition() } : undefined;
  const result = await saveDraft(doc);
  if (!result) return false;
  autoSave.forget(doc.id);
  if (result.document?.id === doc.id) {
    const oldPath = current?.id === doc.id ? current.path : undefined;
    if (previous) documentViews.set(result.document.path, previous);
    const selectedMode = previous?.mode ?? (oldPath ? savedMode(documentViewKey(oldPath)) : undefined);
    if (selectedMode) localStorage.setItem(documentViewKey(result.document.path), selectedMode);
    if (oldPath && oldPath !== result.document.path) localStorage.removeItem(documentViewKey(oldPath));
  }
  await activateDocument(result, true);
  notices.show("文件已保存");
  return true;
}

async function saveForClose(doc: UnsavedDocument): Promise<boolean> {
  if (doc.draft) return persistDraft(doc);
  const outcome = await saveKnownVersion(doc, { background: true });
  if (outcome === "saved" || outcome === "unchanged") {
    autoSave.forget(doc.id);
    return true;
  }
  if (outcome === "conflict" && current?.id === doc.id) await showComparison("save");
  else notices.show("仍有未保存的修改", doc.name);
  return false;
}

async function saveAutomatically(entry: Pick<DocumentInfo, "id" | "version" | "path" | "name" | "draft">): Promise<"done" | "retry"> {
  if (busy || editorIsComposing() || persistence.isSaving || persistence.hasPending || document.querySelector("dialog[open]")) return "retry";
  if (current?.id === entry.id) {
    if (current.version !== entry.version || current.status.conflict || !persistence.isDirty(current)) return "done";
    await requestSave(false);
    return "done";
  }
  try {
    const outcome = await saveKnownVersion(entry, { background: true });
    if (outcome === "conflict") notices.show("后台文档发生外部改写", entry.name);
  } catch (error) {
    reportError(error);
  }
  return "done";
}

async function installAppUpdate(): Promise<void> {
  if (busy || editorIsComposing() || !await flushDocumentEdits()) {
    throw new Error("请先完成当前编辑，再安装更新。");
  }
  await persistence.waitForSave();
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
  if (persistence.isDirty(doc) && (!fromDialog || dialog.mode === "detail")) {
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
    const outcome = await saveKnownVersion({ ...doc, version: review.version }, { overwrite: review.token });
    if (outcome === "saved") {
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
newButton.addEventListener("click", createFile);
treeNewButton.addEventListener("click", () => chooseDocument(newDocument, preferredEditor, true));
welcomeOpen.addEventListener("click", chooseFile);
welcomeNew.addEventListener("click", createFile);
folderButton.addEventListener("click", chooseFolder);
for (const control of exports) control.addEventListener("click", () => { void exportCurrent(control.dataset.export as ExportFormat); });
titleFindButton.addEventListener("click", () => {
  if (!current || busy || documentFind.close(true)) return;
  workbench.closeMenus();
  documentFind.open(titleFindButton);
});
findButton.addEventListener("click", () => {
  if (!current || busy) return;
  workbench.closeMenus();
  documentFind.open();
});
copyMarkdown.addEventListener("click", () => {
  workbench.closeMenus();
  void runAction(async () => {
    if (!current) return;
    await navigator.clipboard.writeText(await readSource(current));
    notices.show("已复制全文源码");
  });
});
documentModeSelect.addEventListener("change", () => {
  const multiple = documentModeSelect.value === "tabs";
  documentModeSelect.value = multipleDocuments ? "tabs" : "single";
  void runAction(async () => {
    if (multiple === multipleDocuments) return;
    const list = await setDocumentTabMode(multiple);
    showDocumentOpenMode(multiple, list);
    localStorage.setItem(documentModeKey, multiple ? "tabs" : "single");
  });
});
for (const id of ["show-home", "file-home"]) element(id).addEventListener("click", () => {
  workbench.closeMenus();
  void runAction(async () => {
    await beforeDocumentSwitch();
    if (currentHtml) {
      await htmlReader.hide();
      currentHtml = undefined;
    }
    workbench.collapseWorkspace();
    showEmptyDocument();
  });
});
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
window.addEventListener("focus", () => {
  scheduleDiskRefresh();
  void listRecentDocuments().then((entries) => recent.render(entries)).catch(reportError);
});
window.addEventListener("resize", updateStatus);
const ownWindow = { target: appWindow.label };
void listen("document-disk-changed", scheduleDiskRefresh, ownWindow).catch(reportError);
void listen<number>("document-drop-hover", ({ payload }) => {
  canvas.toggleAttribute("data-file-hover", payload === 1 || (multipleDocuments && payload > 1));
}, ownWindow).catch(reportError);
void listen<number>("document-drop-ready", ({ payload }) => openDroppedFile(payload), ownWindow).catch(reportError);
void listen<string>("document-drop-rejected", ({ payload }) => notices.show("无法打开拖入的文件", payload), ownWindow).catch(reportError);
void listen<number>("document-focus-draft", ({ payload }) => switchDocumentTab(payload), ownWindow).catch(reportError);
void runAction(async () => {
  const result = await openInitialDrop();
  if (result) await activateDocument(result);
});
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
  element("window-resize-edges").hidden = expanded;
  maximize.dataset.maximized = String(expanded);
  maximize.title = expanded ? "还原窗口" : "最大化";
  maximize.setAttribute("aria-label", maximize.title);
}
for (const edge of document.querySelectorAll<HTMLElement>("#window-resize-edges [data-resize]")) {
  edge.addEventListener("pointerdown", (event) => {
    if (event.button !== 0) return;
    event.preventDefault();
    const direction = edge.dataset.resize as Parameters<typeof appWindow.startResizeDragging>[0];
    void appWindow.startResizeDragging(direction).catch(reportError);
  });
}
maximize.addEventListener("click", () => { void appWindow.toggleMaximize().then(updateWindowState).catch(reportError); });
button("win-min").addEventListener("click", () => { void appWindow.minimize().catch(reportError); });
button("win-close").addEventListener("click", requestWindowClose);
void appWindow.onResized(() => { void updateWindowState().catch(reportError); }).catch(reportError);
void updateWindowState().catch(reportError);
const closeReview = element("close-review") as HTMLDialogElement;
function requestWindowClose(): void {
  if (document.querySelector("dialog[open]")) return;
  if (editorIsComposing()) {
    notices.show("请先完成当前输入，再关闭窗口");
    return;
  }
  void runAction(async () => {
    await persistence.waitForSave();
    if ((await listUnsavedDocuments()).length) {
      closeReview.returnValue = "";
      closeReview.showModal();
    } else {
      await completeWindowClose(false);
    }
  });
}
void listen("document-close-requested", requestWindowClose, ownWindow).catch(reportError);
closeReview.addEventListener("close", () => {
  const choice = closeReview.returnValue;
  if (choice !== "save" && choice !== "discard") return;
  void runAction(async () => {
    await persistence.waitForSave();
    if (choice === "save") {
      for (const doc of await listUnsavedDocuments()) if (!await saveForClose(doc)) return;
    }
    await completeWindowClose(choice === "discard");
  });
});

const highlightBlock = element("highlight-editing-block") as HTMLInputElement;
highlightBlock.checked = localStorage.getItem("justmd.highlightEditingBlock") === "yes";
instantElement.dataset.highlightEditing = String(highlightBlock.checked);
highlightBlock.addEventListener("change", () => {
  instantElement.dataset.highlightEditing = String(highlightBlock.checked);
  localStorage.setItem("justmd.highlightEditingBlock", highlightBlock.checked ? "yes" : "no");
});

document.addEventListener("keydown", (event) => {
  if (event.key === "Escape" && !event.isComposing && !document.querySelector("dialog[open], :popover-open") && documentFind.close(true)) {
    event.preventDefault();
    event.stopImmediatePropagation();
  }
}, true);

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
  if (key === "f" && !event.shiftKey && current && !document.querySelector("dialog[open]")) {
    event.preventDefault();
    findButton.click();
  } else if (key === "s" || key === "o" || key === "n") {
    event.preventDefault();
    if (document.querySelector("dialog[open]")) return;
    if (key === "s") void requestSave(true);
    else if (key === "n") createFile();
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
const aboutDialog = element("about-dialog") as HTMLDialogElement;
button("open-about").addEventListener("click", () => {
  workbench.closeMenus();
  aboutDialog.showModal();
});
aboutDialog.addEventListener("click", (event) => {
  if (event.target !== aboutDialog) return;
  const bounds = aboutDialog.getBoundingClientRect();
  if (event.clientX < bounds.left || event.clientX > bounds.right || event.clientY < bounds.top || event.clientY > bounds.bottom) aboutDialog.close();
});
element("about-github").addEventListener("click", (event) => {
  event.preventDefault();
  const url = (event.currentTarget as HTMLAnchorElement).href;
  void openPreviewLink(url).catch(reportError);
});
void getDocumentCoreStatus().then(({ version, app_updates }) => {
  element("about-version").textContent = version;
  coreStatus.hidden = true;
  if (app_updates) bindAppUpdates(version, () => workbench.closeMenus(), installAppUpdate);
}).catch((error: unknown) => {
  coreStatus.textContent = "无法连接文档内核。";
  reportError(error);
});
