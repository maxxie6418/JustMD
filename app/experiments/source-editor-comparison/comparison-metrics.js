"use strict";

const comparisonVariants = [
  { mode: "source", engine: "textarea", label: "原型 textarea", view: "源码" },
  { mode: "source", engine: "codemirror", label: "CodeMirror 6", view: "源码" },
  { mode: "instant", engine: "textarea", label: "ProseMirror", view: "即时" },
  { mode: "instant", engine: "codemirror", label: "Lexical", view: "即时" },
];
const timingKinds = { open: "载入", input: "输入", scroll: "滚动 P95", table: "表格" };
const resultBody = document.querySelector("#metrics tbody");
const storageStatus = document.querySelector("#results-status");
const clearResultsButton = document.querySelector("#clear-results");
const storageKey = "justmd-editor-comparison-results-v2";
const legacyStorageKey = "justmd-editor-comparison-results-v1";
const resultRows = new Map();
let durability = true;
let flushTimer;
let scrollRun;
let inputRun;
let inputStartedAt;
let measurementId = 0;
const sessionSuffix = Math.random().toString(36).slice(2);

function readStoredResults() {
  const empty = { resetAt: 0, timings: {} };
  try {
    const raw = localStorage.getItem(storageKey);
    const saved = raw === null
      ? { resetAt: 0, timings: JSON.parse(localStorage.getItem(legacyStorageKey) || "{}") }
      : JSON.parse(raw);
    if (!saved?.timings || typeof saved.timings !== "object" || Array.isArray(saved.timings)) return empty;
    return { resetAt: Number.isFinite(saved.resetAt) ? saved.resetAt : 0, timings: saved.timings };
  } catch {
    return empty;
  }
}

const storedResults = readStoredResults();
const timings = storedResults.timings;
let resultsResetAt = storedResults.resetAt;

function makeResultRows() {
  for (const variant of comparisonVariants) {
    const row = resultBody.insertRow();
    row.dataset.view = variant.mode;
    row.dataset.engine = variant.engine;

    const name = document.createElement("th");
    name.scope = "row";
    name.textContent = variant.label;
    const mode = document.createElement("small");
    mode.textContent = variant.view;
    name.append(mode);
    row.append(name);

    const cells = new Map();
    for (const sample of Object.keys(samples)) {
      for (const kind of Object.keys(timingKinds)) {
        const cell = row.insertCell();
        cell.dataset.sample = sample;
        cell.dataset.timing = kind;
        if (kind === "open") cell.className = "sample-boundary";
        cells.set(sample + ":" + kind, cell);
      }
    }
    resultRows.set(variant.mode + ":" + variant.engine, { row, cells });
  }
}

function refreshTimings() {
  let filled = 0;
  const possible = comparisonVariants.length * Object.keys(samples).length * Object.keys(timingKinds).length;
  for (const [variantKey, { row, cells }] of resultRows) {
    row.classList.toggle("active-result", variantKey === active?.mode + ":" + active?.engine);
    for (const [key, cell] of cells) {
      const measurement = timings[variantKey + ":" + key];
      if (measurement && Number.isFinite(measurement.last)) {
        const last = Math.round(measurement.last);
        const average = Math.round(measurement.total / measurement.count);
        cell.textContent = last + " ms";
        cell.title = "最近 " + last + " ms · 平均 " + average + " ms · 最小 " +
          Math.round(measurement.min) + " ms · 最大 " + Math.round(measurement.max) +
          " ms · " + measurement.count + " 次 · 宽度上限 " + measurement.width + " px" +
          (measurement.frames ? " · 最近 " + measurement.frames + " 帧" : "");
        cell.classList.add("has-measurement");
        filled++;
      } else {
        cell.textContent = "—";
        cell.removeAttribute("title");
        cell.classList.remove("has-measurement");
      }
    }
  }
  clearResultsButton.disabled = filled === 0;
  storageStatus.textContent = "已记录 " + filled + " / " + possible + " 项 · " +
    (durability ? "保存在本浏览器" : "本地存储不可用，可导出 CSV");
}

function mergeTiming(previous, stored) {
  if (!previous) return stored;
  if (!stored) return previous;
  const newest = stored.updated > previous.updated ? stored : previous;
  if (!stored.series?.length || !previous.series?.length) return newest;

  const merged = new Map(previous.series.map(item => [item[0], item]));
  for (const item of stored.series) merged.set(item[0], item);
  if (merged.size === previous.series.length) return previous;
  if (merged.size === stored.series.length) return stored;

  const series = [...merged.values()].sort((left, right) => left[1] - right[1]);
  const latest = series.at(-1);
  let min = Infinity;
  let max = -Infinity;
  let total = 0;
  for (const item of series) {
    min = Math.min(min, item[2]);
    max = Math.max(max, item[2]);
    total += item[2];
  }
  return { series, last: latest[2], count: series.length, total, min, max,
    frames: latest[4], width: latest[3], updated: latest[1] };
}

function resetTimings(resetAt) {
  resultsResetAt = resetAt;
  for (const key of Object.keys(timings)) delete timings[key];
  if (flushTimer) clearTimeout(flushTimer);
  flushTimer = null;
  scrollRun = null;
  inputRun = null;
  inputStartedAt = 0;
}

function mergeStoredResults(saved) {
  if (saved.resetAt < resultsResetAt) return;
  if (saved.resetAt > resultsResetAt) resetTimings(saved.resetAt);
  for (const [key, measurement] of Object.entries(saved.timings)) {
    if (measurement && Number.isFinite(measurement.last)) timings[key] = mergeTiming(timings[key], measurement);
  }
}

function flushTimings() {
  if (flushTimer) clearTimeout(flushTimer);
  flushTimer = null;
  try {
    mergeStoredResults(readStoredResults());
    localStorage.setItem(storageKey, JSON.stringify({ resetAt: resultsResetAt, timings }));
    durability = true;
  } catch {
    durability = false;
  }
  refreshTimings();
}

function clearResults() {
  if (!window.confirm("清空四套编辑器的全部测试结果和测量历史？当前试写内容会保留。")) return;

  const resetAt = Math.max(Date.now(), resultsResetAt + 1, readStoredResults().resetAt + 1);
  resetTimings(resetAt);
  flushTimings();
  if (durability) localStorage.removeItem(legacyStorageKey);
}

function saveTiming(record, kind, duration, frames, resetAt) {
  if (resetAt !== resultsResetAt || !Number.isFinite(duration) || duration < 0) return;
  const key = record.mode + ":" + record.engine + ":" + record.sample + ":" + kind;
  const previous = timings[key];
  const updated = Date.now();
  const width = document.querySelector('[data-width][aria-pressed="true"]')?.dataset.width ?? "760";
  const series = previous?.series ?? (previous ? [["previous:" + previous.updated, previous.updated, previous.last, previous.width, previous.frames ?? 0]] : []);
  series.push([sessionSuffix + ":" + ++measurementId, updated, duration, width, frames ?? 0]);
  timings[key] = {
    series,
    last: duration,
    min: Math.min(previous?.min ?? duration, duration),
    max: Math.max(previous?.max ?? duration, duration),
    total: (previous?.total ?? 0) + duration,
    count: (previous?.count ?? 0) + 1,
    frames,
    width,
    updated,
  };
  refreshTimings();
  if (flushTimer) clearTimeout(flushTimer);
  flushTimer = setTimeout(flushTimings, 180);
}

function afterRender(callback) {
  requestAnimationFrame(() => requestAnimationFrame(callback));
}

function recordTableTiming(editor, startedAt) {
  const resetAt = resultsResetAt;
  afterRender(() => {
    if (active === editor) saveTiming(editor, "table", performance.now() - startedAt, undefined, resetAt);
  });
}

function recordInput() {
  if (loading || !active || inputRun?.editor === active || tableDialog.open) return;

  const editor = active;
  const now = performance.now();
  const startedAt = inputStartedAt && now - inputStartedAt < 500 ? inputStartedAt : now;
  const run = { editor, resetAt: resultsResetAt };
  inputRun = run;
  inputStartedAt = 0;

  afterRender(() => {
    if (inputRun !== run) return;
    inputRun = null;
    if (active === editor && !loading) saveTiming(editor, "input", performance.now() - startedAt, undefined, run.resetAt);
  });
}

function measureScroll(run, timestamp) {
  if (scrollRun !== run) return;

  if (run.editor !== active || loading) {
    scrollRun = null;
    return;
  }

  if (performance.now() - run.lastScroll > 115) {
    scrollRun = null;
    if (run.intervals.length >= 3) {
      const sorted = run.intervals.sort((left, right) => left - right);
      const p95 = sorted[Math.ceil(sorted.length * 0.95) - 1];
      saveTiming(run.editor, "scroll", p95, sorted.length, run.resetAt);
    }
    return;
  }

  if (run.lastFrame && timestamp <= run.lastScroll + 28) {
    run.intervals.push(timestamp - run.lastFrame);
    if (run.intervals.length > 180) run.intervals.shift();
  }
  run.lastFrame = timestamp;
  requestAnimationFrame(timestamp => measureScroll(run, timestamp));
}

function captureScroll() {
  if (loading || !active || tableDialog.open) return;
  const now = performance.now();
  if (scrollRun?.editor === active) {
    scrollRun.lastScroll = now;
    return;
  }
  const run = { editor: active, resetAt: resultsResetAt, lastScroll: now, lastFrame: 0, intervals: [] };
  scrollRun = run;
  requestAnimationFrame(timestamp => measureScroll(run, timestamp));
}

function exportResults() {
  flushTimings();
  const rows = [["编辑器", "视图", "样本", "指标", "最近毫秒", "平均毫秒", "最小毫秒", "最大毫秒", "次数", "宽度上限", "最近帧数", "更新时间"]];
  for (const variant of comparisonVariants) {
    for (const [sample, documentSample] of Object.entries(samples)) {
      for (const [kind, label] of Object.entries(timingKinds)) {
        const entry = timings[variant.mode + ":" + variant.engine + ":" + sample + ":" + kind];
        rows.push([variant.label, variant.view, documentSample.label, label,
          entry?.last, entry ? entry.total / entry.count : "", entry?.min, entry?.max,
          entry?.count, entry?.width, entry?.frames, entry?.updated ? new Date(entry.updated).toISOString() : ""]);
      }
    }
  }

  rows.push([], ["逐次记录"], ["编辑器", "视图", "样本", "指标", "实测毫秒", "宽度上限", "滚动帧数", "测量时间"]);
  for (const variant of comparisonVariants) {
    for (const [sample, documentSample] of Object.entries(samples)) {
      for (const [kind, label] of Object.entries(timingKinds)) {
        const entry = timings[variant.mode + ":" + variant.engine + ":" + sample + ":" + kind];
        for (const [, time, duration, width, frames] of entry?.series ?? []) {
          rows.push([variant.label, variant.view, documentSample.label, label, duration, width, frames || "", new Date(time).toISOString()]);
        }
      }
    }
  }
  const csv = rows.map(row => row.map(value =>
    '"' + String(value ?? "").replaceAll('"', '""') + '"').join(",")).join("\r\n");
  const url = URL.createObjectURL(new Blob(["\ufeff", csv], { type: "text/csv;charset=utf-8" }));
  const link = document.createElement("a");
  link.href = url;
  link.download = "justmd-editor-comparison.csv";
  link.click();
  setTimeout(() => URL.revokeObjectURL(url), 5000);
}

function attachTimingListeners() {
  makeResultRows();
  for (const eventName of ["keydown", "beforeinput"]) {
    host.addEventListener(eventName, event => {
      if (!event.target.closest(".interactive-table-region")) inputStartedAt = performance.now();
    }, true);
  }
  host.addEventListener("input", event => {
    if (!event.target.closest(".interactive-table-region")) recordInput();
  }, true);
  canvas.addEventListener("scroll", captureScroll, { passive: true });
  window.addEventListener("pagehide", flushTimings);
  document.addEventListener("visibilitychange", () => {
    if (document.visibilityState === "hidden") flushTimings();
  });
  window.addEventListener("storage", event => {
    if (event.key !== storageKey) return;
    mergeStoredResults(readStoredResults());
    refreshTimings();
  });
  clearResultsButton.addEventListener("click", clearResults);
  document.querySelector("#export-results").addEventListener("click", exportResults);
  flushTimings();
}
