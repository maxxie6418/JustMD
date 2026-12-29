# ArcMD 功能与交互评估

2026-12-29 · JustMD 桌面端 · [双向修改方向已确认，查看开发计划](MINDMAP_DEVELOPMENT_PLAN.md)

**优先讨论同一篇文档的正文与思维导图双栏阅读。** 平时双击文件仍直接读正文。需要看全篇结构时，在当前窗口展开导图，点一个分支就能看对应原文，也能把整节复制给 AI。建议按文档记住分栏比例和图内布局，默认由用户主动打开导图。

[布局与联动](#布局与联动) · [如何接入原生版](#如何接入原生版) · [打开效率](#打开效率) · [其他功能与交互](#其他功能与交互) · [讨论重点](#讨论重点)

依据 [ArcMD v1.0.2](https://github.com/Ciao1019/ArcMD/releases/tag/v1.0.2) 的[固定提交](https://github.com/Ciao1019/ArcMD/tree/c3cfde6a140d9d63ac51fbd1f1df19a90e646512)、源码及测试用例，对照 JustMD 的[产品清单](PRODUCT_FEATURES.md)、[桌面原型](ui_design.html)、[原生重构总纲](refactor/README.md)和[此前的 Aexus Reader 调研](AEXUS_READER_MINDMAP_REVIEW.md)。下文把 ArcMD 已有行为与 JustMD 设想分开。未运行 ArcMD 或测试导图性能，建议尚未纳入规格和排期。

## 布局与联动

### 一个窗口，两种看法

建议在**当前标签**里采用 ArcMD 的分屏布局和文档联动，结合 Aexus 的曲线、分支配色与画布操作，沿用 JustMD 的字形、主题和轻量控件。左边仍是可以阅读、查找和编辑的原文，右边用真实标题、列表、任务和内容摘要呈现结构。下图以部署方案为例，展示拖到等宽分栏后选中「回滚」的状态。

~~~text
  部署方案.md                                                          预览    编辑    视图
 ──────────────────────────────────────────────┬───────────────────────────────────────────────
  3. 数据迁移                                  │  思维导图      单侧   双侧    适应    搜索  ×
                                               │
  3.1 备份                                     │                        ┌─ 备份
  迁移前保留完整快照。                         │            ┌─ 数据迁移 ┤           ┌─ 触发条件
                                               │            │           └─【回滚】──┤
  3.2 回滚                                     │  部署方案 ─┼─ 灰度发布             └─ 恢复快照
  错误率超过阈值时停止发布。                   │            │
  □ 恢复上一个可用快照                         │            └─ 验收清单
 ──────────────────────────────────────────────┴───────────────────────────────────────────────
              正文可独立滚动               拖动分隔线            导图可平移缩放
~~~

- **宽窗左右分屏。** ArcMD 默认给右侧导图约 42% 宽度，分隔线能拖动，靠近 42% 和 50% 时吸附，双击复位。JustMD 可沿用这个起点，按两栏实际可用宽度限制拖动范围。[分栏与复位源码](https://github.com/Ciao1019/ArcMD/blob/v1.0.2/internal/app/documentmap.go#L65-L179)
- **窄窗上下分屏。** ArcMD 在容器宽度小于 580 个逻辑像素时改为上文下图，导图初始占约 44% 高度。JustMD 应扣除侧栏、页边距后判断两栏是否仍可读。上下、左右分别记比例，跨临界宽度留一点缓冲，避免来回切换。[自适应布局](https://github.com/Ciao1019/ArcMD/blob/v1.0.2/internal/app/documentmap.go#L65-L179)
- **图内可单侧或双侧展开。** 单侧从左向右，便于贴着正文按章节顺序读。双侧从中心向两边，适合看全篇。ArcMD 会按分支下的叶节点权重分配两侧。JustMD 可默认单侧，保留双侧切换，沿用当前主题的文字和强调色。[节点布局](https://github.com/Ciao1019/ArcMD/blob/v1.0.2/internal/mindmap/mindmap.go#L567-L625) · [布局切换](https://github.com/Ciao1019/ArcMD/blob/v1.0.2/internal/editor/mindmap.go#L1443-L1478) · [分支配色](https://github.com/Ciao1019/ArcMD/blob/v1.0.2/internal/app/documentmap.go#L47-L63)
- **正文的位置由用户控制。** 建议从「视图」开启。只有主动分屏、改窗宽或拖分隔线时才重新排正文，并尽量把当前段落留在原来的屏幕高度。导图折叠、缩放和展开工具栏都只改变导图栏。关闭后恢复原宽度、选区和编辑模式。
- **与现有大纲共存。** 刻度尺负责轻量跳转，导图负责展开结构。建议分屏时刻度留在正文侧，不覆盖分隔线。若切换前固定了大纲，建议分屏时临时收为刻度，用户仍可重新固定。关闭导图后恢复原状。此处需要与[现有大纲规则](PRODUCT_FEATURES.md)一起确认。

### 图里画什么

只显示标题会与现有大纲重叠。每段全文都画成大卡片，又会让人难以找到主线。建议提供两种内容层次，使用同一棵树和同一组原文位置。

| 形式 | 用户看到什么 | 适用场景 |
| --- | --- | --- |
| **正文结构，建议默认** | 标题构成主干，列表、任务保留层级。当前分支可展开段落首句、引用和表格、代码、图片的简略节点 | 看「回滚」下有哪些条件、命令和任务，点击任一项读原文 |
| **仅看标题** | 只展示标题层级，可切换一、二、三级或全部。正文中未画出的内容归到最近的上级标题 | 快速浏览长报告，章节很多时先确定方向 |

ArcMD 按标题层级与列表缩进建树，支持仅看标题。它为较长内容设预览上限，例如表格最多预览 7 行、6 列。[结构解析](https://github.com/Ciao1019/ArcMD/blob/v1.0.2/internal/editor/mindmap.go#L943-L999) · [根节点与内容归属](https://github.com/Ciao1019/ArcMD/blob/v1.0.2/internal/editor/mindmap.go#L1056-L1094) · [预览上限](https://github.com/Ciao1019/ArcMD/blob/v1.0.2/internal/editor/mindmap.go#L20-L32) · [层级菜单](https://github.com/Ciao1019/ArcMD/blob/v1.0.2/internal/editor/mindmap_actions.go#L794-L839)

**JustMD 的取舍。** 首个独立一级标题可作根，多篇并列或无总标题时用文件名作虚拟根。没有标题时直接展示列表、任务和段落摘句，仍能导航。代码节点先显示语言与行数，表格先显示列名和行数，图片先用说明文字。需要看内容才展开，不为建图加载全部图片、重新跑公式或渲染 Mermaid。摘要取自原文，无需模型推理。截短只影响显示，复制与搜索仍用完整内容。

### 两边如何跟随

ArcMD 的[双向测试](https://github.com/Ciao1019/ArcMD/blob/v1.0.2/internal/app/documentmap_test.go#L32-L64)覆盖光标与点击节点，表格中的光标会对应[整张表的节点](https://github.com/Ciao1019/ArcMD/blob/v1.0.2/internal/app/documentmap_test.go#L156-L169)。源码模式走[独立视图](https://github.com/Ciao1019/ArcMD/blob/v1.0.2/internal/app/view.go#L1044-L1086)。从[刷新条件](https://github.com/Ciao1019/ArcMD/blob/v1.0.2/internal/editor/mindmap.go#L1480-L1503)和[选中逻辑](https://github.com/Ciao1019/ArcMD/blob/v1.0.2/internal/editor/mindmap.go#L1755-L1776)看，无法确认它在单纯滚动正文时也会跟随。以下把这个阅读场景作为 JustMD 的重点补充。

| 动作 | ArcMD 可核实的行为 | JustMD 建议 |
| --- | --- | --- |
| 滚动正文 | 主要依据光标所在内容块选择节点 | 预览用视口上方的当前段落定位。跨章节才换高亮，快速滚动期间不追着平移。落在折叠分支内先点亮可见祖先 |
| 点击正文或移动光标 | [按所属块选择节点](https://github.com/Ciao1019/ArcMD/blob/v1.0.2/internal/editor/mindmap.go#L1755-L1776)，必要时展开路径 | 即时编辑、源码模式均跟随光标。选区跨段时只跟活动端。正在用输入法组字时等提交后更新 |
| 单击节点 | [显示对应正文块](https://github.com/Ciao1019/ArcMD/blob/v1.0.2/internal/editor/mindmap.go#L1853-L1874)，定位块首并短暂提示，键盘焦点仍可留在图内 | 先定位并短亮，保留已有文字选区，允许继续用方向键看相邻节点。明确选择「在正文编辑」才移动插入点 |
| 用方向键或搜索 | [方向键在节点间移动](https://github.com/Ciao1019/ArcMD/blob/v1.0.2/internal/mindmap/mindmap.go#L1025-L1100)，[搜索完整块并展开命中路径](https://github.com/Ciao1019/ArcMD/blob/v1.0.2/internal/editor/mindmap_xmind.go#L193-L235)，可滚动原文而不改选区 | 焦点在哪栏就查哪栏。图中搜索命中折叠内容时只展开必要路径，退出搜索还原临时展开状态 |
| 手动平移、缩放、折叠 | [保住折叠节点的屏幕位置](https://github.com/Ciao1019/ArcMD/blob/v1.0.2/internal/mindmap/mindmap.go#L322-L373)，[目标在视野内时避免重复居中](https://github.com/Ciao1019/ArcMD/blob/v1.0.2/internal/editor/mindmap.go#L1403-L1425) | 只改变导图。手动浏览其他分支时暂停自动平移，保留当前章节提示，用「回到当前段」恢复跟随 |
| 聚焦一支 | [当前分支成为临时根，可沿路径返回](https://github.com/Ciao1019/ArcMD/blob/v1.0.2/internal/editor/mindmap_actions.go#L39-L93) | 只看「数据迁移」时，左边仍是全文。滚到其他章节不强制退出聚焦，退出后还原全图的缩放、折叠和位置 |
| 修改正文 | [按版本更新，有单块修改的复用路径](https://github.com/Ciao1019/ArcMD/blob/v1.0.2/internal/editor/mindmap.go#L1001-L1026) | 输入普通内容只改对应摘要。改标题级别、列表缩进时重算受影响的分支。重排后尽量固定选中节点 |
| 文件被 AI 重写 | ArcMD 对[无本地编辑的文档可直接重载](https://github.com/Ciao1019/ArcMD/blob/v1.0.2/internal/app/watch.go#L460-L504) | 保留 JustMD 现有的「更新」「忽略」「查看详情」。用户确认更新前图文都留在当前版本。更新后用标题路径与邻近原文重新定位，失配时退到可确认的上级 |

**避免两个画面互相拉动。** 例如点「回滚」，正文滚到 3.2，途中经过的 3.1 不应又把图拉回「备份」。一次主动跳转只让目标侧响应，用户滚动滚轮或拖动时立即接管。单纯在图上移动鼠标不触发正文跳转。

### 导图如何修改文档

| 操作 | 建议行为 | 写入边界 |
| --- | --- | --- |
| 导航、缩放、聚焦、折叠、切换布局 | 随时可用。分栏比例和视图状态留在本机 | 不改文件，不创建撤销记录 |
| 复制分支 | 导图节点和右侧大纲共用「复制本节 Markdown」「复制纯文本大纲」。图内还可考虑复制分支图片、导出 PNG 或 SVG | 读取当前内存版本，包含未保存修改。[分支菜单](https://github.com/Ciao1019/ArcMD/blob/v1.0.2/internal/editor/mindmap_actions.go#L739-L775) |
| 在正文中编辑 | ArcMD 用 F2 或右键返回原文，F2 将光标放到对应内容的末尾 | JustMD 预览时只导航。建议编辑时用双击或 F2 在节点内改字，右键「在正文编辑」处理复杂内容。[正文编辑入口](https://github.com/Ciao1019/ArcMD/blob/v1.0.2/internal/editor/mindmap_actions.go#L642-L669) · [键盘行为](https://github.com/Ciao1019/ArcMD/blob/v1.0.2/internal/editor/mindmap_xmind.go#L16-L102) |
| 改标题、增删和移动分支 | 双向修改方向已确认。建议用 Tab 加子项，Enter 加同级，Alt 加上下键移动同级分支。快捷键只在图内节点获得焦点时生效 | 通过正文编辑命令修改源区间，一次操作一次撤销。跨模式共享撤销，源区间失效则中止。[键盘命令](https://github.com/Ciao1019/ArcMD/blob/v1.0.2/internal/editor/mindmap_xmind.go#L16-L102) · [共享撤销](https://github.com/Ciao1019/ArcMD/blob/v1.0.2/internal/editor/mindmap.go#L1526-L1540) |
| 提取成新文档 | ArcMD 会把原分支替换为链接。建议 JustMD 先提供「另存本节副本」，提示相对图片和外部引用可能受目录变化影响 | 保留原章节和当前文件绑定。用链接替换属于另一项会修改原文的操作。[提取逻辑](https://github.com/Ciao1019/ArcMD/blob/v1.0.2/internal/editor/mindmap_actions.go#L588-L634) |

建议把 [Aexus 的自由主题、关系线和样式编辑](AEXUS_READER_MINDMAP_REVIEW.md)留给独立导图讨论。结构导图跟随 Markdown，移动分支意味着改正文顺序。自由导图允许把节点任意摆放，需要另行定义持久化和原文关联。两类操作共用手势时容易误改正文。

## 如何接入原生版

建议沿用当前的原生窗口与共享 Rust 核心。ArcMD 用 Go 和 MyGo 实现，值得参考的是文档与画布的分工。JustMD 可以保留原生文本控件，按需增加一个可关闭的导图视图，不需要启动第二个编辑器或通用插件平台。

| 位置 | 已有基础 | 建议补充 |
| --- | --- | --- |
| 文档与标题 | [DocumentSession](../app/crates/justmd-core/src/document.rs) 提供文档版本、标题与分块。原生 [ReadingDocument](../app/native/src/lib.rs) 已有标题级别、源码字节、源码 UTF-16 和预览位置 | 先复用过滤过 YAML 的标题序列，用层级栈建树。每节从本标题起，到下一个同级或更高级标题前为止。跳级标题挂在最近的较高层级下 |
| 正文细节 | [核心块类型](../app/crates/justmd-core/src/markdown.rs) 公开区分段落、标题和其他。[原生内容对象](../app/native/src/elements.rs)已有部分特殊内容信息 | 打开图后按需补列表归属、任务状态、代码和表格范围。无法可靠识别的内容并回上级，保留完整源码。不要按行扫描井号，围栏里的标题不应成为节点 |
| 两端定位 | macOS [Reader.m](../app/native/macos/Reader.m) 的 `scrolled:` 已按视口位置查当前标题。Windows [text.rs](../app/native/windows/text.rs) 有 `top`、`jump` 和 `heading` | 分离「只滚到这里」和「移动光标并交还焦点」。现有跳转可能改变选区，不能直接用于被动跟随。复用[源码与显示位置映射](../app/native/src/projection.rs)，覆盖中文、表情、折行和内嵌对象 |
| 分屏与绘制 | [原生重构方向](refactor/README.md) 已分开宿主交互与文档语义 | 建议共享节点、树布局、连线和命中区域。两端原生层负责分隔线、字体测量、绘制、键鼠与无障碍。节点用逻辑坐标，缩放平移复用已有几何，只绘制可见区域 |
| 编辑与落盘 | [编辑与保存](../app/native/src/editing.rs)、[外部对比](../app/native/src/changes.rs)和[恢复记录](../app/native/src/recovery.rs)已有各自职责 | 导图使用已接受的内存内容。反向编辑走宿主的局部变更和撤销，保留前言、注释、引用定义、BOM 和原换行。导图异常不阻塞保存、冲突处理或另存副本 |

**同名标题要能区分。** 同一篇文章可能有两个「验收标准」。同一会话内用节点标识和源区间定位，位置变化时随编辑修正。外部更新后按父标题路径、同名次序和附近原文复核。遇到多个可能结果就提示重新定位，不把批注或写入操作猜到另一节。

**只接收当前视图的结果。** 按标签、当前内存内容的版本和导图请求序号核对异步结果。磁盘指纹无法代表未保存编辑。切标签、关闭面板或更换文件时取消旧请求，迟到的布局结果直接丢弃。可借鉴现有 [Reader 的打开序号](../app/native/src/reader.rs)。

## 打开效率

**默认手动打开最有利于保持双击体验。** 未打开导图时，可以让正文完全不等待导图。主动打开仍会增加工作量，自动恢复也可能拖慢首次滚动。静态阅读源码无法证明耗时为零。

ArcMD 在[面板关闭时直接显示原宽正文，开启偏好则可恢复分屏](https://github.com/Ciao1019/ArcMD/blob/v1.0.2/internal/app/documentmap.go#L65-L179)。其[首次建树](https://github.com/Ciao1019/ArcMD/blob/v1.0.2/internal/editor/mindmap.go#L1056-L1094)仍会遍历内容块。超过 80 项时尝试折叠较深分支，富节点按帧分批测量，常规预算为 8 个，选中项有例外。折叠能节省测量与绘制，仍有建树成本。[常量](https://github.com/Ciao1019/ArcMD/blob/v1.0.2/internal/editor/mindmap.go#L20-L32) · [折叠与分帧处理](https://github.com/Ciao1019/ArcMD/blob/v1.0.2/internal/editor/mindmap.go#L1792-L1851) · [可见范围绘制](https://github.com/Ciao1019/ArcMD/blob/v1.0.2/internal/editor/mindmap.go#L1899-L1927) · [约 1,500 块的测试用例](https://github.com/Ciao1019/ArcMD/blob/v1.0.2/internal/editor/mindmap_perf_test.go#L115-L172)

| 使用状态 | 用户可能感到的影响 | 建议处理 |
| --- | --- | --- |
| 扩展关闭 | 可能有安装体积和装载差异 | 不创建画布、导图树、线程、计时器或文档监听。单独比较包体、冷启动和空闲内存 |
| 已启用，面板未开 | 应与普通阅读接近 | 只注册入口和读取少量偏好。不开后台预热，不为了以后可能打开而复制全文或提前建图 |
| 阅读时手动展开 | 正文宽度改变，需要重新换行。图要建树、量字、排布和绘制 | 先记住顶部段落和相对位置，按最终分栏宽度排版。优先显示标题与当前分支，再补可见细节。拖分隔线时合并重复排版，松手后精排 |
| 主动选择自动恢复 | 一起启动会争用 CPU、内存和主线程。先全宽显示再突然分栏还会跳动 | 仅对明确开启恢复的文档，在偏好已知时按最终宽度排正文。首屏可读可滚动后再填导图，用户在滚动或输入时让路。偏好未就绪时保持单栏，不在后台突然改宽 |
| 双栏持续使用 | 快速滚动、键入或加载图片可能触发重复布局 | 只在所属节点变化时刷新高亮。正文输入提交后合并更新，单块变化复用其余节点。大图先折起远处分支，缩小时简化内容，手势结束再补细节 |
| 关闭、切换和退出 | 后台标签可能积累画布、位图和事件订阅 | 关闭时取消布局请求并释放画布、位图和监听。后台标签只保留轻量视图状态，切回按需恢复。停用不删除用户内容 |

**建议扩展默认关闭。** 启用后手动打开面板，同一会话切回标签时恢复该标签的分栏。下次双击文件时保留上次比例和图内布局，先显示单栏正文。经常用双栏的文档再单独选择「下次仍打开导图」。自动恢复涉及启动路径和界面变化，需单独确认。

### 怎样验证有没有变慢

以[原生性能验收方案](refactor/benchmarks.md)为准。以下均为日后验证建议，不代表已测结果。

1. 用同一台设备、相同发行配置和样本，交替测不含导图的基线、扩展关闭、仅启用、手动打开和自动恢复。Windows 与 macOS 分开测。各组建议至少 20 次，保留中位数、P95 和原始毫秒数，区分进程冷启、运行中打开及文件缓存冷暖。
2. 分开计时。双击到**正确正文可见且能滚动**，首次滚动是否停顿，点击导图到**当前节点可点击并能回到原文**，以及完整布局稳定。不能用空分栏或后台计算完成代替用户看见的结果。
3. 同时覆盖 100 KB、1 MB、10 MB，分别选少标题长正文、密集列表、长代码、宽表和图片混排。节点规模分 100–300、1,000 和 5,000。反复开关、切换标签各 30 次，测静置 60 秒后的内存、CPU、持续绘制和退出残留。
4. 沿用当前原生目标作参照，100 KB 文档冷开中位数 300 ms、运行中打开 100 ms。[早期导图讨论的性能建议](AEXUS_READER_MINDMAP_REVIEW.md)另提过未展开时首屏 P95 增幅约 5% 以内、100–300 节点约 300 ms 可交互、双栏输入 P95 增幅约 10% 以内。后三项只是候选门槛，要结合原生实窗基线与测量噪声重新判断。

如果未开面板也明显变慢，应查静态依赖、初始化与订阅。若只有自动恢复影响首屏，保留手动开启。若大图拖慢输入，先降低离屏节点细节与更新频率，保留正文响应和原文完整性。

## 其他功能与交互

以下按使用场景列出上轮建议。源码列给出 ArcMD 的对应操作或可供借鉴的机制。实现列是 JustMD 设想。成本按两端原生窗口共同支持估计，低表示可复用现有索引或入口，中表示需增加控件与状态处理，高表示涉及跨版本定位、编辑保真或排版内核。优先级仅用于讨论。

### 阅读与文件切换

| 功能 | ArcMD 源码 | JustMD 可怎样实现 | 成本 |
| --- | --- | --- | --- |
| 优先 · 章节复制与聚焦 | [分支边界](https://github.com/Ciao1019/ArcMD/blob/v1.0.2/internal/editor/mindmap_actions.go#L139-L179) · [复制格式](https://github.com/Ciao1019/ArcMD/blob/v1.0.2/internal/editor/mindmap_actions.go#L739-L775) | 在大纲标题右键提供复制本节源码和子标题列表。直接取内存原文区间，不重排 Markdown。关闭导图也能使用。聚焦时临时只看这一支，退出恢复视图 | 低至中 |
| 优先 · 同目录浏览与悬停预览 | [临时文件树](https://github.com/Ciao1019/ArcMD/blob/v1.0.2/internal/app/external_folder.go#L21-L104) · [文件预览](https://github.com/Ciao1019/ArcMD/blob/v1.0.2/internal/app/preview.go#L27-L59) | 保留原来的选文件夹操作。文件名菜单增加「浏览所在目录」，首次点开才读同级 Markdown，展开再读子目录。悬停后限量读开头，不打开、不加入最近记录、不建全文索引 | 低至中 |
| 目录自然排序 | [文件夹优先](https://github.com/Ciao1019/ArcMD/blob/v1.0.2/internal/app/treedrag.go#L117-L127) · [数字排序](https://github.com/Ciao1019/ArcMD/blob/v1.0.2/internal/document/sort.go#L72-L113) | 文件夹与文件分别按 1、2、10 排序，遇到 2 和 02 再用原名稳定排序。只影响文件树，不改变最近打开顺序 | 低 |
| 本地链接预览 | [Wiki 链接悬停](https://github.com/Ciao1019/ArcMD/blob/v1.0.2/internal/editor/linkpopover.go#L430-L519) | 从本地笔记链接延伸到相对路径和标题锚点。优先读已打开的内存版本，显示目标标题和几行摘要。滚动或 Esc 关闭。缺失时提示，不建文件，不主动访问外网 | 中 |
| 大纲折叠与自动编号 | [折叠](https://github.com/Ciao1019/ArcMD/blob/v1.0.2/internal/editor/outline.go#L627-L694) · [编号](https://github.com/Ciao1019/ArcMD/blob/v1.0.2/internal/editor/heading_numbering.go#L11-L63) | 大纲可只看指定层级。收起时用祖先表示当前章节。可选编号由标题树计算，正文、大纲、导图共用。偏好存在本机，不改标题、链接、搜索或复制文本 | 低至中 |
| 段落书签 | [文件外保存与重定位](https://github.com/Ciao1019/ArcMD/blob/v1.0.2/internal/app/bookmarks.go#L22-L29) · [页边标记](https://github.com/Ciao1019/ArcMD/blob/v1.0.2/internal/editor/bookmarks.go#L21-L25) | 右键标记段落，右侧刻度显示小标记，大纲列出摘要并支持前后跳转。本机记录标题路径、摘句和相邻文本。找不到时保留为失效项，允许重新定位 | 中 |
| 单篇缩放与续读 | [按文档记录](https://github.com/Ciao1019/ArcMD/blob/v1.0.2/internal/app/readingpos.go#L66-L116) · [恢复位置](https://github.com/Ciao1019/ArcMD/blob/v1.0.2/internal/app/readingpos.go#L164-L222) | 扩展现有[阅读位置](../app/native/src/reader.rs)，记正文段落、段内位置和相对字号。全局设置仍是默认，提供恢复全局值。导图缩放单独记忆 | 中 |
| 快开与命令面板 | [结果排序与内容命中](https://github.com/Ciao1019/ArcMD/blob/v1.0.2/internal/app/palette.go#L974-L1056) | 延续[此前快开设想](COMPETITOR_REVIEW.md)，从最近文件、已打开标签、当前文档标题和可用命令中检索。同名展示父目录或标题路径，Esc 返回原焦点。工作区按需参与 | 中 |

### 代码、表格与图片

| 功能 | ArcMD 源码 | JustMD 可怎样实现 | 成本 |
| --- | --- | --- | --- |
| 优先 · 长代码块阅读 | [折叠](https://github.com/Ciao1019/ArcMD/blob/v1.0.2/internal/editor/codecard_test.go#L75-L154) · [换行](https://github.com/Ciao1019/ArcMD/blob/v1.0.2/internal/editor/codewrap.go#L17-L44) · [限高](https://github.com/Ciao1019/ArcMD/blob/v1.0.2/internal/editor/codecard_test.go#L444-L467) · [查找展开](https://github.com/Ciao1019/ArcMD/blob/v1.0.2/internal/editor/codecard_test.go#L339-L359) | 默认展开。悬停时可单独换行、限高或折叠为语言、首行和总行数。查找命中或进入编辑时展开。复制仍取完整代码，导出完整内容，保留 Mermaid 图表入口 | 中 |
| 优先 · 长表格吸顶 | [表头点击与表尾退出测试](https://github.com/Ciao1019/ArcMD/blob/v1.0.2/internal/editor/table_sticky_test.go#L14-L63) | 仅表头滚出、表格仍可见时贴在正文顶部。横向同步滚动，命中映射回原单元格，滚到表尾自然退出。保留单击选格、双击编辑、同格选字和跨格拖选 | 中 |
| 电子表格粘贴 | [内容识别](https://github.com/Ciao1019/ArcMD/blob/v1.0.2/internal/editor/clipboard.go#L350-L375) · [粘贴为表格](https://github.com/Ciao1019/ArcMD/blob/v1.0.2/internal/editor/csvpaste.go#L87-L120) | 正文空段提供「粘贴为 Markdown 表格」，优先用 HTML 表格或制表符数据，避免变成截图。单格按文本，代码区保留原样。表内继续只覆盖已有单元格 | 中 |
| 优先 · 修复失效图片 | [单处预览草稿](https://github.com/Ciao1019/ArcMD/blob/v1.0.2/internal/editor/image_source.go#L15-L61) · [取消与撤销测试](https://github.com/Ciao1019/ArcMD/blob/v1.0.2/internal/editor/image_source_test.go#L46-L129) | 缺图处可复制路径。编辑态选本地文件或试改路径，预览成功再按 Enter 确认，Esc 取消。只改这次引用，不动图片文件。预览不触发自动保存，提交后一步撤销 | 中 |
| 图片右键操作 | [菜单](https://github.com/Ciao1019/ArcMD/blob/v1.0.2/internal/editor/contextmenu.go#L742-L822) · [宿主操作](https://github.com/Ciao1019/ArcMD/blob/v1.0.2/internal/app/imageactions.go#L368-L474) | 在原图和缺图占位上按可用性提供复制图片、复制路径、复制 Markdown、重新加载、另存副本。多处引用共享原图时默认不覆盖 | 低至中 |

### AI 改稿与文字编辑

| 功能 | ArcMD 源码 | JustMD 可怎样实现 | 成本 |
| --- | --- | --- | --- |
| 优先 · 差异导航 | [逐处跳转](https://github.com/Ciao1019/ArcMD/blob/v1.0.2/internal/app/docchanges.go#L703-L734) · [回到对应正文](https://github.com/Ciao1019/ArcMD/blob/v1.0.2/internal/app/docchanges.go#L804-L846) | 扩展[现有对比](../app/native/src/changes.rs)，给差异组附加源区间与章节路径，提供上一处、下一处和回到正文。只在查看详情时计算，可在刻度和导图临时标出变化。大文件被截断时明确写「仅显示部分差异」，不报虚假总数 | 中高 |
| 选区按用途复制 | [多格式剪贴板](https://github.com/Ciao1019/ArcMD/blob/v1.0.2/internal/editor/clipboard.go#L257-L275) · [纯文本测试](https://github.com/Ciao1019/ArcMD/blob/v1.0.2/internal/editor/copyplain_test.go#L69-L109) | 右键复制所选 Markdown 或纯文本，保留现有全文快捷键。整块取原文，部分选区按语法边界处理，避免截断格式符。纯文本表格用制表符分列 | 中 |
| 审阅批注与汇总 | [选区重新定位](https://github.com/Ciao1019/ArcMD/blob/v1.0.2/internal/comments/anchor.go#L197-L251) · [批注筛选](https://github.com/Ciao1019/ArcMD/blob/v1.0.2/internal/app/agentctl_comments.go#L81-L155) | 本机保存选区引文、位置和意见。按章节汇总未解决项供用户一次复制，未定位项单列。只生成文本，由用户决定是否发给 AI | 高 |
| 多段整体转换 | [连续段落成组](https://github.com/Ciao1019/ArcMD/blob/v1.0.2/internal/document/group.go#L8-L95) | 选中多个普通段落后，一次转为同一引用、提示块或代码块。遇到表格或嵌套结构先保留边界。一次命令一次撤销 | 中 |
| 中英文视觉留白 | [显示间距](https://github.com/Ciao1019/ArcMD/blob/v1.0.2/internal/editor/autospace.go#L58-L102) | 作为可选排版设置，在渲染时为汉字与英文、数字交界增加间距，避开行内代码、公式和已有空格。核对选区、点击定位、复制和换行 | 中高 |
| 中文智能断行 | [候选检测](https://github.com/Ciao1019/ArcMD/blob/v1.0.2/internal/textlayout/layout.go#L139-L176) · [编辑段避让](https://github.com/Ciao1019/ArcMD/blob/v1.0.2/internal/editor/virtualize.go#L902-L905) · [标题与正文策略](https://github.com/Ciao1019/ArcMD/blob/v1.0.2/internal/editor/virtualize.go#L1080-L1086) | 可选优化标题行长和正文末行孤字。只处理可见且有必要调整的段落，正在输入的段落延后。先测混排与长文滚动再决定默认值 | 中高 |

批注汇总是 JustMD 的延伸设想。以同一份部署方案为例，读者划选两处并分别写下修改意见，最后一次复制以下内容，无需在文档里插入批注标记。

~~~text
部署方案.md · 2 条待处理意见

数据迁移 / 回滚
原文　错误率超过阈值时停止发布。
意见　请补充阈值、统计窗口和恢复条件。

验收清单
原文　检查数据一致性。
意见　请给出可重复执行的抽样步骤和判定标准。
~~~

### 可共用的性能处理

| 可借鉴的机制 | JustMD 的使用位置 |
| --- | --- |
| [滚动方向预排](https://github.com/Ciao1019/ArcMD/blob/v1.0.2/internal/editor/virtualize.go#L1456-L1492) | 正文和导图都优先绘制可见内容。有余量再处理滚动方向上的少量内容，换方向、跳转或改宽时取消。按实测时间分配工作，不直接套用 ArcMD 的参数 |
| [暂停后台文档](https://github.com/Ciao1019/ArcMD/blob/v1.0.2/internal/app/document.go#L2223-L2249)与[释放绘制缓存](https://github.com/Ciao1019/ArcMD/blob/v1.0.2/internal/editor/layoutcache.go#L26-L48) | 标签离开前台后保留未保存文本、撤销、选区和位置。优先释放可重建的导图位图、离屏富节点和图片缓存 |
| [输入法临时内容](https://github.com/Ciao1019/ArcMD/blob/v1.0.2/internal/editor/buffer.go#L234-L337) | 中文候选变化期间不重建节点、不记撤销、不把未提交字符存入导图或文件。确认后统一更新 |
| [小地图复用分块几何](https://github.com/Ciao1019/ArcMD/blob/v1.0.2/internal/editor/minimap.go#L86-L120) | 可以借用分块位置在现有刻度上画书签和差异，不额外常驻第二条小地图，也不为缩略图重新排整篇文档 |

本次不建议把多空间、全库索引、Git 与同步、内置 AI 服务、综合数据库、白板、知识卡片、后台驻留纳入 JustMD。它们需要长期管理额外数据和进程，与快速打开单篇 Markdown 的目标关联较弱。原有单文档、可选多标签、按需扩展和文件保护规则继续作为比较基准。

## 讨论重点

1. **图的内容。** 建议用「正文结构」作为打开导图后的初始视图，保留一键「仅看标题」。优先确认段落和列表的展示密度，尤其是几乎没有标题的 AI 文档。
2. **双向修改已确认。** 正文编辑更新导图，导图编辑可写回正文。先验证节点改名、跨模式撤销和重做，再扩展到增删、重排和层级调整。详见[双向思维导图开发计划](MINDMAP_DEVELOPMENT_PLAN.md)。
3. **打开方式。** 建议默认手动展开，按文档选择是否自动恢复。实测恢复分栏影响正文可读时间或首次滚动时，优先保留手动入口。

以上为产品讨论材料。尚未修改现有应用、原型、开发任务或默认行为。
