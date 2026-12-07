import "./font-stepper.js";

const scripts = ["cjk", "latin"] as const;
type Script = (typeof scripts)[number];
const sans = 'system-ui, "Microsoft YaHei", "PingFang SC", sans-serif';

const families: Record<Script, Record<string, string>> = {
  cjk: {
    system: "",
    noto: '"JustMD Noto SC"',
    wenkai: '"JustMD WenKai CJK"',
    xiaowei: '"JustMD XiaoWei"',
    misans: '"JustMD MiSans SC"',
  },
  latin: {
    system: '"JustMD System Latin"',
    noto: '"JustMD Noto Latin"',
    wenkai: '"JustMD WenKai Latin"',
    inter: '"JustMD Inter"',
    lora: '"JustMD Lora"',
    misans: '"JustMD MiSans Latin"',
    jetbrains: '"JustMD JetBrains Mono"',
    cascadia: '"JustMD Cascadia Mono"',
    plex: '"JustMD IBM Plex Mono"',
  },
};
const codeFonts = new Set(["jetbrains", "cascadia", "plex"]);

function choice(script: Script, value: string | null): string {
  return value && Object.hasOwn(families[script], value) ? value : "system";
}

export function bindReadingFonts(remeasure: () => void): void {
  const inputs = {
    cjk: document.querySelector<HTMLSelectElement>("#reading-font-cjk")!,
    latin: document.querySelector<HTMLSelectElement>("#reading-font-latin")!,
  };
  const root = document.documentElement;
  for (const script of scripts) {
    inputs[script].value = choice(script, localStorage.getItem("justmd.readingFont." + script));
  }
  const apply = () => {
    const latin = choice("latin", inputs.latin.value);
    const cjk = choice("cjk", inputs.cjk.value);
    const family = cjk === "system" && latin === "system"
      ? ""
      : [families.latin[latin], families.cjk[cjk], sans].filter(Boolean).join(", ");
    root.style.setProperty("--document-font-family", family);
    root.style.setProperty("--document-code-font", codeFonts.has(latin) ? `${families.latin[latin]}, var(--mono-font)` : "");
  };
  for (const script of scripts) {
    const input = inputs[script];
    const key = "justmd.readingFont." + script;
    input.addEventListener("change", () => {
      localStorage.setItem(key, choice(script, input.value));
      apply();
      requestAnimationFrame(remeasure);
    });
  }
  document.fonts.addEventListener("loadingdone", (event) => {
    if (event.fontfaces.some((face) => /^"?JustMD /.test(face.family))) remeasure();
  });
  apply();
}
