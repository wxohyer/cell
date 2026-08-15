# Cell Blueprint 编辑器视觉稿

本目录保存 `cell_blueprint` 的页面和业务状态设计。当前实现能力与边界以
[`../../../app/cell_blueprint/README.md`](../../../app/cell_blueprint/README.md)
为准，视觉稿不得把提案描述为已实现功能。

## 资源分区

- [`flows/`](flows/README.md)：创建节点、连接、编辑属性、运行与停止等任务流程。
- [`screens/`](screens/README.md)：编辑器完整窗口和响应式布局稿。
- [`states/`](states/README.md)：选择、连接错误、运行、空图和失败等状态。
- [`branding/`](branding/README.md)：程序图标与产品识别资产。

## 当前视觉稿

- [蓝图节点视觉系统 v1](states/blueprint-node-visual-system-v1.svg)（`review`）
- [蓝图节点视觉规格 v1](states/blueprint-node-visual-system-v1.md)
- [Cell Blueprint 工作台 v1](screens/workspace-interface-v1.md)（编辑、调试与 Agent）
- [Cell Blueprint 程序图标 v1](branding/README.md)（`review`）

## 实现映射

| 视觉范围 | 实现位置 |
| --- | --- |
| 工具栏、侧栏、画布和状态栏尺寸 | `app/cell_blueprint/src/layout.rs` |
| 界面组合、命中和应用交互 | `app/cell_blueprint/src/ui.rs` |
| 节点、Pin 和贝塞尔连线表现 | `app/cell_blueprint/src/shape.rs` |
| 通用控件和设计令牌 | `eui/src/` |

设计时应同时覆盖 macOS 触控板与鼠标交互，并检查桌面和 Web 布局。产品级行为规范见
[`../../../docs/product/ui/blueprint-editor.md`](../../../docs/product/ui/blueprint-editor.md)。
