# JustMD 原生阅读预览

[TP03 的功能验证](../../docs/refactor/TP03.md)使用独立程序打开本地 Markdown。此目录提供共享 Rust 读取接口和 Mac AppKit 窗口。常规桌面启动、编辑与导出仍由原应用提供。

## Mac 试用

需要 Apple Clang、Rust、Cargo。在 `app` 下运行以下命令。脚本生成本机临时签名的只读应用，不安装、不声明默认文档类型，不读取或写入正式应用的偏好与最近文件。

```sh
sh native/macos/build.sh --check
open -n "target/native/JustMD Native.app" --args "$PWD/../README.md"
```

直接打开应用会显示系统选取面板。⌘O 在同一窗口切换文档，⌘F 查找，⌘G 前往下一处，⌘C 拷贝选区，⇧⌘C 拷贝整篇 Markdown 源码，⌘W 关闭并退出。源码拷贝使用解码后的原文，保留换行，不包含文件开头的 UTF-8 BOM。

## 数据与窗口生命周期

1. `justmd_native::read` 接受本地 UTF-8 的 `.md` 和 `.markdown` 文件。验证扩展名、真实路径与大小，读取有上限。首版单文档上限 16 MiB，符号链接目标也必须是 Markdown。
2. 同一份解码文本生成显示片段和 `justmd_core::document::DocumentSession`。片段低三位表示标题级别，其余位表示粗体、斜体、代码、引用和链接。源码、格式和大纲由会话持有。显示字符串的偏移与 Markdown 源码偏移不可混用。
3. Mac 在串行队列读取，主线程只接收最新请求。首次打开准备好正文后创建窗口。切换时保留当前内容直至新文档成功，错误时继续读旧文档。关闭窗口使未完成的结果失效，释放当前会话和视图。
4. AppKit 通过 TextKit 排版和选取，查找作用于显示文本。共享库和 Mac 程序均不依赖 Tauri。原有 Cargo 默认构建成员保持不变。

## 目前边界

首版按全文构造样式文本。管道表保留文本行，图片显示替代文字，链接只显示文字，内嵌 HTML 作为文本处理。尚未接入分批索引、编辑与保存、文件变化监听、复杂语法完整排版或 Windows 宿主。Windows 先前的实验独立保存在 `experiment/instant-open`。原生预览不能替代完整编辑器。

`cargo test --locked -p justmd-native` 检查源码、样式和输入限制。`--check` 另以真实 AppKit 窗口检查混合文件输入、只读选区、私有剪贴板、滚动、错误保留、连续切换与关闭。只使用临时文档。
