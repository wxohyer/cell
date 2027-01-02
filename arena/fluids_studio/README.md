# Fluids Studio

基于 `eui` 与 `eui_components::Workbench` 搭建的流体模拟与可视化工作台原型，位于 `arena/fluids_studio`。

## 运行与测试

```bash
cargo run --locked -p fluids_studio
cargo test --locked -p fluids_studio
```

## 架构说明

- **依赖边界**：仅依赖 `eui`、`eui_components`、`eui_winit`、`cell_icons`、`math`、`wgpu` 与 `anyhow`，不依赖 `cell_fluid` 或 `fluid_lab`。
- **Workbench 主界面**：
  - `ActivityBarSlot`：场景预设、发射器与边界、求解器、渲染视图、工作台设置。
  - `TitleBar`：命令入口与 Workbench 内置布局控制按钮。
  - `PrimarySideBar` / `SecondarySideBar` / `PanelRegion`：基于 `SideBarHost` 的多标签页侧栏与底部诊断/输出面板，支持折叠、拖拽缩放与面板换位。
  - `EditorArea`：基于 `WorkbenchViewGrid` 承载中央 `ImageViewport`（3D 视口）。
  - `BottomBar`：工作台状态栏。
