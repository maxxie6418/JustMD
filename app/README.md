# JustMD 桌面工程

[独立原生阅读预览](native/README.md)可在 Mac 和 Windows 上独立构建。下列命令用于完整桌面应用。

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

日常开发使用 `dev`。推送 `main` 触发 Apple Silicon 和 Windows x64 构建。两个平台共用 GitHub Actions 中的更新签名密钥。版本递增时，工作流将安装包和更新文件上传到同一 Release 草稿，校验文件后自动发布。

## macOS 本机打包

安装 Xcode Command Line Tools、Node.js 22 和稳定版 Rust。在 `app/` 目录执行以下命令。

```sh
npm ci
npm run package:mac
```

构建使用本机架构。应用位于 `target/release/bundle/macos/JustMD.app`，安装镜像位于 `target/release/bundle/dmg/`。默认使用本地临时签名。对外分发前请配置 Developer ID 签名和 Apple 公证。

支持从 Finder 打开 `.md` 和 `.markdown` 文件。Mac 版保留 Markdown 导出 HTML，PDF 导出目前仅在 Windows 提供。

请先把应用拖到「应用程序」再运行。打包版启动时检查 GitHub Releases，发现新版本后「关于」会变为「有更新」。也可以在「关于」中手动检查。下载并验签后，点击「安装并重启」。所有窗口都需要先保存修改并处理外部冲突。

Apple Silicon 发布构建使用 `npm run package:mac:release`，需要与发布公钥对应的 `TAURI_SIGNING_PRIVATE_KEY` 和 `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`。安装镜像、更新归档和签名会复制到仓库根目录的 `release/`。发布脚本将 `darwin-aarch64` 和 `windows-x86_64` 写入同一份 `latest.json`。本机测试用 `npm run package:mac`，可接收更新，无需发布私钥。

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
