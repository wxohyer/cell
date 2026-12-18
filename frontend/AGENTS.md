# 前端工作台与预览子系统规范（`frontend/*`）

> 顶层契约：[Cell 顶层架构契约](../docs/architecture/architecture-contract.md) · 涉及拖拽/连续调参/焦点路由时按需阅读 `.agents/rules/domain-input-command.md`。

## 1. 模块职责与依赖约束
- 覆盖 `asset_preview`（材质/粒子/特效编辑面板与预览）、`blueprint`、`ui`、`scene`、`scene_view`、`resource_browser`、`effect_runtime` 与 `shared`（`editor_ui_shared`）。
- 职责：将 `ProjectSession` 的内存授权快照与临时 `Interaction Draft` 投影为工作台界面，并通过窄输入适配将控件交互转译为领域语义意图或统一 `Project Command` 请求。
- **架构禁区**：前端面板与预览状态**绝不是作品事实来源**；禁止在前端缓存中私存未提交的正文充当持久化，禁止在 `Update` 拖拽帧直接每帧刷写权威作品历史。

## 2. 对外公开边界（触碰须执行跨模块验证）
- 各前端子包暴露给 `app/cell_editor` 装配的顶层 `src/lib.rs` 公开组件、意图回调与 ViewModel 结构
- `frontend/shared/src/lib.rs`（跨前端共享基础接口）

## 3. 模块内局部隔离准则
- **前端内部 UI 变更闭环**：修改某个子包内部的面板布局、曲线/数值框交互细节、预览视觉表现或内部辅助模块（如 `frontend/asset_preview/src/particle_editor/*`），只要不改变对外 `lib.rs` 签名与持久文档结构，**禁止跨子系统去读 `db/`、`project/` 或 `blueprint_function_wasm/`**。
- 连续滑块/曲线拖拽严格保持 `Begin (建 Draft) → Update (仅改预览) → Commit (一次请求) / Cancel (丢弃)`。

## 4. 子系统局部验证命令
- 只跑当前修改的前端子包，例如：`cargo test --locked -p asset_preview --lib`（或 `-p blueprint_editor_frontend` / `-p ui_editor_frontend` / `-p scene_editor_frontend`）
- Web 兼容检查（触及跨平台代码时）：`cargo check --locked --target wasm32-unknown-unknown -p <当前子包>`
