import { listen } from "@tauri-apps/api/event";
import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { getDocumentCoreStatus } from "./bridge/document-core";
import {
  closeDocumentTab, compareExternal, completeWindowClose, exportDocument, ignoreExternal, listRecentDocuments, listUnsavedDocuments, newDocument, openDroppedDocument, openDocument,
  openInitialDrop, openPreviewLink, openRecentDocument, planTableInsertion, readDiskStatus, readTableSource,
  readInstantLayout as loadInstantLayout, readInstantPage, readOutline, readPreview as loadPreview, readPreviewChunk, readSearchHtml, readSource, reloadExternal, saveConflictCopy,
  saveDraft, selectDocumentTab, setDocumentTabMode, submitEdits,
} from "./bridge/documents";
import type { DocumentInfo, DocumentSelection, DocumentStatus, DocumentTab, ExportFormat, HtmlDocument, InstantPage, OpenedDocument, PreviewLayout, TextEdit, TextPoint, UnsavedDocument } from "./bridge/documents";
import { DocumentImages } from "./editor/document-images";
import { bindMermaidRenderer } from "./editor/code-blocks";
import { decorateCallouts, findWikiAnchor, ObsidianView } from "./editor/obsidian";
import { PreviewView } from "./editor/preview/preview";
import type { SourceEditor } from "./editor/source/source-editor";
import type { InstantView } from "./editor/wysiwyg/instant";
import { ConflictDialog } from "./features/status/conflict-dialog";
import type { ConflictMode } from "./features/status/conflict-dialog";
import { Notices, setNoticeDot } from "./features/status/notices";
import { OutlineRail, type Anchor } from "./features/outline";
import { EditorTools } from "./features/editor-tools";
import type { Formatting } from "./editor/formatting";
import { Workbench } from "./features/workbench";
import { bindReadingFonts } from "./features/reading-fonts";
import { DocumentFind, locateText, renderedFindIndex, sourceFindMatches } from "./features/document-find";
import { DocumentTabs } from "./features/document-tabs";
import { OfflineHtml } from "./features/offline-html";
import { bindAppUpdates } from "./features/app-updates";
import { RecentDocuments } from "./features/recent-documents";
import { WorkspaceTree, chooseWorkspace, openWorkspaceFile } from "./features/workspace";
import { TableTextEditor } from "./editor/table-editing";
import { TableExtension } from "./editor/table-extension";
import { markdownTable } from "./editor/table-frame";
import { pasteTableCells } from "./editor/table-text";
import "./editor/table-selection.js";
import type { TablePaste } from "./editor/table-selection";
import { DocumentProperties } from "./features/document-properties";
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
const readerRegion = element("reader-region");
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
const obsidianPreferenceKey = "justmd.obsidianSyntax";
const obsidianToggle = element("opt-obsidian-syntax") as HTMLInputElement;
let obsidianEnabled = localStorage.getItem(obsidianPreferenceKey) === "true";
obsidianToggle.checked = obsidianEnabled;
const readPreview = (doc: DocumentInfo) => loadPreview(doc, obsidianEnabled);
const readInstantLayout = (doc: DocumentInfo) => loadInstantLayout(doc, obsidianEnabled);
let openedResources: { doc: DocumentInfo; images: DocumentImages; obsidian: ObsidianView } | undefined;

function resources(doc: DocumentInfo) {
  if (openedResources?.doc !== doc) {
    const images = new DocumentImages(doc.id);
    openedResources = { doc, images, obsidian: new ObsidianView(doc.id, doc.path, images) };
  }
  return openedResources;
}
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
const tableText = new TableTextEditor(instantElement, () => current?.id, loadTable, reportError);
const tableSelection = bindJustMDTableSelection(canvas, markdownTable, {
  canPaste: () => mode === "instant" && !!current && !busy && !editorIsComposing(),
  paste: (targets) => { void pasteSelectedTables(targets).catch(reportError); },
  readCell: (cell) => {
    if (cell.dataset.columnType === "multi_select") {
      return [...cell.querySelectorAll(".table-tag")].map((tag) => tag.textContent?.trim()).filter(Boolean).join(", ");
    }
    const text = cell.cloneNode(true) as HTMLElement;
    for (const decoration of text.querySelectorAll(".table-cell-placeholder, button, .table-resize")) decoration.remove();
    return text.textContent?.trim() ?? "";
  },
});
const documentProperties = new DocumentProperties(
  element("document-properties") as HTMLDetailsElement, element("status-properties"),
  element("head-properties") as HTMLInputElement, element("view-properties-location") as HTMLSelectElement,
  changeDocumentProperties, editSourceSelection,
);
const tableExtension = new TableExtension(previewElement, instantElement, loadTable, tableText,
  (url) => { void openPreviewLink(url).catch(reportError); }, reportError);
const interactiveTablesKey = "justmd.interactiveTables";
const interactiveTablesToggle = element("opt-interactive-tables") as HTMLInputElement;
interactiveTablesToggle.checked = localStorage.getItem(interactiveTablesKey) === "true";
tableExtension.setEnabled(interactiveTablesToggle.checked);
const documentModeKey = "justmd.documentOpenMode";
const documentViews = new Map<string, ViewPosition & { mode: Mode }>();
const persistence = new DocumentPersistence(useStatus, updateStatus, reportError);
const autoSave = new AutoSave(saveAutomatically);

const outline = new OutlineRail(jumpToAnchor, (value) => workbench.setOutline(value));
const workspace = new WorkspaceTree(chooseWorkspaceDocument, chooseFolder);
const tabs = new DocumentTabs(switchDocumentTab, closeTab);
const htmlReader = new OfflineHtml(reportError);
const recent = new RecentDocuments(chooseRecent, listRecentDocuments);
const documentModeSelect = element("document-open-mode") as HTMLSelectElement;
const workbench = new Workbench({
  outline: (value, shown) => outline.setVisibility(value, shown),
  startEditing: () => switchMode(preferredEditor),
  format: (command, trigger) => {
    if (!current || busy || dialog.element.open) return;
    if (command === "emoji") editorTools.openEmoji(trigger);
    else if (command === "image") void insertImage();
    else formatDocument(command);
  },
  widthChanged: updateStatus,
});
const editorTools = new EditorTools(canvas, {
  mode: () => current && !busy && !dialog.element.open ? mode : undefined,
  context: (point) => mode === "source" ? source?.context(point) : mode === "instant" ? instant?.context(point) : undefined,
  slash: () => current && !busy ? mode === "source" ? source?.slashContext() : mode === "instant" ? instant?.slashContext() : undefined : undefined,
  format: formatDocument,
  insert: (command, sample) => {
    if (command === "divider") {
      if (mode === "source") source?.insertMarkdownBlock("---");
      else instant?.insertDivider();
      return;
    }
    if (command === "code") {
      if (mode === "source") source?.format("code", sample);
      else instant?.format("code", sample);
      return;
    }
    if (sample) (mode === "source" ? source?.context() : instant?.context())?.replace(sample, true);
    if (command !== "paragraph") formatDocument(command);
  },
  message: (message) => notices.show(message),
});

function formatDocument(command: Formatting): void {
  if (mode === "source") {
    if (command === "table") insertSourceTable();
    else source?.format(command);
  } else if (mode === "instant") {
    if (command === "table") insertInstantTable();
    else instant?.format(command);
  }
}

async function insertImage(): Promise<void> {
  const doc = current;
  if (!doc || mode === "preview") return;
  const editorMode = mode;
  try {
    let context = mode === "source" ? source?.context() : instant?.context();
    if (doc.draft) {
      await requestSave(true);
      if (!current || current.id !== doc.id || current.draft || mode !== editorMode) return;
      context = mode === "source" ? source?.context() : instant?.context();
    }
    if (!context?.valid()) return;
    const image = await invoke<{ path: string; alt: string } | null>("choose_document_image", { id: doc.id });
    if (!image || current?.id !== doc.id || mode !== editorMode || !context.valid()) return;
    context.restore();
    if (mode === "source") source?.image(image.path, image.alt);
    else instant?.image(image.path, image.alt);
  } catch (error) {
    reportError(error);
  }
}

let findIndex: {
  document: DocumentInfo;
  version: number;
  obsidian: boolean;
  value: Promise<ReturnType<typeof renderedFindIndex>>;
} | undefined;

const documentFind = new DocumentFind(
  async (query) => {
    const doc = current;
    const searchMode = mode;
    if (!doc || !await persistence.flush() || doc !== current || mode !== searchMode) return [];
    if (searchMode === "source") return sourceFindMatches(await readSource(doc), query);
    if (findIndex?.document !== doc || findIndex.version !== doc.version || findIndex.obsidian !== obsidianEnabled) {
      const obsidian = obsidianEnabled ? resources(doc).obsidian : undefined;
      const value = readSearchHtml(doc).then((html) => renderedFindIndex(html, obsidian && ((root) => obsidian.decorate(root, undefined, false))));
      findIndex = { document: doc, version: doc.version, obsidian: obsidianEnabled, value };
      void value.catch(() => { if (findIndex?.value === value) findIndex = undefined; });
    }
    const index = await findIndex.value;
    if (doc !== current || mode !== searchMode) return [];
    return index(query, searchMode === "instant" ? instant?.mountedBlocks() ?? [] : preview.mountedBlocks());
  },
  async (match, query, move) => {
    const currentMode = mode;
    if ("column" in match) return currentMode === "source" ? source?.findRange(match.line, match.column, match.length, move) : undefined;
    const doc = current;
    const block = currentMode === "instant" ? await instant?.findBlock(match.line, move) : await preview.findBlock(match.line, move);
    if (!block?.isConnected || currentMode !== mode || doc !== current) return;
    const range = locateText(block, query, match.occurrence);
    const rect = range?.getClientRects()[0];
    const bounds = canvas.getBoundingClientRect();
    if (move && rect && (rect.top < bounds.top + 28 || rect.bottom > bounds.bottom - 22)) {
      canvas.scrollTop += rect.top - bounds.top - bounds.height / 3;
    }
    return range;
  },
  () => mode === "instant" ? instantElement : mode === "preview" ? previewElement : undefined,
  () => mode === "instant" ? instantElement : mode === "preview" ? previewElement : sourceElement,
  () => { if (current) canvas.focus({ preventScroll: true }); },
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
  const edited = doc.version !== status.version;
  if (edited) scheduleOutline(doc);
  doc.status = status;
  doc.version = status.version;
  if (edited) documentFind.refresh();
  updateStatus();
  scheduleSave();
}

function showMode(next: Mode): void {
  tableSelection.clear();
  editorTools.close();
  if (mode !== next) selectedCount = 0;
  if (mode !== next && mode === "preview") preview.suspend();
  if (mode !== next && mode === "instant") instant?.suspend();
  mode = next;
  documentProperties.setMode(next);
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
  tableExtension.setFrontmatter(layout.tableFrontmatter, false);
  documentProperties.setDocument(doc.id, layout.frontmatter);
  const { images, obsidian } = resources(doc);
  const enabled = obsidianEnabled;
  preview.render(layout, (chunk) => readPreviewChunk(snapshot, chunk), (root) => {
    if (enabled) obsidian.decorate(root);
    else {
      images.decorate(root);
      decorateCallouts(root);
    }
  });
}

function tableFrame(index: number): HTMLElement | null | undefined {
  return instantElement.querySelector(`table[data-md-table="${index}"]`)?.closest<HTMLElement>(".doc-table-frame");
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
    const { line, atEnd, anchor } = currentPosition();
    const editor = instant;
    const tableScroll = tableFrame(index)?.scrollLeft ?? 0;
    editor?.setEditable(false);
    try {
      useStatus(doc, await submitEdits(doc, edits));
      try {
        const frontmatter = inline ? undefined : (await readTableSource(doc, index)).frontmatter;
        if (current !== doc || mode !== "instant") return;
        if (frontmatter !== undefined) tableExtension.setFrontmatter(frontmatter, false);
        if (editor && await editor.refreshTableEdits(edits)) {
          instantVersion = doc.version;
          if (frontmatter !== undefined) tableExtension.setFrontmatter(frontmatter);
          if (tableScroll) tableFrame(index)?.scrollTo({ left: tableScroll });
          return;
        }
      } catch {
        // An unusual edit can change page boundaries or remove the table from the parsed layout.
      }
      if (current !== doc || mode !== "instant") return;
      const layout = await readPreview(doc);
      tableExtension.setFrontmatter(layout.tableFrontmatter, false);
      await mountInstant(doc, line, atEnd, anchor, false);
      if (tableScroll) tableFrame(index)?.scrollTo({ left: tableScroll });
    } finally {
      instant?.setEditable(!busy);
      scheduleSave();
    }
  };
  return { source, commit: (edits: TextEdit[]) => inline ? write(edits) : runAction(() => write(edits)) };
}

async function pasteSelectedTables(targets: TablePaste[]): Promise<void> {
  const doc = current;
  const first = targets[0];
  if (!doc || !first || !await tableText.finish()) return;
  const session = await loadTable(Number(first.table.dataset.mdTable), true);
  if (current !== doc) return;
  const edits = pasteTableCells(session.source, first.changes);
  for (const target of targets.slice(1)) {
    const table = await readTableSource(doc, Number(target.table.dataset.mdTable));
    edits.push(...pasteTableCells(table, target.changes));
  }
  if (!edits.length) return;
  await runAction(async () => {
    await session.commit(edits);
    tableSelection.clear();
  });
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

async function tableInsertionEdits(doc: DocumentInfo, patch: { edit: TextEdit; line: number }): Promise<TextEdit[]> {
  const plan = await planTableInsertion(doc, patch.edit, patch.line);
  if (!plan.frontmatter) return [patch.edit];
  const { shiftTableSchemas } = await import("./editor/table-data");
  return [...shiftTableSchemas(plan.frontmatter, plan.index), patch.edit];
}

function insertInstantTable(): void {
  let inserted: HTMLTableElement | undefined;
  void runAction(async () => {
    const doc = current;
    if (!doc || mode !== "instant") return;
    const patch = instant?.tableEdit();
    if (!patch) return;
    useStatus(doc, await submitEdits(doc, await tableInsertionEdits(doc, patch)));
    const layout = await readPreview(doc);
    if (current !== doc) return;
    tableExtension.setFrontmatter(layout.tableFrontmatter);
    await mountInstant(doc, patch.line, false, undefined, false);
    inserted = instant?.tableAtLine(patch.line);
  }).then(async () => {
    if (inserted?.isConnected && !busy) await tableText.editInsertedTable(inserted);
  }).catch(reportError);
}

function insertSourceTable(): void {
  const doc = current;
  const editor = source;
  if (!doc || !editor || mode !== "source") return;
  let inserted = false;
  void runAction(async () => {
    if (current !== doc || mode !== "source" || source !== editor) return;
    const patch = editor.tableEdit();
    editor.applyTable(await tableInsertionEdits(doc, patch), patch.headerOffset);
    inserted = await persistence.flush();
    if (inserted) sourceVersion = doc.version;
  }).then(() => {
    if (inserted && mode === "source" && source === editor) focusEditor(editor);
  }).catch(reportError);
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
  if (!await tableText.finish()) return false;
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
    await documentModeReady;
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
  return source?.isComposing() === true || instant?.isComposing() === true || tableText.isComposing;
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
    source = new SourceEditor(sourceElement, text, queueEdits, (message) => notices.show(message));
    sourceVersion = doc.version;
  } else {
    showMode("source");
  }
  source.showLine(line, isNew, atEnd);
  focusEditor(source);
}

async function fetchInstantPage(doc: DocumentInfo, page: InstantPage) {
  while (current === doc) {
    if (!await persistence.flush()) throw new Error("当前编辑尚未同步。");
    const version = doc.version;
    try {
      const result = await readInstantPage(doc, { ...page });
      if (!persistence.hasPending && doc.version === version) return result;
    } catch (error) {
      if (!persistence.hasPending && doc.version === version) throw error;
    }
  }
  throw new Error("当前文件已切换。");
}

async function getInstant(doc: DocumentInfo): Promise<InstantView> {
  if (!instant || instantVersion !== doc.version) {
    const [{ InstantView }, layout] = await Promise.all([import("./editor/wysiwyg/instant"), readInstantLayout(doc)]);
    if (current === doc) documentProperties.setDocument(doc.id, layout.frontmatter);
    instant?.suspend();
    const { images, obsidian } = resources(doc);
    instant = new InstantView(instantElement, canvas, layout, (page) => fetchInstantPage(doc, page), queueEdits,
      (text) => notices.show(text), (title, detail) => notices.show(title, detail), images, obsidianEnabled ? obsidian : undefined);
    instantVersion = doc.version;
  }
  return instant;
}

async function mountInstant(doc: DocumentInfo, line: number, atEnd: boolean, anchor?: ReadingAnchor, focus = true): Promise<void> {
  const editor = await getInstant(doc);
  showMode("instant");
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
  const { preview: initialLayout, watchError, ...info } = result;
  const layout = initialLayout.obsidian === obsidianEnabled ? initialLayout : await readPreview(info);
  releaseDocumentEditors();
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
  documentProperties.setDocument(undefined);
  current = undefined;
  openedResources = undefined;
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
  clearDropHighlight();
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
  recent.collapseHome();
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
  if (document.activeElement === canvas) canvas.blur();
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
      await recent.refresh();
      throw error;
    }
  });
}

function clearDropHighlight(): void {
  readerRegion.removeAttribute("data-file-hover");
}

function openDroppedFile(sequence: number): void {
  clearDropHighlight();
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
  const keepReadingAnchor = mode !== "source" && next !== "source" && anchor !== undefined;
  const scrollToEnd = atEnd && !keepReadingAnchor;
  const lastVisibleLine = mode === "preview" ? preview.lastVisibleLine() : mode === "instant" ? instant?.lastVisibleLine() : undefined;
  void runAction(async () => {
    const doc = current!;
    if (mode === "instant") instantVersion = doc.version;
    if (mode === "source") sourceVersion = doc.version;
    if (next === "source") {
      await mountSource(doc, line, atEnd);
    } else if (next === "instant") {
      const editor = await getInstant(doc);
      const release = await editor.prepareLine(line, scrollToEnd, lastVisibleLine);
      try {
        await mountInstant(doc, line, scrollToEnd, anchor);
      } finally {
        release();
      }
    } else {
      const layout = previewVersion !== doc.version ? await readPreview(doc) : undefined;
      if (layout) renderPreview(doc, layout);
      const release = await preview.prepareLine(line, scrollToEnd, lastVisibleLine);
      try {
        showMode(next);
        if (layout) outline.setAnchors(layout.anchors);
        await preview.showLine(line, scrollToEnd, anchor);
        canvas.focus({ preventScroll: true });
      } finally {
        release?.();
      }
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
  const atEnd = canvas.scrollTop > 0 && view?.atEnd() === true;
  const anchor = view?.readingAnchor();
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
titleFindButton.addEventListener("mousedown", (event) => {
  if (event.button === 0 && element("document-find").hidden) event.preventDefault();
});
titleFindButton.addEventListener("click", () => {
  if (!current || busy || documentFind.close(true)) return;
  workbench.closeMenus();
  editorTools.close();
  documentFind.open();
});
findButton.addEventListener("click", () => {
  if (!current || busy) return;
  workbench.closeMenus();
  editorTools.close();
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
  recent.refreshVisible();
});
window.addEventListener("blur", clearDropHighlight);
window.addEventListener("resize", updateStatus);
const ownWindow = { target: appWindow.label };
void listen("document-disk-changed", scheduleDiskRefresh, ownWindow).catch(reportError);
const dropTarget = { target: { kind: "Webview", label: appWindow.label } } as const;
void listen<number>("document-drop-hover", ({ payload }) => {
  readerRegion.toggleAttribute("data-file-hover", payload === 1 || (multipleDocuments && payload > 1));
}, dropTarget).catch(reportError);
void listen<number>("document-drop-ready", ({ payload }) => openDroppedFile(payload), dropTarget).catch(reportError);
void listen<string>("document-drop-rejected", ({ payload }) => {
  clearDropHighlight();
  notices.show("无法打开拖入的文件", payload);
}, dropTarget).catch(reportError);
void listen<number>("document-focus-draft", ({ payload }) => switchDocumentTab(payload), ownWindow).catch(reportError);
void runAction(async () => {
  const result = await openInitialDrop();
  if (result) await activateDocument(result);
}).then(() => {
  requestAnimationFrame(() => requestAnimationFrame(() => { void recent.refresh(); }));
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

document.addEventListener("keydown", (event) => {
  if (event.isComposing || document.querySelector("dialog[open], :popover-open")) return;
  const handled = event.key === "Escape" ? documentFind.close(true) : event.key === "F3" && documentFind.navigate(event.shiftKey ? -1 : 1);
  if (handled) {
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
bindMermaidRenderer(element("mermaid-renderer") as HTMLSelectElement);

const tabScope = "dialog[open], :popover-open:not([role=tooltip]), details[open], .editor-popover:not([hidden]), form, #document-find:not([hidden]), #document-details";
document.addEventListener("keydown", (event) => {
  if (event.defaultPrevented || event.key !== "Tab" || event.altKey || event.ctrlKey || event.metaKey ||
      event.isComposing || editorIsComposing() || (event.target as Element | null)?.closest?.(tabScope)) return;
  event.preventDefault();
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

interactiveTablesToggle.addEventListener("change", () => {
  const next = interactiveTablesToggle.checked;
  interactiveTablesToggle.checked = tableExtension.enabled;
  if (busy || editorIsComposing()) return;
  void runAction(async () => {
    tableExtension.setEnabled(next);
    interactiveTablesToggle.checked = next;
    localStorage.setItem(interactiveTablesKey, String(next));
    previewVersion = undefined;
    instantVersion = undefined;
    const doc = current;
    if (!doc || mode === "source") return;
    const position = currentPosition();
    const layout = await readPreview(doc);
    if (current !== doc) return;
    if (mode === "instant") {
      tableExtension.setFrontmatter(layout.tableFrontmatter, false);
      await mountInstant(doc, position.line, position.atEnd, position.anchor, false);
    } else {
      renderPreview(doc, layout);
      await preview.showLine(position.line, position.atEnd, position.anchor);
    }
  });
});

obsidianToggle.addEventListener("change", () => {
  const next = obsidianToggle.checked;
  if (busy || editorIsComposing()) { obsidianToggle.checked = obsidianEnabled; return; }
  const doc = current;
  obsidianEnabled = next;
  localStorage.setItem(obsidianPreferenceKey, String(next));
  previewVersion = undefined;
  instantVersion = undefined;
  if (!doc) return;
  const { line, atEnd, anchor } = currentPosition();
  void runAction(async () => {
    const layout = await readPreview(doc);
    outline.setAnchors(layout.anchors, true);
    if (mode === "instant") await mountInstant(doc, line, atEnd, anchor);
    else if (mode === "preview") {
      renderPreview(doc, layout);
      await preview.showLine(line, atEnd, anchor);
    }
  });
});

function followWikiLink(link: HTMLAnchorElement): void {
  const doc = current;
  if (!doc || !obsidianEnabled) return;
  const file = link.dataset.obFile!;
  const sourcePath = link.dataset.obSource;
  const anchor = link.dataset.obAnchor;
  void runAction(async () => {
    if (file || sourcePath && sourcePath !== doc.path) {
      await beforeDocumentSwitch();
      const result = await invoke<DocumentSelection | null>("open_wiki_note", { id: doc.id, file, source: sourcePath });
      if (!result) { notices.show("找不到笔记", file); return; }
      await activateDocument(result, true);
    }
    if (!current || !anchor) return;
    const section = findWikiAnchor(await readSource(current), anchor);
    if (!section) { notices.show("找不到段落", anchor); return; }
    const line = section.first + 1;
    if (mode === "preview") await preview.showLine(line, false, { line, offset: 24 });
    else if (mode === "instant") await instant?.showLine(line, false, false, { line, offset: 24 });
    else source?.showLine(line, true, false);
  });
}

canvas.addEventListener("click", (event) => {
  if (!current || busy || mode === "preview" || event.defaultPrevented || event.button !== 0 ||
      event.shiftKey || event.ctrlKey || event.metaKey || event.altKey || !document.getSelection()?.isCollapsed ||
      !(event.target instanceof Element) || event.target.closest("button,a,input,select,textarea:not(.source-tail-lines),summary,[role=button],[contenteditable=false]")) return;
  const tail = mode === "source" ? sourceElement.querySelector(".source-tail-lines") : instantElement.querySelector(".instant-tail-line");
  const bounds = tail?.getBoundingClientRect();
  if (!tail || !bounds || event.clientY < bounds.top || event.clientX < bounds.left || event.clientX > bounds.right) return;
  const lineHeight = parseFloat(getComputedStyle(tail).lineHeight);
  if (!lineHeight) return;
  const rows = Math.max(0, Math.floor((event.clientY - bounds.top) / lineHeight));
  if (mode === "source") source?.focusTail(rows);
  else instant?.focusTail(rows);
});

async function followDocumentJump(link: HTMLAnchorElement, target: "preview" | "instant"): Promise<void> {
  const root = target === "preview" ? previewElement : instantElement;
  const id = decodeURIComponent(link.hash.slice(1));
  const line = Number(link.dataset.mdJump);
  if (!id || !Number.isSafeInteger(line) || line < 1) return;
  const destination = () => root.querySelector<HTMLElement>(`#${CSS.escape(id)}`);
  const initial = destination()?.getBoundingClientRect();
  const viewport = canvas.getBoundingClientRect();
  if (!initial || initial.top < viewport.top || initial.bottom > viewport.bottom) {
    if (target === "preview") await preview.showLine(line, id.startsWith("justmd:note:"));
    else await instant?.showLine(line, id.startsWith("justmd:note:"));
  }
  const element = destination();
  if (!element || root.hidden) return;
  if (!element.hasAttribute("tabindex")) element.tabIndex = -1;
  element.focus({ preventScroll: true });
  const center = () => {
    const box = canvas.getBoundingClientRect();
    const position = element.getBoundingClientRect();
    canvas.scrollTop += position.top - box.top - (box.height - position.height) / 2;
  };
  center();
  requestAnimationFrame(() => {
    if (root.hidden || !element.isConnected || document.activeElement !== element) return;
    const position = element.getBoundingClientRect();
    const box = canvas.getBoundingClientRect();
    if (position.top < box.top || position.bottom > box.bottom) center();
  });
}

function editFormula(formula: HTMLElement): void {
  const [line, column, endLine, endColumn] = (formula.dataset.mdEdit ?? "").split(":").map(Number);
  const raw = formula.dataset.mdSource?.replace(/\r\n?/g, "\n");
  const doc = current;
  if (!doc || !raw || ![line, column, endLine, endColumn].every(Number.isSafeInteger) || line < 1 || column < 0) return;
  void runAction(async () => {
    const full = (await readSource(doc)).replace(/\r\n?/g, "\n");
    let offset = 0;
    for (let at = 1; at < line && offset >= 0; at++) {
      const next = full.indexOf("\n", offset);
      offset = next < 0 ? -1 : next + 1;
    }
    let start = offset < 0 ? -1 : offset + column;
    if (start < 0 || !full.startsWith(raw, start)) {
      const near = Math.max(0, start - 1024);
      const found = full.indexOf(raw, near);
      if (found < 0) {
        notices.show("公式位置已变化", "请切换到源码查看当前公式。");
        return;
      }
      start = found;
    }
    const point = (offset: number) => {
      const lines = full.slice(0, offset).split("\n");
      return { line: lines.length, column: lines.at(-1)!.length };
    };
    const from = point(start);
    if (current !== doc) return;
    await mountSource(doc, from.line);
    source?.selectSource(from, point(start + raw.length));
  });
}

function editSourceSelection(from: TextPoint, to: TextPoint): void {
  const doc = current;
  if (!doc) return;
  void runAction(async () => {
    if (current !== doc) return;
    await mountSource(doc, from.line);
    source?.selectSource(from, to);
  });
}

function changeDocumentProperties(id: number, frontmatter: string, edits: TextEdit[]): void {
  const doc = current;
  if (!doc || doc.id !== id || mode !== "instant") return;
  const position = currentPosition();
  void runAction(async () => {
    if (current !== doc || mode !== "instant") return;
    const layout = await readInstantLayout(doc);
    if (layout.frontmatter.replace(/\r\n?/g, "\n") !== frontmatter) {
      documentProperties.setDocument(id, layout.frontmatter);
      notices.show("文档属性已变化", "请核对后再修改。");
      return;
    }
    useStatus(doc, await submitEdits(doc, edits));
    const previewLayout = await readPreview(doc);
    if (current !== doc) return;
    tableExtension.setFrontmatter(previewLayout.tableFrontmatter, false);
    await mountInstant(doc, position.line, position.atEnd, position.anchor, false);
    scheduleSave();
  });
}

previewElement.addEventListener("click", (event) => {
  const link = (event.target as Element | null)?.closest<HTMLAnchorElement>("a[href]");
  if (!link) return;
  event.preventDefault();
  if (link.classList.contains("ob-link")) { followWikiLink(link); return; }
  const href = link.getAttribute("href");
  if (!href) return;
  if (link.dataset.mdJump) { void followDocumentJump(link, "preview").catch(reportError); return; }
  if (href.startsWith("#")) {
    void Promise.resolve().then(() => preview.showAnchor(decodeURIComponent(href.slice(1)))).catch(reportError);
  } else {
    void openPreviewLink(href).catch(reportError);
  }
});

instantElement.addEventListener("click", (event) => {
  const target = event.target as Element | null;
  const formula = target?.closest<HTMLElement>("[data-md-edit]");
  if (formula) { event.preventDefault(); editFormula(formula); return; }
  const link = target?.closest<HTMLAnchorElement>("a[href]");
  if (!link) return;
  event.preventDefault();
  if (link.classList.contains("ob-link")) { followWikiLink(link); return; }
  const href = link.getAttribute("href");
  if (link.dataset.mdJump) { void followDocumentJump(link, "instant").catch(reportError); return; }
  if (href && (event.ctrlKey || event.metaKey) && /^(https?|mailto):/i.test(href)) {
    void openPreviewLink(href).catch(reportError);
  }
});

instantElement.addEventListener("keydown", (event) => {
  if (event.key !== "Enter" && event.key !== " ") return;
  const formula = (event.target as Element | null)?.closest<HTMLElement>("[data-md-edit]");
  if (!formula) return;
  event.preventDefault();
  editFormula(formula);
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
  if (event.target !== aboutDialog || button("about-close").disabled) return;
  const bounds = aboutDialog.getBoundingClientRect();
  if (event.clientX < bounds.left || event.clientX > bounds.right || event.clientY < bounds.top || event.clientY > bounds.bottom) aboutDialog.close();
});
for (const link of aboutDialog.querySelectorAll<HTMLAnchorElement>('a[href^="https://"]')) {
  link.addEventListener("click", (event) => {
    event.preventDefault();
    void openPreviewLink(link.href).catch(reportError);
  });
}
element("settings-default-apps").addEventListener("click", (event) => {
  if (!(event.target instanceof HTMLAnchorElement)) return;
  event.preventDefault();
  void invoke("open_default_apps").catch(reportError);
});
void getDocumentCoreStatus().then(({ version, app_updates, windows }) => {
  element("settings-default-apps").hidden = !windows;
  for (const control of exports) {
    if (control.dataset.export === "pdf") control.hidden = !windows;
  }
  if (navigator.platform.startsWith("Mac")) {
    for (const key of document.querySelectorAll("[aria-keyshortcuts] kbd")) {
      key.textContent = key.textContent?.replace("Ctrl+Shift+", "⇧⌘").replace("Ctrl+", "⌘") ?? "";
    }
    titleFindButton.title = "文内查找（⌘F）";
  }
  element("about-version").textContent = version;
  element("welcome-version").textContent = version;
  coreStatus.hidden = true;
  if (app_updates) bindAppUpdates(app_updates, installAppUpdate, !windows && appWindow.label === "main");
}).catch((error: unknown) => {
  coreStatus.textContent = "无法连接文档内核。";
  reportError(error);
});
