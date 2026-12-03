# JustMD 桌面工程

在 `app/` 中执行命令。Windows 开发需要 Node.js、Rust MSVC 工具链、Visual Studio C++ 生成工具、Windows SDK 和 WebView2。

```powershell
npm ci
npm run dev
```

`npm run dev` 启动 Tauri 开发窗口。终端中按 `Ctrl+C` 结束开发进程。

| 命令 | 用途 |
| --- | --- |
| `npm run typecheck` | 检查前端 TypeScript。 |
| `cargo build -p justmd-core` | 独立编译 Rust 文档内核。 |
| `npm run build` | 构建可独立启动的生产程序，Windows 默认输出到 `app/target/release/justmd.exe`。 |
| `npm run package:windows` | 构建 Windows x64 NSIS 安装包，将带版本的安装程序归集到根目录 `release/`。 |

按[开发执行索引](../docs/DEVELOPMENT_INDEX.md#开发版本号)设定本次版本。需要调版时，在 `app/` 运行 `npm version <开发版本> --no-git-tag-version`。Tauri 从 `package.json` 读取版本，供应用和安装程序共用。

[编辑器对比页](experiments/source-editor-comparison/index.html)可以直接在浏览器打开。
