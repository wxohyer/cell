# Cell 使用案例

`examples/` 用于放置可从 Cell 主工作区独立运行的小型使用案例。这里的项目只通过
相对路径引用 Cell 的 formal crates，不要求修改本目录之外的源代码、`Cargo.toml`
或文档。

## 目录约定

- 每个案例保持独立 Cargo package，并纳入根 workspace 统一检查。
- UI 示例默认使用 EUI 的 XML/CSS 声明式构建；Rust 只负责窗口装配、绑定和事件响应。
- 案例自己的 README 必须说明运行命令、验证方式，以及当前覆盖的范围。

## 当前案例

- [EUI 布局组件](eui/layout/README.md)：验证 `Panel`、`DockPanel`、`VBox`、`HBox`、
  `GridPanel`、`UniformGridPanel`、`SizeBox`、`Canvas` 与 `TabView` 的声明式组合。
- [EUI Workbench](eui/workbench/README.md)：验证 VS Code 风格工作台的区域布局、显隐、
  换位、拖动和状态恢复。
