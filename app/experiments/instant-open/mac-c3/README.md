# macOS 分批索引实验

[测试结论](report.md) · [交互图表](index.html) · [Windows 同方案](../windows/round2/report.md)

在 `app/experiments/instant-open` 下运行，使用 macOS、Apple Clang、Python 3、Rust 和已缓存的 Cargo 依赖。所有构建及样本放在新目录，脚本只结束自己启动的进程。原有 `native/build.sh` 仍构建第一版轻量阅读器。

```sh
work=$(mktemp -d)
bin="$work/LabReader"
sh native/build-lab.sh "$work"
python3 samples.py "$work/samples"
python3 mac_c3_check.py "$bin" "$work/checks" > "$work/checks.csv"
{ printf '# JustMD Probe\n\n'; cat "$work/checks/probe-rich.md"; } > "$work/samples/probe-mixed.md"
python3 mac_c3_bench.py "$bin" "$work/samples" 20 > "$work/timing.csv"
python3 mac_c3_bench.py "$bin" "$work/samples" 6 --memory --samples 10m 100m > "$work/memory.csv"
python3 mac_c3_bench.py "$bin" "$work/samples" 20 --samples mixed > "$work/mixed.csv"
python3 mac_c3_bench.py "$bin" "$work/samples" 1 --idle > "$work/idle.csv"
python3 mac_c3_report.py "$work"
```

每版每组先预热一次，保留第 0 轮。内存与时间分开跑。计时进程只接受标题为 JustMD Probe 且超过视口的合成文档。脚本会反复打开窗口，验证结束后不会保留后台阅读器。静置组每版各一个进程，同时运行 60 秒。手动试用可执行下列命令。

```sh
python3 bundle.py --index-lab "$work/trial" "$bin"
open -n -a "$work/trial/JustMD C3.app" "$work/samples/probe-100m.md"
```

未设置环境变量时优先 C3。可分别用 `JUSTMD_C3=0 "$bin" 文件.md` 和 `JUSTMD_C3=1 "$bin" 文件.md` 试用。阅读器仅处理首个文件，支持 ⌘O、滚动、跳首尾、选取和复制。仅供试验，UTF-8 Markdown 上限 128 MiB。临时签名，不安装、不注册关联。文件变化显示在标题栏，独立最近记录位于 `~/Library/Application Support/app.justmd.mac-index-lab/`。

### 额外验证

```sh
CARGO_TARGET_DIR="$work" cargo test --manifest-path native/Cargo.toml --release --locked --offline
cargo test --manifest-path ../../Cargo.toml -p justmd-core --features winlab --release --locked --offline
for mode in 0 1; do
  for sample in baseline 1m 10m 100m; do
    JUSTMD_C3="$mode" JUSTMD_SCROLL_CHECK=1 JUSTMD_PROBE=1 "$bin" "$work/samples/probe-$sample.md" || exit 1
  done
done
```

滚动自检独立于主计时。要求视口先下移 160 点，再执行 End，等待后台索引后验证底部并返回顶部。`mac_c3_check.py` 比较 C2 与 C3 的整篇复制文本、正反选区、首中尾页面的离屏位图和各样本原始字节。未访问系统剪贴板。
