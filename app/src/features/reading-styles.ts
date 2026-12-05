import "../styles/reading-styles.css";
import { positionAnchoredPopover, themeChanged } from "./workbench";

type Values = Record<string, string>;
type RangeSetting = { kind: "range"; key: string; label: string; default: string; unit: string; min: number; max: number; step: number };
type ColorSetting = { kind: "color"; key: string; label: string; default: string; swatches: Record<string, string> };
type Setting = RangeSetting | ColorSetting;
type Section = { name: string; controls: Setting[]; toggle?: { key: string; default: boolean; widthKey: string } };
const storageKey = "justmd.readingStyles";
const range = (key: string, label: string, value: number, min: number, max: number, unit = "px", step = 1): RangeSetting =>
  ({ kind: "range", key, label, default: String(value), unit, min, max, step });
const color = (key: string, label: string, fallback: string, swatches: Record<string, string> = { 主色: "--primary" }): ColorSetting =>
  ({ kind: "color", key, label, default: fallback, swatches });

const groups: { label: string; selector: string; sections: Section[] }[] = [1, 2, 3].map((level) => {
  const h = "h" + level;
  return {
    label: ["一级标题 H1", "二级标题 H2", "三级标题 H3"][level - 1],
    selector: h,
    sections: [
      { name: "文字层级", controls: [
        range(h + "-size", "字号", [28, 20, 16][level - 1], 12, 52),
        range(h + "-weight", "字重", level === 1 ? 700 : 600, 300, 900, "", 100),
        range(h + "-alpha", "透明度", 100, 20, 100, "%"),
        color(h + "-color", "颜色", "--foreground", { 默认: "--foreground", 主色: "--primary" }),
      ] },
      { name: "左侧竖线标记", toggle: { key: h + "-bar-enabled", default: false, widthKey: h + "-bar" }, controls: [
        range(h + "-bar-length", "长度", [24, 18, 14][level - 1], 8, 64),
        range(h + "-bar", "粗细", level === 1 ? 4 : 3, 1, 10),
        range(h + "-bar-alpha", "透明度", [85, 80, 65][level - 1], 0, 100, "%"),
        color(h + "-bar-color", "颜色", "--primary"),
      ] },
      { name: "标题底线", toggle: { key: h + "-rule-enabled", default: level === 1, widthKey: h + "-rule" }, controls: [
        range(h + "-rule-length", "长度", [100, 22, 16][level - 1], 5, 100, "%"),
        range(h + "-rule", "粗细", 1, 1, 8),
        range(h + "-rule-alpha", "透明度", [100, 70, 55][level - 1], 0, 100, "%"),
        color(h + "-rule-color", "颜色", "--border", { 边框色: "--border", 主色: "--primary" }),
      ] },
    ],
  };
});
groups.push(
  { label: "引用块", selector: "blockquote", sections: [{ name: "引用块", controls: [
    range("quote-bar", "标线宽度", 3, 0, 8), range("quote-alpha", "标线透明度", 85, 0, 100, "%"),
    color("quote-color", "标线颜色", "--primary"), range("quote-text-alpha", "文字透明度", 95, 20, 100, "%"),
  ] }] },
  { label: "链接与下划线", selector: "a, u", sections: [{ name: "链接与下划线", controls: [
    color("link-color", "链接颜色", "--primary"), range("link-line-alpha", "链接透明度", 45, 0, 100, "%"),
    color("underline-color", "文字底线颜色", "--primary"), range("underline-alpha", "底线透明度", 70, 0, 100, "%"),
  ] }] },
  { label: "分割线", selector: "hr", sections: [{ name: "分割线", controls: [
    range("rule-width", "粗细", 1, 0, 6), range("rule-alpha", "透明度", 75, 0, 100, "%"),
  ] }] },
);
const bodySettings = [
  range("body-size", "字号", 14, 12, 24),
  range("body-line", "行高", 1.72, 1.35, 2.2, "", .01),
  range("body-gap", "段落间距", 20, 0, 40),
  range("body-alpha", "透明度", 92, 60, 100, "%"),
];
const sections = groups.flatMap((group) => group.sections);

function storedSettings(): Values {
  try {
    const data: unknown = JSON.parse(localStorage.getItem(storageKey) ?? "{}");
    if (!data || typeof data !== "object" || Array.isArray(data)) return {};
    return Object.fromEntries(Object.entries(data).filter((entry): entry is [string, string] => typeof entry[1] === "string"));
  } catch {
    return {};
  }
}

function valid(setting: Setting, value: string | undefined): value is string {
  if (value === undefined || value.trim() === "") return false;
  if (setting.kind === "color") return /^#[0-9a-f]{6}$/i.test(value) || Object.values(setting.swatches).includes(value) || value === setting.default;
  const number = Number(value);
  return Number.isFinite(number) && number >= setting.min && number <= setting.max;
}

function applySetting(target: HTMLElement, setting: Setting, value: string): void {
  const css = setting.kind === "range" ? value + setting.unit : value.startsWith("--") ? `var(${value})` : value;
  target.style.setProperty("--doc-" + setting.key, css);
}

function decorationEnabled(toggle: NonNullable<Section["toggle"]>, values: Values): boolean {
  const selected = values[toggle.key];
  if (selected !== undefined) return selected === "true";
  const style = document.documentElement.dataset.uiStyle;
  if (toggle.key === "h1-rule-enabled" && (style === "seamless" || style === "soft" || style === "glass")) return false;
  return toggle.default;
}

function applyDecorations(target: HTMLElement, values: Values): void {
  for (const section of sections) {
    const toggle = section.toggle;
    const enabled = toggle === undefined || decorationEnabled(toggle, values);
    for (const setting of section.controls) {
      const value = !enabled && setting.key === toggle?.widthKey ? "0" : values[setting.key] ?? setting.default;
      applySetting(target, setting, value);
    }
  }
}

function setRangeProgress(input: HTMLInputElement): void {
  const min = Number(input.min);
  const percent = (input.valueAsNumber - min) * 100 / (Number(input.max) - min);
  input.style.setProperty("--range-progress", percent + "%");
}

function rangeControl(setting: RangeSetting, value: string, update: (value: string) => void): HTMLLabelElement {
  const row = document.createElement("label");
  row.className = "reading-range";
  const title = document.createElement("span");
  title.textContent = setting.label;
  const slider = document.createElement("input");
  slider.type = "range";
  slider.dataset.readingStyle = setting.key;
  const number = Number(value);
  slider.min = String(Math.min(setting.min, number));
  slider.max = String(Math.max(setting.max, number));
  slider.step = String(setting.step);
  slider.value = value;
  const output = document.createElement("output");
  const paint = () => {
    output.value = setting.unit ? slider.value + " " + setting.unit : slider.value;
    setRangeProgress(slider);
  };
  paint();
  slider.addEventListener("input", () => { paint(); update(slider.value); });
  row.append(title, slider, output);
  return row;
}

function colorControl(setting: ColorSetting, value: string, update: (value: string) => void): HTMLDivElement {
  const row = document.createElement("div");
  row.className = "reading-color";
  const title = document.createElement("span");
  title.textContent = setting.label;
  const actions = document.createElement("span");
  const input = document.createElement("input");
  input.type = "color";
  input.dataset.readingStyle = setting.key;
  input.title = input.ariaLabel = "自定义" + setting.label;
  const swatch = (color: string) => {
    input.value = color.startsWith("--") ? getComputedStyle(document.documentElement).getPropertyValue(color).trim() : color;
  };
  swatch(value);
  for (const [name, token] of Object.entries(setting.swatches)) {
    const button = document.createElement("button");
    button.type = "button";
    button.textContent = name;
    button.onclick = () => { swatch(token); update(token); };
    actions.append(button);
  }
  input.oninput = () => update(input.value);
  actions.append(input);
  row.append(title, actions);
  return row;
}

export function bindReadingStyles(closeMenus: () => void, onApply: () => void): void {
  const root = document.documentElement;
  const saved = storedSettings();
  let committed: Values = {};
  const body: Values = {};
  for (const section of sections) {
    const toggle = section.toggle;
    if (toggle) {
      if (saved[toggle.key] === "true" || saved[toggle.key] === "false") committed[toggle.key] = saved[toggle.key];
      else if (saved[toggle.widthKey] !== undefined) committed[toggle.key] = String(Number(saved[toggle.widthKey]) > 0);
    }
    for (const setting of section.controls) {
      const value = saved[setting.key];
      if (valid(setting, value)) committed[setting.key] = value;
    }
  }
  for (const setting of bodySettings) {
    const value = saved[setting.key];
    const legacy = setting.key === "body-size" ? [11, 28] : setting.key === "body-line" ? [1.1, 2.6] : [20, 100];
    if (valid(setting, value) || (value !== undefined && Number(value) >= legacy[0] && Number(value) <= legacy[1])) {
      body[setting.key] = value;
    }
  }
  let frame = 0;
  const remeasure = () => {
    if (frame) return;
    frame = requestAnimationFrame(() => { frame = 0; onApply(); });
  };
  const persist = () => localStorage.setItem(storageKey, JSON.stringify({ ...committed, ...body }));
  applyDecorations(root, committed);

  const bodyPanel = document.querySelector<HTMLElement>("#body-layout-panel")!;
  const bodyTrigger = document.querySelector<HTMLButtonElement>("#dock-body-layout")!;
  const viewTrigger = document.querySelector<HTMLButtonElement>("#setting-body-layout")!;
  const bodyValues = bodyPanel.querySelector<HTMLElement>(".body-layout-values")!;
  const sizeLabels = document.querySelectorAll<HTMLElement>("[data-body-size]");
  let anchor: HTMLElement | undefined;

  function applyBody(): void {
    for (const setting of bodySettings) applySetting(root, setting, body[setting.key] ?? setting.default);
    const size = body["body-size"] ?? bodySettings[0].default;
    for (const label of sizeLabels) label.textContent = size + " px";
    bodyTrigger.setAttribute("aria-label", `正文与段落，当前字号 ${size} px`);
    remeasure();
  }
  function renderBodyControls(): void {
    bodyValues.replaceChildren(...bodySettings.map((setting) => rangeControl(setting, body[setting.key] ?? setting.default, (value) => {
      body[setting.key] = value;
      applyBody();
    })));
  }
  function showBodyPanel(from: HTMLElement, event: MouseEvent): void {
    if (bodyPanel.matches(":popover-open") && anchor === from) {
      bodyPanel.hidePopover();
      return;
    }
    closeMenus();
    anchor = from;
    bodyPanel.showPopover();
    positionAnchoredPopover(bodyPanel, from);
    if (event.detail === 0) bodyValues.querySelector("input")?.focus({ preventScroll: true });
  }
  bodyTrigger.onclick = (event) => showBodyPanel(bodyTrigger, event);
  viewTrigger.onclick = (event) => showBodyPanel(viewTrigger.closest("details")!.querySelector("summary")!, event);
  bodyPanel.addEventListener("toggle", () => {
    bodyTrigger.setAttribute("aria-expanded", String(bodyPanel.matches(":popover-open") && anchor === bodyTrigger));
  });
  new ResizeObserver(() => {
    if (!anchor || !bodyPanel.matches(":popover-open")) return;
    if (anchor.offsetWidth) positionAnchoredPopover(bodyPanel, anchor);
    else bodyPanel.hidePopover();
  }).observe(document.documentElement);
  bodyPanel.addEventListener("change", persist);
  bodyPanel.querySelector<HTMLButtonElement>("#reset-body-layout")!.onclick = () => {
    for (const setting of bodySettings) delete body[setting.key];
    applyBody();
    renderBodyControls();
    persist();
  };
  renderBodyControls();
  applyBody();

  let draft: Values;
  let active = 0;
  let dialog: HTMLDialogElement | undefined;
  root.addEventListener(themeChanged, () => {
    applyDecorations(root, committed);
    if (dialog?.open) renderDialog();
    remeasure();
  });
  for (const id of ["open-reading-styles", "dock-reading-styles"]) {
    document.getElementById(id)!.addEventListener("click", () => {
      closeMenus();
      draft = { ...committed };
      dialog ??= createDialog();
      setPane("controls");
      renderDialog();
      dialog.showModal();
    });
  }

  function setPane(pane: string): void {
    dialog!.dataset.pane = pane;
    for (const button of dialog!.querySelectorAll<HTMLButtonElement>("[data-style-pane]")) {
      button.setAttribute("aria-pressed", String(button.dataset.stylePane === pane));
    }
  }

  function renderDialog(): void {
    const modal = dialog!;
    const panel = modal.querySelector<HTMLElement>(".style-values")!;
    const sample = modal.querySelector<HTMLElement>(".style-sample")!;
    const group = groups[active];
    const heading = document.createElement("h3");
    heading.textContent = group.label;
    panel.replaceChildren(heading);
    for (const section of group.sections) {
      const fieldset = document.createElement("fieldset");
      const header = document.createElement("header");
      const toggle = section.toggle;
      if (toggle) {
        const label = document.createElement("label");
        const check = document.createElement("input");
        check.type = "checkbox";
        check.dataset.readingStyle = toggle.key;
        check.checked = decorationEnabled(toggle, draft);
        fieldset.disabled = !check.checked;
        check.onchange = () => {
          draft[toggle.key] = String(check.checked);
          fieldset.disabled = !check.checked;
          applyDecorations(sample, draft);
        };
        label.append(check, section.name);
        header.append(label);
      } else header.textContent = section.name;
      for (const setting of section.controls) {
        const change = (value: string) => {
          draft[setting.key] = value;
          applyDecorations(sample, draft);
        };
        const value = draft[setting.key] ?? setting.default;
        fieldset.append(setting.kind === "range" ? rangeControl(setting, value, change) : colorControl(setting, value, change));
      }
      const block = document.createElement("section");
      block.append(header, fieldset);
      panel.append(block);
    }
    panel.scrollTop = 0;
    for (const [index, button] of [...modal.querySelectorAll(".style-elements button")].entries()) {
      button.setAttribute("aria-pressed", String(active === index));
    }
    applyDecorations(sample, draft);
  }

  function createDialog(): HTMLDialogElement {
    const modal = document.createElement("dialog");
    modal.className = "reading-style-dialog";
    modal.setAttribute("aria-labelledby", "reading-style-title");
    modal.innerHTML = `<header class="reading-style-header"><div><h2 id="reading-style-title">主题样式编辑</h2>
        <p>调整会即时反映在预览里，保存后应用到正文。</p></div><button type="button" data-style-action="cancel" aria-label="关闭">×</button></header>
      <div class="style-compact-switch" role="group" aria-label="样式编辑区域">
        <button type="button" data-style-pane="controls">参数</button><button type="button" data-style-pane="preview">预览</button>
      </div>
      <div class="style-editor-columns"><nav class="style-elements" aria-label="文档元素"></nav>
      <div class="style-values"></div><section class="style-preview" aria-labelledby="style-preview-title">
      <h3 id="style-preview-title">长文视觉层次预览</h3><article class="style-sample markdown-preview">
      <h1>长文档结构与快速视觉定位规范</h1><p>当一篇技术说明或阅读笔记长达数千字时，标题、正文与装饰线的层次能帮助读者定位。</p>
      <h2>一、用轻装饰拉开标题与正文的视觉差</h2><p>给标题选择适当的字号、底线和左侧标记。</p>
      <h3>1.1 引用块与次级说明</h3><blockquote><p>在一页纸上留下清楚的线索。</p></blockquote>
      <p>可以用 <a href="#">文档链接</a> 和 <u>文字底线</u> 标记重点。</p><hr>
      <h2>二、保存后统一生效</h2><p>阅读预览与即时编辑使用同一套样式。</p>
      </article></section></div><footer class="reading-style-actions"><button type="button" data-style-action="reset">一键重置默认</button>
      <button type="button" data-style-action="cancel">取消</button><button type="button" data-style-action="apply">保存并应用</button></footer>`;
    const nav = modal.querySelector("nav")!;
    for (const [index, group] of groups.entries()) {
      const button = document.createElement("button");
      button.type = "button";
      button.textContent = group.label;
      button.onclick = () => { active = index; renderDialog(); };
      nav.append(button);
    }
    for (const button of modal.querySelectorAll<HTMLButtonElement>("[data-style-pane]")) {
      button.onclick = () => setPane(button.dataset.stylePane!);
    }
    modal.querySelector(".style-sample")!.addEventListener("click", (event) => {
      const target = (event.target as HTMLElement).closest("blockquote, h1, h2, h3, a, u, hr");
      if (!target) return;
      event.preventDefault();
      active = groups.findIndex((group) => target.matches(group.selector));
      if (active < 0) active = 0;
      setPane("controls");
      renderDialog();
    });
    modal.addEventListener("click", (event) => {
      const action = (event.target as HTMLElement).closest<HTMLElement>("[data-style-action]")?.dataset.styleAction;
      if (action === "cancel") modal.close();
      if (action === "reset") { draft = {}; renderDialog(); }
      if (action === "apply") {
        committed = draft;
        persist();
        applyDecorations(root, committed);
        modal.close();
        remeasure();
      }
    });
    document.body.append(modal);
    return modal;
  }
}
