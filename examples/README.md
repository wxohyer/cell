# Cell 使用案例

`examples/` 用于放置可从 Cell 主工作区独立运行的小型使用案例。这里的项目只通过
相对路径引用 Cell 的 formal crates，不要求修改本目录之外的源代码、`Cargo.toml`
或文档。

## 目录约定

- 每个案例保持独立 Cargo package，并纳入根 workspace 统一检查。
- UI 示例默认使用 EUI 的 XML/CSS 声明式构建；Rust 只负责窗口装配、绑定和事件响应。
- 案例自己的 README 必须说明运行命令、验证方式，以及当前覆盖的范围。

## 当前案例

- [EUI 示例](eui/README.md)：布局、控件、Workbench、Plot 和 Showcase。
- [动画示例](animation/README.md)：独立时间与插值逻辑如何接入 EUI。
- Blueprint SDK 示例：[数值](blueprint/numeric_functions/README.md)、[类型化](blueprint/typed_functions/README.md)、
  [字节流](blueprint/buffer_functions/README.md)、[WASM](blueprint/wasm_functions/README.md)。
