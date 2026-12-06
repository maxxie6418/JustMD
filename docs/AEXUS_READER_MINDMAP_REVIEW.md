# Aexus Reader 思维导图竞品参考与迁移设想

- 日期：2026-12-06
- 状态：讨论记录 / 可行性初评，待原型及性能验证；不是已确认的开发规格或排期。
- 参考项目：[Aexus Reader](https://github.com/Daijunfan/Aexus-Reader)（MIT，原生 macOS）
- 关联产品：JustMD（JMD）、PicSpace。
- 记录目的：沉淀用户分享、产品设想、讨论结论与后续需要确认的问题，不启动实现。

## 1. 用户分享与设想

用户认为 Aexus Reader 的思维导图成熟度较高，样式和交互比较完整，喜欢其文档与思维导图双屏工作台。

1. PicSpace 已具备导图功能，但细节尚未充分打磨。希望从 Aexus 借鉴布局、视觉表现及交互细节，完善现有功能，而不是必然替换底层引擎。
2. JMD 希望引入类似 Aexus 的文档与导图双屏设计，包括完整的导图交互和样式；作为可插拔、可开关的扩展，用户自行决定是否开启。
3. 共同硬约束：不能影响项目的流畅度。JMD 仍以轻量、快速打开和流畅阅读 Markdown/HTML 为核心；PicSpace 仍以视觉素材白板的流畅操作为核心。

## 2. 参考项目的能力与源码证据

Aexus 使用 Swift 6、AppKit、SwiftUI，目标为 macOS。其导图部分已有相对独立的 XmindCore、XmindCodec、XmindCanvas、XmindUI，另有面向阅读业务的 MindMapEngine 和 CLI。README 描述 23 种结构骨架、彩虹分支、渐缩曲线、节点样式、外框、概要、关系线、节点折叠、自由主题、无限画布、键盘编辑、Markdown/Mermaid 双向代码视图、XMind 文件交换，以及文档摘录与回源。原生性能数字是上游自述，不能视为本项目移植后性能。

| 参考 | 借鉴内容 |
| --- | --- |
| [README 与截图](https://github.com/Daijunfan/Aexus-Reader#界面一览) | 双屏布局、样式检查器、代码与导图的工作流 |
| [Package.swift](https://github.com/Daijunfan/Aexus-Reader/blob/main/Package.swift) | 模块边界与依赖 |
| [Model.swift](https://github.com/Daijunfan/Aexus-Reader/blob/main/Sources/XmindCore/Model.swift) | 节点模型、样式属性、23 种结构 |
| [Layout.swift](https://github.com/Daijunfan/Aexus-Reader/blob/main/Sources/XmindCore/Layout.swift) | 自动布局，节点矩形与边关系分离 |
| [StructureGeometry.swift](https://github.com/Daijunfan/Aexus-Reader/blob/main/Sources/XmindCore/StructureGeometry.swift) | 结构几何规则（后续细读） |
| [AnnotationLayout.swift](https://github.com/Daijunfan/Aexus-Reader/blob/main/Sources/XmindCore/AnnotationLayout.swift) | 外框、概要几何（后续细读） |
| [MapCanvas.swift](https://github.com/Daijunfan/Aexus-Reader/blob/main/Sources/XmindCanvas/MapCanvas.swift) | 原生画布生命周期与渲染状态 |
| [XmindCanvas](https://github.com/Daijunfan/Aexus-Reader/tree/main/Sources/XmindCanvas) | 渲染、路径、拖拽、编辑、空间索引、动画的职责拆分（按需细读） |
| [MindCodeDSL.swift](https://github.com/Daijunfan/Aexus-Reader/blob/main/Sources/XmindCodec/MindCodeDSL.swift) | Markdown/Mermaid 解析、诊断及模型转换 |
| [XmindCoreTests](https://github.com/Daijunfan/Aexus-Reader/tree/main/Tests/XmindCoreTests) | 布局、编解码、性能和交互回归测试参考 |
| [导图模块许可证](https://github.com/Daijunfan/Aexus-Reader/blob/main/Sources/XmindCore/LICENSE-Xmind.txt) | MIT；如复用源码须保留版权和许可声明，并核查其他资源及依赖许可 |

原生画布是 AppKit NSView，布局使用 CoreGraphics/CoreText，因此无法直接嵌入跨平台 Web 前端；可复用思想、数据契约、算法与测试，按目标宿主重新实现渲染和输入层。不能假设所有上游功能均已实测成熟。

## 3. PicSpace：优先打磨现有功能

结论：可行性高。已有导图领域模型、布局、元素注册与画布能力，不需要先引入独立导图库。建议逐项对照上游实际行为，区分小改进与需要修改数据结构的能力。

| 方向 | 借鉴点 | 建议 |
| --- | --- | --- |
| 视觉 | 彩虹分支、渐缩曲线、节点形状、线宽、色彩继承、悬停/选中态 | 优先细化现有样式和默认主题，保持 PicSpace 设计体系 |
| 布局 | 变宽节点、同级间距、子树包围盒、折叠后重排、左右平衡、混合结构 | 优先解决重叠、空白过大、分支路径不自然；按需转译算法 |
| 编辑 | Enter 同级、Tab 子级、快捷删除、改名、节点拖拽重组、折叠、撤销重做 | 与现有画布快捷键及组内交互统一，防止循环父子关系 |
| 高级表达 | 外框、概要、跨节点关系线、多结构切换 | 逐项确认价值，已有能力先完善；不必首轮支持全部 23 种结构 |
| 性能 | 可见范围裁剪、文本尺寸缓存、空间索引、增量布局、批量绘制 | 先测现有瓶颈，避免引入重复渲染循环及重复状态 |

PicSpace 的导图仍是原画布元素，外层坐标、框选、移动缩放、组合、撤销与项目保存由宿主管理；内部编辑有明确的进入/退出和焦点边界。布局、绘制、命中测试及选区包围盒应共享同一几何结果。旧导图项目须无损打开、保存及回滚；不为借鉴而强制升级文件格式。

## 4. JMD：可插拔双屏导图工作台

结论：可行，实施成本中高；完整还原体验属于独立子系统，不是简单渲染 Markdown 的附加按钮。JMD 当前采用 Tauri + TypeScript/Rust，已有文档刻度大纲、Markdown 解析、三种编辑/预览模式、Mermaid/Pele 动态加载、局部写回及外部冲突保护，可沿用宿主能力。参考 [outline.ts](../app/src/features/outline.ts)、[code-blocks.ts](../app/src/editor/code-blocks.ts)、[workbench-layout.ts](../app/src/features/workbench-layout.ts)。

### 4.1 目标体验（待原型确认）

- 插件默认关闭（建议），由设置启用；启用不等于打开面板。按需打开双屏，关闭后回到原阅读/编辑工作区。
- 参照 Aexus 的双屏：正文与导图分区、可调整分隔比例、左右互换；上下分屏和纯导图模式作为后续可选项。保留正文阅读位置、未保存内容及原有模式。
- 导图具有完整的节点选择、添加同级/子级、文本编辑、移动/重组、缩放、平移、折叠、撤销重做、主题与样式检查器；目标体验与 Aexus 对照，不默认复制其他阅读业务。
- 文档标题、列表或用户选择的段落可以转为节点，点击节点回到原文。正文修改后更新相关节点；导图编辑是否反写正文应受模式约束。
- 优先支持 MD 结构生成与可编辑导图；Mermaid mindmap、XMind 导入导出、外框、概要、跨节点关系线等继续评估。上游 PDF/EPUB 精读、闪卡、FSRS、资料库及 CLI 不属于本轮目标。

### 4.2 文档和导图的关系

需明确两个独立语义，不能把整篇文章无损等价为一棵树：

- 结构导图：以正文标题/列表为源，节点与原文区间关联；重命名、调整层级等可在明确支持范围内通过现有编辑事务局部修改原文。禁止整篇重新序列化，保护 Frontmatter、正文、表格、代码块、BOM、CRLF、注释及外部修改。
- 摘录/独立导图：用户选择片段生成节点或自由添加主题、关系线、图片等，关联原文但不自动改写正文。额外样式与导图状态需要独立持久化契约。

两种模式是否都纳入首版、元数据采用旁车文件/其他方案、节点身份与源位置维护、双向编辑允许范围尚待确认。关闭插件不得删除任何数据或破坏普通 Markdown 的通用可读性；有未提交编辑时须提交或明确提示。导图故障不能阻塞文档保存。

### 4.3 插件架构与性能隔离

建议第一阶段采用内置可插拔模块，暂不建设第三方插件市场。提供 enable/disable 与 activate/deactivate 两层生命周期。开启只注册必要入口，实际打开导图才动态加载布局与渲染模块；关闭面板注销监听、取消布局任务和动画、释放画布/DOM 实例及缓存；停用后不再注册文档更新订阅与快捷键。动态 import 的模块缓存不保证立即物理卸载，如将来确需独立安装/卸载或强内存隔离，再评估独立 WebView/进程及其额外成本。

- 不重建第二份 Markdown 编辑器，不增加常驻文档全量监听、轮询或后台解析。
- 复用宿主文档快照与大纲锚点；输入法合成、快速键入时延迟合并布局；旧计算用版本号作废，避免过期结果覆盖新文档。
- 首选轻量 SVG/DOM 或 Canvas2D 原型对比；布局与绘制分离，重型布局可迁入 Worker。选择依据是实测，不先锁定渲染器。
- 大图优先裁剪不可见节点、缓存测量、按需绘制和降级细节；正文输入、滚动、保存优先于导图刷新。
- 双向编辑通过宿主事务、版本/冲突检查及撤销机制；插件异常隔离，停用可回到纯文档状态。

## 5. 性能验收（建议值，未实测）

先用现版同一机器、同一构建配置、同一测试文档建立基线；比较插件关闭、启用但未打开、双屏打开、关闭后四种状态。至少覆盖 Windows WebView2 与 macOS WKWebView（在支持平台实测）。

| 指标 | 候选验收目标 |
| --- | --- |
| 冷启动与首屏 | 关闭/未打开状态 p95 不超过基线约 5%，同时记录绝对毫秒及噪声范围 |
| 文档打开、输入和滚动 | 关闭状态无可感知回退；双屏时正文输入 p95 优先保持在基线 +10% 内，记录长任务与掉帧 |
| 导图首次打开 | 普通规模（100–300 节点）尽量在 300 ms 内完成首次可交互呈现，待基线调整 |
| 导图交互 | 常规规模目标 60 fps（约 16.7 ms 帧预算）；1000/5000 节点测压力和可控降级，不承诺全功能满帧 |
| 资源占用 | 关闭时无导图运行实例、Worker、计时器及额外活跃订阅；记录实际内存增量和包大小 |
| 生命周期 | 连续开关、切换标签各 30 次，无持续增长趋势、残留焦点、重复订阅或错误写回 |
| 文档保真 | 无改动时原文件字节不变；保存失败、外部冲突、撤销、另存、关闭插件均通过原宿主保护 |
| PicSpace 白板 | 同一大量图片项目中，导图升级前后比较帧耗时、命中检测和导入/保存；不因导图升级破坏已有交互与项目兼容 |

这些是拟定的验收门槛，不是性能承诺。基线波动、参考硬件、文档长度、图规模、测量脚本及包大小/内存上限需在 POC 阶段确定。达不到目标应先优化、降级或缩减范围，而不是默认上线。

## 6. 与上一轮讨论的关系

上一轮提出共享 TypeScript MindMapCore（数据模型、布局、几何、编解码）及 Canvas2D/SVG 两种适配器的设想。最新用户意图更强调 PicSpace 现有功能打磨与 JMD 完整双屏扩展，不要求共享引擎。共享代码仅在两个宿主出现稳定、明确重复的需求后再评估；不应为了复用而引入额外仓库、数据模型迁移及发布耦合。先各自验证最合适的实现路径。

## 7. 建议后续研究顺序（未批准实施）

1. 逐项记录 Aexus 实际交互和视觉表现，形成对照功能清单，区分官方介绍、源码证据与实机观察。
2. PicSpace 对照现有导图功能，挑选高收益的样式、布局和交互差距，不重写主画布。
3. JMD 做隔离的双屏 HTML 原型（独立实验页），用与正文真实一致的数据验证开关、布局、节点编辑及回源。
4. 建立性能基线并进行插件生命周期及文档保真 POC；确认是否需 Worker、虚拟化或独立渲染上下文。
5. 用户确认原型、功能清单与性能门槛之后，再更新正式产品规格、架构、执行索引及实现计划。

本轮仅为静态调研与设计讨论。已读取上游部分关键源码、模块目录和目标项目配置/部分代码，未运行 Aexus 或目标应用、未完成全部源码审计、未做基准测试、未实现插件。完整交互的等效范围、格式策略、性能指标和最终架构仍须验证及确认。
