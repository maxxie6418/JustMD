import "../../../docs/prototype-themes.css";
import "../styles/appearance.css";

export const themeChanged = "justmd-theme-change";

const styles = {
  seamless: ["无界", "去边柔影"],
  sheet: ["纸张", "叠页信纸"],
  editorial: ["刊物", "纸墨书刊"],
  flat: ["扁平", "零影色块"],
  soft: ["轻卡", "胶囊浮岛"],
  enterprise: ["商务", "稳重分栏"],
  mono: ["极客", "键帽手稿"],
  craft: ["刊廊", "粗框卡片"],
} as const;
type Style = keyof typeof styles;

const palettes = {
  pure: ["纯白", "纯白中性"], mist: ["冷雾", "冷雾蓝灰"], corp: ["商务蓝", "靛蓝商务"],
  cream: ["暖米", "宣纸暖米"], sage: ["苔绿", "林间苔绿"], oat: ["浅麦", "浅麦柔砂"], clay: ["陶土", "陶土象牙"],
  charcoal: ["柔炭", "柔炭中性"], twilight: ["暮蓝", "深海暮蓝"], espresso: ["暖咖", "暖夜咖啡"],
} as const;
type Palette = keyof typeof palettes;

const groups = [
  { name: "浅色", palettes: ["pure", "mist", "corp"] },
  { name: "暖色护眼", palettes: ["cream", "sage", "oat", "clay"] },
  { name: "深色（低反差）", palettes: ["charcoal", "twilight", "espresso"] },
] as const;

const legacy: Record<string, [Style, Palette]> = {
  white: ["seamless", "pure"], paper: ["sheet", "cream"],
  dark: ["seamless", "charcoal"], "soft-dark": ["soft", "charcoal"],
  "quiet-light": ["soft", "mist"], "quiet-dark": ["soft", "twilight"],
};
const prefs = { style: "justmd.uiStyle", palette: "justmd.palette", dark: "justmd.lastDarkPalette", light: "justmd.lastLightPalette", mode: "justmd.colorMode" };
const isDark = (palette: Palette) => groups[2].palettes.some((key) => key === palette);
const modes = { light: true, dark: true, auto: true } as const;
type ColorMode = keyof typeof modes;

function preference<T extends string>(key: string, values: Record<T, unknown>, fallback: T): T {
  const saved = localStorage.getItem(key);
  return saved && Object.hasOwn(values, saved) ? saved as T : fallback;
}

export function bindAppearance(closeMenus: () => void, showExample: (visible: boolean) => void): void {
  const root = document.documentElement;
  const [oldStyle, oldPalette] = legacy[localStorage.getItem("justmd.theme") ?? ""] ?? ["seamless", "pure"];
  let style = preference(prefs.style, styles, localStorage.getItem(prefs.style) === "glass" ? "soft" : oldStyle);
  const previousPalette = preference(prefs.palette, palettes, oldPalette);
  const previousMode = localStorage.getItem(prefs.palette) || localStorage.getItem("justmd.theme")
    ? isDark(previousPalette) ? "dark" : "light"
    : "auto";
  let mode = preference(prefs.mode, modes, previousMode);
  let darkPalette = preference<Palette>(prefs.dark, palettes, isDark(previousPalette) ? previousPalette : "charcoal");
  let lightPalette = preference<Palette>(prefs.light, palettes, isDark(previousPalette) ? "pure" : previousPalette);
  if (!isDark(darkPalette)) darkPalette = "charcoal";
  if (isDark(lightPalette)) lightPalette = "pure";
  const systemDark = matchMedia("(prefers-color-scheme: dark)");
  const useDark = () => mode === "dark" || (mode === "auto" && systemDark.matches);
  const panel = document.querySelector<HTMLElement>("#theme-picker-menu")!;
  const content = panel.querySelector<HTMLElement>(".theme-picker-content")!;
  const closeButton = panel.querySelector<HTMLButtonElement>("#close-theme-picker")!;
  const styleGrid = panel.querySelector<HTMLElement>(".style-preview-grid")!;
  const paletteGrid = panel.querySelector<HTMLElement>(".palette-groups")!;
  const canvas = document.querySelector<HTMLElement>("#reading-canvas")!;
  const region = document.querySelector<HTMLElement>("#reader-region")!;
  const viewTrigger = document.querySelector<HTMLButtonElement>("#view-theme-picker")!;
  const dockTrigger = document.querySelector<HTMLButtonElement>("#dock-theme-picker")!;
  const bodyTrigger = document.querySelector<HTMLButtonElement>("#dock-body-layout")!;
  const bodyLayout = panel.querySelector<HTMLElement>("#body-layout-panel")!;
  const viewSummary = viewTrigger.closest("details")!.querySelector<HTMLElement>("summary")!;
  const colorMode = document.querySelector<HTMLButtonElement>("#dock-color-mode")!;
  const viewModes = document.querySelectorAll<HTMLButtonElement>(".view-color-modes [data-color-mode]");
  const triggers = [viewTrigger, dockTrigger, bodyTrigger];
  let opener: HTMLButtonElement | undefined;

  function apply(): void {
    const dark = useDark();
    const palette = dark ? darkPalette : lightPalette;
    root.dataset.uiStyle = style;
    root.dataset.palette = palette;
    root.dataset.darkPalette = String(dark);
    localStorage.setItem(prefs.style, style);
    localStorage.setItem(prefs.mode, mode);
    localStorage.setItem(prefs.dark, darkPalette);
    localStorage.setItem(prefs.light, lightPalette);
    panel.querySelector("[data-style-name]")!.textContent = styles[style][0];
    for (const label of document.querySelectorAll("[data-appearance-summary]")) label.textContent = styles[style][0] + " · " + palettes[palette][0];
    for (const option of styleGrid.querySelectorAll<HTMLButtonElement>("button")) {
      option.dataset.palette = palette;
      option.setAttribute("aria-pressed", String(option.dataset.uiStyle === style));
    }
    for (const option of paletteGrid.querySelectorAll<HTMLButtonElement>("button")) {
      option.setAttribute("aria-pressed", String(option.dataset.paletteChoice === lightPalette || option.dataset.paletteChoice === darkPalette));
    }
    for (const button of viewModes) button.setAttribute("aria-pressed", String(button.dataset.colorMode === mode));
    const modeLabel = `切换为${dark ? "浅色" : "深色"}配色`;
    colorMode.title = modeLabel;
    colorMode.setAttribute("aria-label", modeLabel);
    colorMode.querySelector<SVGElement>(".icon-sun")!.style.display = dark ? "" : "none";
    colorMode.querySelector<SVGElement>(".icon-moon")!.style.display = dark ? "none" : "";
    root.dispatchEvent(new Event(themeChanged));
  }

  for (const [key, [label, description]] of Object.entries(styles)) {
    const card = document.createElement("button");
    card.type = "button";
    card.className = "style-preview-card";
    card.dataset.uiStyle = key;
    card.title = label + "（" + description + "）";
    card.innerHTML = `<div class="style-thumb" aria-hidden="true">
      <div class="style-thumb-topbar"><span></span><span></span><span></span></div>
      <div class="style-thumb-body">
        <div class="style-thumb-side"><i></i><i class="is-active"></i><i></i></div>
        <div class="style-thumb-doc"><div class="style-thumb-sheet">
          <div class="style-thumb-h1"></div><div class="style-thumb-p"></div><div class="style-thumb-block"></div>
        </div></div>
      </div>
    </div><div class="style-card-meta"><span class="style-card-name">${label}</span><span class="style-card-tag">${description}</span></div>`;
    card.addEventListener("click", () => { style = key as Style; apply(); });
    styleGrid.append(card);
  }
  for (const group of groups) {
    const row = document.createElement("div");
    row.className = "palette-group-row";
    const label = document.createElement("div");
    label.className = "palette-group-label";
    label.textContent = group.name;
    const list = document.createElement("div");
    list.className = "palette-swatch-list";
    for (const key of group.palettes) {
      const button = document.createElement("button");
      button.type = "button";
      button.className = "palette-swatch-card";
      button.dataset.paletteChoice = key;
      button.title = palettes[key][1];
      button.innerHTML = `<span class="palette-chip" data-palette="${key}" aria-hidden="true">
        <span class="palette-chip-side"></span><span class="palette-chip-main"><span class="palette-chip-dot"></span></span>
      </span><span class="palette-swatch-name">${palettes[key][0]}</span>`;
      button.addEventListener("click", () => {
        if (isDark(key)) darkPalette = key;
        else lightPalette = key;
        apply();
      });
      list.append(button);
    }
    row.append(label, list);
    paletteGrid.append(row);
  }

  function place(): void {
    const open = panel.matches(":popover-open");
    const onHome = open && root.dataset.home === "true";
    if (onHome !== root.hasAttribute("data-theme-example")) showExample(onHome);
    const frame = canvas.hidden ? region : canvas;
    const compact = frame.clientWidth < 700;
    root.toggleAttribute("data-theme-example-compact", onHome && compact);
    if (!open) return;
    const { left, top, width } = frame.getBoundingClientRect();
    panel.style.setProperty("--theme-panel-left", `${Math.max(8, left + 8)}px`);
    panel.style.setProperty("--theme-panel-top", `${Math.max(8, top + 8)}px`);
    panel.style.setProperty("--theme-region-width", `${width}px`);
  }
  function dismiss(): void {
    panel.hidePopover();
    (opener === viewTrigger || !opener?.offsetWidth ? viewSummary : opener).focus({ preventScroll: true });
  }
  for (const trigger of triggers) {
    trigger.addEventListener("click", () => {
      const toggleOff = opener === trigger && panel.matches(":popover-open");
      closeMenus();
      if (toggleOff) return;
      opener = trigger;
      panel.showPopover();
      place();
      content.scrollTop = 0;
      if (trigger === bodyTrigger) bodyLayout.scrollIntoView({ block: "start" });
      const first = trigger === bodyTrigger ? bodyLayout.querySelector("input") : closeButton;
      first?.focus({ preventScroll: true });
    });
  }
  closeButton.addEventListener("click", dismiss);
  panel.addEventListener("toggle", () => {
    for (const trigger of triggers) trigger.setAttribute("aria-expanded", String(trigger === opener && panel.matches(":popover-open")));
    place();
  });
  panel.addEventListener("keydown", (event) => {
    if (event.key !== "Escape") return;
    event.preventDefault();
    event.stopPropagation();
    dismiss();
  });
  const observer = new ResizeObserver(place);
  observer.observe(region);
  observer.observe(canvas);
  new MutationObserver(place).observe(root, { attributes: true, attributeFilter: ["data-home"] });
  for (const button of viewModes) {
    button.addEventListener("click", () => { mode = button.dataset.colorMode as ColorMode; apply(); });
  }
  colorMode.addEventListener("click", () => { mode = useDark() ? "light" : "dark"; apply(); });
  systemDark.addEventListener("change", () => { if (mode === "auto") apply(); });
  apply();
}
