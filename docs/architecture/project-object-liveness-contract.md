# 项目对象生存期合同（P5 前置草案）

> 状态：已完成前置审阅的只读生存期合同与缺口清单；不是最终 GC walker 规范或删除授权。
> 2026-10-26。本文不修改 Core、schema、预算或工具；生产接线仍遵循分阶段计划。
> `BLOCKED` 表示证据或前置合同未闭合；在闭合前不得据此释放对象。

## 1. 目的与证据边界

本合同区分对象自身、引用边、验证读取依赖、计费归属和持有者生命周期。ProjectSession
仍是作者状态、历史、发布和恢复的唯一权威；Storage 只管理字节，不推断领域保留根。
遵守[输入、命令与作品权威契约](editor-interaction-command-contract.md)及
[大文档设计](large-document-authoring-and-storage-design.md)。本文不新增公开 API 或运行时。

[ADR-0036](../adr/0036-canonical-author-documents-and-staged-persistence.md)已批准新作者
文档 canonical 入库。下文 R18/type2 观察中的 raw 表示当前候选实际字节，不能推成保留
外部作者原始排版的新合同；R2 的 Saved 应锚定冻结版本的 canonical 不可变表示，外部
source 原件与二进制资源另按各自规则保留。`RawBody` 角色名也不等于外部源原件。

源码依据冻结于 R18 和 R1a `type-checkpoint-r2`，后者状态为
`SECOND_WIP_TYPE_CHECKPOINT_NOT_FUNCTIONAL_SOURCE_READY`；不是 R1a 最终实现或验收。
两份 `reference_format/schema.rs` 字节相同，SHA-256 为
`de9b2158742973a7440e4836b341893720ced5c237ccda2b1934b722d3f226aa`，包含下表 20 个 Role。
Main 基线提交为 `bb5760a6dd5268800daea33327bc70880700693b`；并发编码后的行号及实现可能变化。
本机证据目录为 `/Volumes/App/codex/cell-large-document-p2-p3-20261025/p5-prep-liveness`，
`source-binding.json` 绑定冻结源码及补充读取文件，`ready.json` 绑定本稿与校验结果。
既有 Core/P5-P6 评审仅用于组织问题，以下分类以源码读取为依据。

本文只认定已查明的边。没有枚举所有领域引用、所有消费者和跨进程读者，也没有运行
Cargo、GUI、GC 或数据删除；不能以本文证明 P3/P4/P5 已完成。

## 2. 边的含义及共同约束

| 分类 | 合同含义 | 不能推导的结论 |
| --- | --- | --- |
| Root | 由明确持有者及生命周期保护的入口；可在 HEAD 外、内存中或尚未写 journal | 只有 HEAD 才是根；观察者取消即可解除根 |
| Strong | 必须保留目标对象，并按目标所处的类型和验证上下文继续保留必要闭包 | 对象内所有 digest 字符串都是递归强边 |
| Shallow | 必须保留并校验目标对象本身；不凭此边递归保留其全部子引用 | 目标可删；或目标内的其他引用已验证/已计费 |
| WeakCommitment | 作为身份、摘要或来源承诺比较；该用途本身不要求读取目标对象 | 目标在任何其他用途下都可删 |
| VerificationDependency | 当前读取器为完成所承诺的重开/恢复/验证必读的材料；按实际读取范围保活 | 额外的永久祖先根；或因为不是作者正文就可忽略 |
| BLOCKED | 边用途、退休协议或消费者覆盖尚未闭合 | 默认 weak、忽略未知 Role 后继续 sweep |

`VerificationDependency` 是保留原因，可同时对应 Strong 或 Shallow；不是绕开保留的第四种弱边。
同一对象经任一 Strong 路径可达时，另一条 Shallow/Weak 路径不能降低其保护等级。
图的访问状态至少区分浅读与完整展开，避免先浅读就错误跳过后来强边。

对象身份须核 project、role、version、digest、logical length 和实际字节；同 role/hash
不同长度等冲突必须拒绝。逻辑去重键不代替完整引用校验；未知版本、坏对象或缺少必读对象
阻挡删除计划。`ImageId`、`AssetRevisionId`、`BlobId`、command binding 的解释由字段类型及
上下文决定，不能对任意 JSON 字符串进行统一递归。见
[ObjectRef 与 schema](../../project/src/reference_format/schema.rs)、
[对象读取校验](../../project/src/reference_format/codec.rs)。

## 3. 冻结 20 Role 的引用矩阵

下表的“根/入口”是已知使用位置，不宣称完整生产枚举已经存在。S1–S8 指第 8 节源码证据。

| Role | 根/入口与已确认 Strong / Shallow | WeakCommitment / VerificationDependency / 未闭合项 |
| --- | --- | --- |
| `RawBody` | `Image::Full.body` 为 Strong 叶子；精确 Saved revision 的原正文必须保活 | 正文内容不是通用 CAS 引用表。精确 Saved anchor 与 mutable ImageIndex 的分离待 R2，**BLOCKED**；不能用 canonical 相等替换原锚点（S1/S2） |
| `Catalog` | 当前 State/Published 的 Catalog 对象本身必留；SavedSelection witness 的 `header.catalog` 为 Shallow | Catalog 内 revision blobs、依赖 pins、checkpoints 需按显式版本/根语义解释；不是全部历史正文永久强边。normal-project 枚举与政策 **BLOCKED**（S2/S3/S8） |
| `Settings` | 当前 State/Published 的 Settings 对象为 Strong 叶子（CAS 层） | `main` 等资产身份由 Catalog/领域关系解释，不扫描成 blob 引用；扩展资源关系由 P3-normal/P4 明确（S1/S2） |
| `PublishedCommit` | HEAD 指向当前提交；当前 catalog/settings/owners 索引必读 | `parent` 非无条件无限 Strong；最新 Save proof 的直接 parent 对象及实际读取材料是 VerificationDependency，详见第 4 节（S2/S4） |
| `Image` | Full → RawBody；Delta → base logical image 的解析对象及 delta，均 Strong | `semantic_digest` 是承诺。必须携带所属 IndexRoot/owner/codec/revision 解析，禁止只用全局 ImageId 找“最新表示”；R2 anchor/未来分块规则 **BLOCKED**（S1/S2） |
| `IndexNode` | 正常完整索引：Branch children、Leaf typed values Strong；membership proof 只保指定 path/value，Shallow | proof 路径中的 sibling 仅承诺。Leaf value role 随 author/saved/images/results/physical 上下文确定，不能脱离上下文复用递归策略（S1/S2/S3） |
| `AuthorOwner` | 当前 author 索引入口；image 按对应 State 的 ImageIndex 解析为 Strong | witness 中的 owner record 可仅 Shallow；不能因此把 witness 的所有 author image 闭包纳入历史（S2/S3） |
| `SavedOwner` | 当前逻辑 saved、physical owners 及 Save selection 的入口；选定 image/revision 原正文须保护 | witness 值本身 Shallow；精确 revision/raw 的最终读取路径待 R2，**BLOCKED**。逻辑 Saved 与 physical Saved 不可合并（S2/S3） |
| `HistoryEntry` | 保留 Undo/Redo 栈的 entry → effect；`Origin::Single.request` Strong | label/charge 不是保活依据；Composite 不凭空补原 request，仍须按实际验证器拒绝不支持来源（S1/S3） |
| `Effect` | Domain 的 before/after/saved-image-at-creation、delta、forward/reverse Diff Strong；SavedSelection 的选定 before/after image Strong | SavedSelection 的 witness Catalog、显式 path/value Shallow；source/header 其余引用、siblings 是相应 proof 用途的 WeakCommitment。完整冻结集的记录不授权扩大正文闭包（S3） |
| `Delta` | Image/Domain effect 的 Strong 叶子（Core CAS 层） | 领域载荷有自己的 schema、owner、codec、语义验证；未来嵌入外部资源引用须登记，不能靠 JSON 扫描猜测（S1/S2） |
| `Diff` | Entry 正反 Diff、Terminal actual Diff 为 Strong 叶子（Core CAS 层） | 结果细节尚未合法退休；Diff 中资产/语义 ID 不自动成为正文强边。领域外部材料合同 **BLOCKED**（S2/S3） |
| `Request` | Entry origin、Terminal、SaveCompletion original 均保留原请求对象 | binding 摘要不能替代完整原请求；CID 去重/原请求校验仍读取它。未来小事实退休方案 **BLOCKED**（S2/S4） |
| `HistoryNode` | retained undo/redo：Branch left/right、Leaf entry Strong | count/charge 不构成释放依据；另一根仍引用时必须保留（S1/S3） |
| `HistoryRoot` | retained State → 双栈 Strong | `publication_context` 是对应 publication 的精确绑定；history ledger 不沿它递归。冷验证另有 publication 参数和读取依赖，不可据此全局标 weak（S2/S3） |
| `TerminalResult` | 当前 results 索引/有效 WAL → Terminal；request、actual_diff Strong | facts 与 details 当前同一 record，所有 results 的 request/diff 仍被冷读；snapshot 字段与显式退休点见第 5 节，最终 body/detail 退休边 **BLOCKED**（S1/S2/S4） |
| `StateRoot` | 当前 CP、有效 WAL、冻结 source/candidate、最新 Save proof N/M 等入口；author/saved/images/results 索引、history/catalog/settings Strong | witness 内嵌 header 只按 witness 上下文解释，不能当完整 StateRoot 展开。当前 cold 还遍历所有声明 image，未裁掉的声明仍为必读依赖（S2/S3） |
| `WalFrame` | uncovered tip 向前至 CP 边界的 frames、最新 Save proof frame、活跃 tail；state/source/terminal/entry 按对应验证器保留 | previous digest 在有效后缀内须解析读取，到 covered 边界只比较。`new_objects` 是声明/账目，未证明完整闭包，不能独立决定 sweep（S2/S4/S5） |
| `Checkpoint` | HEAD → checkpoint.state Strong；`save_proof` → 最新完整 Save frame 及其有限验证依赖 | source_state_digest 为弱审计承诺；covered_frame_id 为边界承诺。reanchored 表与 R1a coverage-only/R2 的最终规则 **BLOCKED**，不能用 coverage 宣告正文退休（S1/S2/S5） |
| `PublicationPlan` | Intent HEAD、活跃 publisher/Unknown → plan；roots、嵌入 source/final HEAD 所需对象受计划生命周期保护 | source_digest/final_digest 为字节绑定；嵌入 HEAD 并非磁盘文件路径。完成并交接后才讨论退休，不能以尚无 journal 判 orphan（S1/S5） |

## 4. logical image、parent 与最新 Save proof

`ImageId` 是逻辑图像身份；`Image` ObjectRef 是某个索引里具体表示的身份。`Images::get`
从该 State 的 image index 解析，检查 owner、codec、revision，Delta 再解析 base。
这些解析边必须进入生存期图，虽然 schema 中并非直接 ObjectRef。物理 publication 的
SavedOwner 与当前解释出的 SavedOwner 可不同；UndoSave 后尤其不能取“当前 latest raw”代替
某个 AssetRevision 的精确内容。R2 必须交付 immutable revision → canonical 不可变正文（P4 后为 manifest）
读取和根映射，再批准最终 Saved walker；本稿不预设新增重复 raw 字段。

当前 `load_save::verify` 先读 `proof.published_commit`，再读其直接 `parent`，用 parent 的
generation/owners 和原 Catalog 验证本次发布；它加载冻结 N 与每个原始 tail frame 的 State，
校验 M，再验证 K、原请求、Terminal、记录和重放结果。因而最新 proof 必须保护这些实际必读
对象及其各自 State 验证闭包。`through_state` 是 M 的精确端点，不能因它也是摘要绑定就删除。

这是有限的 N → 原 tail → M → K 验证，不递归前一个 Save 的完整 proof。
但是每个 N/tail State 内的 history/results/images 仍可能很大，不能把“有限”说成 O(1)。
旧 SavedSelection Entry 走 `save_witness::verify` 的显式 membership path：`source` 通过
内嵌 header 重算引用比对，header 的 Catalog 真读；不读取整个 source StateRoot 或 sibling。
如果同一 source 又被最新 proof/reader/flight 持有，必须按那些独立路径保留。

`PublishedCommit.parent` 和 Catalog 中 `AssetRevision.parent` 的历史导航意义，不自动授予
所有祖先正文永久可读，也不能在仍有 exact pin/用户保留/验证依赖时削弱它。普通 metadata
链与承诺可读版本的集合须由 P3-normal/P5 政策分别列出；完整祖先退休政策 **BLOCKED**。

## 5. 结果事实、详情与计费

`StateRoot.expired_result_snapshots_through` 是显式耐久字段，不是 TTL。当前冷加载仍遍历
results 索引，读取每个 Terminal、完整 Request、actual Diff，验证 CID、binding、cursor 和
outcome。当前 detail 账也按这三个对象计费；字段名中的 snapshot 退休不能授权删除整个结果。

未来可以分开小结果事实、可过期快照/大详情和活动查询，但必须先证明原 CID 的确定结果、
同 CID 不同 payload 拒绝、Unknown reconcile、迟到结果及 PayloadExpired 行为完整。当前代码
没有给出足以据此制定最终 GC 边的统一退休合同，故 snapshot/details 精细退休 **BLOCKED**。
保留原事实不能被实现为“查不到就当未执行”，也不能将当前 Body 偷换成历史结果快照。

history ledger 的 baseline raw 信用只说明该账不重复收费；它不说明对象可删。SavedSelection
Catalog 在 history 账中 Shallow 收费，而 Catalog 中无关 owner 的正文不因此递归收费；这也
不取消无关 owner 自己的 current/Saved/reader 强根。WAL、history、results 各账独立去重，
全局物理 union 单独核算。计费余额、Arc 引用数、压缩后大小和磁盘可释放量不是同一个量。
本文不改变任何预算或现有 admission 规则。

## 6. HEAD 之外必须枚举的持有者

| 持有者/阶段 | 必须保护的材料与交接条件 | 当前覆盖与前置 |
| --- | --- | --- |
| 当前会话与 accepted pending | 当前不可变作者/历史根、原 request/receipt/entry、pending objects/refs；未落盘不削弱接受事实 | R1a type2 的 PendingReservations 是在制机制；最终枚举必须绑定 WAL sequence/原 prefix，不能只按 edit cursor（NoOp 可不推进作者 cursor）。ACK 仅移交原 prefix，后来的 tail 留根（S5） |
| FrozenFlush / worker | 原 confirmed HEAD/fence、冻结 source、pending prefix、projection/job、candidate/plan、新写对象 | Pending/Projecting/Writing/Unknown/Confirmed 未安装阶段均保护；pre-journal 无窗注册、ACK 幂等及失败后材料可恢复须 P3 证明（S5） |
| ReferenceSaveFlight | 冻结 N、当前 sealed M、原接受 tail、physical/source/candidate、original request、plan、准备对象 | Preparing 期间可能继续接受 tail；KnownFailed/Unknown/Confirmed/Complete 不凭名称自动释放。原来源 reconcile 后转移到正式根，晚完成仍消费（S5） |
| Intent / 丢 ACK / Unknown | 同一原 plan/source/final heads、前驱与候选及恢复上下文 | 未知不能盲重试或被 TTL 清理；即使观察者消失，恢复持有者仍需可找回材料。统一新 lane 根枚举 **BLOCKED**（S5/S6） |
| Create / Import staging | 未入 HEAD 的新对象、输入包 exact pins、候选目录、原 CID/创建恢复上下文 | 原子登记或排他 maintenance 阻止删之间二选一须有实证；成功交接、已确认放弃和 Unknown 分别定义。完整 staging 覆盖 **BLOCKED**（S6） |
| 活跃 reader / Run / Export / CLI | 继续按旧根惰性读取的 CAS/manifest/chunks、exact revision pins | 已完全自持有 bytes 的任务与后续还读 CAS 的任务分开；后者首读前取得 GC 可见 lease。全部消费者清单 **BLOCKED**，由 P4 交付（S7） |
| 用户 pin / retained version / dependency | 显式可读版本与精确依赖闭包 | parent metadata 不是默认永久版本；“最近若干/若干小时”未在此批准。normal-project 枚举及策略 **BLOCKED**（S8） |

P3 必须提供唯一 Session 权威下可审计的根快照或等价枚举：完整项目身份、来源/根 generation、
持有者身份与状态、精确引用/逻辑解析上下文、保留原因和移交证据。不要求现在创建名为
RootSnapshot 的新公共 API。旧 `save_flight_retention_roots` 来自旧 `saves()` registry，
不能自动覆盖新 `reference_format::Lane`；必须对照实际持有者逐项证明。

P4 首个惰性 reader 交付前，须完成“取得旧根与注册 lease”无空窗协议、续读/完成/取消、
Session 关闭、跨进程/Tab 失联与权限变化。现有 author root lease 持有 resident body 并检查
Session/当前权限，不等于持久 CAS 的跨进程 root lease；read admission 也只负责数值准入。
TTL、窗口关闭、Arc drop 或取消订阅单独都不足以证明删除安全。lease 不授予额外读写权限。

## 7. 阶段前置与删除门

1. **P3 整体合同**：交付 accepted pending、flight/Unknown/pre-journal/Intent/staging 的真实枚举
   和移交证据、结果事实与 cold `new_objects` 完整性合同。当前有限 R1a 只认证本片所触及
   的 pending/WAL ordinal 前缀及实际 job 保护，不由本文扩大到全局根枚举、staging 或冷闭包修复；
   其它缺口按 R2/R3/R4 收口，R1a 最终源审优先于本稿。
2. **R2**：落实精确 Saved revision 的 canonical 不可变表示锚，列出 current author、logical Saved、physical Saved、
   历史 SavedSelection、最新 proof 与 reader 对该锚点的引用；再替换本稿相应 BLOCKED。
3. **P3-normal / P4**：把 Catalog/领域依赖、版本 pin 与分块 manifest 的完整枚举、全部读取
   消费者和 root lease 接入列为交付门；不能以分页查询结果代替权威闭包。
4. **P5 只读 mark**：以真实 CAS 与独立 oracle 核对 strong/shallow/weak/验证依赖和每项保留
   原因；遇未知对象/不完整枚举拒绝得出删除集合。证明 retained 集合完整后才审真实 sweep。
5. **P5 删除**：另行完成 policy、generation/fence、读者屏障或真实排他维护、可恢复计划、
   故障/Unknown/跨 Tab、回收后重开/Undo/Save/Run/Export 实证；本稿不授权实施。

当前 generic retention 报告固定 `deletion_authorized=false`，只读扫描与任意 blob-like 字符串
递归永不授权删除。它可能过度保留，也可能不能表达新图的真正根；HEAD 前后相等不是原子
快照或读者隔离证明。现有 destructive canary 的场景经验不等于新图的生产 GC 资格。

验收须分别保留：latest proof 的直接 parent 必读、旧 witness sibling 非闭包、Catalog shallow、
raw baseline 免费但仍存活、UndoSave 与 physical Saved 分离、pending tail 与 ACK 交接、
pre-journal/Unknown/晚完成、结果退休后原 CID 查询、旧根 reader 与新 HEAD 竞争等正负例。
在这些门未完成前，磁盘增长不能成为减弱根、缩短保留或提高预算的理由。

## 8. 源码定位

以下相对链接用于导航，精确冻结内容由证据 manifest 绑定；不以 Main 后续改动覆盖本稿依据。

| 编号 | 文件与冻结定位 | 支持的结论 |
| --- | --- | --- |
| S1 | [schema.rs](../../project/src/reference_format/schema.rs)：`Role` 20–41、`Representation`/owner/Published 176–232、witness/SaveCompletion 323–355、State/WAL/CP/Plan 401–480 | 20 Role、逻辑与物理引用形状；字段形状本身不证明 GC 策略 |
| S2 | [load.rs](../../project/src/reference_format/load.rs)：`Images::get`、`load_history`、`state` 569–870、WAL 1500 起 | 实际必读闭包、Saved raw 校验、完整 images 声明、results 原请求/Diff |
| S3 | [save_witness.rs](../../project/src/reference_format/save_witness.rs)：`member`/`verify`；[history_ledger.rs](../../project/src/reference_format/history_ledger.rs)：`ledger_image`/`ledger_entry`/`ledger_history_root` 325–445 | 显式路径、Catalog Shallow、siblings/header 的限定承诺用途与独立计费 |
| S4 | [load_save.rs](../../project/src/reference_format/load_save.rs)：`verify` 1–95、192–241、315 起、386 起 | 最新 proof 直接 parent、冻结 N/tail/M、original/Terminal/原 Catalog 读取 |
| S5 | [flush.rs](../../project/src/reference_format/flush.rs)：Lane/Flight/Snapshot、freeze/ACK；[wal_reservation.rs](../../project/src/reference_format/wal_reservation.rs)；[reference_save.rs](../../project/src/reference_save.rs)：RuntimeCapture、ReferenceSaveFlight；[publication.rs](../../project/src/reference_format/publication.rs) | 在制 R1a 的持有者与原来源发布路径；最终无窗枚举尚须证明 |
| S6 | [retention.rs](../../project/src/retention.rs)；[history.rs](../../project/src/history.rs)：`retention_report`；[session_save.rs](../../project/src/session_save.rs)：`save_flight_retention_roots`；[reference_lifecycle.rs](../../project/src/reference_lifecycle.rs) | generic 报告无删除授权、旧 registry 边界、创建恢复上下文 |
| S7 | [session_edit.rs](../../project/src/session_edit.rs)：`ProjectAuthorRootLease`；[read_admission.rs](../../project/src/read_admission.rs) | resident author lease 与数值 admission 的当前边界 |
| S8 | [resource.rs](../../db/src/resource.rs)：`AssetRevision`/`DependencyEdge`/`ProjectCheckpoint`；[result_budget.rs](../../project/src/reference_format/result_budget.rs) | 版本/依赖元数据字段、当前 result detail 计费角色 |
