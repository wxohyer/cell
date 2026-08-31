# cell_project

`cell_project` 是 UI 无关的项目会话编排层。当前 M1 只实现 Project Revision、Command、Snapshot、
Diff、Adapter 和内存状态机契约；尚未打开真实 `.cell/` 工程、取得写租约、持久化事务或接入
Explorer/编辑器。

## 边界

- 依赖 `cell_id`、`cell_permission`、`cell_storage`、`cell_semantics` 和 `db`；
- 不依赖 `eui`、`eui_components`、`eui_winit`、渲染、应用或具体领域实现；
- 领域能力通过 `ProjectResourceAdapter` 和 `ProjectOperation` 注册；
- `db` 继续拥有 Catalog、Revision、Blob、Checkpoint 和可逆历史内核。

架构见[项目会话、单一 Explorer 与统一事务系统](../docs/architecture/project-session-explorer.md)，
执行顺序见[实施计划](../docs/development/project-session-explorer-implementation-plan.md)。

## 验证

```bash
cargo test -p cell_project
cargo check -p cell_project --target wasm32-unknown-unknown
```
