# cell_project 内部架构

本文描述 `cell_project` crate 自身的内部分层、运行时对象所有权和关键流程的源码走向，
作为阅读与修改源码时的定位图。跨 crate 的批准决策、不变量与协议见文末相关文档；
本文与代码冲突时以源码为准。

## 定位与边界

`cell_project` 是 UI 无关的项目会话编排层：Editor、GUI、Agent、CLI 对作品的一切修改
都经由它的 Command / Prepared / 发布路径，领域编辑器不另建历史、保存器或作者 Revision。

- 只依赖 `cell_id`、`cell_permission`、`cell_semantics`、`cell_storage` 和 `db`；
  `db` 拥有 Catalog、Revision、Blob、Checkpoint 与可逆历史内核，本 crate 只做编排。
- 不依赖 UI、渲染、应用或具体领域实现；平台差异收在 cfg 分隔的宿主模块内。
- 序列化契约版本为 `PROJECT_SESSION_SCHEMA_VERSION`（当前 1），协议变更须同步推进。

## 当前的文档分区会话

产品作者入口使用 `cell-document-project` v3。先在 [生命周期命令](../src/lifecycle.rs)
及 [Provider](../src/store.rs) 建立项目，随后由 [`ProjectDocumentSessionPort`](../src/document_session.rs)
提供按文档读取和事务。Desktop 与 Web 分别从 [原生接入](../src/document_session_native.rs)和
[浏览器接入](../src/document_session_web.rs) 进入同一 [文档会话内核](../src/document_session_runtime.rs)；
浏览器注册与整工程导入在 [文档项目注册](../src/web_document_registry.rs)。

文档内核选择同一 HEAD 的作者、精确 Saved、检查点和短日志尾；[工程存储](../src/document_storage.rs)
管理目录页和不可变段，领域 Adapter 解释目标文档的页组。打开编辑句柄才建立该文档的会话历史，
保存不重建旧全项目历史。版本识别、普通只读打开和离线升级的边界见 [工程格式](../README.md#当前工程格式与兼容边界)。

## 既有资源会话分层

下表及后续旧 `ProjectResourceSession`、完整 Catalog、全局 `OperationHistory` 与发布流程
描述独立的既有资源会话；本 crate 的端口与领域职责同样适用，但其具体磁盘表示和历史规则
不能套用于当前文档会话。crate 内部按「契约 → 内核 → 接入 → 宿主」组织：

| 层 | 当前模块 |
| --- | --- |
| 契约 | `session_port`、`command`、`error`、`snapshot`、`diff`、`revision`、`identity`、`change_set`、`access` |
| 会话内核 | `history`、`resource_operation`、`transaction`、`prepared`、`authorization`、`session_edit` |
| 发布与恢复 | `publication`、`staging`、`managed`、`session_refs`、`session_recovery`、`retention` |
| 领域接入 | `domain`、`domain_query`、`domain_relations`、`author_read`、`resource_read`、`copy` |
| 导入与外改 | `import_staging`、`import_graph`、`import_prepare`、`project_import`、`resource_package`、`external_plan`、`external_hash_cache` |
| 投影与用户状态 | `explorer_projection`、`user_state_writer` |
| 平台宿主 | `store`、`lifecycle`；Desktop 的 `open`、`registry`、`lease`、`external`、`desktop_startup`；Web 的 `web_session`、`web_lease`、`web_external`、`web_resource_cell`；Remote 的 `remote_http` |
| 支撑 | `host`、`task_host`、`test_support`（仅测试） |

- **契约层**：`ProjectSessionPort` 是编辑器业务层唯一持有的边界，内部拆分为 Query、
  Command、Adapter Registry、External Change 四个子接口；`ProjectSessionHandle` 在原生为
  `Arc`、wasm 为 `Rc`。错误经 `ProjectSessionErrorCode` / `ProjectStoreErrorCode` 稳定区分
  ReadOnly、Busy、LeaseBusy、PermissionDenied、Conflict、Unsupported 等失败。
- **会话内核**：命令校验、授权核对、工作副本与 ChangeSet 准备、Undo/Redo 历史。
- **发布内核**：唯一 Head 的不可变 Catalog/Session 发布、日志恢复、受管状态安装与保留盘点。
- **领域接入**：`ProjectDomainAdapter` 提供编码、Action 与提交校验；`ProjectResourceOperation`
  组成 `ProjectChangeSet`，由会话提交到 `db::OperationHistory`。领域适配器不拥有第二套历史。
- **入口管线**：显式暂存、领域中立候选图与 `.cellpack` / 项目文件夹 / 外部作者文件的受管进入。
- **平台宿主**：Provider 与 Session 的 Desktop / Web / Remote 三份实现共用同一内核。

## 运行时对象与所有权

| 对象 | 定义 | 拥有 |
| --- | --- | --- |
| `ProjectResourceSession<S, G>` | `history.rs` | 存储、ID 生成器、`ProjectResourceState`、`OperationHistory<ProjectChangeSet>`、访问模式、恢复标记、已注册领域 Adapter、最近发布回执与导入注册表 |
| `DesktopProjectSession` / `WebProjectSession` | `open.rs` / `web_session.rs` | 平台宿主：每个已打开会话必有资源内核，组合租约与外改通道并实现四个 Session 子接口；当前投影、历史与 Revision 直接查询内核 |
| `DesktopProjectSessionRegistry` / `WebProjectSessionRegistry` | `registry.rs` / `web_session.rs` | 同一规范化路径（或同一页面同一 `ProjectId`）只返回一个 Session Handle |
| `ProjectWriteLease` / `WebProjectWriteLease` | `lease.rs` / `web_lease.rs` | 单写者凭证；内核不自行判定并发，由宿主在打开与每次写命令前出示 |
| `ProjectPublisher<S>` | `publication.rs` | 发布内核；调用方必须已持有写租约并完成领域校验 |
| `PreparedProjectCommand` | `prepared.rs` | 不可改写、不可序列化的审阅对象，持有已分配身份与候选操作 |
| `ImportRun` / `SealedImport` | `import_staging.rs` | 绑定创建它的 Session 实例与完整 Head 的暂存令牌，不能由请求 JSON 构造 |

`ProjectResourceSession` 对存储泛型化（`S: AsyncStorage`），Desktop 使用原生文件存储，
Web 使用 IndexedDB 权威 + OPFS Content 镜像的 `WebHybridStorage`；wasm 侧经
`WebResourceCell` 借用内核，保证没有 `RefCell` guard 跨越 await。

## 关键流程

### 创建与打开

- 创建经 `ProjectLifecycleCommands`（`lifecycle.rs`）在 Session 存在之前接受带命令 ID 的
  Create，绑定 Host 主体后委托 Provider 原子创建：Desktop 在隐藏 staging 内初始化并验证
  reopen，再用不覆盖目标的原子 rename 一次发布到最终路径。
- 打开（`open.rs`）先只读预检当前格式，再取得写租约、复核并恢复当前事务；受管读取验证
  Head、Catalog 与 Session。只读打开同样持有资源内核，不进行恢复写入，也不会被静默升级为可写。
- Desktop 启动打开由 `DesktopProjectStartup` 统一解析 `CELL_PROJECT_PATH` 与
  `CELL_PROJECT_ACCESS`；非法值阻止启动打开，不退回可写。

### 命令执行与审阅后应用

`execute_command` 的走向：宿主核对租约与外改 → `authorization.rs` 集中判定授权 →
`transaction.rs`（crate 内部）把命令编译为 `ProjectChangeSet`，领域部分经
`ProjectDomainAdapter::apply_action_with_context` 产出正文 → `ProjectPublisher::prepare` →
`publish` → 推进 `OperationHistory` 与 Revision。`dry_run` 只做校验，不是提交令牌。

两阶段路径：`prepare_command` 返回 `PreparedProjectCommand`（含精确 Diff 与已分配身份），
`apply_prepared` 消费它并重新核对 Head、状态、Adapter 注册与当前授权；准备本身零持久写入。
要提交审阅过的精确 Diff 必须保留 Prepared 对象，不能用 dry_run 结果代替。

Project 为领域 reducer 提供只读 `ProjectDomainActionContext`：实际 ProjectId、冻结项目版本与
checked 下一提交版本，不从 Semantic arguments 解码。作者文档 revision 在 Undo 时可回退，
不能用它充当新对象的出生序号。仅显式声明 `requires_local_identity_allocation` 的创建操作
从本次准备的 Project ID generator 分配 nonce；未声明的既有领域继续调用原 source-aware reducer，
不额外分配身份。领域把 nonce 与完整所属身份构成 LocalId，调用方不能选择退休对象编号。
丢弃／dry-run 不发布这些身份；apply_prepared 仍核对原项目版本，Undo／Redo 恢复既有对象而不重新分配。
这不增加作者格式、客户端历史或独立发布权限。

### 发布与恢复

- `ProjectPublisher` 保证唯一 Head（`.cell/HEAD.json`）；提交阶段为
  Prepared → Applying → Applied，回滚为 Reverting → Reverted，恢复验证父 Head 链，
  避免旧日志倒写新内容。
- 所有发布写当前 journal schema 1，含分块/保留依赖（包括 Undo/Redo 激活已有版本），其不可变目标只能是 `.cell/objects/<前两位>/<完整摘要>`。详见
  [有界资源导入暂存](import-staging.md)的「引用式发布」。
- Applying 先逐块安装并 flush，全部校验后才发布 Content / Head；缺块或损坏不伪装成取消，
  部分安装只留下不可变块，不提前推进版本。
- Checkpoint、策略更新、普通命令与 Undo/Redo 共享发布失败隔离；有持久日志的未知结果
  阻止新写入，提交候选调用 db 的重开不变量校验。
- 未接入的 Delta Journal 实验协议已退役。现存 `.cell/session/delta-journal.json` 不参与
  作者状态恢复或发布，原字节保留供诊断；冻结历史旁车的回归测试覆盖只读和可写重开。
- `session_recovery.rs` 保留当前作者恢复帧；显式 `memory-first-authoring` 会话的恢复与保存
  继续受 ProjectSession 的权限、基线和发布门禁约束。
- `retention.rs` 提供只读可达性盘点，没有删除 API。

### 导入管线

```text
begin_import → stage_import_blob* → seal_import     （暂存，不动 Catalog/Revision/Undo）
      ↓
ImportCandidateGraph（局部 key、路径、类型、小描述、暂存块、具名绑定）
      ↓
prepare_import_graph（确定性分配 AssetId/RevisionId，零持久写入，返回 Prepared）
      ↓
apply：全部新资源、目录、Revision 与依赖一笔 ChangeSet 发布，只推进一次 Head
```

Run/Seal 绑定 Session 实例、principal 与完整 Head；准备与应用重新验证全部暂存对象。
预算与逐块校验合同见 [import-staging.md](import-staging.md)；`.cellpack` 与项目文件夹导入
分别见 [resource-package.md](resource-package.md) 与 [project-folder-import.md](project-folder-import.md)，
三者复用同一候选图与发布边界。Remote 在可信上传协议接通前明确返回 Unsupported。

### Undo/Redo 与外改

Undo/Redo 由 `OperationHistory<ProjectChangeSet>` 统一承载，Redo 发布新代次而非回写旧日志；
删除保留退休身份与永久历史。Desktop 经 `DesktopProjectWatcher` 区分 clean reload 与 dirty
conflict；Web 经 `WebProjectGenerationChannel`（BroadcastChannel）传播最新 Revision，提交前
拒绝已观察到新 generation 的陈旧写入。外部作者文件的摘要绑定接收计划见
[项目外部变化](../../docs/architecture/project-external-changes.md)。

## 平台宿主与 cfg 边界

| 关注点 | Desktop（非 wasm） | Web（wasm32） | Remote |
| --- | --- | --- | --- |
| 写租约 | `ProjectWriteLease`：三态进程探测 + 启动身份 + 3 秒心跳 | `WebProjectWriteLease`：Web Locks，`ProjectId` 级非抢占 | 服务端裁决 |
| 存储 | 原生文件存储 | `WebHybridStorage`（IndexedDB 权威 + OPFS 镜像） | REST v1 |
| 外改 | `DesktopProjectWatcher` + `FileStamp` 摘要缓存 | BroadcastChannel generation 通道 | 会话缓存快照 |
| Provider | `DesktopProjectStoreProvider`（`.cell` 工作区） | `WebProjectStoreProvider`（`user://` IndexedDB 索引） | `RemoteProjectStoreProvider` + `HttpRemoteProjectGateway` |
| 注册表 | 规范化路径 → 单 Handle | 同页面同 `ProjectId` → 单 Handle | — |

`remote_http.rs` 实现版本化 REST v1 客户端，允许测试注入 `RemoteHttpTransport`；
未配置生产 Gateway 时不虚构联网能力。平台差异只许留在这些宿主模块与
`cell_storage` 的窄 Adapter 内，内核代码保持 Desktop 与 wasm32 双端可编译。

## 模块索引

| 文件 | 职责 |
| --- | --- |
| `lib.rs` | 模块组织、公共导出与 `PROJECT_SESSION_SCHEMA_VERSION` |
| `session_port.rs` | 会话边界四个子接口、Handle 与稳定错误码 |
| `command.rs` | `ProjectCommand` 枚举、请求 / 结果 / 状态与导入文件项 |
| `error.rs` | `ProjectErrorCode`、诊断与命令错误 |
| `snapshot.rs` | 会话 / 历史 / 条目快照与 `ProjectSessionState` |
| `diff.rs` | `ProjectChange` 与 `ProjectDiff` |
| `revision.rs` | `ProjectRevision` 单调版本 |
| `identity.rs` | `ProjectEntryRef` 稳定条目引用 |
| `change_set.rs` | `ProjectChangeSet` 与依赖影响 |
| `access.rs` | `ProjectAccessMode`：只读 / 可写访问模式 |
| `history.rs` | `ProjectResourceSession`：资源命令、Undo/Redo、导入注册表 |
| `resource_operation.rs` | 资源操作、`ProjectResourceState`、tombstone 与工作副本 |
| `transaction.rs` | 命令到 ChangeSet 的内部编译（`pub(crate)`） |
| `prepared.rs` | 不可改写审阅对象与命令预览 |
| `authorization.rs` | 授权要求集中判定 |
| `publication.rs` | `ProjectPublisher`：唯一 Head、两阶段发布与恢复 |
| `staging.rs` | 当前作品变更到发布 mutations 的编排与精确回执；恢复委托当前 managed / publisher 协议 |
| `managed.rs` | 受管状态序列化与可重启格式安装 |
| `session_refs.rs` | Session schema 1：与领域格式独立版本化的不可变草稿正文 |
| `session_recovery.rs` | 当前作者恢复帧、快照与有界恢复日志 |
| `retention.rs` | 保守只读可达性盘点，无删除 API |
| `domain.rs` | `ProjectDomainAdapter` 领域接入 trait |
| `domain_query.rs` | 授权且绑定 Revision 的分页领域发现 |
| `domain_relations.rs` | 冻结候选 Catalog 上的有预算关系校验描述 |
| `relation_validation.rs` | 准备 / 发布 / 历史移动共用的候选校验实现 |
| `author_read.rs` | 完整作者正文读取，独立于分页语义投影 |
| `resource_read.rs` | 按确切版本与 role 的单块授权读取 |
| `copy.rs` | 复制与身份重映射（`pub(crate)`） |
| `import_staging.rs` | 有界显式暂存：`ImportRun` / `SealedImport` / 预算 |
| `import_graph.rs` | 领域中立候选图与确定性身份分配 |
| `import_prepare.rs` | 候选图准备，写入推迟到 ChangeSet 发布 |
| `project_import.rs` | 完整 `.cell` 目录的有界平台中立验证 |
| `resource_package.rs` | `.cellpack` 打包 / 校验 / 导入 |
| `external_plan.rs` | 摘要绑定的外部作者文件接收计划 |
| `external_hash_cache.rs` | 外改摘要缓存，粗粒度时间戳回退内容哈希 |
| `explorer_projection.rs` | Explorer / Browser 确定性只读投影 |
| `user_state_writer.rs` | 项目级用户状态的按 key 串行合并写 |
| `store.rs` | `ProjectStoreProvider` 契约与 Desktop / Web / Remote Provider |
| `lifecycle.rs` | Session 之前的 Host 绑定生命周期命令 |
| `open.rs` | `DesktopProjectSession`：打开、恢复、四个子接口实现 |
| `registry.rs` | Desktop 会话注册表 |
| `lease.rs` | Desktop 写租约与进程探测 |
| `external.rs` | Desktop 外改监视器 |
| `desktop_startup.rs` | Desktop 启动环境解析 |
| `web_session.rs` | Web 会话、项目索引与注册表 |
| `web_lease.rs` | Web Locks 写租约 |
| `web_external.rs` | BroadcastChannel generation 通道 |
| `web_resource_cell.rs` | wasm 借用纪律：guard 不跨越 await |
| `remote_http.rs` | HTTP REST v1 Gateway 与可注入 Transport |
| `host.rs` | 本地 principal 与权限引导（`pub(crate)`） |
| `task_host.rs` | 项目 future 的平台调度 |
| `test_support.rs` | 测试支撑（`cfg(test)`） |

`publication_import_tests.rs`、`relation_publication_tests.rs` 覆盖跨模块协议；
独立集成测试位于 `project/tests/`（Desktop 与 `web_*` 两组镜像）。

## 相关文档

跨 crate 设计与协议（权威）：

- [项目会话、单一 Explorer 与统一事务系统](../../docs/architecture/project-session-explorer.md)
- [工程容器格式](../../docs/architecture/project-container-format.md)
- [当前受管项目状态格式](../../docs/architecture/project-state-format.md)
- [领域查询与准备命令](../../docs/architecture/project-domain-discovery.md)
- [外部作者文件的接收](../../docs/architecture/project-external-changes.md)
- [远程项目 Gateway 与会话协议](../../docs/architecture/remote-project-gateway.md)
- [Input、Command 与作品权威契约](../../docs/architecture/editor-interaction-command-contract.md)

模块级合同（本目录）：[import-staging](import-staging.md)、[resource-package](resource-package.md)、
[project-folder-import](project-folder-import.md)、[domain-relations](domain-relations.md)。

## 验证

```bash
cargo test -p cell_project
cargo check -p cell_project --target wasm32-unknown-unknown
```

Web 集成测试需要与锁定的 `wasm-bindgen` schema 匹配的 `wasm-bindgen-test-runner`
和本机 Chrome 主版本匹配的 `CHROMEDRIVER`，命令见 [README](../README.md#验证)。
