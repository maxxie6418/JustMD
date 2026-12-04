import { writeText } from "@tauri-apps/plugin-clipboard-manager";
import type { Node as PMNode } from "prosemirror-model";
import type { EditorView } from "prosemirror-view";

type Notice = (title: string, details?: string) => void;

let diagramCount = 0;
const diagramLibrary = () => import("./diagrams");
let highlightLibrary: Promise<typeof import("./highlight")> | undefined;

function action(label: string, callback: () => void): HTMLButtonElement {
  const button = document.createElement("button");
  button.type = "button";
  button.textContent = label;
  button.addEventListener("click", callback);
  return button;
}

function copy(text: string, notice: Notice): void {
  void writeText(text).then(() => notice("已复制代码")).catch((error) => notice("复制失败", String(error)));
}

function createBlock(source: HTMLElement, language: string, text: () => string, notice: Notice, editable: boolean) {
  const root = document.createElement("figure");
  root.className = "code-card";
  const header = document.createElement("figcaption");
  header.contentEditable = "false";
  const label = document.createElement("span");
  label.textContent = ({ ts: "typescript", js: "javascript", py: "python", rs: "rust" } as Record<string, string>)[language] ?? (language || "代码");
  const diagram = language.toLowerCase() === "mermaid";
  const graphic = document.createElement("div");
  graphic.className = "mermaid-graphic";
  graphic.contentEditable = "false";
  graphic.hidden = !diagram;
  let displayed: string | undefined;
  const update = () => {
    if (!diagram || graphic.hidden || !root.isConnected || displayed === text()) return;
    const source = displayed = text();
    graphic.textContent = "正在渲染图表…";
    void diagramLibrary().then(({ renderDiagram }) => renderDiagram("justmd-graph-" + ++diagramCount, source))
      .then((svg) => {
        if (displayed !== source) return;
        graphic.replaceChildren(svg);
      }).catch(() => {
        if (displayed !== source) return;
        graphic.textContent = "无法渲染 Mermaid，检查源码后重试。";
      });
  };
  header.append(label);
  if (diagram) {
    if (editable) {
      const toggle = action("编辑 Mermaid 源码", () => {
        graphic.hidden = !graphic.hidden;
        source.hidden = !graphic.hidden;
        toggle.textContent = graphic.hidden ? "渲染图表" : "编辑 Mermaid 源码";
        if (graphic.hidden) source.focus({ preventScroll: true });
        else update();
      });
      toggle.className = "diagram-toggle";
      header.append(toggle);
    } else {
      const caption = document.createElement("span");
      caption.textContent = "矢量预览";
      header.append(caption);
    }
    source.hidden = true;
    root.dataset.diagram = "true";
  } else header.append(action("复制代码", () => copy(text(), notice)));
  root.append(header, source, graphic);
  const observer = new IntersectionObserver(([entry]) => {
    if (!entry.isIntersecting) return;
    observer.disconnect();
    update();
    if (!editable && !diagram && language) {
      highlightLibrary ??= import("./highlight");
      void highlightLibrary.then(({ highlight }) => {
        const code = source.querySelector("code");
        if (code && root.isConnected) highlight(language, code);
      }).catch(() => {});
    }
  }, { rootMargin: "240px" });
  observer.observe(root);
  return { root, update, destroy: () => observer.disconnect() };
}

export function decorateCode(parent: HTMLElement, notice: Notice): () => void {
  const cleanups = [...parent.querySelectorAll<HTMLPreElement>("pre")].map((pre) => {
    const code = pre.querySelector("code");
    const language = [...(code?.classList ?? [])].find((name) => name.startsWith("language-"))?.slice(9) ?? "";
    const source = (code ?? pre).textContent;
    const marker = document.createComment("");
    pre.replaceWith(marker);
    const block = createBlock(pre, language, () => source, notice, false);
    marker.replaceWith(block.root);
    return block.destroy;
  });
  return () => cleanups.forEach((cleanup) => cleanup());
}

export function codeNode(initial: PMNode, view: EditorView, getPos: () => number | undefined, notice: Notice) {
  let node = initial;
  const language = (node.attrs.params as string | null)?.trim().split(/\s+/)[0] ?? "";
  const diagram = language.toLowerCase() === "mermaid";
  const pre = document.createElement("pre");
  const editor = diagram ? document.createElement("textarea") : undefined;
  const block = createBlock(editor ?? pre, language, () => node.textContent, notice, true);
  if (editor) {
    editor.className = "diagram-source";
    editor.value = node.textContent;
    editor.spellcheck = false;
    editor.setAttribute("aria-label", "Mermaid 源码");
    editor.oninput = () => {
      const pos = getPos();
      if (pos === undefined || !view.editable) { editor.value = node.textContent; return; }
      const text = editor.value.replace(/\r\n?/g, "\n");
      const content = text ? node.type.schema.text(text) : null;
      view.dispatch(content ? view.state.tr.replaceWith(pos + 1, pos + node.nodeSize - 1, content)
        : view.state.tr.delete(pos + 1, pos + node.nodeSize - 1));
    };
  }
  return {
    dom: block.root,
    contentDOM: editor ? undefined : pre,
    update(next: PMNode) {
      if (next.type !== node.type || next.attrs.params !== node.attrs.params) return false;
      node = next;
      if (editor && editor.value !== node.textContent) editor.value = node.textContent;
      block.update();
      return true;
    },
    stopEvent(event: Event) { return !!editor || !(event.target instanceof Node && pre.contains(event.target)); },
    ignoreMutation(mutation: MutationRecord | { type: "selection"; target: Node }) {
      return !!editor || (mutation.type !== "selection" && !pre.contains(mutation.target));
    },
    destroy: block.destroy,
  };
}
