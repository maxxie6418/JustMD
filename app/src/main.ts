import { getDocumentCoreStatus } from "./bridge/document-core";
import { openMarkdown, openPreviewLink, readPreview, readPreviewChunk, readSource, submitEdits } from "./bridge/documents";
import type { DocumentInfo, PreviewLayout, TextEdit } from "./bridge/documents";
import { PreviewView } from "./editor/preview/preview";
import type { SourceEditor } from "./editor/source/source-editor";

type Mode = "preview" | "source";

const openButton = document.querySelector<HTMLButtonElement>("#open-file")!;
const previewButton = document.querySelector<HTMLButtonElement>("#preview-mode")!;
const sourceButton = document.querySelector<HTMLButtonElement>("#source-mode")!;
const canvas = document.getElementById("reading-canvas")!;
const previewElement = document.getElementById("preview")!;
const sourceElement = document.getElementById("source")!;
const footer = document.getElementById("document-status")!;
const filename = document.getElementById("file-name")!;
const notice = document.getElementById("file-notice")!;
const preview = new PreviewView(previewElement, canvas);

let current: DocumentInfo | undefined;
let source: SourceEditor | undefined;
let mode: Mode = "preview";
let previewVersion: number | undefined;
let busy = false;
const pending: TextEdit[][] = [];
let committing: Promise<boolean> | undefined;

function reportError(error: unknown): void {
  document.getElementById("file-error")!.textContent = String(error);
  notice.hidden = false;
}

function updateStatus(): void {
  if (!current) return;
  const encoding = current.format.bom ? "UTF-8 BOM" : "UTF-8";
  const format = { none: "", lf: "LF", crlf: "CRLF", cr: "CR", mixed: "混合换行" }[current.format.lineEnding];
  footer.textContent = [pending.length ? "同步编辑中" : current.version ? "有未保存的修改" : "", encoding, format]
    .filter(Boolean).join(" · ");
}

function showMode(next: Mode): void {
  mode = next;
  previewElement.hidden = next !== "preview";
  sourceElement.hidden = next !== "source";
  previewButton.setAttribute("aria-pressed", String(next === "preview"));
  sourceButton.setAttribute("aria-pressed", String(next === "source"));
}

function renderPreview(doc: DocumentInfo, layout: PreviewLayout): void {
  const snapshot = { ...doc };
  previewVersion = snapshot.version;
  preview.render(layout, (chunk) => readPreviewChunk(snapshot, chunk));
}

async function commitEdits(doc: DocumentInfo): Promise<boolean> {
  try {
    while (pending.length) {
      doc.version = await submitEdits(doc, pending[0]);
      pending.shift();
      updateStatus();
    }
    return true;
  } catch (error) {
    footer.textContent = "修改仍保留在编辑区";
    reportError(error);
    return false;
  }
}

function flushEdits(): Promise<boolean> {
  if (!current || !pending.length) return Promise.resolve(true);
  committing ??= commitEdits(current).finally(() => { committing = undefined; });
  return committing;
}

function queueEdits(edits: TextEdit[]): void {
  pending.push(edits);
  updateStatus();
  void flushEdits();
}

async function runAction(action: () => Promise<void>): Promise<void> {
  if (busy) return;
  busy = true;
  openButton.disabled = previewButton.disabled = sourceButton.disabled = true;
  source?.setEditable(false);
  notice.hidden = true;
  try {
    if (await flushEdits()) await action();
  } catch (error) {
    reportError(error);
  } finally {
    busy = false;
    openButton.disabled = previewButton.disabled = sourceButton.disabled = false;
    source?.setEditable(true);
  }
}

function chooseFile(): void {
  void runAction(async () => {
    const result = await openMarkdown();
    if (!result || result.id === current?.id) return;
    source?.destroy();
    source = undefined;
    const { preview: layout, ...info } = result;
    current = info;
    filename.hidden = false;
    filename.textContent = info.name;
    filename.title = info.path;
    document.title = info.name + " — JustMD";
    document.getElementById("welcome")!.hidden = true;
    document.getElementById("view-modes")!.hidden = false;
    footer.hidden = false;
    updateStatus();
    showMode("preview");
    renderPreview(info, layout);
    canvas.scrollTop = 0;
    canvas.focus({ preventScroll: true });
  });
}

function switchMode(next: Mode): void {
  if (!current || mode === next) return;
  void runAction(async () => {
    const doc = current!;
    if (next === "source") {
      const line = preview.visibleLine();
      const isNew = !source;
      if (!source) {
        const [{ SourceEditor }, text] = await Promise.all([import("./editor/source/source-editor"), readSource(doc)]);
        showMode(next);
        source = new SourceEditor(sourceElement, text, queueEdits);
      } else {
        showMode(next);
      }
      const editor = source;
      editor.showLine(line, isNew);
      requestAnimationFrame(() => {
        if (!busy && mode === "source" && source === editor) editor.focus();
      });
    } else {
      const line = source?.visibleLine(canvas.getBoundingClientRect().top) ?? 1;
      const atEnd = canvas.scrollTop > 0 && canvas.scrollHeight - canvas.scrollTop - canvas.clientHeight <= 2;
      const layout = previewVersion !== doc.version ? await readPreview(doc) : undefined;
      showMode(next);
      if (layout) renderPreview(doc, layout);
      await preview.showLine(line, atEnd);
      canvas.focus({ preventScroll: true });
    }
  });
}

openButton.addEventListener("click", chooseFile);
previewButton.addEventListener("click", () => switchMode("preview"));
sourceButton.addEventListener("click", () => switchMode("source"));
document.getElementById("dismiss-error")!.addEventListener("click", () => { notice.hidden = true; });

document.addEventListener("keydown", (event) => {
  if ((!event.ctrlKey && !event.metaKey) || event.altKey) return;
  if (event.key.toLowerCase() === "o") {
    event.preventDefault();
    chooseFile();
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

const coreStatus = document.getElementById("core-status")!;
void getDocumentCoreStatus().then(() => {
  coreStatus.textContent = "打开 Markdown 文件开始阅读。";
}).catch((error: unknown) => {
  coreStatus.textContent = "无法连接文档内核。";
  reportError(error);
});
