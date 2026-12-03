"use strict";

const comparisonTableMarker = "<!-- justmd:comparison-table -->";
const comparisonTableSample = [
  "## 交互表格",
  "",
  comparisonTableMarker,
  "| 事项 | 状态 | 标签 | 日期 | 链接 | 备注 |",
  "| --- | --- | --- | --- | --- | --- |",
  "| 整理阅读笔记 | 已完成 | 阅读, 整理 | 2026-12-03 | https://example.com/notes | 保留引用原文和页码 |",
  "| 复核长段折行 | 进行中 | 测试, 排版 | 2026-12-04 |  | 在窄宽度下试两段连续长句 |",
  "| 对比中文输入 | 待开始 | 编辑, 测试 | 2026-12-05 |  | 观察候选字、标点和光标 |",
  "| 试试表格调序 | 待开始 | 排版, 测试 | 2026-12-06 |  | 可拖动一行或一列到别处 |",
  "| 更新稿件摘要 | 进行中 | 编辑 | 2026-12-08 |  | 摘要放在文档开头 |",
  "| 校对最后一节 | 待开始 | 阅读 | 2026-12-09 |  | 检查段落和长链接 |",
  "",
].join("\n");

const encoder = new TextEncoder();
const numberFormat = new Intl.NumberFormat("zh-CN");
const fence = String.fromCharCode(96).repeat(3);

const normalSample = [
  "---",
  "title: 周末的编辑笔记",
  "tags: [markdown, writing, notes]",
  "---",
  "",
  "# 周末的编辑笔记",
  "",
  "这是一份日常使用的 Markdown。试着在任意段落写几句中文，或者把接下来的一行改得更长，再切换正文宽度。",
  "",
  ...comparisonTableSample.split("\n"),
  "## 阅读和摘录",
  "",
  "上午把桌边堆着的书重新整理了一遍，随手翻到几年前夹在里面的纸条。上面是当时想做的几个小项目，很多已经不记得为什么急着把它们写下来，现在看只剩一些比较具体的问题。",
  "",
  "> 写东西的时候，先把希望表达的意思讲清楚。等想法成形，才值得回来重新整理段落和标题。",
  "",
  "- 将书里的引用和自己的想法分开放。",
  "- 记录页码，方便后面找到原句。",
  "- 把已经读过的段落重新扫一遍，删掉重复的摘录。",
  "",
  "## 长行和折行",
  "",
  "缩窄正文后，这个段落应该随宽度折行。它刻意写得比较长，便于观察滚轮经过一段跨越多行的中文文字时，光标是否容易跟上，选区是否自然，以及标题下的留白是否仍然和原来的画布一致。你也可以把光标放到中间，连续输入或删除几次，然后拖动选区跨过折行的位置。",
  "",
  "A long English sentence with ordinary spaces, followed by a continuous identifier for testing how wrapping behaves when the column is narrow.",
  "",
  "releaseCandidateForMarkdownEditorComparisonWithAutomaticLineWrappingAndInputLatencyOnLongUnbrokenLines_20261203",
  "",
  "## 当天的行程",
  "",
  "| 时段 | 事项 | 备注 |",
  "| --- | --- | --- |",
  "| 上午 | 整理读书笔记 | 归档两篇摘录 |",
  "| 下午 | 调整测试文档 | 用窄宽度检查折行 |",
  "| 晚上 | 对照输入手感 | 试试连续输入和撤销 |",
  "",
  "## 小段代码",
  "",
  fence + "js",
  "const notes = [\"阅读\", \"整理\", \"复查\"];",
  "for (const note of notes) {",
  "  console.log(note);",
  "}",
  fence,
  "",
  "这里仍然显示 Markdown 源码。可以把上面的表格改一列，或把代码块复制到一段新标题下面。",
  "",
  "## 初稿检查",
  "",
  "第一遍通读集中处理容易误解的句子。第二遍校对格式、空行和链接。最后把真正需要留给下次的问题单独写在文末，这样重新打开时很快能续上。",
  "",
  "- [ ] 试一次中文输入，检查候选字和落字位置。",
  "- [ ] 把一个长段落改成两段，再撤销一次。",
  "- [ ] 切换编辑器，和另一份相同样本对照。",
  "",
  "## 文末检查点",
  "",
  "这里是普通样本的最后一节。可以从这里连续滚回文首，观察两种编辑器在相同宽度下的排版。",
  "",
].join("\n");

const longSection = [
  "",
  "## 工作记录 000000",
  "",
  "上午把文档分成能够独立阅读的小节，并给每段记录留出足够的上下文。读者在这里应该能找到当天做过的事情、仍待判断的问题，以及稍后回来时可以从哪里继续。这一行包含比较密集的中文文本，在窄幅正文里会折成多行。滚动到工作记录中段时，可以点击这一行，在标点附近输入几个词，再查看光标附近的文字如何重新折行。",
  "",
  "这份笔记的正文同时保留英文、日期和较长的标识符。The editing sample keeps the original line breaks and punctuation, so changes in the layout can be compared at the same document width.",
  "",
  "- 记录一：阅读前一段材料，检查引号、括号及跨行标记。在需要插入新句子时，把光标放到一段比较长的文字中间，然后尝试连续输入、退格和撤销。",
  "- 记录二：比对计划与实际完成的工作，把这周仍然有效的决定留在文档里。文件含有多种字符，数字 0123456789 和标点也会一起参与折行。",
  "",
  "| 项目 | 进度 | 备注 |",
  "| --- | --- | --- |",
  "| 内容整理 | 进行中 | 先处理重复的段落，再补充遗漏的注释 |",
  "| 稿件复核 | 待复核 | 检查较长的描述能否在窄版画布中顺畅阅读 |",
  "",
  "worklog_export_revision_with_an_unbroken_filename_for_checking_line_wrap_and_caret_position_20261203",
  "",
  "> 这是一段仍以 Markdown 源码显示的引用。滚过这里之后，可以用滚动条直接到文档中间，观察相邻工作记录是如何衔接的。",
  "",
].join("\n");

function makeLongSample(bytes) {
  const label = bytes / 1_000_000 + " MB";
  const head = "---\ntitle: 长文编辑样本\nencoding: UTF-8\n---\n\n# " + label +
    " 长文编辑样本\n\n相同内容用于各个对比模式。可滚到任意一节测试排版和输入。\n\n" + comparisonTableSample + "\n";
  const tail = "\n\n## 文末检查点\n\n已到达 " + label + " 样本的最后一行，可在这里继续输入。\n";
  const sectionBytes = encoder.encode(longSection).length;
  const remainingBytes = bytes - encoder.encode(head + tail).length;
  const count = Math.floor(remainingBytes / sectionBytes);
  const sections = Array.from({ length: count }, (_, index) =>
    longSection.replace("000000", String(index + 1).padStart(6, "0"))
  );
  return head + sections.join("") + " ".repeat(remainingBytes - count * sectionBytes) + tail;
}

const samples = {
  normal: { text: normalSample, bytes: encoder.encode(normalSample).length, lines: normalSample.split("\n").length, label: "普通" },
  medium: { text: null, bytes: 5_000_000, label: "5 MB" },
  long: { text: null, bytes: 10_000_000, label: "10 MB" },
};

function getComparisonSample(sample) {
  const data = samples[sample];
  if (!data.text) {
    data.text = makeLongSample(data.bytes);
    data.lines = data.text.split("\n").length;
  }
  return data;
}
