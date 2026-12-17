# cell_project

`cell_project` 编排 UI 无关的项目会话、权限、Command、Revision、Diff、保存与恢复。领域 Adapter
提供编辑、正文编解码和依赖校验；`db` 提供资源与持久身份原语，`cell_storage` 只处理路径和字节。
GUI、CLI、Agent 不另建作者状态或历史，不得绕过正式命令。

## 当前工程格式与兼容边界

| 格式 | 支持的入口 |
| --- | --- |
| `cell-document-project` v3 | 桌面及 Web 编辑器、本地 CLI 新建和编辑默认格式。文档 Provider 的普通可写和只读打开均使用 v3；浏览器也可导入完整的 v3 `.cell` 目录。 |
| 其他文档工程版本、旧 Reference 和 packed 工程 | 文档 Provider 拒绝打开与导入，不提供迁移工具。 |

当前结构作为文档工程初始基线，保留现有的 wire 标识。独立 packed 会话仍供非文档入口使用，
不参与文档工程的读取、写入或恢复。

三层入口分别是 [v3 Bootstrap](../db/src/document_storage.rs)、[平台 Provider](src/store.rs) 和
[生命周期命令](src/lifecycle.rs)。v3 Bootstrap、HEAD 的版本字段为整数 `3`；不可变段中
的文档页使用 `CDP3`。这些版本独立于领域正文、`.cellpack` 和运行发行包。

## 当前文档会话

- 经 `ProjectLifecycleCommands` 创建，经 `ProjectStoreProvider::open_document_project` 打开；
  Native 先校验格式再取写租约，Web 以 IndexedDB 保存并由浏览器写锁协调单写者。
- 会话从同一 HEAD 验证检查点及有界已提交日志尾（最多 64 帧）。随后按文档点查目录页、
  作者与精确 Saved 根和本次所需依赖；领域 Adapter 解释各自的页组。已提交尾部断链时拒绝恢复。
- 准备/执行均绑定项目、会话、版本、目标身份和当前权限。命令效果与原回执索引由同一 HEAD
  选择，最多保留 128 份未确认回执，单份 2 MiB、总计 32 MiB。
  索引满时仅回收已确认的位置，仍待确认的回执按原命令身份与描述页中的原始序号查询。
  已回收中间空位的工程应使用支持稀疏回执的版本继续操作，旧程序按位置推断序号，无法核验空位之前的回执。请求方可用
  `acknowledge_observed_command_result` 确认完整结果；退役只推进物理 HEAD，不改变作者或 Saved。
- 已授权文档的 `schema_only` 查询直接读取领域 Adapter 的操作定义，仍校验版本、查询范围和输出预算。
  含外部引用的文档也可查询操作定义，读取正文节点仍须满足来源依赖要求。
- 每个打开编辑文档的多个视图共享至多 100 项内存 Undo/Redo；关闭最后一个编辑视图释放历史。
  Undo/Redo 是新的作者事务，`SaveAll` 原子选择所有脏文档的精确版本且不占历史步。进程重开
  分别恢复作者和 Saved，历史从空列表开始。
- 项目浏览器共用独立的资源历史（会话内最多 100 步），不把移动、改名转成旧内容根回放。
  复制使用域的身份重映射，仅所选集合分配新 ID，集合外引用保留原身份；需要可验证的单一源版本。
  删除与回收站批次指针由同一 Author HEAD 选择。批次复用原始不可变页；恢复校验身份、路径、引用和各角色内容。
  一批最多 128 MiB，单资源最多 48 MiB；回收站最多 100 批，还受元数据页等预算限制。超限拒绝，不自动永久清除。
- 不含回收站时省略 `trash` 字段。旧版严格解码器不能读取带此字段的元数据，包含 Saved 仍保留该字段的情况。
  彻底移除批次会清除当前资源历史；Saved、其他批次及已提交日志仍可能引用其段。只有相关根释放后，原生 GC 才可回收，不保证立即释放空间或安全擦除。
- `CreateAsset`、`SetEntrypoint`、`SaveAll` 可在项目作用域执行；创建复用已注册领域的有界工厂。
  `CreateFolder` 保存显式空目录，`RenameEntry` 可重命名无资源的显式目录及其子目录；资源
  路径上的隐含目录由目录投影派生。作者和 Saved 的入口、目录可分别查询。
- 导入原始图片与高斯模型可通过 `ProjectDocumentResourceImport::raw_preview_source` 生成描述，
  仅导入图片的调用方使用 `raw_image`。两者都由 `ImportDocumentResources` 验证并原子发布，
  入口不直接写存储。
- 只含 `content` 的导入资产可由支持分页的领域按原资产 ID 打开。首次有效编辑才将转换前后
  页组纳入事务；若有资源固定引用来源版本，首次编辑或首次发布按引用冲突拒绝。
- 分页资源命令由 Adapter 声明精确输入。会话从同一 Saved 目录读取已授权的不可变导入描述，
  按项目与资产版本交给 Adapter 校验。命令及历史重放新增的固定引用只允许指向不可编辑的
  导入资源，避免可编辑文档在下次保存时丢失被引用的版本。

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

打包桌面工程前先关闭工程，完整保留隐藏目录 `.cell`。若有 `.cell/document-storage/reader-epoch`，
对应的 `readers/<16 位十六进制读代>.lock` 是持久记录，不是 `.cell/session.lock` 会话租约。
不要按 `*.lock` 批量排除文件。交付前将压缩包解到新目录，实际打开、保存并重开验证。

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
[Web 文档创建/导入/重开](src/document_session_web_tests.rs)
与[首编验收](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/document-storage-baseline/README.md)分别覆盖对应范围。旧收据不能当作 v3
的性能或双平台产品验收。

### 迁移前的领域材料验证

旧 P1 的迁移注册表、升级、回退和半态恢复入口均已退役；其实际范围保留在
[历史验证记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/large-document-p1-progress.md)。

## 桌面项目保存后的对象回收

启用 `memory-first-authoring` 时，桌面项目会话关闭后，后台回收可能取得目录独占锁。
重新打开同一项目时，若共享挂载遇到本进程的回收独占阶段，打开方等待该阶段释放写租约和
目录锁，再尝试一次共享挂载。盘点和等待读者退出期间不持有交接锁。其他进程仍占用目录时，
打开方返回 `LeaseBusy`。写租约检查和项目命令不参与重试。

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
