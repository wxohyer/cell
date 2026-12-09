# cell_project

`cell_project` 编排 UI 无关的项目会话、权限、Command、Revision、Diff、保存与恢复。领域 Adapter
提供编辑、正文编解码和依赖校验；`db` 提供资源与持久身份原语，`cell_storage` 只处理路径和字节。
GUI、CLI、Agent 不另建作者状态或历史，不得绕过正式命令。

## 当前工程格式与兼容边界

| 格式 | 支持的入口 |
| --- | --- |
| `cell-document-project` v3 | 桌面及 Web 编辑器、本地 CLI 新建和编辑默认格式。文档 Provider 的普通可写和只读打开均使用 v3；浏览器也可导入完整的 v3 `.cell` 目录。 |
| `cell-document-project` v2 | 普通打开（包括只读）和浏览器目录导入均拒绝。Native Provider 保留显式离线转换 API，从只读、稳定的源写入新的 v3 `.cell` 目录；当前分支不提供独立 CLI 示例。 |
| `cell-document-project` v1、旧 Reference | 不属于当前文档 reader 或离线升级输入。 |
| `cell-packed-project` v1 | 不属于当前文档 reader 或离线升级输入。独立的 packed 会话/Provider 仍存于源码；CLI 的非文档本地只读入口可对符合其严格格式和授权检查的 packed 工程工作。不把低层旧 API 当成当前产品作者入口。 |

三层入口分别是 [v3 Bootstrap](../db/src/document_storage.rs)、[平台 Provider](src/store.rs) 和
[生命周期命令](src/lifecycle.rs)。v3 Bootstrap、HEAD 的版本字段为整数 `3`；不可变段中
的文档页使用 `CDP3`。这些版本独立于领域正文、`.cellpack` 和运行发行包。

离线转换 API 为 [`DesktopProjectStoreProvider::upgrade_v2_document_project`](src/store/desktop.rs)。它从源 HEAD
读取作者及 Saved，复用领域 Adapter 重包已分页文档，并可调用调用方注入的原始资源转换，
保留项目、资产、作者和 Saved 身份。目标以源序号建立新检查点，不保留旧命令回执明细。
报告与原始资源转换 DTO 的跨平台可见性不提供 Web 升级。
当前分支没有 `upgrade_v2_project` Cargo example；不要把历史示例命令当作当前工具。

## 当前文档会话

- 经 `ProjectLifecycleCommands` 创建，经 `ProjectStoreProvider::open_document_project` 打开；
  Native 先校验格式再取写租约，Web 以 IndexedDB 保存并由浏览器写锁协调单写者。
- 会话从同一 HEAD 验证检查点及有界已提交日志尾（最多 64 帧）。随后按文档点查目录页、
  作者与精确 Saved 根和本次所需依赖；领域 Adapter 解释各自的页组。已提交尾部断链时拒绝恢复。
- 准备/执行均绑定项目、会话、版本、目标身份和当前权限。命令效果与原回执索引由同一 HEAD
  选择，未确认回执最多占 128 个顺序位置、单份 2 MiB、总计 32 MiB。请求方可用
  `acknowledge_observed_command_result` 确认完整结果；退役只推进物理 HEAD，不改变作者或 Saved。
- 每个打开编辑文档的多个视图共享至多 100 项内存 Undo/Redo；关闭最后一个编辑视图释放历史。
  Undo/Redo 是新的作者事务，`SaveAll` 原子选择所有脏文档的精确版本且不占历史步。进程重开
  分别恢复作者和 Saved，历史从空列表开始。
- `CreateAsset`、`SetEntrypoint`、`SaveAll` 可在项目作用域执行；创建复用已注册领域的有界工厂。
  `CreateFolder` 保存显式空目录，`RenameEntry` 可重命名无资源的显式目录及其子目录；资源
  路径上的隐含目录由目录投影派生。作者和 Saved 的入口、目录可分别查询。
- 只含 `content` 的导入资产可由支持分页的领域按原资产 ID 打开。首次有效编辑才将转换前后
  页组纳入事务；若有资源固定引用来源版本，首次编辑或首次发布按引用冲突拒绝。

`Accepted` 进入唯一内存作者状态；`flush_document_recovery` 成功后才可承诺相应的
`RecoverySynced`；`Saved` 另指向保存选定的版本。正常写入从冻结材料可靠发布，不默认完整回读；
失败不回滚已接受作者，Unknown 按原命令查询、不盲目重试。详见
[作品权威](../docs/architecture/editor-interaction-command-contract.md)、[持久化与恢复](../docs/architecture/project-memory-persistence-contract.md)
和[存储与类型解耦](../docs/architecture/storage-type-independence-contract.md)三项强制契约。

### Native 段维护

在支持本地挂载锁的文件系统上，会话固定读代。保存成功或释放最后视图可调度回收，
`maintain_document_storage` 可报告盘点、删除逻辑字节和读者延期。回收保护作者、Saved、
检查点/日志、未确认结果和活动历史；按读代延期删除，每批最多 16 段。来源不一致或发布待确认时停止删除。
没有脏修改、编辑视图或 Saved 预览时，可按 Saved 目录不少于 16 段的条件压实，输入限
32 MiB、输出段限 8 MiB，保留身份、版本和结果水位。回执记录逻辑字节、实际分配量另行计量。
见[存储设计](../docs/architecture/document-scoped-project-storage.md)和[课件空间验收](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/document-storage-baseline/course-compaction.md)。

## 接入导航

- [本机工程目录导入浏览器](docs/project-folder-import.md)与[可移植资源包](docs/resource-package.md)：
  整工程复制保留身份，`.cellpack` 交换资源时按领域重映射身份，不能相互替代。
- [内部架构与源码入口](docs/architecture.md)、[项目设置](docs/project-settings.md)、
  [领域发现与准备命令](../docs/architecture/project-domain-discovery.md)。
- [有界暂存](docs/import-staging.md)、[跨资源关系](docs/domain-relations.md)和
  [受管读取准入](docs/managed-read-admission.md)。
- [远程项目 Gateway](../docs/architecture/remote-project-gateway.md)：显式 REST v1 接入，不能
  将低层可传输接口解释为当前文档会话对 Remote 的支持。
- [既有 packed/Reference 会话](docs/packed-session.md)：旧 API 和证据的索引。全项目 Undo/Redo、
  受限 owner 合同及旧 Saved 预览不是 v3 可写入口的约束，也不代表对更早工程的兼容。

## 验证

从工作区根执行。Native、wasm 编译和实际浏览器运行是不同验证：

```bash
cargo test --locked -p cell_project -p db
cargo check --locked -p cell_project --target wasm32-unknown-unknown
# 实际浏览器；提供与 Chrome 匹配的 driver，runner 版本匹配锁定的 wasm-bindgen。
CHROMEDRIVER=/path/to/chromedriver \
CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER=wasm-bindgen-test-runner \
  cargo test --locked -p cell_project --lib --target wasm32-unknown-unknown document_session::web::tests::document_project_
```

[Native 文档](src/document_session_tests.rs)、[恢复](src/document_storage_recovery.rs)、
[离线升级](src/document_session_upgrade.rs)、[Web 文档创建/导入/重开](src/document_session_web_tests.rs)
与[首编验收](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/document-storage-baseline/README.md)分别覆盖对应范围。旧收据不能当作 v3
的性能或双平台产品验收。

### 迁移前的领域材料验证

旧 P1 的迁移注册表、升级、回退和半态恢复入口均已退役；其实际范围保留在
[历史验证记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/large-document-p1-progress.md)，与上面的 v2 → v3 离线入口无关。

## Publication 对象无损精简

以下是既有 `ProjectPublisher` 的私有对象兼容合同，不是 v3 文档段格式。

Publication 私有 CAS 支持 `CELLOBZ1`（8 字节标记、8 字节 little-endian 原长度、
zlib 数据）物理封装。CAS 文件名、Head、引用长度和所有校验身份仍以**解压后的原字节**计算；
小对象和压缩无收益对象保留 raw。旧 raw 文件继续可读；`.cell/objects` 资源库、Content、
恢复日志和公开工程格式不改。读取先核 raw digest，避免旧原文恰好以魔数开头时误判。
解码最多 512 MiB，Catalog/Session 的 header 验证仍限制 64 MiB；拒绝超限、截断、
尾随数据和错误 digest。调用方的逻辑字节预算不会被压缩绕过。

`ProjectPublisher::compact_objects(expected_head, check_writer)` 只改变私有 CAS 的物理表示，
保留全部版本、恢复帧、撤销重做和旧说明文字，不做垃圾删除或历史截断。调用方必须先完整备份，
在候选副本上持有原有 Project writer lease，使用 `check_writer` 复核租约所有权/健康；
入口、每次替换前和出口复核 Head，拒绝未决 publication intent。每个对象先验证逻辑身份，
再原子替换并读回；中途失败只留下可共同读取的 raw/压缩混合对象，可安全重试。
候选必须通过会话打开、保存、冷开和撤销重做验收，才由 Host 在无写者时替换原项目。

**兼容范围**：新 reader 同时读旧 raw 与新封装；旧版本程序不能读压缩文件。
部署新程序后再交换项目，旧程序回退必须使用完整备份。此能力节省磁盘重复 JSON，
不声称消除全量语义历史的内存/序列化成本；领域适配器仍应产生局部 Diff。

新 Project Command 请求的 `label` 和 `merge_key` 各最多 1024 UTF-8 字节；
共享会话准入在任何作者写入之前以 `BudgetExceeded` 拒绝超限请求，不静默截断。
旧历史说明继续完整读取，撤销重做不会因旧说明超限而失效。

完整执行顺序、兼容边界和验证语义见[项目历史无损精简](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/project-history-compaction.md)。
