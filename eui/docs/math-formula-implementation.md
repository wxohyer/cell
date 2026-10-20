# 数学公式 Widget 实施与验收

设计与范围见 [设计文档](math-formula-design.md)。本轮从
`a2a39b0799f93fd6a239290f33b6650d8e0b90f4` 开始；按阶段提交，以下状态在验证后更新。

## 当前状态

| 阶段 | 范围 | 状态 |
| --- | --- | --- |
| F1 | 有界 LaTeX 解析、基线度量、数学布局 | 自动化门通过，独立阶段提交 |
| F2 | MathFormula Widget、Slot、主题、错误和缓存 | 自动化门通过，最终视觉见 F4 |
| F3 | 内置标签、Text 绑定、样式和纯作者校验 | 自动化门通过，独立阶段提交 |
| F4 | UI Editor、Showcase 二次函数案例和最终验收 | 实施中，待验证 |

## 生成物与验证口径

运行生成物统一位于 `/Volumes/App/codex/cell-math-formula/`，含 `logs/`、
构建缓存、独立原始提交基线源码、应用包、浏览器构建和截图。

自动化测试及 Computer Use 按用户要求由 GPT-6.1 sol、low 推理代理执行。
编译、测试、真实 Native/Web 运行、视觉、体积各自记录，不相互替代。

全库环境校验发现未实体化的 LFS 资源。EUI 必需字体已从本地 LFS 恢复；
无关模块缺失资源不计通过，也不为本任务下载全库。实际构建结果在下文记录。

## 待补证据

待完成阶段测试、Native/Web 真实显示、作者保存重开及同宿主体积对比。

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
