# JustMD 原生预览 0.1.2 · Windows 验收

2026-12-29，Windows 11 专业版 10.0.26200 x64，96 DPI。版本号属于独立原生预览。保留正式版 0.7.11、原文件关联和已有用户配置。本次没有升级安装、签名、发布或修改原型。

[重构任务包与状态](README.md) · [原型 001–077 逐项对照](prototype-audit-0.1.2.md) · [表格、图文及导出](windows-objects-0.1.2.md) · [运行方式和快捷键](../../app/native/README.md)

## 同文档对照

用[项目发布计划](../../app/native/examples/release.md)在 1000 × 700 的窗口对照。正文左边界均为 168 px，标题首行顶边约为 84 和 85 px，表头下边线约为 298 和 297 px。左下角均显示 297 字。原版截图早于原型 036、037，原生端采用当前的 15 px 正文、1.68 行高、16 px 段距和引用标记。小字号字重、混排字距、滚动条显示时机和系统菜单仍有差异。

| 原版截图 | 原生预览实窗 |
| --- | --- |
| ![原版](../screenshots/theme-light.png) | ![原生预览](evidence-0.1.2/release.png) |

### 窗口截图

| 范围 | 取样 |
| --- | --- |
| 首页与顶栏 | [首页](evidence-0.1.2/home.png) · [窄首页](evidence-0.1.2/home-narrow.png) · [关于](evidence-0.1.2/about.png) · [字体许可](evidence-0.1.2/about-fonts.png) · [模拟更新](evidence-0.1.2/about-update.png) · [窄窗更新](evidence-0.1.2/about-update-narrow.png) |
| 阅读与编辑 | [阅读](evidence-0.1.2/reading.png) · [即时编辑](evidence-0.1.2/instant.png) · [查找](evidence-0.1.2/find.png) · [文档状态](evidence-0.1.2/status.png) · [表情](evidence-0.1.2/emoji.png) · [斜杠插入](evidence-0.1.2/slash.png) · [标题筛选](evidence-0.1.2/slash-headings.png) |
| 选区与宽度 | [预览](evidence-0.1.2/selection.png) · [即时](evidence-0.1.2/selection-instant.png) · [源码](evidence-0.1.2/selection-raw.png) · [左边缘](evidence-0.1.2/width-left.png) · [右边缘](evidence-0.1.2/width-right.png) · [宽窗](evidence-0.1.2/wide.png) · [窄窗](evidence-0.1.2/narrow.png) · [390 px 桌面窗口](evidence-0.1.2/mobile-width.png) |
| 版式 | [首页只读样例](evidence-0.1.2/home-style.png) · [主题面板](evidence-0.1.2/style.png) · [暖色](evidence-0.1.2/warm-style.png) · [深色](evidence-0.1.2/dark.png) · [自定义](evidence-0.1.2/custom.png) · [宽窗自定义](evidence-0.1.2/custom-wide.png) · [纸张](evidence-0.1.2/paper.png) · [空白纸张](evidence-0.1.2/empty-paper.png) · [专注](evidence-0.1.2/focus-paper.png) |
| 文字 | [六级标题](evidence-0.1.2/headings-full.png) · [纸张标题](evidence-0.1.2/headings-paper.png) · [行内标记、引用、脚注](evidence-0.1.2/typography-full.png) · [即时编辑](evidence-0.1.2/typography-edit.png) · [深色](evidence-0.1.2/typography-dark.png) · [代码](evidence-0.1.2/code.png) · [深色代码](evidence-0.1.2/code-dark.png) |
| 表格与对象 | [公式与表格](evidence-0.1.2/advanced.png) · [横向滚动](evidence-0.1.2/advanced-right.png) · [选格](evidence-0.1.2/table-selected.png) · [原位编辑](evidence-0.1.2/table-edit.png) · [流程图与时序图](evidence-0.1.2/diagrams.png) · [图表编辑](evidence-0.1.2/diagrams-edit.png) · [图片编辑](evidence-0.1.2/image-edit.png) · [连续表第四页](evidence-0.1.2/windows-pdf-table-page-4.png) |
| 提示与冲突 | [提示](evidence-0.1.2/notices.png) · [窄窗提示](evidence-0.1.2/notices-narrow.png) · [双栏对照](evidence-0.1.2/conflict.png) · [外部再次变化](evidence-0.1.2/conflict-dark-changed.png) · [上下对照](evidence-0.1.2/conflict-narrow.png) |

更新说明采用离线构造的版本和资产数据。390 px 样本仍是 Windows 窗口。左右拖动时两侧指示线应同时出现，因此同一宽度下两张截图相同。

## 正文与编辑

- 保留同一 RichEdit 的文本、换行、光标、选区和撤销记录。在字宽吻合的纯文字行使用 DirectWrite 灰度绘制。保留系统控件的混排、选区、输入法及私有字体回退，避免绘制位置与点击位置脱节。表格和图形在实际行内占位，扩大只读窗口后仍能绘制。
- 11 款内置字体在预览和即时编辑中通过字体读回检查。测试还核对了切回默认字体后的系统自动选字设置。无 MiSans 缓存的其他构建环境可能缺少该字体。
- 引用块、列表和正文中的脚注定义按首次引用顺序移到预览文末，验证多处回跳、UTF-16 与源码字节的双向映射。即时编辑和源码保留原文。图片说明的局部替换、跨图替换及撤销已回归。
- 临时文件含 BOM、CRLF 和中文。只读保存失败后编辑内容仍在，原文件不变。外部改写触发冲突，另存副本后阅读会话与标签仍指向原路径，保留本地修改与冲突。磁盘再次变化时拒绝按过期版本覆盖，外部删除后不会静默重建。副本路径由测试传入，系统保存对话框未做前台操作。

## 任务包逐项结果

| 任务 | 本轮证据 | 未通过或待验 |
| --- | --- | --- |
| TP01 基线 | 原版 0.7.11 和同文档截图对照 | 完整跨平台基准和正式版冷启动分段 |
| TP02 HTML 阅读移除 | 原生文档树和默认应用入口排除独立 HTML，保留 HTML 导出 | 老安装升级、关联与移动端回归 |
| TP03 渲染选型 | Win32、RichEdit、DirectWrite、WIC 实窗验证 | 真实候选窗、读屏、混合 DPI 及 Mac 对照 |
| TP04 文档核心 | 行内标记、脚注、文件保护和表格事务 | 结构编辑仍可能全文重算 |
| TP05 窗口 | 标题栏、标签、导航、续读、模式记忆和文件事件 | 跨屏位置恢复及真实升级 |
| TP06 阅读 | 同文档宽窄窗、主题、选区及分段首屏 | 缓存回收、完整视口虚拟化和 100 MiB |
| TP07 编辑 | 即时与源码切换、撤销、查找、冲突和副本 | 系统剪贴板、真实输入法和无障碍 |
| TP08 高级内容 | 两类表格、图文、公式、流程图、时序图、PDF 与 HTML | 完整扩展语法、复杂混排和其他平台打印 |
| TP09 四平台 | Windows x64 已构建，其他端见[上次记录](verification-0.1.1.md) | 缺 Apple 与 Android 本轮安装包和实机结果 |
| TP10 发布 | Windows 本地 Release 耐久、资源与静置采样 | 四端候选、升级、签名、回退与发布未执行 |

本轮按原生重构总纲对照已落地的原型 001–077。另行规划的 078 双向思维导图仍属独立原型，未接入原生预览。


## 构建与验证

代码提交 `ba108eb`。本机生成的 Windows x64 Release 可执行文件为 28,890,112 字节。免安装包 `JustMD-0.1.2-ba108eb-win64.zip` 内有 21 个文件，包括 6 份 Markdown 样本、HTML 和 PDF 样例、说明及许可。逐文件比对解压内容并通过 ZIP 校验。未打开面向用户的 EXE 或改变默认程序。

| 文件 | SHA-256 |
| --- | --- |
| justmd-native-windows.exe | `b7e55ddb86a7b01aac363e89ca059532c22631548824397fbf6c0b48cfaa942c` |
| 免安装 ZIP | `3de54881323024f2064fe632878b67fe11d4746eb0b2600a3ea8c04c9cfd5d38` |

- Windows Release 串行测试 86 项通过。包括按需截图、打印、静置、循环及长文用例。跳过自行创建子进程的父测试，另在独立桌面逐次执行其 100 个子进程。共享库 98 项、其余工作区 33 项通过，总计 217 项。重复运行和 100 个独立子进程不重复计数。Clippy 将警告视作错误，检查通过。
- 副屏为左侧 DISPLAY2，工作区从 (−1920, 353) 到 (0, 1385)。[隔离脚本](../../app/native/windows/verify_secondary.py)为每次运行新建非交互桌面，不切换用户桌面。测试只在自己的控件上分发消息。截图使用 PrintWindow 请求本次窗口绘制，拒绝超出副屏工作区的窗口。整轮检查 76 次窗口边界，落盘 60 张 BMP，保留 50 张代表性 PNG 及 1 张 PDF 末页。修剪样例末尾空行后再跑一次参考页截图，结果通过。
- 使用临时文件和测试专用会话，未接管主屏、移动实体指针、注入系统键盘输入或改写系统剪贴板。操作系统菜单、真实输入和显示器合成效果需另行验收。测试使用与预览相同的原生窗口及控件代码，文件选择、偏好持久化和外部链接等副作用采取隔离措施。

## 性能样本

以下是本机本轮采样，未控制系统文件缓存。分段首屏从请求打开计时至隐藏的原生只读控件就绪，全文就绪包含后续解析及完整控件加载。两项均不包含用户双击、进程创建及桌面最终合成。

| 临时中文文档 | 只读开头 | 全文就绪 |
| --- | ---: | ---: |
| 102,908 字节 | 7.72 ms | 33.90 ms |
| 1,049,672 字节 | 8.81 ms | 128.86 ms |
| 10,486,100 字节 | 22.19 ms | 1,328.03 ms |
| 100 MiB | 被 16 MiB 上限拒绝 | 没有创建残缺文档，不能记为支持 |

临时只读开头不能保存或进入编辑，替换为完整内容后保留选区。上述输入为有完整段落边界的普通文章，依赖全文上下文的文档可能等候完整解析。

| 操作 | 结果 |
| --- | --- |
| 100 个独立测试进程 | 全部打开和关闭临时文档并正常退出。单次中位 78.65 ms，P95 为 116.31 ms。包括隔离桌面的创建、测试进程启动、读文档、关闭和桌面回收。此前一轮为 132.19 ms 和 153.57 ms，环境波动较大。 |
| 循环开关 1,000 次 | 9.24 秒，预热后与结束时的进程句柄、GDI 和 USER 数均为 391、83、81。 |
| 同时打开 100 个标签 | 逐一切换并核对标题，回到 1 个标签后资源数仍为 391、83、81。 |
| 在隔离实窗开关长文 120 次 | 验证翻页及滚动，资源数从 559、112、118 到 559、110、116。另 20 轮视图切换前后 GDI、USER 均为 111、150。 |
| 隐藏窗口静置 60 秒 | 进程时间采样为单逻辑核的 0.0000%，消息唤醒 1 次，重绘 0 次。尚缺正常桌面前台可见静置数据。 |

## 复验

PowerShell 在 `app` 下执行。窗口测试需要接入副屏、Python 3 与 Windows 环境，打印测试需要 Microsoft Print to PDF。以下命令只编译窗口测试，之后通过隔离脚本执行。若缺副屏或私有桌面创建失败，停止窗口验证。

```powershell
$ErrorActionPreference = 'Stop'
cargo clippy --locked -p justmd-core -p justmd-native --all-targets -- -D warnings
cargo build --locked --release -p justmd-native --bin justmd-native-windows
cargo test --locked --workspace --exclude justmd-native -- --test-threads=1
cargo test --locked -p justmd-native --lib -- --include-ignored --test-threads=1
$compiled = cargo test --locked --release -p justmd-native --bin justmd-native-windows --no-run --message-format=json
if ($LASTEXITCODE -ne 0) { throw '测试程序编译失败' }
$exe = ($compiled | ConvertFrom-Json | Where-Object {
    $_.executable -and $_.target.name -eq 'justmd-native-windows'
} | Select-Object -Last 1).executable
$out = New-Item -ItemType Directory -Path (Join-Path $env:TEMP ([guid]::NewGuid().ToString()))
$env:JUSTMD_EXPORT_TEST_DIR = $out.FullName
$log = Join-Path $out.FullName 'windows.log'
python native/windows/verify_secondary.py $exe $log --include-ignored --skip launches_100 --test-threads=1 --nocapture
if ($LASTEXITCODE -ne 0) { throw "窗口测试失败，详见 $log" }
Get-Content -LiteralPath $log -Encoding utf8 | Select-String 'test result|hidden RichEdit|wakes|cycles|tabs'
```

需要复测进程开关时沿用上面的编译产物，每次启动单独指定隔离桌面，测量时在 Python 进程内调用 `verify_secondary.run`，排除 Python 解释器本身的启动时间。命令行逐项核对通过与否也可使用以下循环。

```powershell
foreach ($i in 1..100) {
    $one = Join-Path $out.FullName "launch-$i.log"
    python native/windows/verify_secondary.py $exe $one --ignored --exact host::lifecycle::launch_child --test-threads=1
    if ($LASTEXITCODE -ne 0 -or !(Select-String -LiteralPath $one -Pattern '1 passed' -Quiet)) {
        throw "第 $i 次打开失败，详见 $one"
    }
}
```
