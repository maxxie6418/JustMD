import type { Node as MarkdownNode } from "prosemirror-model";
import type { NodeView } from "prosemirror-view";
import { themeChanged } from "../features/workbench";
import { highlightCode } from "./code-tokens";
import "../styles/code-blocks.css";

type Feedback = (title: string, detail?: string) => void;
type DiagramColors = Record<string, string | boolean>;
const mermaidRendererKey = "justmd.mermaidRenderer";
const mermaidRendererChanged = "justmd-mermaid-renderer-change";
let nextDiagram = 0;
let diagramQueue = Promise.resolve();
let renderer: Promise<(source: string, colors: DiagramColors) => Promise<string>> | undefined;
const diagramReadiness = new WeakMap<Element, Promise<void>>();

function mermaidRenderer(): "mermaid" | "pele" {
  return localStorage.getItem(mermaidRendererKey) === "pele" ? "pele" : "mermaid";
}

export function bindMermaidRenderer(select: HTMLSelectElement): void {
  const sync = () => {
    select.value = mermaidRenderer();
    document.documentElement.dispatchEvent(new Event(mermaidRendererChanged));
  };
  select.value = mermaidRenderer();
  select.addEventListener("change", () => {
    localStorage.setItem(mermaidRendererKey, select.value);
    sync();
  });
  window.addEventListener("storage", (event) => {
    if (event.key === mermaidRendererKey || event.key === null) sync();
  });
}

export async function waitForMermaid(section: HTMLElement): Promise<void> {
  await Promise.all(Array.from(section.querySelectorAll("[data-mermaid]"), async (card) => {
    let pending;
    do {
      pending = diagramReadiness.get(card);
      await pending;
    } while (pending !== diagramReadiness.get(card));
  }));
}

function renderMermaid(source: string): Promise<string> {
  const styles = getComputedStyle(document.documentElement);
  const color = (token: string) => styles.getPropertyValue(token).trim();
  const darkMode = styles.colorScheme === "dark";
  const background = color("--background");
  const node = color("--diagram-node") || color("--card");
  const line = color("--diagram-line") || color("--muted-foreground");
  const foreground = color("--foreground");
  const border = color("--border");
  const colors = {
    darkMode, background, fontFamily: styles.fontFamily, fontSize: "12px",
    primaryColor: node, secondaryColor: color("--secondary") || color("--sidebar"), tertiaryColor: color("--card"),
    primaryTextColor: foreground, secondaryTextColor: foreground, tertiaryTextColor: foreground,
    textColor: foreground, primaryBorderColor: color("--primary"), lineColor: line, defaultLinkColor: line,
    secondaryBorderColor: line, tertiaryBorderColor: border,
    edgeLabelBackground: background, clusterBkg: color("--card"), clusterBorder: border, titleColor: foreground,
    actorBkg: node, actorBorder: line, actorTextColor: foreground, signalColor: line, signalTextColor: foreground,
    noteBkgColor: color("--card"), noteBorderColor: border, noteTextColor: foreground,
  };
  renderer ??= Promise.all([import("mermaid"), import("dompurify")]).then(([mermaid, purifier]) => {
    const engine = mermaid.default;
    let activePalette = "";
    return (text, theme) => {
      const task = diagramQueue.then(async () => {
        const palette = JSON.stringify(theme);
        if (activePalette !== palette) {
          engine.initialize({
            theme: "base", themeVariables: theme,
            startOnLoad: false, securityLevel: "strict", htmlLabels: false,
            suppressErrorRendering: true, maxTextSize: 32_000, maxEdges: 400,
            secure: ["secure", "securityLevel", "startOnLoad", "maxTextSize", "maxEdges", "suppressErrorRendering", "htmlLabels"],
          });
          activePalette = palette;
        }
        const { svg } = await engine.render(`justmd-diagram-${++nextDiagram}`, text);
        return purifier.default.sanitize(svg, { USE_PROFILES: { svg: true, svgFilters: true } });
      });
      diagramQueue = task.then(() => {}, () => {});
      return task;
    };
  });
  return renderer.then((render) => render(source, colors));
}

async function renderPele(source: string, fontFamily: string): Promise<string> {
  const [{ renderAsync }, { default: purifier }] = await Promise.all([import("pele/lazy"), import("dompurify")]);
  const { svg } = await renderAsync(source, {
    fontFamily, idPrefix: `justmd-diagram-${++nextDiagram}`,
    limit: 32_000, maxEdges: 400, links: false, images: false,
  });
  return purifier.sanitize(svg, { USE_PROFILES: { svg: true, svgFilters: true } });
}

function decorateCode(pre: HTMLPreElement, code: HTMLElement, language: string, editable: boolean, notify: Feedback) {
  const wrapper = document.createElement("div");
  wrapper.className = "code-block";
  const bar = document.createElement("div");
  bar.className = "code-block-bar";
  bar.contentEditable = "false";
  const label = document.createElement("span");
  label.textContent = language || "代码";
  const copy = document.createElement("button");
  copy.type = "button";
  copy.textContent = "复制代码";
  copy.onclick = () => void navigator.clipboard.writeText(editable ? code.textContent ?? "" : (code.textContent ?? "").replace(/\n$/, "")).then(
    () => notify("已复制代码"), () => notify("无法复制代码"),
  );
  bar.append(label, copy);
  wrapper.append(bar, pre);

  let request = 0;
  let unbindDiagram: (() => void) | undefined;
  if (language.toLowerCase() === "mermaid") {
    wrapper.dataset.mermaid = "";
    copy.className = "mermaid-copy";
    copy.setAttribute("aria-label", "复制 Mermaid 源码");
    const caption = document.createElement("span");
    caption.className = "mermaid-caption";
    caption.textContent = "矢量预览";
    caption.hidden = true;
    if (editable) caption.setAttribute("aria-hidden", "true");
    const diagram = document.createElement("div");
    diagram.className = "mermaid-diagram";
    diagram.contentEditable = "false";
    diagram.hidden = true;
    diagram.setAttribute("role", "img");
    diagram.setAttribute("aria-label", "Mermaid 图表");
    const toggle = document.createElement("button");
    toggle.type = "button";
    toggle.textContent = "渲染图表";
    let wantsDiagram = true;
    const showDiagram = async () => {
      const version = ++request;
      const engine = mermaidRenderer();
      toggle.disabled = true;
      try {
        const source = code.textContent ?? "";
        const svg = await (engine === "pele" ? renderPele(source, getComputedStyle(diagram).fontFamily) : renderMermaid(source));
        if (version !== request || !wrapper.isConnected) return;
        diagram.innerHTML = svg;
        diagram.hidden = false;
        pre.hidden = true;
        caption.hidden = false;
        wrapper.setAttribute("data-mermaid-rendered", "");
        toggle.removeAttribute("title");
        toggle.textContent = editable ? "编辑 Mermaid 源码" : "查看 Mermaid 源码";
      } catch {
        if (version === request && wrapper.isConnected) {
          diagram.hidden = true;
          pre.hidden = false;
          caption.hidden = true;
          wrapper.removeAttribute("data-mermaid-rendered");
          toggle.textContent = "渲染图表";
          const detail = engine === "pele" ? "请检查图表源码，或在设置中切回 Mermaid。" : "请检查图表源码。";
          toggle.title = detail;
          notify(engine === "pele" ? "Pele 无法渲染图表" : "无法渲染 Mermaid", detail);
        }
      } finally { if (version === request) toggle.disabled = false; }
    };
    const render = () => {
      const ready = showDiagram();
      diagramReadiness.set(wrapper, ready);
      return ready;
    };
    toggle.onclick = () => {
      if (!pre.hidden) { wantsDiagram = true; void render(); return; }
      ++request;
      wantsDiagram = false;
      diagram.hidden = true;
      pre.hidden = false;
      caption.hidden = true;
      wrapper.removeAttribute("data-mermaid-rendered");
      toggle.textContent = "渲染图表";
    };
    const actions = document.createElement("div");
    actions.className = "mermaid-actions";
    actions.append(copy, toggle);
    bar.append(caption, actions);
    wrapper.append(diagram);
    const refresh = () => {
      if (wantsDiagram && wrapper.isConnected && code.textContent?.trim()) return render();
    };
    const root = document.documentElement;
    const onTheme = () => {
      if (mermaidRenderer() === "mermaid" && (!diagram.hidden || toggle.disabled)) void refresh();
    };
    root.addEventListener(themeChanged, onTheme);
    root.addEventListener(mermaidRendererChanged, refresh);
    unbindDiagram = () => {
      root.removeEventListener(themeChanged, onTheme);
      root.removeEventListener(mermaidRendererChanged, refresh);
    };
    diagramReadiness.set(wrapper, Promise.resolve().then(refresh));
  }
  return { wrapper, destroy: () => { ++request; unbindDiagram?.(); } };
}

export function decoratePreviewCode(root: HTMLElement, notify: Feedback): () => void {
  const cleanups: (() => void)[] = [];
  for (const code of root.querySelectorAll<HTMLElement>("pre > code")) {
    const pre = code.parentElement as HTMLPreElement;
    const language = [...code.classList].find((name) => name.startsWith("language-"))?.slice(9) ?? "";
    highlightCode(code, language);
    const position = document.createComment("");
    pre.replaceWith(position);
    const block = decorateCode(pre, code, language, false, notify);
    position.replaceWith(block.wrapper);
    cleanups.push(block.destroy);
  }
  return () => { for (const cleanup of cleanups) cleanup(); };
}

export function editableCodeBlock(node: MarkdownNode, notify: Feedback): NodeView {
  const pre = document.createElement("pre");
  const code = document.createElement("code");
  pre.append(code);
  const params = String(node.attrs.params ?? "");
  const block = decorateCode(pre, code, params.trim().split(/\s+/, 1)[0], true, notify);
  return {
    dom: block.wrapper, contentDOM: code,
    update: (next) => next.type === node.type && String(next.attrs.params ?? "") === params,
    stopEvent: (event) => !code.contains(event.target as Node),
    ignoreMutation: (record) => record.type !== "selection" && !code.contains(record.target),
    destroy: block.destroy,
  };
}
