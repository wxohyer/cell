# 项目、会话与存储子系统规范（`project/` · `db/` · `storage/` · `resources/`）

> 顶层契约：[Cell 顶层架构契约](../docs/architecture/architecture-contract.md) · 触及事务/持久化/恢复/GC 时必读 `.agents/rules/domain-memory-persistence.md` 与 `.agents/rules/domain-storage-decoupling.md`。

## 1. 模块职责与依赖约束
- `cell_storage` 只负责虚拟路径、字节/范围读写与平台存储后端隔离（Native / Web），**严禁引入资产、权限或具体领域格式**。
- `db` 与 `cell_project` 负责 `cell-document-project` v3 文档分区存储、单写者租约、权限核验、原子发布、单文档 100 步内存 Undo/Redo 与崩溃恢复。
- **架构禁区**：不依赖具体编辑器、UI、渲染或应用；**严禁按任何具体蓝图节点名、UI 控件名或函数库名分支编写存储、预算或恢复特判**。

## 2. 对外公开边界（触碰须执行跨模块验证）
- `project/src/lib.rs`、`project/src/command.rs`、`project/src/session_port.rs`、`project/src/domain.rs`（Domain Adapter 接口）
- `db/src/document_storage.rs`、`project/src/document_storage_pages.rs`（触碰持久字节布局须同步核对 [格式基线](../docs/architecture/format-baseline.md) 与 `scripts/check_format_baseline.py`）
- `storage/src/storage.rs`、`storage/src/async_storage.rs`

## 3. 模块内局部隔离准则
- 未改动上述公开 Trait / Wire 格式的内部优化（如页缓存淘汰、段整理内部算法、恢复诊断测试），属子系统内部闭环变更，无需扫描 `frontend/` 或 `app/`。
- 正常写入不得默认写后完整回读；持久化失败必须保留内存 `Accepted` 状态，不得静默回退到旧磁盘快照。

## 4. 子系统局部验证命令
- `cargo test --locked -p cell_storage`
- `cargo test --locked -p db`
- `cargo test --locked -p cell_project --lib`
- 若触碰持久 schema：`python3 scripts/check_format_baseline.py`
