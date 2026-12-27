# JustMD 原生阅读预览

在 Mac 和 Windows 上直接用系统窗口阅读本地 Markdown。两个窗口实现共用 Rust 文档会话，无需 Node、WebView 或 Tauri。预览独立运行，不安装、不接管文件关联、不修改文档或正式应用的偏好。编辑、保存和导出请继续使用完整应用。

## Mac

需要 Apple Clang、Rust、Cargo。在 `app` 目录运行以下命令。脚本生成本机临时签名的应用，`--check` 会用临时文件打开真实的 AppKit 窗口进行回归测试。

```sh
sh native/macos/build.sh --check
open -n "target/native/JustMD Native.app" --args "$PWD/native/README.md"
```

无参数时显示系统选取面板。一次传入多个文件时分别开窗。重复的系统打开请求聚焦到已有窗口。关闭最后一个窗口后应用退出。

## Windows x64

在装好 Rust MSVC 工具链、Visual Studio C++ 生成工具和 Windows SDK 的 Windows 机器上，进入 `app` 运行以下命令。最后一条命令可以省略文件路径，改用系统选取面板。

```powershell
cargo test --locked -p justmd-native
cargo build --release --locked -p justmd-native --bin justmd-native-windows
.\target\release\justmd-native-windows.exe .\native\README.md
```

Win32 窗口使用系统 RichEdit。每次启动处理一个文件，打开另一个文件时可在当前窗口切换。Windows 上的测试还会创建隐藏的系统控件，检查中文、emoji、粗体、只读状态和两种视图的选区。交叉编译无法代替这项实机测试。

## 操作

| 操作 | Mac | Windows |
| --- | --- | --- |
| 当前窗口打开 | ⌘O | Ctrl+O |
| 新窗口打开 | ⇧⌘O | 另启进程 |
| 切换阅读和只读源码 | ⌘E 或顶部切换按钮 | Ctrl+E |
| 按标题导航 | ⌘\\ 显示大纲，点击标题 | Alt+↑ / Alt+↓ |
| 查找，下一处，上一处 | ⌘F，⌘G，⇧⌘G | 暂未接入 |
| 全选、复制选区 | ⌘A、⌘C | Ctrl+A、Ctrl+C |
| 复制整篇 Markdown | ⇧⌘C | Ctrl+Shift+C |
| 关闭窗口 | ⌘W | Ctrl+W |

源码复制使用解码后的原文，保留原换行，去除开头的 UTF-8 BOM。Windows 控件将内嵌空字符显示为替换符，整篇复制时会提示无法完整复制，保留原剪贴板内容。

## 共享文档与窗口

1. `ReadingDocument::open` 检查路径、真实目标、文件类型与大小。只接受不超过 16 MiB 的本地 UTF-8 文件，扩展名为 `.md` 或 `.markdown`。读取时再次限制字节数。
2. 每个文档持有一个 `justmd_core::DocumentSession`，保留原文、版本、格式和大纲。显示文本由同一份解码结果生成。样式片段关联显示范围和源字节范围。选区两端分别向内取界，例如选中 **粗体** 后切换到源码，选区只包含两个汉字。
3. 每个窗口持有一个 `Reader`，后台读取，界面线程只接受最新结果。第一次加载成功后才显示窗口。切换期间保留旧正文，失败后仍可继续阅读。每个窗口最多记住 32 个文件的阅读位置，显示内容改变时从头开始。关闭后这些记录会清空，未完成的请求失效。
4. 管道表按文本行显示，图片显示替代文字，链接只显示标签，内嵌 HTML 作为文本处理。目前全文构建样式，未接入实验分支的分批索引、文件监听、编辑和保存。详见[原生重构计划](../../docs/refactor/README.md)。

## 功能回归

`cargo test --locked -p justmd-native` 在两端都能检查样式、输入限制、选区、标题、过期请求和 Windows 的换行映射。Mac 的 `--check` 还会验证真实文本视图和工具栏、私有剪贴板、重复标题、多窗口、打开失败、滚动恢复与关闭。Windows 实机上还需检查文件选择器、高 DPI、复制到其他程序、连续切换和最后窗口关闭后进程退出。
