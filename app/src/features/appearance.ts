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
  glass: ["琉璃", "磨砂透光"],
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
const prefs = { style: "justmd.uiStyle", palette: "justmd.palette", dark: "justmd.lastDarkPalette", light: "justmd.lastLightPalette" };
const isDark = (palette: Palette) => groups[2].palettes.some((key) => key === palette);

function preference<T extends string>(key: string, values: Record<T, unknown>, fallback: T): T {
  const saved = localStorage.getItem(key);
  return saved && Object.hasOwn(values, saved) ? saved as T : fallback;
}

export function bindAppearance(closeMenus: () => void): void {
  const root = document.documentElement;
  const [oldStyle, oldPalette] = legacy[localStorage.getItem("justmd.theme") ?? ""] ?? ["seamless", "pure"];
  let style = preference(prefs.style, styles, oldStyle);
  let palette = preference(prefs.palette, palettes, oldPalette);
  let lastDark = preference<Palette>(prefs.dark, palettes, "charcoal");
  let lastLight = preference<Palette>(prefs.light, palettes, "pure");
  const panel = document.querySelector<HTMLElement>("#theme-picker-menu")!;
  const styleGrid = panel.querySelector<HTMLElement>(".style-preview-grid")!;
  const paletteGrid = panel.querySelector<HTMLElement>(".palette-groups")!;
  const viewTrigger = document.querySelector<HTMLButtonElement>("#view-theme-picker")!;
  const dockTrigger = document.querySelector<HTMLButtonElement>("#dock-theme-picker")!;
  const viewSummary = viewTrigger.closest("details")!.querySelector<HTMLElement>("summary")!;
  const colorMode = document.querySelector<HTMLButtonElement>("#dock-color-mode")!;
  let anchor: HTMLElement | undefined;
  let opener: HTMLElement | undefined;

  function apply(): void {
    root.dataset.uiStyle = style;
    root.dataset.palette = palette;
    root.dataset.darkPalette = String(isDark(palette));
    localStorage.setItem(prefs.style, style);
    localStorage.setItem(prefs.palette, palette);
    if (isDark(palette)) lastDark = palette;
    else lastLight = palette;
    localStorage.setItem(prefs.dark, lastDark);
    localStorage.setItem(prefs.light, lastLight);
    panel.querySelector("[data-style-name]")!.textContent = styles[style][0];
    panel.querySelector("[data-palette-name]")!.textContent = palettes[palette][1];
    for (const label of document.querySelectorAll("[data-appearance-summary]")) label.textContent = styles[style][0] + " · " + palettes[palette][0];
    for (const option of styleGrid.querySelectorAll<HTMLButtonElement>("button")) {
      option.dataset.palette = palette;
      option.setAttribute("aria-pressed", String(option.dataset.uiStyle === style));
    }
    for (const option of paletteGrid.querySelectorAll<HTMLButtonElement>("button")) {
      option.setAttribute("aria-pressed", String(option.dataset.paletteChoice === palette));
    }
    const modeLabel = `切换为${isDark(palette) ? "浅色" : "深色"}配色`;
    colorMode.title = modeLabel;
    colorMode.setAttribute("aria-label", modeLabel);
    colorMode.querySelector<SVGElement>(".icon-sun")!.style.display = isDark(palette) ? "" : "none";
    colorMode.querySelector<SVGElement>(".icon-moon")!.style.display = isDark(palette) ? "none" : "";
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
      button.addEventListener("click", () => { palette = key; apply(); });
      list.append(button);
    }
    row.append(label, list);
    paletteGrid.append(row);
  }

  function place(): void {
    if (!anchor || !panel.matches(":popover-open")) return;
    const box = anchor.getBoundingClientRect();
    const left = Math.max(8, Math.min(box.left, innerWidth - panel.offsetWidth - 8));
    panel.style.left = left + "px";
    const top = Math.max(8, box.bottom + 4);
    panel.style.top = top + "px";
    panel.style.maxHeight = Math.max(80, innerHeight - top - 8) + "px";
  }
  for (const [trigger, target] of [[viewTrigger, viewSummary], [dockTrigger, dockTrigger]]) {
    trigger.addEventListener("click", (event) => {
      const toggleOff = opener === trigger && panel.matches(":popover-open");
      closeMenus();
      if (toggleOff) return;
      anchor = target;
      opener = trigger;
      panel.showPopover();
      place();
      if (event.detail === 0) styleGrid.querySelector<HTMLButtonElement>('[aria-pressed="true"]')?.focus({ preventScroll: true });
    });
  }
  panel.addEventListener("toggle", () => {
    for (const trigger of [viewTrigger, dockTrigger]) trigger.setAttribute("aria-expanded", String(trigger === opener && panel.matches(":popover-open")));
  });
  panel.addEventListener("keydown", (event) => {
    if (event.key !== "Escape") return;
    event.preventDefault();
    event.stopPropagation();
    panel.hidePopover();
    anchor?.focus({ preventScroll: true });
  });
  window.addEventListener("resize", place);
  colorMode.addEventListener("click", () => { palette = isDark(palette) ? lastLight : lastDark; apply(); });
  apply();
}
