# Windows 原生预览 0.1.2 表格、图文与导出验收

2026-12-29 在 Windows 11 专业版 10.0.26200 x64 验证。使用原生 RichEdit 控件、Windows Imaging Component 和 Microsoft Print to PDF。输入来自仓库样本及测试临时目录，所有改字、未命名草稿发布、撤销和导出均使用测试文件。

## 实窗与编辑

| 验证项 | 操作和结果 |
| --- | --- |
| 版式 | 在 1000 × 700 窗口打开[项目发布计划](../../app/native/examples/release.md)，与[浅色原图](../screenshots/theme-light.png)对照。正文横向范围为 168–832 px。表头底线约在 y=297，原图约 y=298。行高 33 px。深色表头和圆角、即时编辑表头菜单分别用实窗截图核对。 |
| 列宽与横滚 | [岛屿观测手册](../../app/native/examples/advanced.md)首表 5 个显式列宽合计 720 px，正文宽 664 px。向右滚动可完整看到末列四个公式。窄窗口测试检查两行之间的列边界、命中归属、长文本增高和表格末行不遮挡后文。 |
| 选格和文字选取 | 拖选 2 × 2 范围，复制结果按制表符与 CRLF 分隔。反向拖动加粗单元格中的“甲🌊”，替换为“乙”后两侧星号完整，一步撤销恢复原文。取消空选区输入法合成后表格仍可命中。 |
| 两类表格 | 在交互表格关闭、开启两种状态下分别通过鼠标事件选取矩形和跨表范围。跨表反向拖动仅选中三个正文单元格。分组粘贴到两张表，核对一次撤销恢复全文。批量清空再撤销，表头与中间段落保持不变。剪贴板分组测试使用内存中的 TSV，未改写系统剪贴板。 |
| 原位输入 | 对照 `docs/prototype-themes.css` 和 `app/src/styles/table-base.css`。两种表格均核对左、中、右三种对齐。用原生 EDIT 的 `EM_POSFROMCHAR` 实测首字坐标，横纵偏差均不超过 1 px。实窗[选格](evidence-0.1.2/table-selected.png)和[输入](evidence-0.1.2/table-edit.png) 分别核对主色 13% 的单元格底色、1 px 主色 26% 的表格圆角内描边及文本选区。 |
| 格内链接和混排 | 同格多个链接按各自文字范围命中，链接间空白不触发跳转。加粗、斜体和链接分段测量与绘制，换行后按实际行高布局。回归覆盖相邻链接、空白点击、嵌套样式及 UTF-16 映射。 |
| 标签和元数据 | 新增包含表情的多选标签，正文和 YAML 可选值同时更新。一次撤销还原两处，切换至源码模式仍能重做。共享测试用两张已有配置的表和一张混合换行表，逐格比较布局与编辑事务的 UTF-16 范围。另覆盖日期、跨表复制、未知 YAML 字段、带引号的值及尾部注释。 |
| 图片路径与刷新 | 临时子目录中使用带空格的中文 PNG。未命名草稿首次发布后绑定正式文档目录。独立图片和同段小图都能显示。目录外、缺失、远程和超过 20 MiB 的目标不解码。点击图片展示完整 Markdown，光标离开后复用同一份解码像素。 |
| 搜索和修改 | 隐藏图片说明“样本”命中 UTF-16 区间 `10..12`，曾被 RichEdit 自动扩大到 `9..24`。现在仅展开相关段落、重新指定选区，替换后图片路径与括号完整。另从第一幅图片的说明跨两个回车选到第二幅图片说明，核对替换结果、撤销、重做、再次撤销和源码模式全文。磁盘原文逐字节不变。 |

共享 Rust 库通过 97 项常规测试和 1 项按需测试，其中表格事务 13 项。Windows 实窗验证涉及 `inline_grid_hit_copy_scroll_and_live_undo`、`instant_images_reveal_reuse_pixels_and_keep_native_history`、`figures_keep_source_history_and_clear_the_next_line` 和 `rich_edit_preview_and_source_roundtrip_without_showing_a_window`。截图测试只请求本次创建的窗口绘图。

## PDF 与 HTML

通过 `print_sample` 生成三份 A4 PDF。用 Poppler 逐页渲染并核对共 8 页，同时检查导出拒绝覆盖已有文件及源 Markdown 保持不变。

| 样本 | 页数 | 核对结果 |
| --- | ---: | --- |
| 北岛观测 | 2 | [图文样本](../../app/native/examples/instant.md)重复四次。跨页段落、复选项、引用、行内代码、链接和删除线可见。 |
| 岛屿手册 | 2 | 第一页含 5 列表格、4 个单元格公式、矩阵、根式、积分和完整流程图。第二页含时序图的两名参与者与四条消息、网址表及回跳链接文字。屏幕横滚位置未影响导出范围。 |
| 长表 | 4 | 行号依次为 R001–R029、R030–R060、R061–R091、R092–R100，续页重复表头。末页包含 240 × 64 的蓝色 PNG、缺图说明、正文小图和同排公式、Rust 代码以及尾段。缺图说明前无对象占位方框。 |

![长表 PDF 第四页，含重复表头、独立图与混排图、缺图说明、代码和结尾](evidence-0.1.2/windows-pdf-table-page-4.png)

同次导出的岛屿手册 HTML 结构中有 2 张表、11 个 MathML 公式和 2 个内嵌 SVG。此项为 HTML 结构核对，未据此推断浏览器的逐像素表现。

## 差异与适用范围

- PDF 按纸张宽度排版，使用浅色网格和纯文字标签。屏幕中的彩色标签、横滚条与交互按钮不会进入 PDF。代码段背景在 PDF 中随字符范围绘制，首尾行的边距处有窄浅灰底，未覆盖相邻段落。
- Windows 的表头和标签操作使用原生菜单与输入框，临时筛选和排序也可在独立查看器完成。菜单、字体和抗锯齿与网页原型仍有差异。
- 屏幕单视图最多处理前 64 个图片引用，解码预算 32 MiB。表内图片、多行图片语法保留文字。现有实窗样本覆盖独立图、混排图和完整单元格公式，尚未验证任意组合的图文混排。
- 本次结果限 Windows 原生预览，未在 macOS 或移动端复测。

## 复验

按[隔离桌面复验步骤](verification-0.1.2.md#复验)准备独立目录并运行测试，`JUSTMD_EXPORT_TEST_DIR` 对应本次打印输出。使用已安装的 Microsoft Print to PDF 和 Poppler 验证。

```powershell
foreach ($pdf in Get-ChildItem $env:JUSTMD_EXPORT_TEST_DIR -Filter '*.pdf') {
    pdfinfo $pdf.FullName | Select-String 'Pages|Page size'
    pdftoppm -scale-to 1220 -png $pdf.FullName (Join-Path $pdf.DirectoryName $pdf.BaseName)
}
```
