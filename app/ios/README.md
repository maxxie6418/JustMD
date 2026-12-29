# JustMD iOS 只读预览 0.1.1

从首页选择文件，或从系统文件菜单通过「用其他应用打开」将 Markdown 和 TXT 发给 JustMD。也可以从分享面板选择「用 JustMD 阅读」，在扩展内读完后点「完成」返回原应用。支持 `.md`、`.markdown` 和 `.txt`，最大 32 MiB。

## 构建

在 macOS 准备 Xcode、Rust 和项目要求的 Node.js，先在 `app` 执行 `npm ci`。iOS 最低版本为 16.0。

1. Apple Silicon 模拟器执行 `rustup target add aarch64-apple-ios-sim`，Intel 模拟器使用 `x86_64-apple-ios`，真机使用 `aarch64-apple-ios`。
2. 用 Xcode 打开 `JustMD.xcodeproj`，选择 JustMD 目标及具体设备运行。真机上应用与 `JustMDShare.appex` 需要同一团队的两个开发签名，扩展标识符须以主应用标识符加句点开头。仓库不指定签名团队。
3. 构建阶段执行 `build-support.sh`，根据设备架构链接独立的 Rust 静态库，并打包与 Android 共用的离线阅读页。Xcode 脚本环境须能找到 `node` 和 `cargo`。

## 工作方式

- 系统文件选择器及外部文件请求使用同一读取路径。读取由文件协调器管理，复制到内存后释放安全作用域。授权失效时重新选择文件。阅读器没有写入附件的接口。
- 分享扩展仅接受单个附件。扩展在系统提供的读取回调内创建内存快照，结束后释放授权，不复制到共享目录，不启动主应用。扩展使用自己的阅读位置记录和临时网页存储，主应用与扩展的进度分别保留。
- `bridge` 单独维护 Cargo 锁文件，使用 `justmd-core::mobile::MobileDocument`。正文按块传入 WKWebView，首块先显示，后续内容逐步追加。整篇加载后 DOM 仍保留在页面里，超长文档内存峰值和低内存恢复待实机验证。
- `build-reader.mjs` 复用 Android 的 HTML、样式、Markdown 清理和阅读逻辑。iOS 通过隔离的 WK 内容世界提供消息通道，页面脚本及外部网络加载默认关闭。触摸选区由系统提供。
- 阅读位置按文件名和内容指纹区分，本地最多保存 250 条。相同名称、不同内容的文档独立续读。相同名称且内容完全相同的副本共享位置。系统回收页面进程后，重新选择原文件即可读取上次保存的位置。

## 可移植测试

在本目录执行以下命令。前端测试需要 Python Playwright 和 Chromium，可以通过环境变量 `CHROMIUM_PATH` 指定已有浏览器的可执行文件。

```sh
cargo test --manifest-path bridge/Cargo.toml --locked
cargo clippy --manifest-path bridge/Cargo.toml --locked --all-targets -- -D warnings
node build-reader.mjs
python check-reader.py
```

Rust 测试验证关闭文件后仍能分块读取、原附件字节不变、拒绝独立 HTML 文件。浏览器测试模拟 WK 消息，核对打开、分块、目录、查找、续读、同名隔离、明暗与 TXT 原文。Xcode 编译、模拟器和真机需分别记录结果，重点检查离线行为、系统打开与分享菜单、扩展结束与取消、文件提供商权限、选区、后台恢复、动态字体和 VoiceOver。同一份大文件应分别从主应用和分享扩展打开，确认扩展内存限制下的表现。
