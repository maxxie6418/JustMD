# JustMD 跨平台极速架构设计文档

> **核心目标**：
> 1. **模块高度解耦**：各功能域边界清晰，支持后续独立替换、裁剪与迭代优化。
> 2. **多平台支持**：一期覆盖 **Windows 10/11 & macOS（Apple Silicon / Intel）** 桌面端；预留移动端（**iOS / iPadOS / Android**）统一内核共享层。
> 3. **极致性能红线**：软件冷启动 `< 300ms`、打开 `10MB / 10万行` 超长 Markdown `< 100ms`、大纲切换与滚动恒定 `60/120fps`、增量自动保存 `< 15ms`、导出无阻塞。

---

## 1. 技术栈选型总览

| 层级 | 桌面端（Windows / macOS） | 未来移动端（iOS / Android） | 选型理由 |
| --- | --- | --- | --- |
| **系统壳 & 原生 I/O** | **Tauri 2（Rust Core）** | **Tauri 2 Mobile** 或共用同一 Rust 核心静态库（UniFFI） | 包体 `< 10MB`（无 Chromium 打包负担），Windows 用 WebView2、macOS 用 WKWebView，冷启动毫秒级 |
| **文档内核** | **Rust Core（Rope + 增量 AST 索引）** | 同一 Rust Core + 原生/轻量 Web 编辑桥 | 统一维护文档内容、索引及保存 |
| **即时编辑引擎** | **ProseMirror**，由 JustMD 管理分块视口 | 结合移动端交互另行选型 | 按需渲染可编辑的文档块 |
| **UI 视图层** | **TypeScript + Vanilla / 极轻量响应式 Signal（SolidJS 或 Preact Signals）** + **CSS Variables Token 层** | 共享 State/Tokens，移动端独立手势适配外壳 | 零多余运行时、无虚拟 DOM diff 巨型文档树开销 |
| **源码视图引擎** | **CodeMirror 6**（自带精确视口行虚拟化） | 移动端轻量化只读/源码编辑 | 轻松承载百万字符级 `.md` 源码高亮与查找替换 |

---

## 2. 总体分层与解耦模块化架构

所有功能严格按「原生系统层 → Rust Core 核心服务层 → 前端状态与内核协调层 → 独立 UI 插件模块」四层隔离，模块间仅通过强类型事件总线 / Command 接口通信：

```text
+-------------------------------------------------------------------+
|  4. UI Manifest / Shell Modules (按需挂载，可单独开关与重构)         |
|  [WindowChrome] [SidebarTree] [OutlineRail] [DockBar] [StyleModal] |
|  [StatusCapsule] [FocusOverlay] [NotionTableView] [SourceView]    |
+-------------------------------------------------------------------+
|  3. Editor Core & Virtualization (前端协调核心)                    |
|  - DocumentSession Store (Signal 状态中心，零全局重渲染)           |
|  - Viewport Block Virtualizer (视口外文档块按高度占位卸载 DOM)      |
|  - CSS Variable Theme & Style Token Injector                      |
+-------------------------------------------------------------------+
|  2. Rust Core Shared Library (跨 Win / macOS / Mobile 共享)        |
|  - Rope Text Buffer & Incremental Line/Heading Index (极速行索引)  |
|  - Streaming Markdown + Frontmatter Scanner (只扫描可见区与标题骨架) |
|  - Atomic File Writer & Async Exporter (mmap/异步流式保存导出)     |
|  - Workspace File Watcher (目录 tree 增量监听，只扫 .md/.markdown)   |
+-------------------------------------------------------------------+
|  1. OS Native Bridge (Windows / macOS / Mobile 平台适配器)          |
|  - Win32 无边框标题栏/DWM磨砂  |  macOS TrafficLight/Vibrancy       |
+-------------------------------------------------------------------+
```

---

## 3. 核心模块职责与可演进设计

为方便后续对任意单个功能做优化或重写，每个核心模块强制遵循 **「单向数据流 + 独立销毁句柄 + 无跨模块 DOM 强耦合」**：

| 模块名 | 核心职责 | 后续优化/调整插槽 |
| --- | --- | --- |
| `WindowChromeModule` | 无边框集成标题栏、菜单触发、右上角静默保存/冲突态、专注开关；Focus 模式下接管顶边悬停覆盖动画 | 未来可按 Win11 Snap Layout / macOS 红绿灯靠左做平台差异化布局而不影响画布 |
| `StatusCapsule` | 在字数右侧展示提示。可交互提示占底部，仅提示列表在上方堆叠。每条仅提示独立计时，悬停或聚焦时暂停，并遵循设置中持久化的保留偏好。可交互提示按文档会话的待处理状态显示 | 重要程度与展示时长分开管理。源文件提示与详情从同一会话读取冲突状态和本地编辑状态，使用相同级别的色点 |
| `WorkspaceTreeModule` | 目录树虚拟列表、`.md` 过滤、拖拽改宽（`180–460px`）并发布 `leftInset` 布局信号；转发外部变更事件（绝不静默重载） | 后续可插拔接入全文搜索索引（Tantivy / ripgrep）、Git 状态微标或标签视图 |
| `CanvasLayoutEngine` | 统一计算安全阅读宽度 `availWidth`、纸张连续边框开关、正文边线拖宽（节流至 `rAF`） | 移动端可直接输出 `availWidth = 100vw` 并关闭边线拖拽手柄 |
| `OutlineWhisperModule` | 订阅 Rust Core 返回的轻量 Heading 索引列表，渲染零感磁吸轨、单显气泡、按住拖拽跳转 | 因仅依赖 `{id, level, text, byteOffset}` 轻量索引，百级章节也能瞬间渲染，不依赖 DOM 测量 |
| `WysiwygVirtualEditor` | 分块虚拟化的 ProseMirror / Block 编辑器，负责实时 WYSIWYG 编辑、语法提示 gutter | 后续可独立替换段落/公式/图表 NodeView，无需改框架 |
| `SourceEditorModule` | 接管源码 `.md` 展示与编辑，基于 CodeMirror 6 视口按需渲染与高亮，支持在阅读画布内连续滚动和自动折行 | 后续可增强 Vim 键位、大文件正则查找替换 |
| `TableSchemaExtension` | 解析/序列化头部 YAML `litemark_tables`，提供轻弹窗列属性配置、单元格标签/日期/URL 交互与行/列拖拽调序 | 可作为独立插件挂载。表格功能范围的调整见第 6 节 |
| `ThemeStyleManager` | 维护基础配色 Token 与 `customStyles` 叠加 CSS 变量（草稿预览隔离 → 保存提交 → 持久化 JSON） | 样式规则纯 CSS 变量注入，切换主题与改字号/透明度复杂度均为 `O(1)`，不触发 AST 重解析 |
| `FocusController` | 控制专注态切换、右上角分裂胶囊、允许的底部 Dock / 胶囊 / 大纲组件白名单及顶边覆层唤出 | 可独立拓展专注计时器、打字机居中滚动等可选能力 |

### 3.1 编辑引擎选型与一期范围

桌面一期采用 **CodeMirror 6** 实现源码编辑，采用 **ProseMirror** 实现即时编辑。各自在对应的编辑模块内接入，两种视图共用同一份 Markdown、文档版本与保存流程。

一期优先完成源码与即时编辑切换、表格操作及 Markdown 写回。统一编辑器适配层暂缓，待编辑主流程成形后，再结合实际的应用扩展和引擎替换需求评估。

### 3.2 离线 HTML 阅读

HTML 与 Markdown 共用文件选择、工作区和标签，HTML 只保存路径和会话标识。Windows 阅读器按需创建独立 WebView2 配置，应用命令仅由主视图接收。原生请求回调仅提供所选 HTML 及其目录下的受支持静态资源，拒绝网络路径、重解析点和需召回的文件。

HTML 响应带沙箱和内容安全策略。原生层还拦截外部导航、其他资源请求和下载，并禁用浏览器的网络直连。离线拦截初始化失败或平台缺少该实现时，页面停止在未加载状态。

---

## 4. 平台支持策略（Windows / macOS / 未来移动端）

### 4.1 桌面端首发：Windows & macOS
- **文件系统与编码**：统一基于 Rust `tokio::fs` + 原生内存映射（`memmap2` 只读打开大文件），支持 CRLF/LF 自动保留、UTF-8 BOM 透明处理、原子写（写 `.tmp` 后 `rename` 防断电损坏）。
- **平台界面细节差异化（由 `PlatformAdapter` 注入）**：
  - **Windows 10/11**：右侧集成原生风格 `─ □ ✕` 按钮；支持 Win32 无边框拖拽与 Windows 11 贴靠布局（Snap Layouts）；可选 Acrylic/Mica 轻底衬。
  - **macOS**：将原生红绿灯置入顶部标题栏最左侧，隐藏右侧 Win 窗控按钮；文本菜单保留顶栏与 macOS 原生顶部菜单栏双绑定；快捷键自动映射 `Cmd` 与 `Ctrl`。
- **渲染一致性**：Windows WebView2 (Chromium) 与 macOS WKWebView (WebKit) 在 `color-mix()`、`backdrop-filter`、`content-visibility` 均有良好现代支持；所有布局避免依赖浏览器特有滚动条宽度，统一使用精细自定义/覆盖式滚动轨。

### 4.2 未来移动端演进（iOS / iPadOS / Android）
- **逻辑 100% 复用**：Rust Core（Rope 缓冲、Heading 大纲索引、增量解析、YAML 表格序列化、Exporter）直接编译为 `aarch64-apple-ios` 与 `aarch64-linux-android` 静态库。
- **自适应界面协议（Responsive Shell Profile）**：
  - `Viewport < 768px` 时自动切换至移动端外壳：左侧文档树变为全屏滑出抽屉；底部工具 Dock 自动悬浮贴合虚拟键盘上方工具条；右侧磁吸刻度轨改为触摸友好型侧缘速滑手柄；表格进入横向弹性滚动并放大手势热区。

---

## 5. 极致性能架构设计（启动 / 打开超长文 / 保存 / 导出）

针对 **「打开快、超长文本快、保存导出快」** 的三大核心性能指标，设计以下硬性工程链路：

### 5.1 毫秒级冷启动（目标 `< 300ms`）
1. **零重量级前端框架 & 零运行时 CSS 编译器**：生产构建使用预编译原生 CSS（不使用运行时 Tailwind JS），静态资源打包进二进制内存直接协议响应。
2. **延迟激活非首屏模块**：启动首屏仅初始化「窗口外壳 + 当前可见区约 1.5 屏文档渲染」；设置浮层、样式编辑弹窗与表格浮层按需加载。Mermaid 首屏渲染方案见第 6 节。
3. **启动直开窗口**：优先恢复上一次文件视口快照或直接读入单文件首屏块，目录树扫描放在后台异步线程流式推送，不阻塞首屏文字绘制。

### 5.2 超长文本（10MB / 5万行+）瞬开与 60fps 滚动
> **关键瓶颈**：如果一次性把 5 万行 Markdown 解析成完整 DOM 树放进页面，任何浏览器/WebView 都会瞬间消耗数百 MB 内存并阻塞主线程数秒。

1. **Rust Side 字节流预扫描与分块（Chunked Block Index）**：
   - 文件打开时用 `mmap` + 多线程/SIMD 字节扫描换行符与区块边界（空行、围栏代码块、标题），`< 20ms` 内建成全文件 **Block 字节偏移索引 + Heading 大纲索引**。
   - **首屏优先原则**：只把当前阅读偏移量上下 `±4000px` 对应的数十个 Block 解析成轻 JSON 发送给前端立即上屏；其余文档以精确估算高度的轻量骨架/空间区间存在。
2. **DOM 视口虚拟化（Windowed Rendering）**：
   - **即时编辑 & 预览视图**：严格仅保留当前视口及上下缓冲区（约 `2~3 屏`，通常 `< 80` 个 DOM 节点）的真实 DOM；滚出视口的块自动回收 DOM 并用精确缓存高度的 Spacer 占位。
   - **源码模式（`CodeMirror 6`）**。使用虚拟视口渲染可见区域附近的文本行。用户在同一阅读画布内连续滚动，浏览和编辑完整源码，长行随正文宽度自动折行。
3. **CSS 渲染隔离**：每个渲染 Block 启用 `contain: layout style;`（不可见区域用 `content-visibility: auto` 辅助），避免在长文档中修改某一行或拖动大纲时引发全页重排（Reflow）。

### 5.3 极速保存、外部冲突安全保护与导出
1. **零全量重构的自动保存与外部变更安全闸（`< 15ms`）**：
   - 前端编辑只通过细粒度 Transaction Patch 发送「变更块范围与内容」给 Rust Core 的 **Rope 数据结构**（`O(log N)` 插入/删除，而非 `O(N)` 拼接 10MB 字符串）。
   - **基线指纹与自写过滤**：打开和每次由本应用落盘完成时记录 `(mtime, blake3_hash)` 基线，写盘瞬间打标过滤本进程触发的 File Watcher 回声事件，避免误报。
   - **外部变更与自动保存**。当 `Workspace File Watcher` 检测到当前文件的磁盘指纹被外部应用改动时，Rust Core 将该文档会话置为 `diskState = 'diverged'`，通知前端展示可交互提示。编辑器保留当前正文，后台自动覆盖暂停，直到冲突解决。冲突与提示是否已忽略均按文档会话维护，切换文档时读取对应会话的状态。
   - **双阶段交互决策链路**：
     - **更新提示**提供三个操作。`更新` 重读源文件以更新正文显示和大纲，有未保存修改时先确认。`忽略` 收起提示并维持 `diverged`。`查看详情` 展示两版差异，查看与关闭详情都保留待处理状态。
     - **对比窗口**复用默认弹窗。打开时获取当前源文件的最新快照，与编辑缓冲生成差异片段及上下文，覆盖视口外的改动。源码模式显示 Markdown 源文，预览和即时编辑模式显示对应的可读内容。
     - **窗口内刷新**。文档会话保留最新外部版本，窗口记录正在展示的版本标识。展示版本落后时，在窗口内提示「刷新对比」。中间版本合并到最新版本，刷新保留现有的查看或保存确认模式，以及当前编辑缓冲。更新、抛弃当前或覆盖以已确认的最新版本为目标，覆盖前复核磁盘版本。
     - **保存冲突三选一**。只要 `diskState === 'diverged'`（含已选择「忽略」），显式保存时仍需选择 `抛弃当前（载入源文件版本）`、`覆盖更新（原子写盘并刷新基线）` 或 `另存为（新文件）`。
     - **另存为**将当前编辑内容写入副本。成功后继续使用原文档会话和原文件路径，保留原文件的 `diverged` 状态和自动覆盖暂停状态。文档绑定随用户主动切换文件而变更。
   - **无冲突正常落盘**：仅当 `diskState === 'in_sync'` 时，后台停顿防抖（约 300ms）通过异步队列 + 临时文件原子替换（`write temp -> fsync(可选配置) -> rename`）写入磁盘，主线程零卡顿。
2. **超快导出引擎（PDF / HTML / 纯净 .md）**：
   - **纯标准 `.md` 导出**：直接由内存 Rope 按块流式写出（或剥离头部扩展 YAML 块写出），零 DOM 依赖，10MB 文件 `< 30ms` 完成。
   - **HTML 导出**：在 Rust 独立线程池中直接用高速原生解析器（`pulldown-cmark` / `comrak` + 并行块渲染）流式写入 HTML 文件，不占 UI 线程。
   - **PDF 导出**：借助桌面端系统原生无头打印管线（Windows WebView2 `PrintToPdf` / macOS `WKWebView PDF`），仅在用户触发导出时挂载脱离主视口的轻量打印容器分批渲染输出。

---

## 6. 性能清理清单（逐项确认）

下表记录候选方案和已确认的决定。涉及功能、交互、视觉效果或现有实现的移除、降级、替换与范围裁减，须逐项取得项目负责人的明确确认后方可执行。执行范围以该项确认的内容为准。

| 涉及项 | 潜在性能或复杂度问题 | 候选方案或已确认决定 | 确认状态 |
| --- | --- | --- | --- |
| **大面积实时毛玻璃（`backdrop-filter: blur()`）** | Windows WebView2 和部分低功耗 GPU 在滚动长文时，叠加实时模糊浮层可能掉帧并增加功耗 | 默认使用轻量视觉样式。毛玻璃保留为设置中的可选视觉效果，默认关闭 | 已确认 |
| **源码 `<textarea>` 全文撑高** | `scrollHeight` 全文撑高在 5,000 行以上输入时可能引发布局抖动与纹理内存增长 | 正式源码模式采用 CodeMirror 6 的虚拟视口，支持同一画布内连续滚动、自动折行和全文编辑 | 已确认 |
| **全量 Mermaid 同步首屏渲染** | 单篇文档含 20+ 个复杂流程图时，同步渲染可能增加首屏耗时 | 评估进入视口后再渲染（`IntersectionObserver`），并在源码未变更时复用 SVG 缓存 | 待确认 |
| **正文字体透明合成（`color-mix` 叠加大量半透明）** | 大量元素使用 alpha 混合可能增加 GPU 合成开销 | 评估将正文和标题的主题色预计算为 HEX 色值并注入 CSS 变量，在确需混色时计算一次 | 待确认 |
| **表格功能范围与公式引擎** | 公式联动、筛选多视图和跨表引用会增加编辑器复杂度和 Markdown 元数据负担 | 讨论是否将首期范围限定为现有列属性（文本、单选、多选、日期、链接）、行列拖拽与单表列排序，以及是否延后跨表引用和复杂公式 | 待确认 |
| **Prototype Console（原型控制台）** | 用于原型阶段切换和测试多种界面状态 | 讨论发布包是否移除原型控制台，以及对应开关是否由顶部栏、左上角菜单和设置面板承接 | 待确认 |

---

## 7. 项目目录

- `docs/` 存放产品功能清单、架构设计、界面原型和视觉规范。
- `app/` 是应用工程入口，前端、Tauri/Rust 源码及构建配置统一放在此目录下。
- `release/` 存放供发布或交付的打包产物，例如安装包和压缩包。

### 7.1 代码结构树

桌面一期采用以下代码结构。开发与打包从 `app/` 进入，交付包集中到仓库根目录的 `release/`。

```text
justmd/
├── docs/                              # 产品需求、架构、原型与视觉规范
├── app/                               # 开发与构建入口
│   ├── package.json                   # 前端依赖与开发、构建、打包命令
│   ├── tsconfig.json                  # TypeScript 配置
│   ├── index.html                     # 前端页面入口
│   ├── src/                           # TypeScript 前端
│   │   ├── main.ts                    # 应用初始化与模块装配
│   │   ├── shell/                     # 标题栏、文件与视图菜单、窗口控制
│   │   ├── bridge/                    # 类型化的 Tauri 命令与事件
│   │   ├── editor/
│   │   │   ├── session/               # 活动文档、视图状态、编辑补丁与冲突处理
│   │   │   ├── viewport/              # 分块虚拟化、滚动与定位
│   │   │   ├── preview/               # 只读预览
│   │   │   ├── wysiwyg/               # ProseMirror 即时编辑
│   │   │   ├── source/                # CodeMirror 6 源码编辑
│   │   │   └── blocks/                # 预览与即时编辑共用的块级功能
│   │   │       ├── tables/            # 表格属性、行列拖拽与手动列宽
│   │   │       ├── code/              # 代码高亮与复制
│   │   │       └── mermaid/           # 流程图展示与编辑
│   │   ├── features/
│   │   │   ├── workspace/             # 打开文件或目录、文档树与筛选
│   │   │   ├── canvas/                # 阅读宽度、侧栏避让与连续纸张
│   │   │   ├── outline/               # 大纲、刻度轨与章节跳转
│   │   │   ├── editor-dock/           # 编辑工具栏
│   │   │   ├── focus/                 # 专注模式与顶部覆层
│   │   │   ├── status/                # 字数与阅读时间、仅提示与可交互提示
│   │   │   └── settings/              # 偏好设置与自定义样式草稿
│   │   └── styles/                    # CSS 变量、主题与排版
│   ├── src-tauri/                     # Tauri 桌面壳
│   │   ├── Cargo.toml
│   │   ├── build.rs
│   │   ├── tauri.conf.json
│   │   ├── capabilities/              # 窗口与原生调用权限配置
│   │   ├── icons/                     # 应用和安装包图标
│   │   └── src/
│   │       ├── main.rs                # 桌面程序入口
│   │       ├── lib.rs                 # 壳层初始化与命令注册
│   │       ├── commands/              # 将前端请求转给文档内核或平台适配
│   │       ├── preferences.rs         # 本地偏好与已应用样式的持久化
│   │       └── platform/              # Windows/macOS 窗口、原生菜单与 PDF 输出
│   ├── crates/
│   │   └── justmd-core/               # 独立 Rust 文档内核
│   │       ├── Cargo.toml
│   │       └── src/
│   │           ├── lib.rs             # 文档内核对外接口
│   │           ├── document/          # Rope、增量编辑、块与标题索引
│   │           ├── markdown/          # 按块解析、GFM 与 litemark_tables（含列宽）
│   │           ├── workspace/         # Markdown 文件扫描与变更监听
│   │           ├── storage/           # 文件读取、编码与换行保留、冲突检查与原子保存
│   │           └── export/            # Markdown 与 HTML 导出
│   └── scripts/                       # 打包入口与平台产物归集
└── release/                           # 对外交付的安装包和压缩包
```

- **文档与编辑**。Rust 内核统一维护正文和索引。前端的预览、即时编辑和源码模式共用文档会话，通过 Tauri 提交编辑补丁并按需读取内容。
- **原生能力**。窗口、系统菜单和 PDF 输出由 Tauri 层适配 Windows 与 macOS。`justmd-core` 保持独立，供未来移动端复用。
- **构建与发布**。前端静态资源和 Rust 编译中间产物留在 `app/` 内。打包脚本将最终交付文件归集到 `release/`。

入口布局参考 [Tauri 2 项目结构](https://v2.tauri.app/zh-cn/start/project-structure/)。
