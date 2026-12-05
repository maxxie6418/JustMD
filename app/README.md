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
| `npm run package:windows:release` | 构建带应用更新的 Windows x64 NSIS 安装包，将安装程序、Tauri 签名和 `latest.json` 归集到同一目录。使用发布签名密钥和密码。 |

按[开发执行索引](../docs/DEVELOPMENT_INDEX.md#开发版本号)设定本次版本。需要调版时，在 `app/` 运行 `npm version <开发版本> --no-git-tag-version`。Tauri 从 `package.json` 读取版本，供应用和安装程序共用。

日常开发使用 `dev`。推送 `main` 触发 Windows x64 构建。工作流使用 GitHub Actions 中的 JustMD 签名密钥，将递增版本的文件上传到同一 Release 草稿。核对上传内容后发布为最新版本。

## Windows x64 单文件免安装版

在 `app/` 执行以下命令。复制出来的 EXE 可以单独放到其他目录运行。目标系统需要已安装 Microsoft Edge WebView2 Runtime，应用偏好与草稿使用系统的应用数据目录。 [WebView2 分发说明](https://learn.microsoft.com/zh-cn/microsoft-edge/webview2/concepts/distribution)

```powershell
npm ci
npm run build -- --target x86_64-pc-windows-msvc -- --locked
if ($LASTEXITCODE -ne 0) { throw "JustMD 构建失败。" }
$version = (Get-Content -Raw -LiteralPath package.json | ConvertFrom-Json).version
New-Item -ItemType Directory -Path ../release -Force | Out-Null
Copy-Item -LiteralPath target/x86_64-pc-windows-msvc/release/justmd.exe -Destination "../release/JustMD_${version}_x64-portable.exe"
```

[编辑器对比页](experiments/source-editor-comparison/index.html)可以直接在浏览器打开。
