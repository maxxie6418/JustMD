# 内置阅读字体

这些 WOFF2 文件随应用资源提供，WebView 在对应字体被选用时按需加载。

## 开源字体

| 资源 | 上游版本与来源 | 许可 |
| --- | --- | --- |
| `noto-sans-sc.woff2` | [Noto Sans SC 2.004-H2，Google Fonts `a85815a`](https://github.com/google/fonts/tree/a85815a42757630ce188fdad368c2dfc444d4773/ofl/notosanssc) | [OFL](noto-sans-sc-OFL.txt) |
| `noto-sans.woff2` | [Noto Sans 2.015，Google Fonts `8b0a1d0`](https://github.com/google/fonts/tree/8b0a1d0f5983c89bc2b93f1b5fb55f9e252744b5/ofl/notosans) | [OFL](noto-sans-OFL.txt) |
| `lxgw-wenkai-lite.woff2` | [霞鹜文楷 Lite v1.530，LXGWWenKaiLite-Regular.ttf](https://github.com/lxgw/LxgwWenKai-Lite/releases/tag/v1.530) | [OFL](lxgw-wenkai-lite-OFL.txt) |
| `zcool-xiaowei.woff2` | [站酷小薇体，Google Fonts `4662aa0`](https://github.com/google/fonts/tree/4662aa00aa3cbe69de11428b65ead922c2ab9683/ofl/zcoolxiaowei) | [OFL](zcool-xiaowei-OFL.txt) |
| `inter.woff2` | [Inter v4.1，InterVariable.woff2](https://github.com/rsms/inter/releases/tag/v4.1) | [OFL](inter-OFL.txt) |
| `lora-regular.woff2`、`lora-bold.woff2` | [Lora v3.001，官方 Regular 与 Bold WOFF2](https://github.com/cyrealtype/Lora-Cyrillic/releases/tag/v3.001) | [OFL](lora-OFL.txt) |
| `jetbrains-mono-regular.woff2`、`jetbrains-mono-bold.woff2` | [JetBrains Mono v2.304，Regular 与 Bold](https://github.com/JetBrains/JetBrainsMono/releases/tag/v2.304) | [OFL](jetbrains-mono-OFL.txt) |
| `cascadia-mono.woff2` | [Cascadia v2407.24，Cascadia Mono 可变字体](https://github.com/microsoft/cascadia-code/releases/tag/v2407.24) | [OFL](cascadia-mono-OFL.txt) |
| `ibm-plex-mono-regular.woff2`、`ibm-plex-mono-bold.woff2` | [IBM Plex Mono 2.5.0，Regular 与 Bold](https://www.npmjs.com/package/@ibm/plex-mono/v/2.5.0) | [OFL](ibm-plex-mono-OFL.txt) |

从上游 TTF 转为 WOFF2 时关闭表变换。解压后逐表核对原始字节，封装格式处理的 `head` 校验和、压缩标志和独立数字签名 `DSIG` 除外。字形、字库覆盖、名称和许可元数据与所列上游文件一致。霞鹜文楷 Lite 和 Noto Sans SC 的原始文件均无 `DSIG`，仅 `head` 的校验和与压缩标志有变化。[SIL WOFF2 许可说明](https://openfontlicense.org/ofl-faq/)

## MiSans 小米字体

本应用使用小米科技有限责任公司提供的 MiSans 字体。中文和英文分别嵌入 [小米官方字体包](https://hyperos.mi.com/font/download) 中原样的 MiSans Regular 和 MiSans Latin Regular WOFF2，完整许可随应用提供。[MiSans 字体知识产权许可协议](misans-license.pdf)

开发和构建时，Vite 从官方 ZIP 下载所需字节段，校验 SHA-256 后缓存，以便后续离线构建。MiSans 字体文件随应用嵌入，缓存文件排除在 Git 外。
