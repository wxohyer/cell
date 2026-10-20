# 数学公式 Widget 实施与验收

设计与范围见 [设计文档](math-formula-design.md)。本轮从
`a2a39b0799f93fd6a239290f33b6650d8e0b90f4` 开始；按阶段提交，以下状态在验证后更新。

## 当前状态

| 阶段 | 范围 | 状态 |
| --- | --- | --- |
| F1 | 有界 LaTeX 解析、基线度量、数学布局 | 自动化门通过，独立阶段提交 |
| F2 | MathFormula Widget、Slot、主题、错误和缓存 | 自动化门通过，最终视觉见 F4 |
| F3 | 内置标签、Text 绑定、样式和纯作者校验 | 自动化门通过，独立阶段提交 |
| F4 | UI Editor、Showcase 二次函数案例和最终验收 | 回归及 Native/Web 实际展示通过 |

## 生成物与验证口径

运行生成物统一位于 `/Volumes/App/codex/cell-math-formula/`，含 `logs/`、
构建缓存、独立原始提交基线源码、应用包、浏览器构建和截图。

自动化测试及 Computer Use 按用户要求由 GPT-6.1 sol、low 推理代理执行。
编译、测试、真实 Native/Web 运行、视觉、体积各自记录，不相互替代。

全库环境校验发现未实体化的 LFS 资源。EUI 必需字体已从本地 LFS 恢复；
无关模块缺失资源不计通过，也不为本任务下载全库。实际构建结果在下文记录。

## 待补证据

阶段测试、作者保存冷开、Native/Web 实际展示与 v3 内部滚动复验均已完成。

## F1：公式内核与字体度量

新增源码/token/节点/深度/行数/字形预算、带 UTF-8 字节范围的语法诊断、数学盒布局。
文字行保留真实 baseline/ascent/descent/advance；公式直接复用字形图集和规则线/路径。
度量代际区分字体配置与普通像素追加；DPI 变化使 Scene 重新测量。

验证（完整候选工作树，后续 Widget/声明式变更另阶段提交）：

- `cargo test --locked -p eui --test math_formula_parser`：7 组通过。
- `cargo test --locked -p eui --lib`：689 通过，0 失败，1 忽略；包含4组新增几何回归与原字体调用方。
- `cargo check --locked -p eui --target wasm32-unknown-unknown`：通过。
- 原始日志：`logs/f1-eui-lib-test-final.log`、`logs/f1-wasm-check.log`。

初次失败来自新增类型后旧注册数量断言和测试预算样本未达到阈值，已修正对应测试；
没有压制实现错误。旧注册数量修正归入 F3。布局阶段诊断暂以 `0..0` 标记整式，
只有语法诊断承诺精确子串位置。字体适配目前直接放在布局模块，未单拆文件。

## F2：MathFormula 展示控件

提供源码更新、根数学样式、主题样式、精确 Slot、默认无焦点/无指针命中、Text语义，
按 Scene 字体代际保留当前布局。超长源码不保留全文，不截断后当有效输入；错误清除旧几何。
图集资源失败不缓存为永久内容错误，Host 消费错误后可重新准备并恢复。

- `cargo test --locked -p eui --test math_formula`：5 组通过，包含图集失败重试与恢复。
- `cargo check --locked -p eui --target wasm32-unknown-unknown`：通过。
- Native/Web Showcase 候选已编译；最终实际运行与视觉统一在 F4 记录，不将编译当作通过。
- 原始日志：`logs/f2-f3-test.log`。

接口示例及支持范围见 [组件文档](components.md#mathformula)。

## F3：声明式与动态绑定

内置 `MathFormula` 注册为 Slot leaf，源码复用 Text 绑定。静态 factory 通过共享 parser
做无字体校验；绑定新值直接进入有效/错误状态，错误输入不会保留旧公式冒充新值。
CSS/token、显式字段覆盖与主题切换复用正式样式适配器。

- `cargo test --locked -p eui --test math_formula_declarative`：4 组通过。
- 覆盖静态语法/字号/枚举/语义标签拒绝、XML实体、无字体作者校验、同值绑定、类型错误、
  语法错误、超限清源和恢复、主题字段覆盖。
- builtin 数量由56增为57；新增 descriptor 精确断言，旧标签能力保持。
- `cargo fmt --all -- --check`、`python3 scripts/check_docs.py`、`git diff --check` 通过；
  原始记录见 `logs/f2-f3-test.log`、`logs/fmt-check-final.log`、`logs/check-docs-final.log`。

## F4：作品接入与二次函数实验室

新增工具箱与默认公式、属性发现、共享图标及多行公式 Draft 编辑面板；
保留原 `widget.text` 字段与会话回执，不新增作品写入或历史通道。
Showcase 左侧“数学公式”或 `UI_SHOWCASE_PAGE=formulas` 打开实验室。

十个实际 MathFormula 案例：

| 案例 | 内容 |
| --- | --- |
| 01 | 一般式 `y=ax^2+bx+c`，并展示 `a\ne0` |
| 02 | 顶点式 `y=a(x-h)^2+k` |
| 03 | 交点式 `y=a(x-r_1)(x-r_2)` |
| 04 | 对称轴 `x=-\frac{b}{2a}` |
| 05 | 顶点坐标与伸展括号 |
| 06 | 判别式 `\Delta=b^2-4ac` |
| 07 | 求根公式，分式、正负号、平方根和上下标 |
| 08 | 三行 aligned：一般式、顶点式与因式分解 |
| 09 | cases 分段函数与不等式 |
| 10 | 嵌套分式与嵌套根式 |

实时输入、14/24/40px、Text/Display、载入推导、错误示例、恢复和主题切换均复用正式控件。
大公式由水平/垂直 ScrollView 查看，默认不缩小或截断成另一条公式。

自动化结果（GPT-6.1 sol / low）：

- UI Editor：91库测试和26集成测试通过；Frontend最终183通过、0失败、1忽略。
- 公式 Inspector：3组通过，覆盖换行不提交、确认一次、非法/取消零写入和过期候选。
- 正式 Project Command、Undo/Redo、冲突、SaveAll 与 MemoryStorage 冷开同字节：1组通过。
- Showcase完整库：39通过、0失败、1忽略。另含10案例均 Ready、有字形与几何、
  错误清屏恢复、字号/主题、源码框实际尺寸的回归。
- EUI、UI Editor与Frontend wasm检查通过。日志见任务目录的 `logs/f4-*.log`。

实际运行验收发现并修复：ScrollView直接子误用Slot导致启动拒绝、源码框仅设置高度导致零宽、
40px多行公式预览不能纵向滚动。另恢复了本工作树已有的两份测试PNG LFS资源。
对应失败日志保留，最终候选需在修后重新构建；不把旧候选启动尝试计入通过。

Native包位于 `Cell Math Formula.app`，独立 bundle id `dev.cell.ui-showcase.math-formula`；
Web验收服务为 `http://127.0.0.1:18786/`。两者都是本任务本地验收产物。
截图由指定轻量模型的 CUA 捕获，保存在其当前任务记录后归档到 `screenshots/`，
`manifest.json` 记录捕获时间与调用。未使用其它技术替代 CUA 进行截图。

### 体积与性能口径

隔离基线为 `a2a39b07`，使用相同 ui_showcase 宿主、Rust1.99.0、锁定依赖、Release、
Trunk wasm-opt=0。五份字体与两份PNG逐字节一致，新增字体0字节。
最终数字与SHA-256以 `logs/final-size-comparison.json` 为准；Native比较签名前二进制，
签名验收包另记hash，不混用两种体积。最终 v3 同宿主测量：

| 项目 | 基线字节 | v3字节 | 增量字节 |
| --- | ---: | ---: | ---: |
| Native签名前二进制 | 29871440 | 29981008 | 109568（107 KiB） |
| Web wasm | 24913599 | 25041114 | 127515（约124.5 KiB） |
| wasm gzip level9/mtime0 | 10206329 | 10249200 | 42871（约41.9 KiB） |

全部Web文件gzip合计增量42869字节；JS/HTML包含hash文件名，因此与仅wasm压缩增量略有差别。
没有新增第三方公式依赖或字体数据。

Release CPU样本使用预热的共享字体/图集：新实例parse+prepare+draw中位23.542µs、P95 28.042µs；
热缓存draw中位1.958µs、P95 2.083µs；2000条不同源码更新中位13.375µs、P95 33.459µs。
这不包含GPU、进程冷启动或完整RSS，不能作为进程内存泄漏/60FPS保证。
原始日志为 `logs/formula-performance.log`。

### F1–F4边界与限制

- 本轮覆盖上述LaTeX数学子集；没有完整TeX宏包、数学斜体、行内富文本和公式结构编辑。
- 纯语法错误有精确UTF-8字节范围；字形或数学布局错误目前标记整式。
- 保存冷开验证是正式命令与MemoryStorage回归；没有声称实际Cell Editor原生窗口冷开已人工验收。
- 全库环境脚本仍因无关LFS缺失不通过；本任务必需的7项资源已按大小和SHA-256核对，
  记录在 `logs/required-lfs-verified.json`。没有运行与本改动无关的整个workspace全平台验收。

### 最终实际展示证据

GPT-6.1 sol / low 使用 CUA 在 Native 与 Web 分别完成：10个案例图形检查、
14/24/40px、Text/Display、深浅主题、源码有效→非法→修复、外页及内部滚动。
非法源码清除旧式并显示字节诊断，修复后真实图形重新READY。
v3的40px三行推导内部滚到底部可见完整末行，外页保持首部。
两端最终保留24px Display求根公式，可直接演示。

- Native v3签名后二进制SHA-256：`0255e4a84d8bf4f461e55d85a8324e865ac0bdcf7b7dc7afb0dfaeb0ac17fc66`。
- Web v3 wasm SHA-256：`d8b41c073e41cf5979eecce10b9e140c4f3f0998b6a8f4570356715abdfb8674`。
- `screenshots/cua-26.jpg`：最终Native求根演示；`cua-27.jpg`：最终Web演示。
- `screenshots/cua-23.jpg`、`cua-25.jpg`：Native/Web的40px推导内部滚动末行。
- 新增滚动回归1项通过，原始记录为 `logs/f4-showcase-scroll-test.log`。

CUA没有验证实际Cell Editor palette/Inspector窗口、Native磁盘项目冷开和发布运行；
这些环节仅按上述代码/回归范围报告。没有将Showcase操作扩称为完整Editor人工验收。

阶段提交：F1 `6a2358bc`，F2 `520b3973`，F3 `6a14051e`；F4包含本实施记录收尾，
以仓库提交历史为准。本轮不修改工具链或依赖锁文件。

## 后续视觉优化

用户反馈上标悬空后，本轮以F4提交为基线优化字形、脚标及结构间距，默认追加小型数学字体。
F1–F4的“无新增字体/未支持数学斜体”是当时交付边界；当前行为、成本和验收见
[视觉优化](math-formula-visual-tuning.md)，不覆盖历史体积测量。
