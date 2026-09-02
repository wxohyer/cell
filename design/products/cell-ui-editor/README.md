# Cell UI Editor 视觉稿

本目录保存 Cell UI Editor 的页面视觉设计。当前独立试炼实现能力与边界以
[`../../../arena/cell_ui_workbench/README.md`](../../../arena/cell_ui_workbench/README.md)
为准，视觉稿不得把提案描述为已实现功能。

配色、字体层级、面板/字段/芯片规则直接复用
[Cell Blueprint 视觉设计](../cell-blueprint/README.md)已确认的深色令牌（`#0C1015`
应用背景、`#171C23` 顶栏与面板、`#151A21` 停靠面板、`#3FB2FF` 强调色等），两款应用
共享同一套 `eui` 基础，不另建一套通用控件样式。

## 资源分区

- [`screens/`](screens/README.md)：编辑器完整窗口与工作模式布局稿。

## 当前视觉稿

- [Cell UI Editor 工作台 v1](screens/workspace-interface-v1.md)（设计、预览与绑定）（`draft`）

## 实现映射

| 视觉范围 | 实现位置 |
| --- | --- |
| 编辑器壳层、停靠面板尺寸 | `app/cell_ui_editor/ui/cell_ui_editor.eui.xml` |
| 颜色、字体、间距令牌 | `app/cell_ui_editor/ui/cell_ui_editor.eui.css` |
| 文档状态、命令与数据绑定 | `app/cell_ui_editor/src/` |
| 通用控件、Inspector 与设计令牌 | `eui/src/` |

设计时应同时覆盖 macOS 触控板与鼠标交互，并检查桌面和 Web 布局。视觉稿中新增的
活动栏、绑定与预览工作台在实现前需先经过设计与开发评审。
