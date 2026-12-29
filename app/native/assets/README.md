# 原生桌面图标

`icons.png` 每行保存一个 64 × 64 的透明图标，名称及顺序见 `icons.txt`。Windows 在编译时嵌入两份文件，运行时按当前主题着色，按窗口 DPI 缩放。不需要浏览器、网络或图标字体。

标题栏、欢迎页、文档树、查找和固定工具栏按钮来自 `app/index.html`。大纲图钉来自 `docs/ui_design.html`，格式工具来自 `app/src/editor/formatting.ts`。`build-icons.mjs` 还定义了文件、左右箭头和勾选四个路径，复用同一套线宽及端点样式。应用标志直接读取 `app/src-tauri/icons/icon.png`，不在图集中。

## 更新图标

Emoji 的八个分类图标、七组常用字符和中文名称来自 `app/src/features/emoji-catalog.ts`。脚本同时写入 `emoji.tsv`，其中以 `emoji-` 开头的行标记分类；最近使用项按本机插入记录生成。

只有源图变化时才需要重新生成。以下 PowerShell 命令从仓库根目录执行。工具安装在临时目录，生成脚本使用本地页面且禁用网络。首次生成和复核均使用 Playwright 1.61.0-alpha-1781023400000 自带的 Chromium headless shell 1223。

```powershell
$tools = Join-Path $env:TEMP 'justmd-icon-tools'
npm install --prefix $tools --no-save playwright@1.61.0-alpha-1781023400000
$env:NODE_PATH = Join-Path $tools 'node_modules'
node (Join-Path $env:NODE_PATH 'playwright/cli.js') install chromium --only-shell
node app/native/assets/build-icons.mjs
cargo test --manifest-path app/native/Cargo.toml --bin justmd-native-windows overlay_icons
```

使用已安装的 Chromium 时，可通过环境变量 `JUSTMD_TEST_BROWSER` 指向其可执行文件。更换浏览器版本可能改变抗锯齿或 PNG 编码。提交前检查图集差异，确保图标索引与 PNG 同步更新。
