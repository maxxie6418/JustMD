type Choice = "system" | "noto" | "wenkai";
type Script = "cjk" | "latin";
type Preset = "theme" | "sans" | "serif" | "mono" | "custom";
const sans = 'system-ui, "Microsoft YaHei", "PingFang SC", sans-serif';
const presets: Record<Preset, { title: string; family: string }> = {
  theme: { title: "主题默认", family: "" },
  sans: { title: "无衬线", family: sans },
  serif: { title: "衬线", family: 'Lora, Georgia, "Noto Serif CJK SC", "Songti SC", SimSun, serif' },
  mono: { title: "等宽", family: 'var(--mono-font)' },
  custom: { title: "按语种", family: "" },
};
const presetKey = "justmd.readingFont.preset";

const families: Record<Script, Record<Choice, string>> = {
  cjk: { system: "", noto: '"JustMD Noto SC"', wenkai: '"JustMD WenKai CJK"' },
  latin: { system: '"JustMD System Latin"', noto: '"JustMD Noto Latin"', wenkai: '"JustMD WenKai Latin"' },
};

function choice(value: string | null): Choice {
  return value === "noto" || value === "wenkai" ? value : "system";
}

export function bindReadingFonts(remeasure: () => void): void {
  const inputs = {
    cjk: document.querySelector<HTMLSelectElement>("#reading-font-cjk")!,
    latin: document.querySelector<HTMLSelectElement>("#reading-font-latin")!,
  };
  const root = document.documentElement;
  for (const [script, input] of Object.entries(inputs)) {
    input.value = choice(localStorage.getItem("justmd.readingFont." + script));
  }
  const saved = localStorage.getItem(presetKey);
  let preset: Preset = saved && Object.hasOwn(presets, saved)
    ? saved as Preset
    : inputs.cjk.value === "system" && inputs.latin.value === "system" ? "theme" : "custom";
  const selects = [...document.querySelectorAll<HTMLSelectElement>("select[data-document-font]")];
  const apply = () => {
    const family = preset === "custom"
      ? [families.latin[choice(inputs.latin.value)], families.cjk[choice(inputs.cjk.value)], sans].filter(Boolean).join(", ")
      : presets[preset].family;
    root.style.setProperty("--document-font-family", family);
    for (const select of selects) select.value = preset;
  };
  const selectPreset = (next: Preset) => {
    preset = next;
    localStorage.setItem(presetKey, preset);
    apply();
    requestAnimationFrame(remeasure);
  };
  for (const select of selects) {
    select.replaceChildren(...Object.entries(presets).map(([value, config]) => new Option(config.title, value)));
    select.addEventListener("change", () => selectPreset(select.value as Preset));
  }
  for (const [script, input] of Object.entries(inputs)) {
    const key = "justmd.readingFont." + script;
    input.addEventListener("change", () => {
      localStorage.setItem(key, choice(input.value));
      selectPreset("custom");
    });
  }
  document.fonts.addEventListener("loadingdone", (event) => {
    if (event.fontfaces.some((face) => /^"?JustMD /.test(face.family))) remeasure();
  });
  apply();
}
