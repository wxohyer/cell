# 项目对象生存期合同（P5 前置）

> **历史归档契约。** 本文已迁入历史归档供设计追溯与旧基线对照，不作为当前现行接口或工程格式依据。现行核心约束见[顶层架构契约](../architecture/architecture-contract.md)及 `.agents/rules/` 下的专项架构契约。

> 2026-10-29，当前源码基线 `cb2e7972`，分支 `codex/large-document-p1`。
> 已批准刷新合同并提前开展 P5-A 只读准备；不是全图 walker 已完成、P5-B/C 已实现或删除授权。
> 本次仅同步文档，编译、测试、Native/Web 运行和真实删除均 NOT RUN。

## 2026-11-19 Native 保存后回收

现行保留窗口继续使用项目的 1000 步 Undo/Redo 和字节预算。新建工程通过严格的
HEAD 版本及读取协议声明启用资格。1.0 工程可做持久清单诊断，后续保存沿用原格式。
下文的 P5 前置状态记录的是 10 月的实现边界。

Native 保存完成后，后台在原工程目录上使用只读挂载运行正式冷恢复校验，另外保留历次发布、
各目录的版本正文、原始正文、请求、差异和初始创建恢复计划。清单还须完整识别保留的
导入、归档和 checkpoint 依赖。遇到不支持的重锚、未能验证的归档谱系或预算不足，任务退出。

首版使用整工程挂载锁保护活跃读者、作者会话及在途存储。只读清单可与编辑并行。
实际清理等待所有项目挂载释放，包含触发保存的会话。每批重新取得目录独占锁和写入租约，
核对保存来源的目录身份、项目 ID、读取协议及清单对应的完整 HEAD。更新的 WAL 或保存
使原清单过期，任务重新盘点。按内容地址删除已验证的候选，并同步本批涉及的父目录。
删除批次和清单均可丢弃。下次可写重开先完成作者恢复，在该会话释放时重新盘点。
期间有实际保存则由保存直接调度，避免同一工程在打开时并行做第二次完整冷恢复。桌面编辑器和 CLI 正常退出时
等待已具备条件的工作收尾，其他进程仍在使用工程时把清理留给后续可写会话。

实际清理要求 Native 后端能验证本地文件系统的跨进程锁和目录身份，其他后端保留读取与保存
能力。已接受但尚未同步的编辑仍遵循原恢复契约。GC 的诊断或失败独立于已确认的保存结果。
新旧工程的盘点、分配空间和进程故障验收见[保存后对象回收验收](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/post-save-object-collection-validation.md)。

## 1. 目的、当前事实与历史依据

ProjectSession 仍是作者状态、历史、发布和恢复的唯一权威；Storage 只管理字节。
本合同区分完整对象身份、引用用途、验证依赖、计费和持有者生命周期，遵守
[输入、Command 与作品权威契约](editor-interaction-command-contract.md)、
[大文档设计](../architecture/large-document-authoring-and-storage-design.md)与
[实施计划](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/large-document-authoring-implementation-plan.md)。
启动与证据状态见[P4–P6 进展](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/large-document-p4-p6-progress.md)，
读取者清单见[P4 消费者](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/p4-document-reader-checklist.md)。

当前 schema 为 **22 Role / 21 typed 对象**：RawBody 以 exact bytes 单列，其余按 typed
Envelope 校验；二者统计口径不同。新增于旧稿的 Folders 与 ResourceArchive 必须登记。
精确 Saved canonical anchor 已在 R2 实现：按 SavedOwner.revision 找不可变 revision.content，
读取唯一 RawBody；当前 Image 只证明领域语义，不提供旧 Saved 字节地址。
R3-C 也已实现 Terminal fact 与详情用途退休：过水位的本结果用途不再冷读 Request/Diff，
原 CID/binding/终态事实保留，查询可返回 ResultDetailsExpired。以上是源码/已有阶段记录事实，
不是本次新运行结论；运行范围以[阶段记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/large-document-p2-p3-progress.md)为准。

2026-10-26 旧稿绑定 R18/R1a `type-checkpoint-r2` 在制快照、Main `bb5760a6`、20 Role，
证据在 `/Volumes/App/codex/cell-large-document-p2-p3-20261025/p5-prep-liveness` 的
`source-binding.json`/`ready.json`，旧文可从 Git 历史追溯。它不再是当前矩阵或当前
BLOCKED 判断的依据；旧“待 R2 Saved 锚”和“所有结果仍冷读 Request/Diff”已被实现替代。
[ADR-0036](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0036-canonical-author-documents-and-staged-persistence.md)的 canonical
规则不变；RawBody 角色名不意味着外部源原排版，二进制/source 原件按各自合同保留。

## 2. 边、身份与计费的共同约束

| 分类 | 合同含义 | 不能推导的结论 |
| --- | --- | --- |
| Root | 明确持有者及生命周期的入口，可在 HEAD 外、内存中或 pre-journal | 只有 HEAD 才是根；观察者取消就解除原恢复根 |
| Strong | 留目标并按其类型、owner、索引/验证上下文展开必要闭包 | 任意 digest 字符串都是递归强边 |
| Shallow | 留并验证目标自身，该用途不递归其所有子引用 | 目标可删或内部其他用途已经验证 |
| WeakCommitment | 该用途只比较身份/摘要/来源承诺，不要求读取目标 | 目标在其它用途下可删 |
| VerificationDependency | 为承诺的重开/恢复/验证实际必读材料，按实际范围保活 | 永久保留全部祖先，或因为非正文就忽略 |
| BLOCKED | 用途、根枚举、退休或读取者覆盖未闭合 | 默认 weak，忽略未知对象继续 sweep |

VerificationDependency 是保留原因，可以对应 Strong 或 Shallow。同一对象按所有保留原因
取 union，Strong 优先；访问状态须区分 shallow/expanded，先 shallow 后 strong 必须升级。
完整身份核 project、role、version、digest、logical length、实际 bytes；同 hash/role 不同长度
等冲突拒绝。ImageId、revision、BlobId 由字段类型和解析上下文解释，不能全局“取最新”。
未知 schema/role、缺块、身份冲突或不完整 roots/lease 必须阻断删除候选。

HistoryLedger、VerifiedRefs/Coverage、quota 和 GC live set 分别建模。baseline RawBody 免费
只表示本账不重复收费；membership siblings 的弱承诺不削弱其它 owner 的当前强根。
VerifiedRefs 证明完整身份的字节/type 已核，不展开 children 或授予全图语义信用；new_objects
仍是待核声明，不能成为唯一 live set。WAL/history/results 逻辑账、全局去重物理 union 和后端
实际可释放字节分别报告。ArchivePart 是账内分组，不是独立持久对象；本文不改预算。

## 3. 当前 22 Role 的引用矩阵

表中是当前读取用途和 P5 必须表达的保留关系，不表示生产已存在完整 typed walker。
上下文含 current author、logical Saved、physical Published、history、proof、result、flight；
同一对象必须按用途 union，不可只按 digest 标记一次。源码入口见第 8 节。

| Role | Strong / Shallow 与当前入口 | 承诺、验证依赖及剩余缺口 |
| --- | --- | --- |
| `RawBody` | Full Image.body 和精确 Saved revision.content 为 Strong 叶子 | exact bytes/领域验证；不是通用引用表。R2 锚已实现，未来 P4 页锚须另登记 |
| `Catalog` | current/selected_resource_catalog/Published 的目录根；Saved witness header.catalog 可 Shallow | revision blobs、dependency pins、retired 身份按用途/版本政策解释；不是全部历史正文永久根 |
| `Settings` | current/selected_settings/Published 及 resource effect 端点 | main 等资产身份按 Catalog/领域解析，不扫描成 blob；无 selected 时依当前合同解释 |
| `Folders` | current/selected_folders、Published 及 folders/resource selection/effect 的前后根 | 路径元数据，CAS 层叶；跨根路径/资产一致性仍须验证，省略字段按正式 loader 处理 |
| `ResourceArchive` | current/selected_archive、FrozenResourceSource、history effect 与保留快照中的 Archive；各 archived owner.image 为 exact Strong | 保留墓碑 metadata/dependencies/entrypoints/owner/codec/revision/dirty_at_delete；不能取当前 ImageId 别名，也不能按 active owner 消失判断死亡 |
| `PublishedCommit` | HEAD 当前提交及其 catalog/settings/owners，当前 folders/archive 等实际根 | parent 不无限强；最新 Save proof 的直接 parent 及实际读取材料是 VerificationDependency |
| `Image` | Full→RawBody，Delta→对应上下文 base logical Image 与 delta；Archive 可直接 exact ImageRef | 核 owner/codec/revision；semantic_digest 是承诺，不能跨索引用全局 ImageId 取 latest |
| `IndexNode` | 完整索引 Branch children/typed Leaf values 强；membership path/value 可 Shallow | siblings 仅该 proof 用途弱；author/saved/images/results/physical 的 value 解释不同 |
| `AuthorOwner` | current author → 对应 ImageIndex 下 image | witness record 可 Shallow；不据此保留整个 witness author 集 |
| `SavedOwner` | logical saved、physical owners、历史 chooser 的精确 revision.content 与语义 Image | witness 值可 Shallow；稀疏无 Saved 合法，logical/physical Saved 独立 union，R2 精确锚已实现 |
| `HistoryEntry` | retained undo/redo entry→effect；Single origin.request 强 | label/charge 不授权退休；每种 Composite 来源按实际验证器处理 |
| `Effect` | Domain 前/后/creation image、delta、正反 Diff；SavedSelection 目标；ResourceTopology/AssetPaths/Folders 等 metadata 前后根及 Archive owner image | metadata witness/path/value 可 Shallow，siblings/header 按用途承诺；resource effects 不能漏 Catalog/Folders/Archive/Settings 或把浅计费直接当全局弱边 |
| `Delta` | Image/Domain effect 的 Strong 叶子（Core CAS 层） | 领域 schema/owner/codec/语义及未来外部资源引用须显式登记 |
| `Diff` | History 正反 Diff、未退休 Terminal 详情、uncovered WAL/latest proof 实际读取用途 | 结果详情用途过期不再强，其他独立路径仍保活；语义 ID 不自动成正文边 |
| `Request` | History origin、未退休 Terminal 详情、SaveCompletion original、有效 WAL/proof 实际读取用途 | binding fact 不等于永远保留完整 Request；过水位仅解除本结果详情用途，不解除其它根 |
| `HistoryNode` | retained undo/redo Branch 子节点、Leaf entry 强 | count/charge 不构成释放授权 |
| `HistoryRoot` | retained State→undo/redo 双栈 | publication_context 是精确绑定；history 账不展开它不代表冷验证所需 publication 可删 |
| `TerminalResult` | results/有效 WAL→Terminal fact 始终读取并核 CID/binding/outcome | Request/actual_diff 按结果退休水位区分；事实独立退休未获授权，达到 fact 上限仍背压 |
| `StateRoot` | CP/WAL、冻结 source/candidate、proof N/tail/M；author/saved/images/results/history/catalog/settings、selected catalog/archive/folders/settings 按上下文强 | witness 内嵌 header 只按 witness 用途展开；仍被 loader 必读的声明 image/验证材料须保活 |
| `WalFrame` | uncovered tip 到 CP 边界、活跃 tail、最新 Save proof；state/source/terminal/entry 按验证器保留 | covered 边界 digest 可仅承诺；new_objects 不是删除授权/完整 live set |
| `Checkpoint` | HEAD→state；save_proof→最新完整 Save frame 及有限验证依赖 | source_state_digest/covered_frame_id 为边界审计承诺；coverage 不等于正文退休 |
| `PublicationPlan` | Intent/活跃 publisher/Unknown→原 plan、source/final HEAD、candidate 与准备根 | source/final digest 是字节绑定；完成交接前不能因尚无 journal 判 orphan |

Catalog/Archive 内 retained version、用户 pin、dependency pin 和恢复承诺的完整政策仍 BLOCKED；
不是 Saved anchor 未实现。P4 新 manifest/page/chunk role/schema 到位后必须先登记，未知即阻断。

## 4. 精确 Saved、Archive 与最新 proof

Saved 读取由 immutable revision.content 决定，Image 只证明语义端点。同一 Image 重新表示、
UndoSave、稀疏 Saved 或当前 owner 退役不能让 anchor 漂移。logical Saved、physical Published、
历史 chooser、最新 proof 和 reader 保护取 union；不能只留当前 selected 集。未来 Chunked
映射由[P4-A0 合同](document-root-read-contract.md)先审，不预设新增重复 raw 字段。

Archive 是可 Restore 的作者状态，包含 exact 历史 ImageRef；load 核 owner/revision/codec 和
正文。current/selected Archive、history effect、chooser、result snapshot 是独立保留用途。
墓碑目录不是物理垃圾目录；dirty_at_delete 与当前 dirty 不互相替代，retired 身份不能复用。

最新 load_save proof 真读 published commit、直接 parent、原 request、冻结 N、原 tail 各 State、
M/K 与结果链；保护实际读取闭包，不递归前一个 Save 的全部 proof，但不把大状态说成 O(1)。
旧 SavedSelection witness 的显式 path、catalog 真读，siblings/source 其余引用按承诺处理；
同一 source 另经 reader/flight/proof 持有时独立升级。PublishedCommit.parent 与 revision.parent
的 metadata 导航不自动授予全部祖先正文可读，完整版本/祖先退休政策仍待明确。

## 5. 结果事实、详情与独立退休

StateRoot.expired_result_snapshots_through 是耐久 ordinal 水位，不是 TTL。load 始终读 Terminal
并核 CID/binding/终态；过水位仅不沿“本结果详情”用途读 Request/Diff。reference_result 保留
accepted IDs/facts，详情已退休明确返回 ResultDetailsExpired，不把当前正文冒作旧结果。

因此不再把所有结果 Request/Diff 一律列为永久强边。History、uncovered WAL、最新 Save proof、
flight/Unknown 等仍独立保活；删除判断必须先 union 所有用途。4096/16 MiB fact 计费背压
不授予 Terminal 退休。未来事实独立退休须另证同 CID 同 payload 查原结果、不同 payload 拒绝、
Unknown 原 plan、晚完成和跨冷开的确定性；不得通过删 fact 绕背压。

## 6. HEAD 外 root holders 与 reader 缺口

| 持有者/阶段 | 必须保护与交接 | 当前事实 / 剩余门 |
| --- | --- | --- |
| current / accepted pending | 当前作者/历史、原 request/receipt/entry、pending refs/objects | 按 lane/epoch/event ordinal/原 prefix 绑定；no-op cursor 可不变，ACK 仅交原 prefix，后续 tail 留根；全图枚举仍待接 |
| flush / projection / worker | 原 HEAD/fence、source、pending prefix、job/projection/candidate/plan/新写对象 | 现 Lane/Flight 已存在；Pending/Projecting/Writing/KnownFailed/Unknown/Confirmed 未安装各阶段与 pre-journal 无窗交接待联合枚举 |
| ReferenceSaveFlight / capture | 冻结 N/sealed M/tail、author/saved/images/results/physical、catalog/archive/folders/settings 与 candidate/原 plan | 原 capture/lane 可复用；完成/取消/晚完成不凭状态名自动释放，按原来源 reconcile 后交接 |
| Intent / Unknown / creation recovery | 原 source/final HEAD、plan/candidate/前驱/创建上下文 | 现原 plan 恢复已有实现；未决根与前后注册全图覆盖待证明，TTL/观察者退出不能清除 |
| import staging / exact pins | pre-HEAD 对象、原包 pins、候选 metadata 与原 CID | seal/cancel/Unknown 分别登记；写出前保护到正式根交接无空窗，完整覆盖 BLOCKED |
| reader / Run / Export / CLI / Native 进程 / Web Tab | 继续按旧根读取的 CAS/manifest/pages、exact revision pins | resident author lease 只保护 RAM；全部消费者与跨进程/Tab GC 可见注册、续读/取消/退出、root generation 保护待 P4/P5-B |
| retained versions / user/dependency pins | 明确承诺可读版本与依赖闭包 | parent metadata 不等于永久版本；不能为配额自动淘汰 pin/current/Unknown/active reader，政策 BLOCKED |

根快照或等价枚举由唯一 Session 权威提供，带 project/owner/state/generation、确切引用与解析
上下文、volatile/durable、取得/交接/释放证据、是否后续读 CAS 和覆盖状态。旧
save_flight_retention_roots 来自旧 saves registry，不自动覆盖新 reference Lane。

P4 可先在对象只增不删条件下接 reader、记录保护缺口；这不证明删除安全。P5-B 必须让
“取得旧根 + 注册 lease”无空窗，新根发布/旧对象复活/reader 注册和 quarantine/sweep 受同一
维护屏障/epoch；逐批复核 root/lease generation 并保护到确认。原 writer guard 保留，但不能
排除只读进程；TTL、窗口关闭、Arc drop 单独不证明可删，lease 不授额外权限。

## 7. 已批准 P5 分片与停止条件

1. **P5-A 可提前只读准备**：刷新当前矩阵、holders 证据表、独立 oracle/正负例、typed dry-run
   输出规格及 P5-B 状态机/故障切点。触及共享 Core 的真实 CAS 只读接线须排在当前包后；
   不增加 writer/格式/配额，不把规格或 oracle 准备称生产 walker 完成。
2. **P5-A 全图退出**：按完整身份/上下文核真实 CAS 与独立 oracle retained union；报告所有
   原因、强/浅升级、unknown/missing/conflict/lease blocker，以及逻辑/物理账，固定
   deletion_authorized=false。不完整根/消费者/schema 不产出可执行删除集合。
3. **P5-B**：全部 holder/reader、维护代际、原 fence/plan、无窗注册与逐批保护联合闭合；
   Native 进程/Web Tab/Run/Export/CLI 并发与退出实测，不靠 writer 排他推定 reader 安全。
4. **P5-C 当前不开**：仅在具体保留政策、B 与 P4 前置闭合后，审可恢复 quarantine/sweep、
   后端删除/Unknown/kill/reconcile、事实独立退休及删后冷开/Undo/pins/Run/export。真实原项目
   仍需具体已确认清理计划；本轮没有删除授权。

现 retention 报告固定 deletion_authorized=false；generic JSON BlobId 扫描不能表达本表，
HEAD 前后相等不是根/reader 原子快照。旧隔离 canary 的后端 remove/故障经验可复用，
不能称当前 reference 22 Role GC 通过。

必留正负例：baseline raw 免费但存活；先 shallow 后 strong；旧 witness sibling 不扩大闭包；
当前 B 强根不被 A 浅 proof 降级；Archive exact 旧 image 非当前别名；logical/physical/稀疏
Saved；latest proof 直接 parent/N/tail/M；原 ordinal ACK/后续 tail；pre-journal/Intent/Unknown/
creation recovery/晚完成；详情过期仍 CID 可核且异 payload 拒绝；旧 root reader 对新 HEAD/
新注册/旧对象复活竞争；每个 quarantine/delete 确认点 kill 冷开。
任一根/身份/版本/lease/复活/Unknown 交接未证明即停止删除，不以磁盘增长、预算或降样例绕门。

## 8. 当前源码导航

以下符号对照 `cb2e7972`；当前源事实与历史运行收据分开，未来变更须重绑，不能沿旧行号实施。

| 文件 | 当前作用 |
| --- | --- |
| [schema.rs](../../project/src/reference_format/schema.rs) | 22 Role、Folders/Archive、ResourceMetadataRoots、Effect、StateRoot 与耐久退休水位 |
| [saved_anchor.rs](../../project/src/reference_format/saved_anchor.rs)、[load.rs](../../project/src/reference_format/load.rs) | revision.content exact anchor、Archive hydrate、Terminal fact/detail 分支与必读闭包 |
| [load_save.rs](../../project/src/reference_format/load_save.rs)、[save_witness.rs](../../project/src/reference_format/save_witness.rs) | 最新 proof 直接 parent/N/tail/M、历史 membership path 与有限承诺 |
| [history_ledger.rs](../../project/src/reference_format/history_ledger.rs)、[closure.rs](../../project/src/reference_format/closure.rs) | Archive exact image、resource effects、浅计费、VerifiedRefs/Coverage；不是全局 GC live set |
| [reference_result.rs](../../project/src/reference_result.rs)、[result_budget.rs](../../project/src/reference_format/result_budget.rs) | facts/ResultDetailsExpired 与独立预算边界 |
| [flush.rs](../../project/src/reference_format/flush.rs)、[reference_save.rs](../../project/src/reference_save.rs)、[publication.rs](../../project/src/reference_format/publication.rs) | Lane/Flight/capture、原 writer guard/plan、pre-journal 发布与未知结果 |
| [retention.rs](../../project/src/retention.rs)、[history.rs](../../project/src/history.rs)、[session_save.rs](../../project/src/session_save.rs) | generic 只读报告及旧 registry 的明确边界 |
| [session_edit.rs](../../project/src/session_edit.rs)、[import_staging.rs](../../project/src/import_staging.rs)、[resource.rs](../../db/src/resource.rs) | resident lease、staging、版本/依赖元数据；联合 root/reader 政策仍待证明 |
