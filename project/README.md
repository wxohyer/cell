# cell_project

`cell_project` 是 UI 无关的项目会话编排层。M1 已实现 Project Revision、Command、Snapshot、
Diff、Adapter 和内存状态机契约；M2 已实现 Desktop `.cell/` MetadataOnly 打开、进程内唯一
Session Registry、单写者租约和 UI 无关 ExplorerSnapshot；M4A 已实现同一原子存储对象内的
可逆资源事务和项目级历史。Content 源文件 staging、Desktop 权威 Catalog 发布以及编辑器领域
接入仍未实现。

## 边界

- 依赖 `cell_id`、`cell_permission`、`cell_storage`、`cell_semantics` 和 `db`；
- 不依赖 `eui`、`eui_components`、`eui_winit`、渲染、应用或具体领域实现；
- 领域能力通过 `ProjectResourceAdapter` 和 `ProjectOperation` 注册；
- `db` 继续拥有 Catalog、Revision、Blob、Checkpoint 和可逆历史内核。

## 当前入口

- `DesktopProjectSession::open`：校验 ProjectWorkspace 并只读取 Manifest/Catalog；
- `DesktopProjectSessionRegistry`：同一进程中一个规范化工程路径只返回一个 Session Handle；
- `ProjectWriteLease`：Desktop 可写工程的非抢占式单写者锁；
- `project_explorer_snapshot`：从 Manifest/Catalog 生成确定性、Content 扁平的只读投影。
- `ProjectResourceSession`：执行 Create/Rename/Move/Duplicate/Delete/Restore/SetEntrypoint，
  校验 expected Revision 与权限，并统一管理有预算的 Undo/Redo。
- `ProjectResourceState`：M4A 的隔离资源工作状态，保存显式目录、可恢复 tombstone 和入口映射；
  `project_explorer_snapshot_from_resource_state` 可投影包括空目录在内的树。

Desktop 第二个写入者会得到显式 Lease Busy；同进程只读 Session 不会被静默升级。M4A 将候选
状态写入单个 `project://session/resource-state.json`，原子替换成功后才发布状态、Revision 和
History；该文件是 M4A 的事务验证边界，不会冒充现有 `catalog.json` 与 Content 已完成联合发布。
M4B 将把它接入正式 Catalog/Content staging。Web 当前可编译共享事务协议，跨 Tab 租约尚未实现。

架构见[项目会话、单一 Explorer 与统一事务系统](../docs/architecture/project-session-explorer.md)，
执行顺序见[实施计划](../docs/development/project-session-explorer-implementation-plan.md)。

## 验证

```bash
cargo test -p cell_project
cargo check -p cell_project --target wasm32-unknown-unknown
```

创建用于三个 Workbench 只读运行检查的临时工程：

```bash
cargo run -p cell_project --example create_project_fixture -- /tmp/ExplorerDemo.cell
```
