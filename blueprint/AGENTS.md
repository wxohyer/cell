# 蓝图执行与运行子系统规范（`blueprint*` · `runtime/` · `player/` · `publish/` · `release/`）

> 顶层契约：[Cell 顶层架构契约](../docs/architecture/architecture-contract.md) · 触及函数库/SDK/Wasm 执行器时必读 `.agents/rules/domain-wasm-library.md`。

## 1. 模块职责与依赖约束
- `blueprint_definition` 只承载纯作者 DTO、稳定 ID 与结构预算（仅依赖 `cell_id` 与 `serde`）。
- `blueprint` 与 `cell_runtime` 拥有运行时图求值、类型化值、有界执行预算、任务调度与调试检视协议。
- `cell_player`、`cell_publish`、`cell_release` 负责只读运行宿主与 `.cellapp` 发布容器。
- **架构禁区**：运行期只消费冻结/编译后的程序与绑定计划，**严禁反向依赖 `editor/*`、`frontend/*` 或读取 EUI Widget 状态**；严禁为特定课件硬编码节点或时间特判。

## 2. 对外公开边界（触碰须执行跨模块验证）
- `blueprint_definition/src/lib.rs`、`blueprint_definition/src/function_library.rs`（触碰持久作者定义须核对 [格式基线](../docs/architecture/format-baseline.md)）
- `blueprint/src/lib.rs`、`blueprint/src/program.rs`、`runtime/src/lib.rs`
- `blueprint_function/src/lib.rs`、`blueprint_function_wasm/src/lib.rs`、`release/src/lib.rs`

## 3. 模块内局部隔离准则
- 在不改变 `blueprint_definition` 序列化结构与公开 VM Trait 的前提下，VM 内部指令优化、调试断点局部逻辑、内置纯算子单测均属子系统内部闭环变更。
- 所有循环、递归、集合分配与外部 Wasm 调用必须受 `ExecutionLimits` / 沙箱配额约束，跨挂起（Yield / Delay）不重置单次调用总预算。

## 4. 子系统局部验证命令
- `cargo test --locked -p blueprint_definition -p blueprint -p cell_runtime --lib`
- 函数库/Wasm 变更：`cargo test --locked -p cell_blueprint_function -p cell_blueprint_function_wasm`
- 跨平台兼容：`cargo check --locked --target wasm32-unknown-unknown -p blueprint -p cell_runtime`
