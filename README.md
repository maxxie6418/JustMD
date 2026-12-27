# JustMD

本项目采用 [MIT + NO CLAUDE 许可证（MITNC-1.0）](LICENSE)。第三方组件和字体遵循各自的许可证。

## 概述

JustMD 是一款为快速阅读 AI 编写的 Markdown 文档而设计的轻量桌面应用。把生成的方案、报告或笔记保存为 `.md`，用 JustMD 打开即可按排版阅读，也可以直接编辑原文。

## 功能特色

- **启动迅速。** 双击已关联的 Markdown 文件，启动后直接进入正文。
- **界面简洁。** 默认采用单文档视图，收起侧栏，把空间留给正文。
- **功能纯粹。** 围绕本地 Markdown 提供预览、编辑和保存。

开发分支已停止打开独立的 `.html` 和 `.htm` 文件，现有文件请用浏览器打开。Markdown 内嵌 HTML 和导出 HTML 仍保留。旧版用户可查看[升级说明](docs/refactor/TP02.md#升级与回退)。

## 主题截图

| 无界 · 纯白 | 纸张 · 暖米 | 轻卡 · 暮蓝 |
| :---: | :---: | :---: |
| [![无界风格与纯白配色](docs/screenshots/theme-light.png)](docs/screenshots/theme-light.png) | [![纸张风格与暖米配色](docs/screenshots/theme-warm.png)](docs/screenshots/theme-warm.png) | [![轻卡风格与暮蓝配色](docs/screenshots/theme-dark.png)](docs/screenshots/theme-dark.png) |

## 拓展功能

多标签模式、Obsidian 语法、交互式表格和 Pele 默认关闭，可在设置中按需开启。

- **多标签模式。** 在同一窗口打开多份文档，通过标签切换。
- **双屏思维导图（计划中）。** 并排显示正文与思维导图，方便对照阅读和梳理文档结构。
- **Obsidian Markdown 语法。** 支持提示块和高亮等语法。
- **交互式表格。** 为 Markdown 表格增加单选、多选和日期等列类型，以及排序和行列拖拽。普通表格与交互表格都支持拖选、批量复制粘贴和双击改字。
- **Pele。** 可选的 Mermaid 图表渲染引擎。

## 技术架构

| 层级 | 实现 |
| --- | --- |
| 桌面应用 | Tauri 2 使用系统 WebView 显示界面，窗口管理、文件选择和本地文件访问通过 Rust 命令完成。 |
| 界面 | TypeScript 和 CSS 实现阅读画布、刻度大纲与文档树，使用 Vite 构建。 |
| 文档内核 | Rust 的 `justmd-core` 使用 Ropey 管理文本缓冲，使用 pulldown-cmark 解析 Markdown，维护标题与分块索引，并按文档版本应用局部编辑。 |
| 阅读与编辑 | 预览、ProseMirror 即时编辑和 CodeMirror 6 源码编辑共用同一份文档。预览与即时编辑按可见区域加载文档区块。 |
| 本地保存 | 写盘前用文件指纹检查外部改动，遇到冲突时提示用户。保存时先写入临时文件再替换原文件，并保留 UTF-8 BOM 状态与换行格式。 |
| 按需加载 | 即时编辑和源码编辑在首次进入对应模式时加载。遇到图表时，再加载所选的 Mermaid 或 Pele 渲染器。 |

注：以上内容由Codex独立完成，我只负责向他许愿。

[架构设计](docs/ARCHITECTURE.md) · [开发与构建](app/README.md) · [开发执行索引](docs/DEVELOPMENT_INDEX.md)
