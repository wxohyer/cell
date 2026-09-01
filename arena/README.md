# Arena 演练场总览

> 演练场（arena）用于收集在正式接入主程序之前的技术原型、渲染实验与工具链验证，方便快速试错与知识沉淀。

## 目录结构

| 目录 | 说明 | 主要入口 | 补充文档 |
| --- | --- | --- | --- |
| `altas/` | UI 素材生成流程的功能回归测试，验证 `render` 模块中的资产导出能力。 | `cargo test -p altas` | [Altas 功能测试说明](altas/README.md) |
| `console/` | `cell_core::control` 的终端适配器，验证变量、命令、历史与真实交互。 | `cargo run -p console` | [Console 终端适配器](console/README.md) |
| `cell_eui_console/` | 基于 EUI 的本地 Console 工作台，验证结构化输出、补全、变量编辑与任务进度。 | `cargo run -p cell_eui_console` | [Cell EUI Console](cell_eui_console/README.md) |
| `cell_blueprint_workbench/` | Blueprint 编辑器独立试炼与项目事务回归入口。 | `cargo run -p cell_blueprint_workbench` | [Blueprint Workbench](cell_blueprint_workbench/README.md) |
| `cell_ui_workbench/` | UI 编辑器独立试炼与项目事务回归入口。 | `cargo run -p cell_ui_workbench` | [UI Workbench](cell_ui_workbench/README.md) |
| `cell_scene_workbench/` | Scene/Prefab 编辑器独立试炼与项目事务回归入口。 | `cargo run -p cell_scene_workbench` | [Scene Workbench](cell_scene_workbench/README.md) |
| `render_demo/` | 最小化渲染示例，保持渲染环境与依赖配置的可编译状态。 | `cargo run -p render_demo` | [渲染 Demo 备注](render_demo/README.md) |
| `render_playground/` | 基于 `render` 模块的交互式渲染沙盒，可加载 GLTF 模型并切换控制模式。 | `cargo run -p render_playground` | [渲染沙盒指南](render_playground/README.md) |
| `main_frame/` | 直接依赖 `eui` 的编辑器主框架原型，验证布局控件的嵌套、缩放与分栏交互。 | `cargo run -p main_frame` | [main_frame 布局验证说明](main_frame/README.md) |
| `sdf/` | 使用 wgpu 演示 SDF 网格渲染及相关着色器实验。 | `cargo run -p sdf` | [SDF 实验说明](sdf/README.md) |

## 迭代建议

- **保持文档同步**：每个子目录的 README 聚焦当前原型的目标、运行方式与已知限制；如有重要更新请即时补充。
- **最小可运行**：原型代码可随时运行验证，必要时在 README 中写明依赖前置条件或资源下载方式。
- **复用素材**：`altas` 与 `sdf` 生成的资源放在 `assets/` 下，其他原型可直接复用，避免重复生成。
- **提升成熟能力**：Arena 应用可以快速验证独立布局，但正式领域逻辑先提升到 `editor`、
  `ui_editor`、`scene_editor`、`cell_project` 或 `eui_components`，再由 `app/cell_editor` 组合；
  正式 crate 不直接依赖 `arena/*`。

## 如何贡献

1. 在对应子目录中完成实验或工具的实现。
2. 更新子目录 README，说明用途、运行方法、关键设计以及后续迭代方向。
3. 若新增子目录，请在本文档的目录结构表中补充条目，确保导航一致。
以上约定帮助我们快速定位某个实验的背景、运行方式与后续计划，保持演练场的可维护性。
