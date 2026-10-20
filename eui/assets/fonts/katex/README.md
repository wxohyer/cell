# Cell 数学公式字体

仅供公式显式请求的 `Cell Math` family 使用，普通 UI、等宽字体及其 fallback 不引用本目录。
两个未经修改的 TTF 来自锁定的 `katex@0.16.22` npm 发布包；没有添加公式引擎或运行时依赖。
`Main-Regular` 用于数字、运算符和直立数学符号，`Math-Italic` 用于数学变量与相应希腊字母。

| 文件 | 原始下载位置 | 字节 | SHA-256 |
|---|---|---:|---|
| `KaTeX_Main-Regular.ttf` | [npm 0.16.22 原文件](https://cdn.jsdelivr.net/npm/katex@0.16.22/dist/fonts/KaTeX_Main-Regular.ttf) | 53,580 | `d0332f52868370fd83ae7fa46470f90c8f2eab2fcf12bc4f88080b340c95a830` |
| `KaTeX_Math-Italic.ttf` | [npm 0.16.22 原文件](https://cdn.jsdelivr.net/npm/katex@0.16.22/dist/fonts/KaTeX_Math-Italic.ttf) | 31,308 | `08ce98e51b04d58945a301e639e02b6998af29fdfd61a7b8afdd07bbfc479d4a` |

合计 **84,888 字节**，不含许可证和此说明。实际应用/wasm 增量由最终链接与压缩决定。
下载与字体 metadata 核对日期：2026-10-21。

## 字体授权

TTF 的 name table（ID 13）明确指定 SIL Open Font License 1.1，并包含：

- Copyright (c) 2009-2010 Design Science, Inc. (`www.mathjax.org`)
- Copyright (c) 2014-2018 Khan Academy (`www.khanacademy.org`)
- Reserved Font Name：`KaTeX_Main`、`KaTeX_Math`

本目录 [LICENSE](LICENSE) 保留这两个版权主体、保留字体名称及完整 OFL 1.1 正文。
正文来自 [SIL OFL 官方文本](https://openfontlicense.org/documents/OFL.txt)。
字体文件和其内部名称保持原样；`Cell Math` 仅是 EUI 字体目录的运行时别名。

KaTeX npm 软件包的根许可证为 MIT，完整保存在
[KATEX-PACKAGE-LICENSE](KATEX-PACKAGE-LICENSE)，来源为
[npm 包根 LICENSE](https://cdn.jsdelivr.net/npm/katex@0.16.22/LICENSE)。
软件包的 MIT 声明不替代字体文件明确标记的 OFL 授权。

## 集成

`FontManager::new()` 在原有 5 个 face 之后追加 Regular / Italic，保留原 FontId。
face 注册仅保留字体字节与 metadata，继续由 `ParsedFaceCache` 按需准备字形。
`build_support/font_validation.rs` 统一检查本目录字体是否缺失、是 LFS pointer 或 SFNT 损坏。
