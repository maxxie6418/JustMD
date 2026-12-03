export const formatting = [
  { id: "heading1", label: "H1", title: "一级标题" },
  { id: "heading2", label: "H2", title: "二级标题" },
  { id: "heading3", label: "H3", title: "三级标题" },
  { id: "bold", label: "B", title: "粗体" },
  { id: "italic", label: "I", title: "斜体" },
  { id: "strike", label: "S", title: "删除线", sourceOnly: true },
  { id: "inlineCode", label: "‹/›", title: "行内代码" },
  { id: "quote", label: "引用", title: "引用" },
  { id: "bullet", label: "• 列表", title: "无序列表" },
  { id: "ordered", label: "1. 列表", title: "有序列表" },
  { id: "task", label: "☑ 待办", title: "待办列表", sourceOnly: true },
  { id: "link", label: "链接", title: "链接" },
  { id: "code", label: "代码块", title: "代码块" },
  { id: "mermaid", label: "Mermaid", title: "插入 Mermaid 源码", sourceOnly: true },
  { id: "table", label: "表格", title: "插入 Markdown 表格", sourceOnly: true },
  { id: "undo", label: "↶", title: "撤销" },
  { id: "redo", label: "↷", title: "重做" },
] as const;

export type Formatting = (typeof formatting)[number]["id"];
