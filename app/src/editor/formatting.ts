export const formatting = [
  { id: "heading1", title: "一级标题", icon: "M3 5v14M13 5v14M3 12h10m4 0 2-2v9" },
  { id: "heading2", title: "二级标题", icon: "M3 5v14M13 5v14M3 12h10m3 0a2 2 0 0 1 4 0c0 2-4 3-4 6h4" },
  { id: "heading3", title: "三级标题", icon: "M3 5v14M13 5v14M3 12h10m3-1a2.5 2 0 0 1 4 1.5 2 2 0 0 1-2 2 2 2 0 0 1 2 2 2.5 2.5 0 0 1-4 1.5" },
  { id: "code", title: "插入代码块", icon: "M5 4h14a1 1 0 0 1 1 1v14a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V5a1 1 0 0 1 1-1zM10 9l-3 3 3 3m4-6 3 3-3 3" },
  { id: "inlineCode", title: "行内代码", icon: "m7 7-5 5 5 5m10-10 5 5-5 5m-3-13-4 16" },
  { id: "image", title: "插入图片", icon: "M4 4h16v16H4zM8 9h.01M4 16l4-4 3 3 4-5 5 5" },
  { id: "emoji", title: "插入 Emoji", icon: "M21 12a9 9 0 1 1-18 0 9 9 0 1 1 18 0ZM8.5 9.5h.01m7 0h.01M8 14a5 5 0 0 0 8 0" },
  { id: "bold", title: "加粗", icon: "M6 12h8a3.5 3.5 0 0 1 0 7H6V5h7a3.5 3.5 0 0 1 0 7H6" },
  { id: "italic", title: "斜体", icon: "M11 5h7M6 19h7m1.5-14-5 14" },
  { id: "strike", title: "删除线", icon: "M17 7c-.8-1.3-2.5-2-5-2-2.7 0-4 1.3-4 3 0 1 .4 1.7 1.8 2.3M4 12h16m-5.8 1.7c1.5.6 2.8 1.3 2.8 2.8 0 1.6-1.8 2.5-4.5 2.5-2.4 0-4.3-.7-5.5-2" },
  { id: "quote", title: "引用块", icon: "M10 6H7.5A3.5 3.5 0 0 0 4 9.5V16h6v-6H4m16-4h-2.5a3.5 3.5 0 0 0-3.5 3.5V16h6v-6h-6" },
  { id: "bullet", title: "无序列表", icon: "M8 6h12M8 12h12M8 18h12M4 6h.01M4 12h.01M4 18h.01" },
  { id: "task", title: "任务列表", icon: "M10 6h10M10 12h10M10 18h10M3 6l1.5 1.5L7 5m-4 7 1.5 1.5L7 11m-4 7 1.5 1.5L7 17" },
  { id: "mermaid", title: "插入 Mermaid 图表", icon: "M9 3h6v5H9zM3 16h6v5H3zm12 0h6v5h-6zM12 8v4m-6 4v-4h12v4" },
  { id: "table", title: "插入 Markdown 表格", icon: "M3 4h18v16H3zM3 9h18M3 14h18M12 9v11" },
  { id: "ordered", title: "有序列表", icon: "M10 6h10M10 12h10M10 18h10M4 4h1v4m-2 0h4m-4 5a2 2 0 0 1 4 0c0 1-4 3-4 5h4", secondary: true },
  { id: "link", title: "链接", icon: "m10 13 4-4m-6 5-2 2a3 3 0 0 1-4-4l4-4a3 3 0 0 1 4 0m4 0 2-2a3 3 0 0 1 4 4l-4 4a3 3 0 0 1-4 0", secondary: true },
  { id: "undo", title: "撤销", icon: "m8 6-5 5 5 5M3 11h11a6 6 0 0 1 6 6v2", secondary: true },
  { id: "redo", title: "重做", icon: "m16 6 5 5-5 5m5-5H10a6 6 0 0 0-6 6v2", secondary: true },
] as const;

export type DockAction = (typeof formatting)[number]["id"];
export type Formatting = Exclude<DockAction, "image" | "emoji">;

export function fencedBlock(text: string, language = ""): string {
  let size = 3;
  for (const run of text.matchAll(/`+/g)) size = Math.max(size, run[0].length + 1);
  const fence = "`".repeat(size);
  return fence + language + "\n" + text + "\n" + fence;
}
