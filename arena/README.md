# Arena 演练场总览

> 演练场（arena）用于收集在正式接入主程序之前的技术原型、渲染实验与工具链验证，方便快速试错与知识沉淀。

## 目录结构

| 目录 | 说明 | 主要入口 | 补充文档 |
| --- | --- | --- | --- |
| `altas/` | UI 素材生成流程的功能回归测试，验证 `render` 模块中的资产导出能力。 | `cargo test --locked -p altas` | [Altas 功能测试说明](altas/README.md) |
| `console/` | `cell_core::control` 的终端适配器，验证变量、命令、历史与真实交互。 | `cargo run --locked -p console_demo --bin console` | [Console 终端适配器](console/README.md) |
| `cell_eui_console/` | 基于 EUI 的本地 Console 工作台，验证结构化输出、补全、变量编辑与任务进度。 | `cargo run --locked -p cell_eui_console` | [Cell EUI Console](cell_eui_console/README.md) |
| `sdf/` | 使用 wgpu 演示 SDF 网格渲染及相关着色器实验。 | `cargo run --locked -p sdf` | [SDF 实验说明](sdf/README.md) |
| `gaussian_splatting/` | 真实 3D Gaussian 数据、屏幕过滤和 Mesh 共享深度/HDR 的只读渲染实验。 | `cargo run --locked -p gaussian_splatting` | [Gaussian Splatting Lab](gaussian_splatting/README.md) |
| `fluid_lab/` | 独立浅水试验场，含五个场景、交互扰动、液面与网格诊断。 | `cargo run --locked -p cell_fluid_lab` | [Fluid Lab](fluid_lab/README.md) |
| `fire_lab/` | 营火、烟雾的 GPU 体积演化与 EUI 交互试炼。 | `cargo run --locked -p cell_fire_lab` | [火焰试炼](fire_lab/README.md) |
| `fire_editor/` | 基于 EUI Workbench 的营火预设、层级、属性和 3D 预览。 | `cargo run --locked -p fire_editor` | [火焰编辑器](fire_editor/README.md) |
| `fluids_studio/` | 基于 EUI Workbench 的流体模拟与可视化工作台原型。 | `cargo run --locked -p fluids_studio` | [Fluids Studio](fluids_studio/README.md) |

火焰试炼和火焰编辑器都使用工作区根目录的 [Fire 引擎](../fire/README.md)。

## 迭代建议

- **保持文档同步**：每个子目录的 README 聚焦当前原型的目标、运行方式与已知限制；如有重要更新请即时补充。
- **最小可运行**：原型代码可随时运行验证，必要时在 README 中写明依赖前置条件或资源下载方式。
- **复用素材**：`altas` 与 `sdf` 生成的资源放在 `assets/` 下，其他原型可直接复用，避免重复生成。
- **提升成熟能力**：Arena 应用可以快速验证独立布局，但正式领域逻辑先提升到 `blueprint_editor`、
  `ui_editor`、`scene_editor`、`cell_project` 或 `eui_components`，再由 `app/cell_editor` 组合；
  正式 crate 不直接依赖 `arena/*`。

## 如何贡献

1. 在对应子目录中完成实验或工具的实现。
2. 更新子目录 README，说明用途、运行方法、关键设计以及后续迭代方向。
3. 若新增子目录，请在本文档的目录结构表中补充条目，确保导航一致。
以上约定帮助我们快速定位某个实验的背景、运行方式与后续计划，保持演练场的可维护性。
