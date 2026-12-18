# 领域编辑与无头宿主子系统规范（`editor/*` · `scene_editor/`）

> 顶层契约：[Cell 顶层架构契约](../docs/architecture/architecture-contract.md) · 触及命令/草稿/自动化协议时必读 `.agents/rules/domain-input-command.md` 与 `.agents/rules/domain-storage-decoupling.md`。

## 1. 模块职责与依赖约束
- `blueprint_editor`、`ui_editor`、`scene_editor` 拥有领域作者规则、纯校验、局部 reducer、正反语义 Diff、分页编解码与 `ProjectDomainAdapter` 实现，以及蓝图到运行图的编译器（`blueprint_compiler`）。
- `cell_editor_protocol` 拥有跨宿主共享线格式、格式基线清单导出与 MCP JSON-RPC 传输骨架；`cell_editor_host` 拥有零 GUI/GPU 的无头 `ProjectSession` 装配与自动化引擎。
- **架构禁区**：本子系统必须保持 **100% 无窗口、无 GPU（禁引 `wgpu`、`render`、`eui_winit`、`frontend/*`）**；只接收设备无关语义 Action / Command，不读取键鼠事件；不自建第二套 Undo/Redo 或文件落盘旁路。

## 2. 对外公开边界（触碰须执行跨模块验证）
- 各领域 Adapter 与语义 Action 入口：`editor/blueprint/src/lib.rs`、`editor/ui/src/lib.rs`、`scene_editor/src/lib.rs`
- 共享协议与无头宿主接口：`editor/protocol/src/lib.rs`、`editor/protocol/src/format_registry.rs`、`editor/host/src/lib.rs`、`editor/host/src/automation/schema.rs`

## 3. 模块内局部隔离与属性解耦准则
- 新增或调整领域对象属性时，优先在所属领域的属性 Schema / 描述符中声明并复用通用 `property_set` / 局部记录通道，避免跨层新增专用顶层命令枚举。
- 仅涉及单个领域内部的校验规则、编译诊断或局部 reducer 修复时，直接在本包内完成无头单测，无需启动 GUI 应用或扫描 `frontend/`。

## 4. 子系统局部验证命令
- 蓝图编辑/编译：`cargo test --locked -p blueprint_editor -p blueprint_compiler --lib`
- UI / Scene 编辑：`cargo test --locked -p ui_editor --lib` 或 `cargo test --locked -p scene_editor --lib`
- 无头宿主与协议：`cargo test --locked -p cell_editor_protocol -p cell_editor_host --lib`
