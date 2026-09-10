# Cell

Cell 是一个以 Rust 构建的图形化编程语言与编辑器工作区，目标是在桌面端与 Web
端提供统一的节点编辑、执行、调试、输入和渲染体验。

## 快速开始

使用仓库锁定的工具链和依赖；构建 EUI 应用前先确认 Git LFS 资源已实体化：

```bash
python3 scripts/check_environment.py
```

运行统一正式编辑器（Blueprint、UI、Scene 共用项目会话与历史）：

```bash
cargo run --locked -p cell_editor
```

产品入口和能力边界见 [Cell Editor](app/cell_editor/README.md)。
独立蓝图画布应用与三个 Arena Workbench 用于专项开发、试炼和回归，不替代统一产品入口：

```bash
cargo run --locked -p cell_blueprint
cargo run --locked -p cell_blueprint_workbench
cargo run --locked -p cell_ui_workbench
cargo run --locked -p cell_scene_workbench
```

运行 EUI 验证程序：

```bash
cargo run --locked -p ui_showcase
```

运行工作区测试：

```bash
cargo test --locked --workspace --all-targets
```

上述命令是验证入口，不表示当前提交已通过全部平台验收。普通测试不会执行被 `#[ignore]`
标记的 GPU 截图测试；截图导出也不能代替窗口交互验收。
桌面与 Web 目标的当前入口见[开发指南](docs/development/desktop-and-web.md)，
环境前提、分层门禁和审查基线见[验证矩阵](docs/development/validation-matrix.md)。

## 工作区

| 区域 | 职责 |
| --- | --- |
| `id/` | 全工作区共享的类型化持久 ID、生成器与序列化 |
| `semantics/` | 跨领域语义快照、类型化 Action、Diff 与 Provider 协议 |
| `permission/` | 全工作区共享的能力、作用域、策略与权限判定 |
| `storage/` | 虚拟路径、跨平台字节存储、原子替换与范围读取 |
| `project/` | UI 无关的项目会话契约、MetadataOnly 打开、单写者租约与 Explorer 投影 |
| `core/` | 全工作区共享的 ECS、运行时变量、命令与控制事件 |
| `console/` | 平台无关的 Console 会话、脱敏历史、输出与补全展示模型 |
| `math/` | 数学、几何和通用算法 |
| `graphics/` | CPU 二维绘制协议、UI Mesh 与 SVG |
| `icons/` | 图标源包、分类、稳定引用、注册与 SVG/PNG CPU 光栅化 |
| `blueprint/` | 运行时图、节点语义、执行与调试 |
| `db/` | 统一资源目录、内容寻址版本、工程文档模型、事务、历史与持久化 |
| `input/` | 平台事件到语义 Action 的转换 |
| `eui/` | 保留式 UI、布局、控件和事件传播 |
| `eui_components/` | 基于 EUI 的应用级组合控件、展示模型和工作区结构 |
| `eui_project/` | ProjectSession 到 EUI 的共享投影与 Explorer 集成适配 |
| `eui_control/` | Control 命令到 EUI 宿主策略的可复用适配器 |
| `eui_winit/` | EUI 桌面窗口、输入和 GPU 提交的共享平台集成 |
| `render/` | wgpu 渲染上下文、UI 绘制、静态三维基础颜色预览和帧调度 |
| `editor/` | 平台无关的蓝图编辑状态与图编译 |
| `ui_editor/` | 平台无关的 UI 文档、层级、绑定与项目适配 |
| `three_d/` | 三维作者文档、稳定 ID 与纯校验；Scene/Prefab 与静态 Model/Material/Texture 格式 |
| `three_d_tools/` | 有预算的三维来源转换、身份 sidecar 与逐块输出 |
| `scene_editor/` | Scene/Prefab 项目 Adapter、语义编辑与三维来源导入接入 |
| `app/cell_editor/` | Blueprint、UI、Scene 的统一项目 Workbench 组合根 |
| `arena/cell_*_workbench/` | 三个领域编辑器的独立试炼与回归入口；成熟能力提升后由 `cell_editor` 集成 |
| `animation/` | 动画曲线、序列和运行时调度 |
| `perf/` | 与应用无关的性能样本、统计和报告格式 |
| `app/` | 可执行应用与组合根 |
| `arena/` | 实验、原型和回归验证程序 |

`db/` 是正式的持久化 crate；项目级文档统一位于 `docs/`。

## 文档导航

- [文档中心](docs/README.md)
- [产品愿景](docs/product/vision.md)
- [视觉设计工作区](design/README.md)
- [UI 产品规范](docs/product/ui/README.md)
- [系统架构](docs/architecture/overview.md)
- [模块边界](docs/architecture/module-boundaries.md)
- [依赖规则](docs/architecture/dependencies.md)
- [图标资源与接入](icons/README.md)
- [Cell 3D 资源与现代渲染设计（提案）](docs/architecture/three-d-asset-system.md)
- [运行时控制系统](docs/architecture/runtime-control.md)
- [统一 ID 系统](docs/architecture/id-system.md)
- [统一权限系统](docs/architecture/permission-system.md)
- [跨平台存储系统](docs/architecture/storage-system.md)
- [文档与资源管理系统](docs/architecture/document-resource-system.md)
- [项目会话、单一 Explorer 与统一事务系统](docs/architecture/project-session-explorer.md)
- [远程项目 Gateway 与会话协议](docs/architecture/remote-project-gateway.md)
- [Cell Console 系统](docs/architecture/console-system.md)
- [构建与测试](docs/development/build-and-test.md)
- [验证矩阵与平台验收](docs/development/validation-matrix.md)
- [2026-09-10 main 审查与优先事项](docs/development/cell-project-review-2026-09-10.md)
- [性能基准测试](docs/development/performance-benchmarking.md)
- [架构决策记录](docs/adr/README.md)
- [Arena 演练场](arena/README.md)

## 支持范围

工作区以 Rust、wgpu 和 winit 为主要技术基础，多数 crate 使用 Rust 2024 edition。
桌面端是日常开发和
调试入口；部分应用同时支持 `wasm32-unknown-unknown`。具体支持范围以各应用
README 和[平台模型](docs/architecture/platform-model.md)为准。

尚未完成的功能应记录在 Issue 或里程碑中；README 只描述当前可以验证的能力。
