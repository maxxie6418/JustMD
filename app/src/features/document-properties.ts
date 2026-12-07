import { isMap, isScalar, isSeq, parseDocument } from "yaml";
import type { TextEdit, TextPoint } from "../bridge/documents";

type Span = readonly [number, number, number];
type Scalar = string | number | boolean;
type Tags = { value: string; span: Span }[];
type Field = { name: string; key: Span; span?: Span; value?: Scalar | Tags; flow?: boolean };
type Patch = readonly [number, number, string];
const localKey = "justmd.headProperties";
const normal = (raw: string) => raw.replace(/\r\n?/g, "\n");

function metadata(raw: string) {
  const open = /^---[^\S\n]*\n/.exec(raw);
  const close = open && /^(?:---|\.\.\.)[^\S\n]*(?=\n|$)/m.exec(raw.slice(open[0].length));
  const start = open && close ? open[0].length : 0;
  const body = open && close ? raw.slice(start, start + close.index) : "";
  const yaml = parseDocument(body);
  const map = isMap(yaml.contents) ? yaml.contents : undefined;
  const invalid = yaml.errors.length > 0 || (yaml.contents !== null && !map);
  const fields: Field[] = [];
  if (!invalid) for (const { key, value } of map?.items ?? []) {
    if (!isScalar(key) || typeof key.value !== "string" || !key.range || key.value === "litemark_tables") continue;
    const field: Field = { name: key.value, key: key.range };
    if (isScalar(value) && value.range && !value.anchor && !value.tag && !body.slice(value.range[0], value.range[1]).includes("\n")) {
      if (typeof value.value === "string" || typeof value.value === "boolean" || typeof value.value === "number" && Number.isFinite(value.value)) {
        field.span = value.range;
        field.value = value.value;
      }
    } else if (key.value === "tags" && isSeq(value) && value.range && !value.anchor && !value.tag
      && (!value.flow || !body.slice(value.range[0], value.range[1]).includes("\n"))) {
      const tags: Tags = [];
      for (const item of value.items) {
        if (!isScalar(item) || typeof item.value !== "string" || !item.range || item.anchor || item.tag
          || body.slice(item.range[0], item.range[1]).includes("\n")) break;
        tags.push({ value: item.value, span: item.range });
      }
      if (tags.length === value.items.length) {
        field.span = value.range;
        field.value = tags;
        field.flow = value.flow;
      }
    }
    fields.push(field);
  }
  return { start, body, fields, invalid, canAppend: !invalid && !map?.flow, present: !!close };
}

function point(raw: string, offset: number): TextPoint {
  const lines = raw.slice(0, offset).split("\n");
  return { line: lines.length, column: lines.at(-1)!.length };
}

function tagPatches(body: string, field: Field, change: string | number): Patch[] {
  if (!Array.isArray(field.value) || !field.span) return [];
  const tags = field.value;
  if (field.flow || tags.length === 0) {
    const values = tags.map((tag) => tag.value);
    if (typeof change === "number") values.splice(change, 1);
    else values.push(change);
    return [[field.span[0], field.span[1], JSON.stringify(values)]];
  }
  const lineStart = (offset: number) => body.lastIndexOf("\n", offset - 1) + 1;
  const indent = /^ */.exec(body.slice(lineStart(tags[0].span[0])))![0];
  if (typeof change === "string") {
    const end = tags.at(-1)!.span[2];
    return [[end, end, `${body[end - 1] === "\n" ? "" : "\n"}${indent}- ${JSON.stringify(change)}\n`]];
  }
  const { span } = tags[change];
  const comment = body.slice(span[1], span[2]).trim();
  const patches: Patch[] = [[lineStart(span[0]), span[2], comment ? `${indent || " "}${comment}\n` : ""]];
  if (tags.length === 1) {
    const colon = body.indexOf(":", field.key[1]);
    patches.unshift([colon + 1, colon + 1, " []"]);
  }
  return patches;
}

export class DocumentProperties {
  private raw = "";
  private id: number | undefined;
  private mode = "preview";

  constructor(private readonly panel: HTMLDetailsElement, private readonly status: HTMLElement,
    private readonly placement: HTMLInputElement, viewLocation: HTMLSelectElement,
    private readonly commit: (id: number, raw: string, edits: TextEdit[]) => void,
    private readonly editSource: (from: TextPoint, to: TextPoint) => void) {
    const syncControls = (showHead: boolean) => {
      placement.checked = showHead;
      viewLocation.value = showHead ? "document" : "status";
    };
    syncControls(localStorage.getItem(localKey) === "true");
    const setLocation = (showHead: boolean) => {
      syncControls(showHead);
      localStorage.setItem(localKey, String(showHead));
      this.render();
    };
    placement.addEventListener("change", () => setLocation(placement.checked));
    viewLocation.addEventListener("change", () => setLocation(viewLocation.value === "document"));
  }

  setDocument(id: number | undefined, raw = ""): void {
    raw = normal(raw);
    if (id === this.id && raw === this.raw) return;
    if (id !== this.id) this.panel.open = Boolean(raw);
    this.id = id;
    this.raw = raw;
    this.render();
  }

  setMode(mode: string): void {
    if (mode === this.mode) return;
    this.mode = mode;
    this.render();
  }

  private render(): void {
    const showHead = this.placement.checked;
    const editable = this.mode === "instant";
    this.panel.hidden = this.id === undefined || this.mode === "source" || !showHead || (!editable && !this.raw);
    this.status.hidden = this.id === undefined || showHead || !this.raw;
    if (this.panel.hidden && this.status.hidden) return;
    const info = metadata(this.raw);
    const id = this.id!;
    const raw = this.raw;
    const apply = (patches: Patch[]) => this.commit(id, raw, patches.map(([from, to, insert]) => ({
      from: point(raw, info.start + from), to: point(raw, info.start + to), insert,
    })));
    const open = (field?: Field) => this.editSource(point(raw, info.start + (field?.key[0] ?? 0)), point(raw, info.start + (field?.key[1] ?? 0)));
    const target = this.panel.hidden ? this.status : this.panel;
    const body = document.createElement("div");
    body.className = "document-property-body";
    const isEditable = editable && target === this.panel;
    for (const field of info.fields) {
      const row = document.createElement("div");
      row.className = "document-property-row";
      const name = document.createElement("span");
      name.textContent = field.name;
      row.append(name);
      if (Array.isArray(field.value)) {
        const tags = document.createElement("div");
        tags.className = "document-property-tags";
        for (const [index, tag] of field.value.entries()) {
          const chip = document.createElement("span");
          chip.className = "document-property-tag";
          chip.textContent = tag.value;
          if (isEditable) {
            const remove = button("×", () => apply(tagPatches(info.body, field, index)));
            remove.setAttribute("aria-label", `移除标签 ${tag.value}`);
            chip.append(remove);
          }
          tags.append(chip);
        }
        if (isEditable) tags.append(this.tagForm(field, info.body, apply));
        row.append(tags);
      } else if (field.value === undefined && target === this.panel) {
        row.append(button("在源码中查看", () => open(field)));
      } else if (isEditable && field.span && field.value !== undefined) {
        const input = document.createElement("input");
        input.type = typeof field.value === "boolean" ? "checkbox" : typeof field.value === "number" ? "number" : "text";
        input.setAttribute("aria-label", field.name);
        if (input.type === "checkbox") input.checked = field.value === true;
        else input.value = String(field.value);
        if (input.type === "number") { input.step = "any"; input.required = true; }
        input.onchange = () => {
          if (!input.reportValidity()) return;
          const value = input.type === "checkbox" ? input.checked : input.type === "number" ? input.valueAsNumber : input.value;
          if (field.value !== value) apply([[field.span![0], field.span![1], JSON.stringify(value)]]);
        };
        row.append(input);
      } else {
        const value = document.createElement("span");
        value.textContent = String(field.value ?? "复杂属性");
        row.append(value);
      }
      body.append(row);
    }
    if (!info.fields.length) {
      const empty = document.createElement("div");
      empty.textContent = info.invalid ? "YAML 格式有误" : "暂无文档属性";
      body.append(empty);
    }
    if (target === this.panel) {
      body.append(button("编辑 YAML 源码", () => open()));
      if (isEditable && (info.canAppend || !info.present)) body.append(this.addForm(info, apply));
      const summary = document.createElement("summary");
      summary.textContent = "文档属性";
      target.replaceChildren(summary, body);
    } else target.replaceChildren(body);
  }

  private tagForm(field: Field, source: string, apply: (patches: Patch[]) => void): HTMLFormElement {
    const form = document.createElement("form");
    const input = document.createElement("input");
    input.placeholder = "添加标签";
    input.setAttribute("aria-label", "新标签");
    const add = document.createElement("button");
    add.textContent = "添加标签";
    form.append(input, add);
    form.onsubmit = (event) => {
      event.preventDefault();
      const value = input.value.trim();
      if (value && Array.isArray(field.value) && !field.value.some((tag) => tag.value === value)) apply(tagPatches(source, field, value));
    };
    return form;
  }

  private addForm(info: ReturnType<typeof metadata>, apply: (patches: Patch[]) => void): HTMLDetailsElement {
    const details = document.createElement("details");
    const summary = document.createElement("summary");
    summary.textContent = "添加属性";
    const form = document.createElement("form");
    form.innerHTML = `<input aria-label="属性名" placeholder="属性名" required><select aria-label="属性类型">
      <option value='""'>文本</option><option value="0">数字</option><option value="false">布尔值</option>
      <option value="[]">标签列表</option></select><button>添加</button>`;
    details.append(summary, form);
    form.onsubmit = (event) => {
      event.preventDefault();
      const input = form.querySelector("input")!;
      const name = input.value.trim();
      const value = form.querySelector("select")!.value;
      if (!name || name === "litemark_tables" || info.fields.some((field) => field.name === name) || (name === "tags") !== (value === "[]")) {
        input.setCustomValidity("请使用未占用的属性名，标签列表使用 tags");
        input.reportValidity();
        input.addEventListener("input", () => input.setCustomValidity(""), { once: true });
        return;
      }
      const line = `${JSON.stringify(name)}: ${value}\n`;
      apply(info.present ? [[info.body.length, info.body.length, line]] : [[0, 0, `---\n${line}---\n\n`]]);
    };
    return details;
  }
}

function button(text: string, action: () => void): HTMLButtonElement {
  const control = document.createElement("button");
  control.type = "button";
  control.textContent = text;
  control.onclick = action;
  return control;
}
