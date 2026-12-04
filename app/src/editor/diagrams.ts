import mermaid from "mermaid";
import DOMPurify from "dompurify";

mermaid.initialize({
  startOnLoad: false,
  securityLevel: "strict",
  secure: ["secure", "securityLevel", "startOnLoad", "maxTextSize", "suppressErrorRendering", "maxEdges", "themeCSS", "themeVariables", "theme", "htmlLabels", "flowchart"],
  suppressErrorRendering: true,
  htmlLabels: false,
  flowchart: { htmlLabels: false, curve: "basis", nodeSpacing: 76, rankSpacing: 38, diagramPadding: 10 },
  theme: "base",
  themeVariables: {
    fontSize: "12px", fontFamily: "system-ui, Microsoft YaHei, sans-serif",
    primaryColor: "#ffffff", primaryTextColor: "#18181b",
    primaryBorderColor: "#d4d4d8", lineColor: "#71717a", edgeLabelBackground: "#ffffff",
  },
});

export async function renderDiagram(id: string, source: string): Promise<DocumentFragment> {
  const { svg } = await mermaid.render(id, source);
  const diagram = DOMPurify.sanitize(svg, {
    RETURN_DOM_FRAGMENT: true,
    USE_PROFILES: { svg: true, svgFilters: true },
    FORBID_TAGS: ["image", "foreignObject", "a", "style"],
  }) ?? document.createDocumentFragment();
  const graphic = diagram.querySelector("svg");
  if (graphic) {
    graphic.setAttribute("role", "img");
    graphic.setAttribute("aria-label", "Mermaid 流程图");
  }
  return diagram;
}
