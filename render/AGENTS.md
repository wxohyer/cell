# 三维与图形渲染子系统规范（`render/` · `three_d*` · `fire/` · `fluid/` · `animation/`）

> 顶层契约：[Cell 顶层架构契约](../docs/architecture/architecture-contract.md)。

## 1. 模块职责与依赖约束
- `cell_3d` 拥有三维 Scene / Prefab / 材质 / 静态资源纯数据模型、稳定 ID 与有界校验；`cell_3d_tools` 负责来源字节（如 GLB）纯转换，不直接读写项目 Catalog/Head。
- `cell_fire`、`cell_fluid`、`animation` 提供与 UI/窗口解耦的仿真与曲线补间算法。
- `render` 拥有 `wgpu` 上下文、光栅/光追管线、图集与三维视口绘制，只消费冻结的授权快照与规范化资源数据。
- **架构禁区**：渲染层与纯三维模型层**严禁反向依赖 `cell_project`、`scene_editor` 或具体应用**；GPU 缓存与显存派生资源必须绑定完整资源身份与版本，可随时丢弃重建，绝不反写成为作品事实。

## 2. 对外公开边界（触碰须执行跨模块验证）
- `three_d/src/lib.rs`（触碰持久三维文档格式须同步核对 [格式基线](../docs/architecture/format-baseline.md)）
- `three_d_tools/src/lib.rs`、`render/src/lib.rs`、`fire/src/lib.rs`、`fluid/src/lib.rs`

## 3. 模块内局部隔离准则
- 着色器（`.wgsl`）、管线 Pass 参数、HDR 背景采样、火焰/流体解算器内部性能优化，只要不改 `cell_3d` 持久文档结构与 `render` 顶层公开调用签名，均属子系统内部闭环变更，避免牵连 `project/` 或 `editor/`。
- 共享代码须保持 Desktop 与 WebGPU / `wasm32` 的特性与布局对齐。

## 4. 子系统局部验证命令
- `cargo test --locked -p cell_3d -p cell_3d_tools --lib`
- `cargo test --locked -p cell_fire -p cell_fluid -p render --lib`
