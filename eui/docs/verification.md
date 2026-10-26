# EUI 内核验证基线

本文定义 EUI 基础能力每次迁移都要重复执行的验证集合。它区分静态检查、自动化测试、
运行时交互和视觉证据；任意一类通过都不能替代另一类。

视觉结构以 [Cell EUI Showcase 总览 v1](../../design/products/cell-eui-showcase/screens/showcase-overview-v1.svg)
为当前评审参考，实际运行入口为 [`ui_showcase`](../../examples/eui/ui_showcase/README.md)。

## 长期验证门禁

从工作区根目录执行，使用锁定工具链与依赖：

```bash
python3 scripts/check_environment.py
cargo fmt --all -- --check
python3 scripts/check_docs.py
git diff --check
cargo test --locked -p eui --lib --tests --examples --features cell_icons/builtin
cargo test --locked -p eui --doc
cargo test --locked -p eui_components --lib
cargo check --locked -p eui -p ui_showcase --target wasm32-unknown-unknown
```

图标示例要求 `cell_icons/builtin`；doctest 另跑，不能由 all-targets 代替。
`--all-targets` 还会执行基准程序；`layout_slots` 默认进行多次预热与采样，
可用 `EUI_BENCH_SAMPLES=2 EUI_BENCH_WARMUP=1` 做有界冒烟，但不会缩小其他基准的数据集。
大型基准应作为单独工作包执行并设置截止，不阻塞常规功能验证。
性能测量须单独使用 release 配方，不能从 debug 冒烟数字推断性能提升。
涉及输入、几何、渲染或应用适配时，再按改动运行 `input`、`math`、`render`、
`eui_winit` 与实际调用方测试。Clippy 按工作包执行，并记录现有告警与新增告警，
不能把历史“零告警”描述当作当前结果。

旧版 Kernel 2 的测试数字只对应 2026-08-19 基线；测试数随能力增长，不固定维持。
每次交付必须记录实际提交、命令、通过/失败/忽略数量及平台限制；本轮见
[类库规整验收](library-cleanup-acceptance.md)。

## 输入与事件矩阵

| 场景 | 必须观察的结果 |
| --- | --- |
| Pointer down/move/up | Capture、Target、Bubble 顺序稳定；拖出边界后捕获仍有效 |
| Scroll | 只滚动指针下最内层可滚动容器，未消费时才向祖先传播 |
| Tab / Shift+Tab | 顺序稳定、可逆，隐藏和禁用控件不参与 |
| Enter / Space / Escape | 只作用于当前焦点或活动 FocusScope，不触发背景控件 |
| 文本与 IME | Preedit 不提前写入值，Commit 写入一次，caret 位置提供给平台层 |
| Copy/Paste/Cut | 编辑命令只发送给当前可编辑焦点，read-only 控件不改变 |
| 拖动中窗口失焦/指针离开 | 捕获目标收到 Pointer Cancel，pressed/dragging 清零且不触发提交 |

## 图层与焦点矩阵

| 场景 | 绘制 | 命中与焦点 |
| --- | --- | --- |
| Popup 位于普通容器内 | 不受父容器裁剪 | Popup 接收事件，外部点击不激活底层 |
| Popup 位于 Window 内 | 高于所属 Window 内容 | 焦点留在 Window stacking context |
| Popup 位于 Modal 内 | 高于 Modal 内容且低于更高 Modal | Tab 不离开 Modal FocusScope |
| 嵌套 Popup | 子 Popup 高于父 Popup | Escape 逐层关闭并逐层恢复焦点 |
| 多个 Window | 活动 Window 位于同级最上方 | 点击 Window 可 bring-to-front |
| Toast/Message | 按系统层顺序显示，不破坏文字批次 | 非交互区域不阻断背景输入 |

## Showcase 运行时检查

使用固定窗口尺寸 1600 × 1000，分别打开以下页面：

```bash
UI_SHOWCASE_PAGE=general cargo run --locked -p ui_showcase
UI_SHOWCASE_PAGE=data-entry cargo run --locked -p ui_showcase
UI_SHOWCASE_PAGE=feedback cargo run --locked -p ui_showcase
UI_SHOWCASE_PAGE=layout cargo run --locked -p ui_showcase
UI_SHOWCASE_PAGE=diagnostics cargo run --locked -p ui_showcase
```

每次涉及输入、图层、焦点或布局的变更，都应保存至少以下证据：

1. 普通页面完整窗口；
2. Dropdown 或 Picker 打开状态；
3. Popover/Popconfirm 由按钮触发后的状态；
4. Window、Popup 与 Modal 同时出现的状态；
5. 容器动态增删控件后的布局；
6. 键盘焦点可见且 Modal 已锁定焦点的状态。

截图属于诊断产物，不放入 EUI 运行时资源目录。需要长期评审的设计稿放入 `design/`，一次性
本机运行证据放入 `/Volumes/App/codex/<任务名>/`；本轮使用
`/Volumes/App/codex/eui-library-cleanup-20261026/`。

## 平台与性能

- 原生桌面必须检查真实拖动、滚动、IME、剪贴板和窗口失焦；
- Web 必须单独执行 `wasm32-unknown-unknown` 检查和浏览器交互；
- 事件路由基准记录命中路径长度与访问节点数；
- Overlay 基准记录可见浮层数量、绘制批次数和命中测试次数；
- 性能结论必须来自测量，不能用单元测试通过代替。
