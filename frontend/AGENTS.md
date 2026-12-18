# 前端工作台与预览州地域法（`frontend/*`）

> 上位法：[最高架构宪法](../docs/architecture/constitution.md) · 涉及拖拽/连续调参/焦点路由时按需阅读 `.agents/rules/domain-input-command.md`。

## 1. 管辖边界与禁区
- 管辖 `asset_preview`（材质/粒子/特效编辑面板与预览）、`blueprint`、`ui`、`scene`、`scene_view`、`resource_browser`、`effect_runtime` 与 `shared`（`editor_ui_shared`）。
- 职责：将 `ProjectSession` 的内存授权快照与临时 `Interaction Draft` 投影为工作台界面，并通过窄输入适配将控件交互转译为领域语义意图或统一 `Project Command` 请求。
- **绝对禁区**：前端面板与预览状态**绝不是作品事实来源**；禁止在前端缓存中私存未提交的正文充当持久化，禁止在 `Update` 拖拽帧直接每帧刷写权威作品历史。

## 2. 对外海关接口（触碰须走跨州通关）
- 各前端子包暴露给 `app/cell_editor` 装配的顶层 `src/lib.rs` 公开组件、意图回调与 ViewModel 结构
- `frontend/shared/src/lib.rs`（跨前端共享基础契约）

## 3. 州内自治与省 Token 准则
- **前端内部 UI 微调高度自治**：修改某个子包内部的面板布局、曲线/数值框交互细节、预览视觉表现或内部辅助模块（如 `frontend/asset_preview/src/particle_editor/*`），只要不改变对外 `lib.rs` 签名与持久文档结构，**严禁去读 `db/`、`project/` 或 `blueprint_function_wasm/`**！
- 连续滑块/曲线拖拽严格保持 `Begin (建 Draft) → Update (仅改预览) → Commit (一次请求) / Cancel (丢弃)`。

## 4. 本州极速验证
- 只跑当前修改的前端子包，例如：`cargo test --locked -p asset_preview --lib`（或 `-p blueprint_editor_frontend` / `-p ui_editor_frontend` / `-p scene_editor_frontend`）
- Web 兼容检查（触及跨平台代码时）：`cargo check --locked --target wasm32-unknown-unknown -p <当前子包>`
