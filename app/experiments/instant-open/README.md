# 双击打开摸底实验

[Mac 分批索引对照](mac-c3/report.md) · [Mac 复测步骤](mac-c3/README.md) · [Windows 实验](windows/README.md)

后续的 [AppKit 与优化 Tauri 实测](routes.md) 包含首屏优先排版、切换动效和两个 macOS 试用包的构建方式。下文保留第一轮记录。

基于 main 的 2d8de27（0.7.11），本地分支 experiment/instant-open。仅覆盖 TP01 的一部分，未完成选型。macOS 27.3.1 arm64，release，系统文件缓存已预热，合成样本包含标题、中英混排和强调。未测 Windows、Finder 事件分发、磁盘冷缓存和退出回收。

## 结果

[桌面原始数据](desktop.csv) 记录从 Python 启动新进程前到收到各消息的累计毫秒数。命令行传入 100 KiB 文件，两种文件内容相同。每组第 0 轮单列，之后调换顺序测 5 对。首次运行的 baseline 在进入 main 前已用 520 ms，原因待查。下表是第 1 至 5 轮中位数。

| 路径 | 进入 main | Tauri setup 回调 | 发起打开 | 返回文档 | 标题有高度且正文可滚动 |
| --- | ---: | ---: | ---: | ---: | ---: |
| 现有流程 | 17.10 | 165.61 | 234.15 | 243.14 | 313.05 |
| 禁用正文动画 | 16.98 | 166.67 | 235.42 | 244.69 | 315.42 |

计时副本在 setup 中主动显示并请求焦点，两组均保留欢迎页。WebKit 在本次环境中报告页面隐藏，可见帧与动画结束列留空。布局检查会触发同步测量。无法据此判断真实可读时间、动画观感或 300 ms 目标是否达标。各轮采完后由脚本结束自己的子进程，不能用于评估正常退出。

[核心原始数据](core.csv) 使用微秒。单进程内每个大小预热一次后测 20 次，按最近秩取 P95。下表单位为毫秒。

| 文件 | 读取至首块预览中位数 | P95 | 其中创建文档会话中位数 |
| --- | ---: | ---: | ---: |
| 100 KiB | 0.584 | 0.607 | 0.410 |
| 1 MiB | 5.617 | 5.834 | 4.299 |
| 10 MiB | 48.263 | 51.360 | 36.391 |
| 100 MiB | 437.071 | 719.010 | 328.278 |

核心路径覆盖读取与哈希、解码、统计与建索引、预览布局生成。未包括文件监听、最近记录写入、IPC、WebView 和屏幕绘制。大文件的会话创建值得拆分计时，普通文件优先测量发起打开请求前的窗口创建、WebView 初始化、前端模块与配置等待。先用可见桌面和 Finder 验证第一帧，记录欢迎页、空白帧、字体切换和位置变化，再与原生窗口对照。现有数据不能单独归因于 WebView。

## 复测

在 app 下执行，需已安装前端依赖、字体和离线 Cargo 缓存。目录必须是新路径。计时副本使用独立应用标识，不安装或注册文件关联。运行 desktop.py 会依次打开窗口并终止测试子进程，请勿在测试窗口编辑。

```sh
work=$(mktemp -d)
python3 experiments/instant-open/build.py "$work/probe"
python3 experiments/instant-open/samples.py "$work/probe/samples"
cargo run --release --offline --locked -p justmd-core --example open_probe -- "$work/probe/samples"/probe-{baseline,1m,10m,100m}.md > "$work/core.csv"
python3 experiments/instant-open/desktop.py "$work/probe" 5 > "$work/desktop.csv"
```

## 手动试用

另建不带计时钩子的副本。启动文件确定前隐藏欢迎内容，首次打开跳过正文淡入，无文件或未能打开时恢复首页。仍可能看到空白窗口，晚到的 Finder 请求可能走常规打开流程。试用版仍有编辑和保存能力，请使用合成文档。单独验证空启动、找不到文件、正常打开及随后切换文档。

```sh
python3 experiments/instant-open/build.py "$work/trial" --trial
"$work/trial/app/target/release/justmd" "$work/probe/samples/probe-baseline.md"
```
