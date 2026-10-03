# 场景灯光与相机 M1 验证（2026-10-03）

基线设计提交 `e26a42e8`。M1 建立 Scene/Prefab v8、Project Head epoch 15、四种独立灯光组件、相机配置/主相机引用、无窗口 Project 命令和可逆保存闭环。Spot/Area 的真实像素照明属于后续阶段。

- 环境检查确认 LFS 实体化；未修改工具链和 Cargo.lock。
- `cargo test --locked --no-fail-fast -p cell_3d -p scene_editor -p cell_project -p db`：[原始日志](domain-tests.log)，全部目标零失败。覆盖 v8 精确主相机身份、删除清空与 Diff/Undo/Redo、Point/Sun/Spot/Area/Camera 单事务创建、只读、Prefab 唯一根、正式保存重开及未来格式拒绝。
- `cargo test --locked -p render --test static_scene_gpu -- --nocapture`：[Metal GPU 日志](metal-gpu.log)，Apple M4 Metal 38/38 通过。现有 Point/Sun 渲染及资源缓存回归通过；不代表 Spot/Area 照明已经实现。
- `cargo check --locked -p cell_editor -p cell_project -p render --target wasm32-unknown-unknown`：[wasm 日志](wasm-check.log)，编译通过。该命令执行时工作树已包含下一阶段的视口输入草稿；按整个当前源码口径报告，非 M1 提交快照的独立构建。
- `python3 scripts/check_docs.py`、`python3 scripts/workspace_dependencies.py --check`、`cargo fmt --all -- --check`、`git diff --check` 通过。

本阶段未执行新增灯光/相机的实际桌面操作、Web 页面交互或 Spot/Area 像素验收。每阶段通过后再分别补证据。
