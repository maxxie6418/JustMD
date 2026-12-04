type Rule = {
  id: string; label: string; initial: number | string | boolean;
  range?: [min: number, max: number, step: number, unit: string];
  options?: [value: string, name: string][];
};
type Values = Record<string, Rule["initial"]>;

function range(id: string, label: string, initial: number, min: number, max: number, unit = "", step = 1): Rule {
  return { id, label, initial, range: [min, max, step, unit] };
}

const colors: Rule["options"] = [["foreground", "默认"], ["primary", "主色"], ["muted-foreground", "柔和"]];
const lineColors: Rule["options"] = [["border", "边框色"], ["primary", "主色"]];
function heading(size: number, weight: string, underline = false): [string, Rule[]][] {
  return [
    ["文字层级", [range("size", "字号", size, 12, 48, "px"), range("alpha", "透明度", 100, 35, 100, "%"),
      { id: "weight", label: "字重", initial: weight, options: [["500", "中等"], ["600", "半粗"], ["700", "粗体"]] },
      { id: "color", label: "颜色", initial: "foreground", options: colors }]],
    ["左侧竖线", [{ id: "bar", label: "显示竖线", initial: false }, range("bar-size", "粗细", 3, 1, 8, "px"),
      range("bar-alpha", "透明度", 80, 10, 100, "%"), { id: "bar-color", label: "颜色", initial: "primary", options: lineColors }]],
    ["底部分割线", [{ id: "line", label: "显示分割线", initial: underline }, range("line-size", "粗细", 1, 1, 3, "px"),
      range("line-alpha", "透明度", underline ? 100 : 70, 10, 100, "%"), { id: "line-color", label: "颜色", initial: "border", options: lineColors }]],
  ];
}

const sections: Record<string, { label: string; rules: [string, Rule[]][] }> = {
  h1: { label: "一级标题 H1", rules: heading(28, "700", true) },
  h2: { label: "二级标题 H2", rules: heading(20, "600") },
  h3: { label: "三级标题 H3", rules: heading(16, "600") },
  body: { label: "正文与段落", rules: [["文字排版", [range("size", "字号", 14, 10, 24, "px"),
    range("line-height", "行高", 1.72, 1.2, 2.5, "", .01), range("alpha", "透明度", 92, 35, 100, "%")]]] },
  quote: { label: "引用块", rules: [["左侧竖线", [range("size", "粗细", 3, 1, 8, "px"),
    range("alpha", "透明度", 85, 10, 100, "%"), { id: "color", label: "颜色", initial: "primary", options: lineColors }]]] },
  link: { label: "链接与下划线", rules: [["下划线", [range("alpha", "链接底线", 45, 0, 100, "%"),
    range("text-alpha", "文字底线", 70, 0, 100, "%")]]] },
  hr: { label: "分割线", rules: [["分割线", [range("size", "线宽", 1, 1, 2, "px"), range("alpha", "透明度", 75, 10, 100, "%")]]] },
};

const rules = Object.entries(sections).flatMap(([key, section]) =>
  section.rules.flatMap(([, items]) => items.map((rule) => [key + "-" + rule.id, rule] as const)));
const defaults = Object.fromEntries(rules.map(([key, rule]) => [key, rule.initial]));
const preference = "justmd.customStyles";

function storedStyles(): Values {
  try {
    const saved = JSON.parse(localStorage.getItem(preference) ?? "{}") as Values;
    return Object.fromEntries(rules.map(([key, rule]) => {
      const value = saved?.[key];
      const valid = rule.range ? typeof value === "number" && value >= rule.range[0] && value <= rule.range[1]
        : rule.options ? rule.options.some(([option]) => option === value) : typeof value === "boolean";
      return [key, valid ? value : rule.initial];
    }));
  } catch {
    return { ...defaults };
  }
}

function apply(target: HTMLElement, values: Values): void {
  for (const [key, rule] of rules) {
    const value = values[key];
    const css = typeof value === "boolean" ? value ? "1" : "0"
      : rule.range ? value + rule.range[3]
      : rule.id.includes("color") ? "var(--" + value + ")" : String(value);
    target.style.setProperty("--doc-" + key, css);
  }
}

export function bindThemeStyle(onOpen: () => void, onApply: () => void): void {
  let saved = storedStyles();
  const sheet = document.getElementById("document-sheet")!;
  apply(sheet, saved);
  const opener = document.querySelector<HTMLButtonElement>("#custom-style")!;
  opener.addEventListener("click", () => {
    onOpen();
    const dialog = document.querySelector<HTMLDialogElement>("#theme-style")!;
    let draft = { ...saved };
    let selected = "h1";
    const selector = dialog.querySelector<HTMLElement>("nav")!;
    const panel = dialog.querySelector<HTMLElement>(".style-parameters")!;
    const preview = dialog.querySelector<HTMLElement>(".style-preview")!;

    function pick(key: string): void {
      selected = key;
      for (const button of selector.querySelectorAll("button")) button.setAttribute("aria-pressed", String(button.dataset.element === key));
      panel.replaceChildren();
      for (const [label, items] of sections[key].rules) {
        const group = document.createElement("fieldset");
        const legend = document.createElement("legend");
        legend.textContent = label;
        group.append(legend);
        for (const rule of items) {
          const property = key + "-" + rule.id;
          const row = document.createElement("label");
          row.append(rule.label);
          const control = rule.options ? document.createElement("select") : document.createElement("input");
          const output = document.createElement("output");
          control.setAttribute("aria-label", rule.label);
          if (control instanceof HTMLSelectElement) {
            for (const [value, name] of rule.options!) control.add(new Option(name, value));
            control.value = String(draft[property]);
            row.append(control);
          } else if (rule.range) {
            const [min, max, step, unit] = rule.range;
            control.type = "range";
            Object.assign(control, { min, max, step, value: String(draft[property]) });
            output.value = control.value + unit;
            row.append(control, output);
          } else {
            control.type = "checkbox";
            control.checked = draft[property] === true;
            row.append(control);
          }
          control.oninput = () => {
            if (control instanceof HTMLSelectElement) draft[property] = control.value;
            else if (rule.range) {
              draft[property] = control.valueAsNumber;
              output.value = control.value + rule.range[3];
            } else draft[property] = control.checked;
            apply(preview, draft);
          };
          group.append(row);
        }
        panel.append(group);
      }
    }

    selector.replaceChildren();
    for (const [key, { label }] of Object.entries(sections)) {
      const button = document.createElement("button");
      button.type = "button";
      button.textContent = label;
      button.dataset.element = key;
      button.onclick = () => pick(key);
      selector.append(button);
    }
    preview.onclick = (event) => {
      const target = (event.target as HTMLElement).closest<HTMLElement>("[data-style-pick]");
      if (target) {
        event.preventDefault();
        pick(target.dataset.stylePick!);
      }
    };
    dialog.querySelector<HTMLButtonElement>("[data-reset]")!.onclick = () => {
      draft = { ...defaults };
      pick(selected);
      apply(preview, draft);
    };
    dialog.querySelector<HTMLFormElement>("form")!.onsubmit = (event) => {
      if ((event.submitter as HTMLButtonElement).value !== "apply") return;
      saved = draft;
      localStorage.setItem(preference, JSON.stringify(saved));
      apply(sheet, saved);
      onApply();
    };
    pick(selected);
    apply(preview, draft);
    dialog.showModal();
  });
}
