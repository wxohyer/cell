# Cell Blueprint 编辑器视觉稿

本目录保存 Blueprint 编辑体验的页面和业务状态设计。当前可视模型与应用集成分别见
[`blueprint_editor`](../../../editor/blueprint/README.md) 和
[`Cell Editor`](../../../app/cell_editor/README.md)，视觉稿不得把提案描述为已实现功能。

## 资源分区

- [工作台操作](../../../app/cell_editor/docs/workbench-workflows.md#蓝图)：创建、连线、编辑和运行的现行入口；视觉流程稿与页面稿一起维护。
- [`screens/`](screens/README.md)：编辑器完整窗口和响应式布局稿。
- [`states/`](states/README.md)：选择、连接错误、运行、空图和失败等状态。
- [`branding/`](branding/README.md)：程序图标与产品识别资产。

## 当前视觉稿

- [蓝图节点视觉系统 v1](states/blueprint-node-visual-system-v1.svg)（`review`）
- [蓝图节点视觉规格 v1](states/blueprint-node-visual-system-v1.md)
- [Cell Blueprint 工作台 v1](screens/workspace-interface-v1.md)（编辑、调试与 Agent）
- [蓝图变量查看器与成员管理 v1](screens/variable-inspector-v1.md)（断点变量、成员声明、函数与虚拟树表，`draft`）
- [Cell Blueprint 程序图标 v1](branding/README.md)（`review`）

## 实现映射

| 视觉范围 | 实现位置 |
| --- | --- |
| 节点图可视状态和编译 | `blueprint_editor/src/model.rs` |
| 画布、节点操作和命中 | `app/cell_editor/src/blueprint_surface.rs` |
| 节点、Pin 和贝塞尔连线表现 | `app/cell_editor/src/blueprint_paint.rs` |
| 通用控件和设计令牌 | `eui/src/` |

设计时应同时覆盖 macOS 触控板与鼠标交互，并检查桌面和 Web 布局。产品级行为规范见
[`../../../docs/product/ui/blueprint-editor.md`](../../../docs/product/ui/blueprint-editor.md)。
