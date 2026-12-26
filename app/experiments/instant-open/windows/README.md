# JustMD Windows 启动对比实验

[第二轮 C2 / C3 大文件报告](round2/report.md) · [交互对照](round2/index.html) · [复测第二轮](#第二轮复测)

[本机结果](results/report.md) · [重构总纲](../../../../docs/refactor/README.md) · [macOS 对照](../routes.md)

以 543d229 实验分支、2d8de27 桌面代码为基线。版本 0.7.11（M7.1.1），只做 TP01 的 Windows 摸底。独立 EXE 不注册文件关联，不安装，不启用自更新。A/B 仍能编辑和保存，请只使用合成样本。C1 和 C2 是同一个二进制的两种模式，保留 C2.exe 文件名或在文件参数后指定 --session。

| 版本 | 路径 | 主要差异 |
| --- | --- | --- |
| A | Tauri、WebView2 | 保留欢迎页、动画与原始加载顺序，追加计时点 |
| B | Tauri、WebView2 | 单标签提前请求，首块直接挂载，启动时隐藏欢迎内容并跳过正文入场动画。保留原有编辑器和模块划分 |
| C1 | Rust、Win32、DirectWrite、Direct2D 软件绘制 | 读取与解码全文，复用 macOS 实验的 pulldown-cmark 样式解析。仅对视口和下方约 440 DIP 排版 |
| C2 | C1 加会话 | 另建 DocumentSession、Rope、索引和首块预览，绑定 notify 监听并维护独立最近记录。文件变化只提示重新打开 |

C2 模拟主要会话成本，尚未共享一份排版索引。全文 Markdown 事件解析和会话索引都在首屏前同步完成。原生两版都只读，支持 Ctrl+O、拖入一个文件、基础样式、滚轮、翻页、Home/End、选择与复制。滚动条按段落估算位置，单个极长段落仍整体排版。没有等价的编辑、搜索、表格、图片、公式、Mermaid、工作区、主题、续读和保存冲突界面。不能把时间差全部归因于 WebView。

## 复测

需要 x64 Windows、MSVC 2022 和 Windows SDK、Rust、项目 npm 依赖与字体、离线 Cargo 缓存、Python 3.13、PowerShell 7。进入本目录执行。输出位于 app/target/winlab，首次使用空目录。A/B 使用目录联接共享只读构建输入 docs 和 node_modules，请勿沿联接递归清理源目录。三个独立数据目录均位于 %LOCALAPPDATA% 下，名称为 app.justmd.winlab.base、app.justmd.winlab.fast、app.justmd.winlab.native。

```powershell
./prepare.ps1
python bench.py A B C1 C2
python compare.py desktop 20 baseline 1m 1k 10m 100m
python extra.py
python summarize.py
python control.py
python exercise.py
./build.ps1 -TestSelection
python memory.py
python empty.py
python idle.py baseline empty
python residual.py
$lab = (Resolve-Path ../../../target/winlab).Path
cargo run --manifest-path ../../../Cargo.toml --release --locked --offline -p justmd-core --example open_probe -- "$lab/samples/probe-1k.md" "$lab/samples/probe-baseline.md" "$lab/samples/probe-1m.md" "$lab/samples/probe-10m.md" "$lab/samples/probe-100m.md" > "$lab/core.csv"
$env:PYTHONUTF8 = "1"
python tables.py > "$lab/tables.md"
```

需要可见且未锁定的桌面。主屏 100% 缩放，窗口客户区 1000 × 700，保持默认浅色主题和单标签。测试窗口会短暂置顶。请勿在测试过程中编辑或移动窗口。bench.py 保存静止和滚动后的客户区参考图。compare.py 按四种循环起点轮换，0 轮单列。control.py 暂时统一 A/B 的实验窗口位置并恢复。exercise.py 加测混排、代码与长行。idle.py 四窗同开，在每组结束后跟踪已记录的进程。

主表中时间均为从创建新进程前起计的累计毫秒，exit 单独从请求关闭计时。main、setup、request、response、layout 为应用打点。原生 frame 是 EndDraw 返回，WebView frame 来自页面回调。两者都不代表上屏。visible 要求已报告排版并且桌面标题及正文区域与本版参考图的深色字形 Dice 系数超过 0.80。scroll 要求随后发给该窗口的滚轮消息引起显著非空画面变化。1 KiB 只测显示。group 是滚动检查之后一次采样的进程树 USS，单位 MiB，不代表峰值或稳态。exit 不含人为决策，remaining 为主进程结束后等待最多 2 秒仍存活的已知子进程数。测试脚本按顺序执行，避免 WebView2 宿主复用。extra.py 会排除未发现独立进程树的桌面记录并补足 20 轮。memory.py 负责额外的峰值采样，同时生成供 empty.py 使用的空窗参考图。每轮都应检查日志、样本哈希、行数、滚动空值和残留列。summary.csv 排除第 0 轮，中位数取中间两项均值，P95 用最近秩。

## 第二轮复测

仅在第一轮测试目录齐备时使用。保留 C2.exe、C2.png、samples、python，勿重新运行第一轮构建或覆盖 C2。按上方依赖准备环境，确认 app/target/winlab/round2 尚无同名测试记录。以下命令在本目录串行运行，避免同名窗口、采样与计时相互干扰。用本次实测 C2 的 SHA-256 核对对照组；自行重建的对照需另记构建来源。

```powershell
$env:PYTHONUTF8 = "1"
./build.ps1 -C3
./build.ps1 -C3 -TestSelection
cargo test --manifest-path ../../../Cargo.toml --locked --offline -p justmd-core --features winlab
python paired.py pairs 20 100m 10m
python paired.py small 5 1m baseline
python profile_pair.py
python c3check.py
```

C3 的实验数据在 %LOCALAPPDATA%/app.justmd.winlab.c3。paired.py 核对未改动的 C2，按顺序读同一个合成样本。profile_pair.py 独立采峰值与静置。c3check.py 另生成混排、引用、边界与文件变化用例。各次运行的原始记录存入 app/target/winlab/round2。仓库内 round2 保存已审查的本次快照。summarize_pair.py 从仓库快照的 pairs、small 和 memory 三份 CSV 重新生成 summary.csv 和 index.html，不直接覆盖新的实验记录。
