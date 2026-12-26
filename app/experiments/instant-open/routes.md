# 两条启动路线的初测

基于 2d8de27 和第一轮实验 f141e45，macOS 27.3.1、Apple Silicon、release、文件缓存已热。此次只回答普通文档首屏该优先试哪条路线。TP01 与 TP03 均未完成。

## 结果和边界

第二轮用同一文件轮换启动优化 Tauri 和按视口排版的 AppKit，每组 20 次。P95 按最近秩计算，以下均为毫秒。两组原始数据分别为 [100 KiB](pair-baseline.csv) 和 [1 MiB](pair-1m.csv)。

| 样本 | 优化 Tauri 中位数 / P95 | AppKit 中位数 / P95 | 中位数缩短 |
| --- | ---: | ---: | ---: |
| 100 KiB | 261.64 / 268.69 | 146.82 / 150.78 | 44% |
| 1 MiB | 263.39 / 268.04 | 187.23 / 193.46 | 29% |

100 KiB 从起点到发起读文档请求的中位数分别为 233 和 112 ms。原生方案的主要优势出现在读取之前。1 MiB 上原生版仍需约 25 ms 读取并转为富文本、约 50 ms 创建窗口和排版，后续应继续测复杂文档。

两个本机试用包均通过 codesign 校验。通过 NSWorkspace 分别向两个新实例发送打开同一 Markdown 样本的请求，确认启动与正常终止后样本 SHA-256 不变。该检查没有验证屏幕显示。

从 Python 启动新进程前计时，用标准错误管道接收标记。每次全新进程，轮换顺序，每组第 0 轮预热单列。计时终点为样本标题已排版且正文高度超过视口。Tauri 查 DOM 的标题和滚动高度，AppKit 在请求排版后查标题和文本视图高度。AppKit 在窗口前置之前上报，Tauri 还包含 IPC 和最多约 5 ms 的轮询等待。窗口均报告隐藏。**这些数字不能当作双击到肉眼可读的耗时。** 没有计入 Finder 分发、合成器上屏和真实滚轮响应。计时脚本只终止自己启动的子进程，不测正常退出。

样本由 samples.py 生成，包含中英文、标题、段落和粗体。两端均为 1000 × 700 内容区域、约 760 点正文宽度、15 点系统正文、29 点一级标题。原生版沿用系统标题栏和颜色，排版及字形没有逐像素校准。

## 第一轮为何还要改原生版

[100 KiB，20 轮](comparison.csv) 的布局中位数依次为现有 Tauri 306 ms、优化 Tauri 244 ms、全文排版 AppKit 191 ms。[1 MiB，5 轮探索](comparison-1m.csv) 分别为 313、266、821 ms。后者原生版仅从收到富文本到完成排版就花了约 682 ms。首轮用的是全排版原型，现可通过 JUSTMD_FULL_LAYOUT=1 复测。第二轮改成 TextKit 非连续排版，优先覆盖窗口及其下方 440 点。两份样本都通过了跳至末字符、检查可见区域再回到顶部的程序化检查。

- **Tauri** 保留完整应用。单标签模式提前发起打开请求，沿用原有多标签设置顺序。直接挂载已有首块，免等 IntersectionObserver。启动文件确认前暂时隐藏欢迎内容，仍可能出现空窗。首次正文没有入场动画，后续文档切换只在 85 ms 内将不透明度从 95% 调至 100%，取消位置移动，遵循减少动态效果设置。晚到的 Finder 请求可能沿用后续切换效果。
- **AppKit** 使用 justmd-core 的 DiskSnapshot 和 pulldown-cmark，直接生成带样式的文本，用 NSTextView 显示。仍会读取并解析全文，当前仅将排版按需化。支持单文档只读、选区复制、标题、强调、常用列表、引用和代码。保留系统窗口交互，不为正文增加入场等待。仅限 2 MiB 内的 UTF-8 Markdown，打开多文件只处理第一份。链接只呈现样式，图片仅保留替代文本，不支持复杂表格、公式、图表、编辑、工作区或续读。没有完整文档会话、最近记录和监听开销，性能差异不能全部归因于 WebView。

下一步优先验证 AppKit 可见首帧、长文快速滚动和字体回退，再接入完整文档会话、搜索、表格和中文输入。保留优化 Tauri 作为持续对照。

## 复现

在本目录下使用已有前端依赖、Rust 离线缓存和 macOS 命令行工具。临时目录和输出目录使用新路径。试用包仅本地临时签名，未声明文件关联。Tauri 版仍能写入文件，试用请用样本副本。

```sh
work=$(mktemp -d)
python3 samples.py "$work/samples"
sh native/build.sh "$work/native"
python3 build.py "$work/original"
python3 build.py "$work/optimized" --optimized
python3 build.py "$work/manual" --trial
orig="$work/original/app/target/release/justmd"
fast="$work/optimized/app/target/release/justmd"
reader="$work/native/Reader"
for name in baseline 1m; do
  sample="$work/samples/probe-$name.md"
  runs=20
  if [ "$name" = 1m ]; then runs=5; fi
  python3 compare.py "$sample" "$orig" "$fast" "$reader" "$runs" > "$work/first-$name.csv"
  python3 compare.py "$sample" - "$fast" "$reader" 20 --pair > "$work/pair-$name.csv"
done
python3 summarize.py "$work"/*.csv
python3 bundle.py "$work/JustMD-Lab" "$reader" "$work/manual/app/target/release/justmd" "$work/samples/probe-baseline.md"
```
