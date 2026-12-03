# 内置阅读字体

这些 WOFF2 文件随应用资源提供，WebView 在对应字体被选用时按需加载。字体按各自随附的 SIL Open Font License 1.1 许可使用。

| 资源 | 上游版本与来源 | 许可 |
| --- | --- | --- |
| `noto-sans-sc.woff2` | [Noto Sans SC 2.004-H2，Google Fonts `a85815a`](https://github.com/google/fonts/tree/a85815a42757630ce188fdad368c2dfc444d4773/ofl/notosanssc) | [OFL](noto-sans-sc-OFL.txt) |
| `noto-sans.woff2` | [Noto Sans 2.015，Google Fonts `8b0a1d0`](https://github.com/google/fonts/tree/8b0a1d0f5983c89bc2b93f1b5fb55f9e252744b5/ofl/notosans) | [OFL](noto-sans-OFL.txt) |
| `lxgw-wenkai-lite.woff2` | [霞鹜文楷 Lite v1.530，LXGWWenKaiLite-Regular.ttf](https://github.com/lxgw/LxgwWenKai-Lite/releases/tag/v1.530) | [OFL](lxgw-wenkai-lite-OFL.txt) |

从上游 TTF 转为 WOFF2 时关闭表变换。解压后逐表核对原始字节，`head` 中由封装格式处理的校验和与压缩标志除外。字形、字库覆盖、名称和许可元数据与所列上游文件一致。中英文显示范围由应用的 CSS 配置控制。
