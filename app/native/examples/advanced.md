---
title: 岛屿观测手册
litemark_tables:
  0:
    columns:
      观测站: {type: text, width: 176}
      进度: {type: single_select, options: [已归档, 复核中, 待采集], width: 115}
      样本: {type: multi_select, options: [海水, 砂砾, 藻类], width: 157}
      日期: {type: date, width: 162}
      换算: {type: text, width: 110}
  1:
    columns:
      网址: {type: url, width: 305}
      说明: {type: text, width: 230}
---

# 岛屿观测手册

## 列设置

下表使用模拟观测数据。Mac 上双击表头，可按日期排序，或输入「海水」筛选并复制所选行。

| 观测站 | 进度 | 样本 | 日期 | 换算 |
| :--- | :---: | :--- | :---: | ---: |
| **北岸灯塔** | 已归档 | 海水, 藻类 | 2026-06-15 | $x^2$ |
| [南湾码头](#矩阵与根式) | 复核中 | 砂砾 | 2026-06-12 | $\sqrt{x}$ |
| 白石滩<br>东侧样点 | 待采集 | 海水, 砂砾 | 2026-06-18 | $2x+1$ |
| 西堤 | 已归档 | 海水 | 2026-06-13 | $x/2$ |

## 矩阵与根式

设 $v = (x,y)$，两个方向的观测值分别为 $x$ 和 $y$。向量长度为 $\sqrt{x^2+y^2}$。

$$
A = \begin{bmatrix} a & b \\ c & d \end{bmatrix}
\qquad
m = \frac{1}{n} \sum_{i=1}^{n} x_i
$$

## 公式与 Mermaid

对曲线 $y = x^2$ 进行积分。

$$
\int_0^1 x^2 \, \mathrm{d}x = \frac{1}{3}
$$

~~~mermaid
flowchart LR
  A[现场采样] --> B[记录数据]
  B --> C{复核通过？}
  C -->|是| D[归档]
  C -->|否| E[补充观测]
~~~

~~~mermaid
sequenceDiagram
  participant A as 观测员
  participant B as 数据站
  A->>B: 提交样本记录
  B-->>A: 返回观测编号
  A->>B: 上传复核结果
  B-->>A: 确认归档
~~~

## 参考资料

| 项目 | 网址 | 说明 |
| :--- | :--- | :--- |
| JustMD | https://github.com/maxxie6418/JustMD | 阅读器源码 |
| Mermaid | https://mermaid.js.org/ | 图表语法参考 |

[回到观测表](#列设置)
