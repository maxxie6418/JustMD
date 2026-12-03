"use strict";

const drafts = new Map();
const canvas = document.querySelector("#canvas");
const host = document.querySelector("#editor-host");
const activeEngine = document.querySelector("#active-engine");
const sampleSize = document.querySelector("#sample-size");
const blockCount = document.querySelector("#block-count");
const status = document.querySelector("#load-status");
const engineButtons = [...document.querySelectorAll("button[data-engine]")];
const sampleButtons = [...document.querySelectorAll("button[data-sample]")];
const widthButtons = [...document.querySelectorAll("button[data-width]")];
const instantToolbar = document.querySelector("#inline-toolbar");
const formatButtons = [...instantToolbar.querySelectorAll("[data-format]")];
const toTop = document.querySelector("#to-top");
const toBottom = document.querySelector("#to-bottom");
const reset = document.querySelector("#reset-sample");
const openTable = document.querySelector("#open-table");
const toTable = document.querySelector("#inline-table");
const controls = [...engineButtons, ...sampleButtons, ...widthButtons, toTop, toBottom, reset, openTable, toTable];
let active;
let loading = false;

function resizeTextarea(textarea) {
  textarea.style.height = "auto";
  textarea.style.height = Math.max(420, textarea.scrollHeight + 8) + "px";
}

function makeTextarea(text) {
  const textarea = document.createElement("textarea");
  textarea.setAttribute("aria-label", "原型 textarea 源码编辑区");
  textarea.spellcheck = false;
  textarea.setAttribute("autocorrect", "off");
  textarea.setAttribute("autocapitalize", "off");
  textarea.value = text;
  textarea.setSelectionRange(0, 0);
  textarea.addEventListener("input", () => resizeTextarea(textarea));
  return textarea;
}

function makeCodeMirrorState(text) {
  const { EditorState, EditorView, defaultKeymap, history, historyKeymap, keymap } =
    window.JustMDCodeMirror;
  return EditorState.create({
    doc: text,
    extensions: [
      EditorView.lineWrapping,
      EditorView.contentAttributes.of({
        "aria-label": "CodeMirror 6 源码编辑区",
        spellcheck: "false",
        autocorrect: "off",
        autocapitalize: "off",
      }),
      EditorView.updateListener.of(update => { if (update.docChanged) recordInput(); }),
      history(),
      keymap.of([...defaultKeymap, ...historyKeymap]),
    ],
  });
}

function setPressed(buttons, key, value) {
  for (const button of buttons) {
    button.setAttribute("aria-pressed", String(button.dataset[key] === value));
  }
}

function updateToolbar() {
  const view = active?.instant?.getView();
  for (const button of formatButtons) {
    button.disabled = loading || !view || !view.canAction(button.dataset.format);
  }
}

function setLoading(isLoading, message) {
  loading = isLoading;
  canvas.setAttribute("aria-busy", String(isLoading));
  for (const control of controls) control.disabled = isLoading;
  status.hidden = !message;
  status.textContent = message;
  updateToolbar();
}

function draftSource(draft, sample) {
  return draft.textarea?.value ?? draft.editorState?.doc.toString() ?? draft.sourceText ?? sample.text;
}

function editSpan(previous, next) {
  let from = 0;
  let to = previous.length;
  let end = next.length;
  while (from < to && from < end && previous.charCodeAt(from) === next.charCodeAt(from)) from++;
  while (to > from && end > from && previous.charCodeAt(to - 1) === next.charCodeAt(end - 1)) {
    to--;
    end--;
  }
  return { from, to, insert: next.slice(from, end) };
}

function changeSource(editor, source) {
  const { draft, view, sample } = editor;
  const previous = view?.state.doc.toString() ?? draftSource(draft, getComparisonSample(sample));
  if (source === previous) return;

  draft.sourceText = source;
  const changes = editSpan(previous, source);
  if (draft.textarea) {
    draft.textarea.setRangeText(changes.insert, changes.from, changes.to, "preserve");
    if (draft.textarea.isConnected) resizeTextarea(draft.textarea);
  }
  if (view) view.dispatch({ changes });
  else if (draft.editorState) draft.editorState = draft.editorState.update({ changes }).state;
}

function saveAndUnmount() {
  if (!active) return;

  const { draft, mode, instant, view } = active;
  const scrollRange = canvas.scrollHeight - canvas.clientHeight;
  draft.position = {
    mode,
    top: canvas.scrollTop,
    ratio: scrollRange ? canvas.scrollTop / scrollRange : 0,
  };

  if (instant) changeSource(active, instant.stop());
  if (view) {
    draft.editorState = view.state;
    view.destroy();
  }
  host.replaceChildren();
  active = null;
}

function refreshMode(mode) {
  const instant = mode === "instant";
  blockCount.hidden = !instant;
  instantToolbar.hidden = !instant;
  openTable.hidden = instant;
  host.classList.toggle("is-instant", instant);
}

function restorePosition(editor) {
  const position = editor.draft.position;
  if (!position) {
    canvas.scrollTop = 0;
    return;
  }
  canvas.scrollTop = position.mode === editor.mode
    ? position.top
    : Math.round((canvas.scrollHeight - canvas.clientHeight) * position.ratio);
}

function mount(engine, sample, clearDraft, mode, resetAt) {
  const data = getComparisonSample(sample);
  const startedAt = performance.now();
  const key = engine + ":" + sample;
  if (clearDraft) drafts.delete(key);

  const draft = drafts.get(key) ?? {};
  drafts.set(key, draft);
  const editor = { engine, sample, draft, mode };
  active = editor;
  refreshMode(mode);

  function opened() {
    afterRender(() => {
      if (active === editor) saveTiming(editor, "open", performance.now() - startedAt, undefined, resetAt);
    });
  }

  if (mode === "instant") {
    const source = draftSource(draft, data);
    if (draft.instantModel?.source !== source) draft.instantModel = newInstantDraft(source);
    blockCount.textContent = "";
    editor.instant = mountInstantEditor({
      model: draft.instantModel,
      framework: engine === "codemirror" ? "lexical" : "prosemirror",
      onTransaction: recordInput,
      onFocus: updateToolbar,
      onReady: opened,
      onTable: startedAt => recordTableTiming(editor, startedAt),
      onError(error) {
        if (active !== editor) return;
        setLoading(false, "即时编辑载入失败，请重新选择实现或样本。");
        console.error(error);
      },
      onBlocks: count => {
        if (active === editor) {
          blockCount.textContent = "当前挂载 " + numberFormat.format(count) + " 个正文块";
          updateToolbar();
        }
      },
    });
  } else if (engine === "textarea") {
    draft.textarea ??= makeTextarea(draftSource(draft, data));
    host.append(draft.textarea);
    resizeTextarea(draft.textarea);
    opened();
  } else {
    draft.editorState ??= makeCodeMirrorState(draftSource(draft, data));
    editor.view = new window.JustMDCodeMirror.EditorView({
      state: draft.editorState,
      parent: host,
      root: document,
    });
    opened();
  }

  activeEngine.textContent = comparisonVariants.find(variant => variant.mode === mode && variant.engine === engine).label;
  sampleSize.textContent = "样本 " + numberFormat.format(data.bytes) + " 字节 · " + numberFormat.format(data.lines) + " 行";
  refreshTimings();
  restorePosition(editor);
}

function showEditor(engine, sample, clearDraft = false, mode = active?.mode ?? "source") {
  if (loading || (!clearDraft && active?.engine === engine && active.sample === sample && active.mode === mode)) return;

  for (const button of engineButtons) {
    button.setAttribute("aria-pressed", String(button.dataset.engine === engine && button.dataset.view === mode));
  }
  setPressed(sampleButtons, "sample", sample);
  setLoading(true, "正在载入" + samples[sample].label + "样本…");
  const resetAt = resultsResetAt;

  afterRender(() => {
    try {
      saveAndUnmount();
      mount(engine, sample, clearDraft, mode, resetAt);
      setLoading(false, "");
    } catch (error) {
      host.replaceChildren();
      active = null;
      setLoading(false, "载入失败，请重新选择编辑器或样本。");
      console.error(error);
    }
  });
}

function setWidth(width) {
  canvas.style.setProperty("--paper-width", width + "px");
  setPressed(widthButtons, "width", width);
}

for (const button of engineButtons) {
  button.addEventListener("click", () =>
    showEditor(button.dataset.engine, active?.sample ?? "normal", false, button.dataset.view));
}
for (const button of sampleButtons) {
  button.addEventListener("click", () => showEditor(active?.engine ?? "textarea", button.dataset.sample));
}
for (const button of widthButtons) {
  button.addEventListener("click", () => setWidth(button.dataset.width));
}
for (const button of formatButtons) {
  button.addEventListener("mousedown", event => event.preventDefault());
  button.addEventListener("click", () => active?.instant?.getView()?.applyAction(button.dataset.format));
}
toTop.addEventListener("click", () => { canvas.scrollTop = 0; });
toBottom.addEventListener("click", () => { canvas.scrollTop = canvas.scrollHeight; });
toTable.addEventListener("click", () => {
  if (!active?.instant) return;
  canvas.scrollTop = 0;
  afterRender(() => {
    const table = active?.instant?.findTable();
    if (table) canvas.scrollTop += table.getBoundingClientRect().top - canvas.getBoundingClientRect().top - 12;
  });
});
reset.addEventListener("click", () => {
  if (active) showEditor(active.engine, active.sample, true);
});

const paper = document.querySelector(".paper");
let measuredWidth = 0;
new ResizeObserver(([entry]) => {
  const width = entry.contentRect.width;
  if (width === measuredWidth) return;
  measuredWidth = width;
  if (active?.mode === "source" && active.engine === "textarea") resizeTextarea(active.draft.textarea);
}).observe(paper);

attachTimingListeners();
showEditor("textarea", "normal");
