type Choice = "system" | "noto" | "wenkai";
type Script = "cjk" | "latin";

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
  const apply = () => {
    const cjk = choice(inputs.cjk.value);
    const latin = choice(inputs.latin.value);
    if (cjk === "system" && latin === "system") {
      root.style.removeProperty("--document-font-family");
    } else {
      const stack = [families.latin[latin], families.cjk[cjk], 'system-ui, "Microsoft YaHei", sans-serif'];
      root.style.setProperty("--document-font-family", stack.filter(Boolean).join(", "));
    }
  };
  for (const [script, input] of Object.entries(inputs)) {
    const key = "justmd.readingFont." + script;
    input.value = choice(localStorage.getItem(key));
    input.addEventListener("change", () => {
      localStorage.setItem(key, choice(input.value));
      apply();
      requestAnimationFrame(() => remeasure());
    });
  }
  document.fonts.addEventListener("loadingdone", (event) => {
    if (event.fontfaces.some((face) => /^"?JustMD /.test(face.family))) remeasure();
  });
  apply();
}
