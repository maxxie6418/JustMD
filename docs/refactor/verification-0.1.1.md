# JustMD 原生预览 0.1.1 验证记录

2026-12-29 从 `origin/dev` 的 `ef74028` 接续，代码提交 `b69f5ca0f2c83fd88934164ab05f23d80d4130cb`。按[十一步路线](../../REFACTOR_ROADMAP.md)核对，任务状态见[重构总纲](README.md)。本次交付为独立预览。正式版 0.7.11、默认应用和用户数据仍沿用原入口。

**结论**　Windows x64 可运行并试用。尚缺跨平台设备验收、完整的视口排版及扩展兼容验证，不切换默认编辑核心，不做安装升级或签名发布。

## 运行与回归

本机为 Windows 11 专业版 10.0.26200 x64，i7-13700KF，24 个逻辑处理器，96 GiB 内存。Rust 和 Cargo 1.99.1，Node 26.13.0。MSVC 优化构建 `app/target/release/justmd-native-windows.exe` 为 3,378,176 字节，SHA-256 为 `AF81FAF35E03C4EE79ED1A60B43EB7D1152D1317DC747F81EFDDED0D70253589`。

在 `app` 执行以下命令。界面截图、打印、耐久和导出样本为独立测试，有窗口、虚拟打印机或时间要求。样本使用临时目录，最近记录、恢复目录及预览设置的写入隔离。

```powershell
cargo build --release --locked -p justmd-native --bin justmd-native-windows
cargo test --locked --workspace -- --test-threads=1
cargo clippy --locked -p justmd-core -p justmd-native --all-targets -- -D warnings
cargo test --locked -p justmd-native --bin justmd-native-windows capture_native_window -- --ignored --test-threads=1 --nocapture
cargo test --locked -p justmd-native --bin justmd-native-windows export::print_sample -- --ignored --nocapture
cargo test --locked -p justmd-native --lib export_advanced_sample -- --ignored --nocapture
cargo test --release --locked -p justmd-native --bin justmd-native-windows host::lifecycle:: -- --ignored --test-threads=1 --nocapture
npm run build:frontend
npm run build:android-frontend
node scripts/check-mobile-reader.mjs
node scripts/rehearse-migration.mjs
```

Rust 工作区常规测试通过 164 项（5 + 8 + 20 + 90 + 41），另行运行 8 项按需测试通过。共享核心和原生预览 Clippy 严格检查通过。两个前端构建通过。旧桌面前端仍有大于 500 kB 的模块提示。移动端浏览器检查使用 Playwright 和系统 Edge，浏览器位置可由 `JUSTMD_TEST_BROWSER` 指定。

## 路线对照

| 步骤 | 已接入及验证 | 仍需核对 |
| --- | --- | --- |
| 1 编辑基础 | [共享命令](../../app/native/src/commands.rs)处理 UTF-16 选区、跨行、嵌套、空选区、标题、引用、待办、续写、缩进与插入。Windows 用真实按钮和快捷键检查选区、工具栏三态、跨模式历史及样式不进入撤销栈。 | Mac 实窗、中文候选框、读屏与全部快捷键焦点顺序。 |
| 2 即时编辑 | 文末点击延后插入换行，已有链接和引用定义定位，插图和粘贴、代码语言、常见语法着色。Windows 用真实 GDI 位图和临时文件回归。 | 未命名草稿需先保存再插图。跨应用剪贴板、外部图片与复杂代码高亮仍需验收。 |
| 3 普通表格 | [共享表格事务](../../app/native/src/table_edit.rs)覆盖定位、转义、中文、Tab、Enter、Esc、矩形粘贴、增删行列和表外原文。Windows 隐藏控件验证双击编辑和跨表粘贴到边界。 | 与原型逐像素对照。Mac 编辑选区仍由 TextKit 连续字符承载，复制按矩形执行。 |
| 4 交互表格 | 列类型与宽度、标签搜索与新建、日期、网址、拖行列、配置与正文一起撤销。Windows 验证拖动列、重做、日历清空、关闭扩展后普通表格可用。独立查看器横滚、筛选、三态排序，退出后源文件逐字节不变。 | 窄格长文字、悬停与缩放的实机对照。Mac 使用原生附表选择标签和日期，独立面板横向滚动。 |
| 5 高级内容 | 简单 YAML 字段与标签修改，复杂值回源码。Windows 原生弹窗确认与取消通过。目录、脚注多次引用和回跳、重复标题、可选双链与简单高亮均验证。 | 完整 Obsidian 嵌入、注释、块引用及全方言图表尚未对齐。内嵌 HTML 仍以安全文本为主。 |
| 6 桌面界面 | Windows 已接树、筛选、标签、大纲、主题浮窗、设置与关于。首页范例不加入最近记录。字号、行距、中英文字体、段距和透明度可调整。 | Windows 采用系统菜单与本机字体。尚需核对原型的纸张、浮层、手柄、键盘与辅助功能，以及自定义样式和离线字体。 |
| 7 导出 | [HTML](../../app/native/src/export.rs)和 [Windows PDF](../../app/native/windows/host/export.rs)对独立副本和复杂文档做了实际导出，见下文。 | Mac 打印、嵌套格式、超长混排和多种驱动仍需复验。 |
| 8 桌面系统 | Windows 监听父目录变化，覆盖替换、删除和恢复，激活后核对版本。保存有效窗口边界与最大化状态。记录最近 32 个无修改文档的锚点和编辑偏好。 | 跨屏、高 DPI、休眠唤醒、Finder、实际文件关联和升级回退。 |
| 9 启动和长文 | Windows 对适合的长文先展示同一磁盘快照的只读开头。独立段落即时样式可局部重算，对照完整解析。长文结果见下文。 | 原生仍有 16 MiB 限制。完整视口排版、后台标签回收、跨块增量与 100 MiB 目标尚未完成。 |
| 10 移动只读 | [移动核心](../../app/crates/justmd-core/src/mobile.rs)供 Android、iOS 和分享扩展使用。支持 Markdown 和 TXT，按块传递，查找按需建立 256 条高亮范围。 | Android、iOS 的系统授权、真机分享、低内存重建、触摸选区和后台重进。 |
| 11 发布评估 | 完成 Windows 局部耐久回归和[隔离迁移及回退演练](migration-rehearsal.md)，覆盖中断、重试、损坏数据与字节核对。 | 四端候选构建、真实安装升级、更新签名、许可清单及发布决策。 |

## 文件与历史保护

- [北岛观测笔记](../../app/native/examples/instant.md)临时副本带 UTF-8 BOM 和 CRLF。选中「旧码头」加粗，切源码撤销，回即时重做，保存并重开。原文其余字节与换行保持一致。另有 LF、混合换行、中文、emoji、组合字符和隐藏地址测试。
- 只读文件保存失败后内容保留。外部改写触发冲突，另存为新副本后原件和会话绑定不变，再次保存仍检测冲突。首段显示阶段没有编辑控件、可用写入基线或恢复租约。
- 修复未命名草稿的副本操作误走首次保存。测试覆盖取消、同名拒绝、成功导出、原草稿仍未命名且有修改、随后首次保存、撤销及自动保存。副本在后续步骤保持原字节。
- 修复 RichEdit 全选包含末尾虚拟段落符、主题排版写入撤销历史、待办符号与相邻中文排版干扰。以实际控件和窗口像素检查 960、1024、1280、1296、1360 五种宽度。IME 通过合成消息测试，未验证物理输入法候选窗。

## Windows 界面与导出

[宽窗编辑](evidence-0.1.1/wide.png) · [窄窗编辑](evidence-0.1.1/narrow.png) · [阅读](evidence-0.1.1/reading.png) · [主题](evidence-0.1.1/style.png) · [首页范例](evidence-0.1.1/home-style.png) · [窄窗范例](evidence-0.1.1/home-narrow.png)

截图来自真实窗口的同步 PrintWindow，标题栏外观可能与桌面合成后的窗口不同。连续 20 轮视图、树和工具栏切换前后，GDI / USER 计数同为 57 / 133。

- [高级样本](../../app/native/examples/advanced.md)导出 HTML 后，在阻断外部域名解析的 Chrome 中分别以 [1060](evidence-0.1.1/offline-1060.png) 和 [540](evidence-0.1.1/offline-540.png) 宽度打开，检查表格换行、MathML 和静态 SVG。仅支持的语法生成图形。不执行作者脚本，无法解析的图表保留源码。
- Windows 使用 Microsoft Print to PDF，图表复用原生绘制指令，本地独立图片按需使用 WIC。高级样本的[第 1 页](evidence-0.1.1/advanced-1.png)检查五列表格、行内及块公式、中文流程图，[第 2 页](evidence-0.1.1/advanced-2.png)检查时序图和链接文字。初次导出末列被裁，调整为按打印宽度排表，复查五列完整。
- 北岛样本重复四次导出两页，提取文本每页两处「旧码头」。100 行长表导出四页，表头每页一次，100 个编号逐个检查无缺失或重复，最后一段、嵌入图片和缺图说明均保留。输出拒绝覆盖原件或已存在的副本。打印仍为同步操作，复杂文件可能短时占用界面线程。

## Windows 性能与耐久

[20 轮原始样本](evidence-0.1.1/progressive.csv)来自优化构建的独立测试进程。每轮依次打开三个临时中文文件。计时从已创建隐藏窗口发起打开开始，记录首段控件就绪和全文接管，包含异步读取及原生控件准备。没有清空系统文件缓存，不含进程创建、桌面合成或首次可滚动测量。按每组第 19 个顺序统计量计算 P95。

| 样本字节 | 首段中位数 | 首段 P95 | 全文中位数 | 全文 P95 |
| ---: | ---: | ---: | ---: | ---: |
| 102,908 | 18.38 ms | 22.72 ms | 55.60 ms | 71.08 ms |
| 1,049,672 | 14.24 ms | 17.13 ms | 142.05 ms | 158.90 ms |
| 10,486,100 | 24.73 ms | 26.82 ms | 1,205.80 ms | 1,231.70 ms |

10 MiB 样本的早期实测曾达 8.33 秒。连续普通中文段落合并同样式操作后完成以上 20 轮。在另一轮耐久套件内全文仍耗时 2.56 秒。引用、表格、围栏、HTML 等可能依赖后文的开头保留完整解析。100 MiB 测试仅验证拒绝超限文件，未通过性能目标。

[耐久原始输出](evidence-0.1.1/endurance.txt)中，重复开关 1,000 次用时 26.10 秒，每 100 次取样进程句柄 / GDI / USER 均为 213 / 34 / 79。打开 100 个标签及回到单标签后均为 213 / 35 / 83。100 个独立隐藏测试进程全部退出，包含启动、读取和退出在内的总时长中位数 153 ms，P95 为 207 ms。隐藏窗口静置 60 秒占单逻辑处理器约 0.026%，消息等待唤醒 113 次，绘制消息 0 次。未验证可见窗口静置、稳定内存、文件缓存冷启动、真实键入与滚动帧率。

## 平台交接

- **macOS**　[AppKit 回归](../../app/native/macos/check.m)已扩展。Windows 临时兼容构建验证 Mac Rust 桥接 5 项，完成 Objective-C 语法和 45 个 C/Rust 接口核对。本轮没有 macOS SDK，须在 Mac 的 `app` 目录运行 `sh native/macos/build.sh --check`，重点复核表格手势、跨模式撤销、续读与实际打印。
- **Android**　共享壳浏览器模拟覆盖分块边界、20 万命中、首尾跳转、取消、目录、进度及过期会话释放。本机未安装 Android SDK、JDK 或连接测试设备。前端构建结果不包含 APK 和系统授权验证。
- **iOS**　[独立工程与复验入口](../../app/ios/README.md)包含主应用与分享扩展。Rust 静态库可移植测试、5 个接口核对、工程和 plist 解析、390 × 844 消息模拟通过。未在 Xcode 编译、签名或运行。扩展与主应用进度隔离，同名且同字节副本共用各自容器内的进度。移动端分块完成后仍保留全文 DOM，低内存恢复需继续验证。
- **回退**　可直接停止独立预览并使用原版。已主动保存的 Markdown 修改会保留。不要删除尚未手动保存的恢复副本。未修改正式配置、安装入口和线上更新渠道。
