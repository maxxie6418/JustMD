# JustMD 竞品体验调研

2026-12-04。以 JustMD `dev` 的 `0.6.38` 为基线。现有工作区已能筛选文件名，首页列出最近五份文档，正文有刻度大纲、字数胶囊和隐藏界面控件的专注模式。文件保护已覆盖未命名草稿、外部冲突对比和另存。竞品行为依据官方资料核对，推荐顺序是产品判断。 [产品功能清单](PRODUCT_FEATURES.md)

## 借鉴方向

| 优先级 | 建议 | 首版体验与成本 | 竞品依据 |
| --- | --- | --- | --- |
| 优先 | 文内查找 | `Ctrl+F` 唤起轻浮条，显示当前匹配和总数，Enter / Shift+Enter 跳转，Esc 返回原操作位置。首版对当前编辑缓冲做全文查找。中等成本，预览、即时编辑和源码模式共享查询时需验证定位一致，替换可后续沿用现有编辑事务，验证撤销和 Markdown 保真。 | Typora 提供文内查找和替换。 [Typora Search](https://support.typora.io/Search/) |
| 优先 | 按键快开 | `Ctrl+P` 从首页、阅读和编辑中打开同一弹层，复用工作区文件列表与最近文档，同名项展示父目录，方向键与回车选中文件。中低成本，使用现有打开入口验证单文档、标签和未保存修改。 | Typora 的快开可模糊匹配当前目录和最近使用的文件。 [Typora Search](https://support.typora.io/Search/) |
| 下一步 | 键盘跳章节 | 快开稳定后增加当前文档标题结果，选中后复用刻度大纲跳转。中低成本，重点验证同名标题、超长文档和三模式的目标位置。 | iA Writer 8 将大纲接入快搜，可以按标题跳转。 [iA Writer Search to Navigate](https://ia.net/topics/search-to-navigate) |
| 小改动 | 选区计数 | 有选区时，现有字数胶囊显示选区字数，取消选区即恢复全文统计。低到中等成本，统一中文、英文和源码标记的统计口径。 | Typora 在有选区时显示选中文字的计数。 [Typora Word Count](https://support.typora.io/Word-Count/) |
| 可选 | 当前段落专注 | 在已有专注胶囊增加可选的段落强调，跟随光标，保持正文位置。中等成本，先验证多行列表、输入法合成、跨段选区和可读性。 | iA Writer for Windows 提供当前句或段落强调，打字机滚动可独立开关，官方记录了居中时可能出现的跳屏。 [iA Writer Focus Mode](https://ia.net/writer/support/editor/focus-mode/focus-mode-windows) |
| 后续 | 本地历史 | 从单文件的时间列表进入差异预览，先提供复制或另存，后续再接入显式恢复。高成本，需要定义文档身份、存储上限与保留期限，恢复时复核当前文件版本并沿用冲突保护。 | Obsidian 的文件恢复按周期保存本机快照，可以查看差异、复制或恢复。 [Obsidian File recovery](https://obsidian.md/help/plugins/file-recovery) |

## 第一轮原型验收

先用两段流程判断收益。打开含重复术语的长文，全键盘找下一处并返回编辑位置。打开有两份同名 Markdown 的工作区，从收起侧栏的阅读页直接选中指定路径，并核对待保存内容的现有保护。优先记录按键与点击次数、命中位置，以及弹层出现时画布是否移动。
