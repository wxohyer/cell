# 大文档编辑与存储统一重构方案（已批准）

状态：用户已批准 P0–P6；P0 已完成本轮验收，后续实现按阶段交付。2026-10-23。

本页保留设计期审计证据；当前状态见[实施记录](../development/large-document-authoring-progress.md)，已冻结的接口、格式与保留政策以[P0 合同](large-document-p0-contracts.md)及[ADR-0034](../adr/0034-large-document-roots-and-chunk-storage.md)为准。

历史设计审计基线：`/Volumes/App/worktrees/86d3/Cell`，分支 `codex/eui-plot`，HEAD `67f4705e`，本次检查工作树干净。本文没有修改或清理原始 Parabola 项目。由 GPT-6.1 sol low 执行隔离测量，Astra Ultra 参与架构设计与审查；未经一致 profile 校正的耗时不作为最终性能基线。


## 审阅摘要

本轮要修正的是系统规模模型：普通属性变化应按实际变化与必要依赖闭包付费，不能随整个文档或整个历史栈放大。上轮无损压缩把原件从约2.47GB降到约228MiB，但只降低物理存储常数；普通属性全量回退、重复恢复种子、全定义回显校验及无回收的版本根仍存在，不能作为本轮根治完成的依据。

**已批准作为统一工程分阶段落地，全部端到端门禁通过后才宣布完成：**

1. 延续同一个 ProjectSession/Command 权威，以拥有完整宿主关系的 typed root 和局部可逆事务覆盖高频属性与结构操作。
2. 接受操作后发送小回执；回显、Inspector、命中和绘制消费按版本/身份切片的只读投影。
3. Undo、崩溃恢复、自动保存与长期版本共用不可变条目/根引用，各有独立预算和生命周期。
4. **目标选用版本化分块正文与分页 Catalog。** 完整 JSON 保留为显式导入/导出，兼容期保存仍有全文成本，不能提前声称大文件增量保存完成。
5. 长期版本由用户命名/固定，自动版本滚动保留；中间恢复与终态事务材料经过可达性、读者租约和故障恢复验证后清理。
6. 以真实Parabola、1k/5k/10k节点、2/20/100MiB正文、1000次混合编辑和保存交错为联合验收集，不能只验证移动。

上述新格式与历史保留规则已进入 P0 合同；最初设计阶段只产出分析，当前实现和验收状态另见实施记录。

### 设计期隔离测量摘要

原始输入为 `/Volumes/App/Cell Projects/Parabola-r11.cell.zip`：ZIP 2,313,874字节，解压38,199,824字节，Main.eui仅2,173,857字节。初始包已经含三份约9.09MB Catalog，各有一条9,087,776字节的命令调试说明。当前Main.eui为2,174,714字节，正文规模几乎不变；两者都是18图、1017节点、1123连接，最大主图446节点。

| 相同正式Session序列中的步骤 | r11隔离副本 | 当前项目隔离副本 |
| --- | ---: | ---: |
| 第二次热移动 accept | 4.90ms | 50.02ms |
| 普通非root子控件name属性 accept | 19,684.18ms | 12,273.24ms |
| 该属性恢复flush | 14,436.59ms | 8,925.33ms |
| 属性之后立即移动、没有中间save | 6,652.79ms | 7,313.46ms |
| 一次热移动新增recovery | 5,354B | 5,360B |
| 一次普通子控件属性新增recovery | 13,954,446B | 13,960,442B |
| 最后save新增publication物理字节 | 616,277B | 618,923B |
| 最后save新增publication逻辑字节 | 11,277,093B | 11,290,752B |

这是正式Session/Adapter独立harness的墙钟样本，复用了与应用相关的sha2/math/image dev优化；不是GUI松手到呈现的总延迟，也不是Release性能承诺。主机未独占，没有用单轮数据推导两版本的精确倍率。关键可复验证据是：普通子控件属性同样进入慢路径、写入约14MB恢复记录，并使下一个移动重新冷初始化。保存会同时清理旧rec，因此目录净大小下降不代表publication停止累计。

本机完整证据位于 `/Volumes/App/codex/cell-edit-growth-analysis`，包含inventory.json、measurement-method.json、r11/analysis-results.json、profile-matched-current/analysis-results.json、保存后字段核对及隔离harness。原ZIP、原件、原备份均未被写入。

## 1. 最核心的架构判定

**保留同一个 ProjectSession，把一次编辑从头到尾变成有界的领域事务：结构共享的作者根 → 局部验证与可逆差量 → 小回执 → 局部投影；恢复、发布和长期历史引用这些不可变对象，而不是反复包入完整文档和历史。**

已有 ADR-0030、`ProjectDocumentBytes`、`ProjectDomainWorkingState`、Project Command、OperationHistory、Publisher 和 Storage Port 是正确接缝，应该演进这些能力。当前局部 typed 优化只是链路中的一段；回执重新复制整个定义、Inspector 重验全文、fallback 把 typed 态换回 bytes、每个恢复 epoch 复制历史种子、每次发布保存全 Catalog/正文，使端到端成本重新随正文和保留历史增长。

不能通过以下方式宣布完成：增大线程池、把所有步骤异步化、增加整文档缓存、改 release、压缩对象、频繁删 `.cell`、把 Undo 搬到编辑器、让 GUI 绕过 Command。压缩能减少物理字节，不能减少逻辑读写、解码、全图扫描和引用放大。

存在一个必须批准的格式取舍：若每次保存都要求完整 `Content/*.eui/*.bp` JSON 与全量 Catalog 同步落盘，局部保存的最坏成本仍为 O(文档长度)。要同时获得大正文局部保存和稳定保留空间，最终必须采用版本化的文档根与分块发布。旧完整 JSON 保持导入/导出兼容，内部格式迁移显式版本化；不能把一个未声明的旁路缓存偷偷升级为权威。

## 2. 已核对的代码与边界

| 现有能力/问题 | 代码或文档依据 | 设计含义 |
| --- | --- | --- |
| 内存接受、恢复同步、保存分层已批准 | `docs/adr/0030-memory-first-editor-authoring.md` | 继续使用 AcceptedInSession / RecoverySynced / Published，不改 Applied 的耐久含义 |
| WorkingCopy 托管不可变 typed 态，bytes 是惰性投影 | `project/src/working_document.rs:12`、`project/src/domain.rs:16` | 不新增作者仓库；把隐式全文物化改成显式有预算的边界 |
| typed 支持范围有限，仍有完整回退 | `project/docs/session-incremental-authoring.md`、`editor/ui/src/blueprint_incremental.rs:346` | 扩展 UI/嵌入 Blueprint 的统一 typed root，不能让一个普通 UI 属性使整个附件退回冷 bytes |
| 全体编辑 busy 等到投影结束 | `app/cell_editor/src/project_controller/blueprint_author.rs:3848`、`:3872` | 轻量接受回执与投影构建分离；慢读不能成为写入完成条件 |
| 局部回执还克隆完整作者图 | `app/cell_editor/src/project_controller/blueprint_author.rs:2296` 起的 `Arc::make_mut` | Arc 本身不证明结构共享；前端必须消费切片/句柄而非完整 mutable definition |
| 每作者 context 更新重建、再验证 Inspector 元数据 | `app/cell_editor/src/editor_documents.rs:657`、`frontend/blueprint/src/inspector_metadata.rs:43`、`frontend/blueprint/src/blueprint_surface.rs:924` | 已验证声明租约与局部字段投影分离；位置改变不重建声明、Host signatures、绑定索引 |
| typed 实现已有固定深度 sparse tree，但部分声明为整 Vec | `editor/blueprint/src/incremental_adapter.rs:221` | 可先复用现有 persistent overlay；结构编辑阶段换为稳定 ID 的分页树/持久索引，避免 overlay 无限累积 |
| history seed 每个新 epoch 克隆所有 Undo/Redo | `project/src/session_edit.rs:471`、`project/src/session_recovery.rs:277`、`:506` | 历史条目、历史栈根、WAL frame 分开存储，epoch 只引用一个 seed root |
| 当前历史已有预算 | `db/src/operation_history.rs:52` | 默认 1000 操作 / 64 MiB 是进程历史预算，不能当作整个项目磁盘预算 |
| Preserve 保存保留 Undo；完成后无 tail 清 recovery log | `project/src/session_save.rs:1265`、`:1313` | 下个 epoch 不应重新嵌入同一批历史；保留与恢复应共享历史对象 |
| 历史 frame 整 JSON 超限后写入整 CAS 对象 | `project/src/session_recovery.rs:521` | 完整 frame 哈希只去重完全相同帧，不产生跨帧结构共享 |
| 终态 journal 搬到 archive | `project/src/publication.rs:1069` | terminal commit receipt 与内容保留根必须拆开；永久可查询结果不应永久保留每份旧正文 |
| Content、Catalog、Session 是同一保存协议 | `docs/architecture/project-container-format.md:52`、`docs/architecture/project-state-format.md` | 分块发布须明确迁移这个协议，而不是在 Editor 写第二份文件 |
| Web IDB 单值读取并非任意大堆有界 | `docs/architecture/storage-system.md` | 真分块必须进入对象布局，单次 read budget 和 OPFS 镜像不能替代 |
| UI 目前 8 MiB / 10k 节点 | `editor/ui/README.md` | 大正文验收须新增逻辑规模、分页大小、单事务与总内存的分层预算 |
| Blueprint 默认整个 definition 累计最多4096节点、16384连线、16384端口、64图 | `blueprint_definition/src/data.rs:196`、`:384`、`:406` | 5k/10k不是仅“优化后跑快些”，当前会被验证拒绝，须先批准规模能力和预算合同 |

当前项目实物：Parabola 当前正文约 2.17 MB、18 个图共 1017 节点/1123 连线；历史逻辑对象约 2.47 GB，物理压缩后约 239 MB，55 个 recovery frame 的逻辑数据约 2.13 GB。一次普通 `ui.property_set(name)` 新增 recovery object 解码后 27,776,346 B，压缩后 1,609,534 B，另有 486 B `.rec`；同一课件 warm move 的 `.rec` 约 5,360 B。该组数字说明不同路径的写放大，不直接证明某个统一构建的耗时。typed Value 与普通 struct 编码顺序不同，使 byte splice 从偏移 5 起接近全文；应统一 codec，但 byte splice 仍不适合作为常规领域编辑机制。

独立测量随后完成与 app 相关 dev profile 匹配的正式 Session API 测量（非GUI端到端、非Release、非独占主机）：r11 warm move 4.9ms，普通非root child name修改接受19.68s/flush14.44s，未保存紧接move6.65s；当前副本分别约50ms、12.27s/8.93s、7.31s。child修改回执约49KB，而每次恢复`.rec`约13.96MB；warm move约5.36KB。最终一次save新增publication约0.616MB物理/11.277MB逻辑、resource CAS约2.177MB，同时清掉13.96MB `.rec`。因此净目录变小不能证明没有长期写放大。秒数只作为该指定Session harness的观测，不转述为实际GUI延迟或新架构SLO。

## 3. 复杂度合同和不变的强保证

记 N 为总节点数，E 为连线数，D 为实际变更和必要约束依赖闭包，V 为可见节点/线条，B 为正文总字节，H 为保留历史条目，U 为保留根实际可达的唯一对象字节。

- 普通节点位置、标题、标量、UI 属性：目标是 O(log N + D)，不能因为 N 或 H 增加而编码/复制整文档。高扇出签名变更、删除大子树等 D 本身可能很大，不声称所有操作 O(1)。
- 可见图每帧：目标 O(log N + V + 本帧变化)，不每帧扫描 N/E，不每个 revision 重建全图 hit cache、Inspector、线条 mesh。
- 新格式打开：根和索引首屏成本取决于所需页及可见图；读整个旧单文件 JSON 的第一次导入仍至少 O(B)，只允许后台有进度、可取消、有预算，不能称为懒加载。
- 局部持久化：写入新页、事务条目和根路径，成本与有效变化及分页写放大相关；没有“保存次数 × 全文 × 历史”项。
- 空间稳态：`live unique content + retained version unique content + bounded Undo + bounded WAL + bounded staging + compaction slack`。保留无限个版本或用户固定无限数据不可能绝对有界；必须公开预算与保留政策。

以下是正确性保证，不能以性能目标为由削弱：唯一 Session 写者；完整 Project/Asset/Definition/Graph/Node/Pin 身份；原基线、权限和精确旧值检查；确认一次原子事务；Draft Update 不改变作品、dirty、历史或 revision；取消不回写；完整可逆 Diff；未知写结果先 reconcile；迟到 Accepted/Applied 仍消费；保存失败不丢已接受状态；缓存删除后可从权威恢复；Native/Web 同语义。

性能数值在第 12 节作为待测验收目标，不属于未经测量的保证。

## 4. 会话作者模型与局部验证

```mermaid
flowchart LR
    Draft[交互 Draft] --> Command[统一 Command]
    Command --> Session[ProjectSession typed 作者根]
    Session --> Receipt[小回执与精确版本]
    Receipt --> View[只读切片与可见投影]
    Session --> Entry[不可变事务条目]
    Entry --> History[有界 Undo / Redo 根]
    Entry --> WAL[增量恢复 WAL]
    Session --> Publish[分块 Published Root]
    Publish --> Versions[策略保留与命名版本]
    History --> GC[根集与租约驱动的回收]
    WAL --> GC
    Versions --> GC
    View --> Lease[读者快照租约]
    Lease --> GC
```

此图中的投影和恢复层都只引用同一作品根，不拥有第二份可写作者状态。



### 4.1 一份会话权威，多个不可变投影

沿用 `ProjectWorkingCopy` 托管 `Arc<dyn ProjectDomainWorkingState>`。UI 的 owning typed root 包含 UI 树、属性、Plot bindings、Inline Blueprint、Shared 引用和资源关系；这些不是分别可写的子仓库。Blueprint 独立文件、Library 和 UI/Scene 嵌入图共享领域 reducer，通过各 owning Adapter 完成宿主约束验证。

建议内部按稳定 ID 索引：document → definition/graph table → node/edge/declaration/presentation pages。节点身份与列表顺序分离，插入/删除不改变其它节点 key；局部属性、位置、注释、端口与边更新复制有限路径。已有 33 层 sparse tree 可先复用作过渡，但结构编辑必须支持新节点、删除 tombstone、稳定顺序和图级分页；不能永远在初始全定义上叠 overlay。

区分 immutable root 与有界驻留缓存：历史 root 引用不应因 `OnceLock<Vec<u8>>` 永久携带每个旧版本的完整物化字节。正文编码改为显式 `materialize/read_export` 操作，离开普通 `Deref/Serialize/PartialEq` 隐式触发路径；bytes、编译结果、Inspector 和 mesh 用受预算的弱引用/缓存管理，不作为作品所有权。

### 4.2 TransactionDelta

规模预算必须成为统一可发现的 Session/Adapter 能力，不能只修改某个 `DefinitionLimits::default()`。明确分离整个作品逻辑规模（目标10k节点及更大的明确上限）、单个loaded page、单事务变化闭包、单次查询响应、并发驻留内存、WAL和保留历史预算。GUI、CLI、Import、Undo、恢复、保存、编译和Native/Web都消费同一经授权项目策略；平台只可声明更低的资源能力，不能悄悄截断文档。新预算在解码/分配前准入，并在语义解析和全局汇总时继续累加验证。拒绝错误必须指出实际限制及作用域。现有8MiB UI正文和4096 Blueprint节点上限保持旧格式/旧能力行为，目标格式通过显式能力版本开启；增加上限本身不算性能工作完成。

继续 `ProjectCommand::ApplySemanticAction` 和既有 `prepare/apply/accept`，Adapter 返回有版本的领域 transaction delta：操作 ID、确切目标及 base root、read dependencies、受影响成员的 before/after 或 blob refs、前后局部摘要、完整 forward/reverse effect、需要检查的关系范围。大型值直接引用不可变对象；禁止 JSON 中再嵌套几十 MB 的字节数组。

同一事务安装作者根、EditCursor、历史条目和恢复待写记录。进入之前做预算预留，失败不得只安装某一部分。对小属性/位置/启用/声明名称等使用字段 delta；节点/连线增删、重排、子树替换使用集合 delta；附件/外部文档替换才走明确的大范围事务。记录实际 effect，恢复与 Undo 不重新运行“自动排版”等算法，也不分配新 ID。

验证按影响分类：geometry 只检查有限值、合法目标与布局记录；普通值检查类型/范围及直接关系；结构检查索引、端口、边、唯一性及受影响依赖闭包；接口签名变更检查所有真实使用方，按预算后台执行或明确拒绝。Plot 绑定的参数签名和来源索引成为 UI typed root 的组成部分，局部修改证明其约束不受影响；不能仅以“含 Plot”让整个宿主退回 bytes。

没有加载或没有验证依据的区域不能凭缓存“假定有效”。导入/迁移做完整有预算校验；后续不可变根携带内部验证来源与依赖摘要，增量事务维护其不变量。只有受控 Session 验证并产生，或已经完整验证且具有本机可信验证来源记录的确切根，才可复用语义验证结果。记录必须绑定完整项目/root 身份、schema、validator 版本、预算策略和相关依赖版本；SHA/Merkle 只证明字节与指定根一致，项目自带的 validation stamp 不能自行证明语义合法，也不能替代当前权限检查。未知来源、验证依据缺失/失效时，先进行有预算、可取消的后台完整验证；完成前只允许安全解析内容的只读展示，不接受作者写入。删除普通投影缓存可以重建；删除可信验证依据后则必须重新验证，不能仍承诺同样的快速可编辑时间。

正式保存继续证明完整持久不变量：先可保留后台完整校验，再在专项证明和差分回归通过后复用未变化页的验证证据、重验变化闭包。验证摘要不是客户端自报授权，且权限变化仍重新验权。不能跳过完整性约束后声称增量保存已完成。

canonical codec 应由 owning Adapter 唯一定义：一致字段次序、同一默认省略规则、合法数值规范、稳定对象 map 顺序；有业务含义的数组顺序必须保留。对当前 schema 1 的两空格 JSON 做 typed/fallback/Undo/恢复/导出往返等价。编码一致性减少偶然写放大，但普通编辑仍以语义差量工作，不再以字符串 prefix/suffix patch 判断局部性。

## 5. 小回执、版本化投影与调度

### 5.1 回执与投影分离

最小接受回执：原 command ID、完整 Session/Project 身份、from/to EditCursor、PublishedRevision、受影响 document revision/root、Accepted/Rejected 状态、历史 cursor/canUndo/canRedo、完整 effect 的 inline 小值或不可变 ChangeSetRef。正常小事务的完整 Diff 应能 inline；大事务返回绑定原结果的完整 Diff handle，分页有 coverage/hash/end 标识，不能截断权威 Diff 只报摘要。外部 API 版本化兼容老客户端的完整回执读取。

回执消费只更新受影响字段/投影根和版本 stamp，释放写入等待；图/Inspector 的额外切片按需读。投影失败不把已接受编辑误报失败、不盲目重试该命令；保留明确的已接受状态，重建投影。连续快速操作不等待整个图重新读取。

前端对象只持有领域只读 graph/node/declaration lease 或页句柄。Inspector 请求选中项的字段和对应声明/库签名页，不持有可变全 `BlueprintDefinition`。几何、拓扑、声明签名、绑定来源、值和展示失效各有受 Project/root 约束的派生 stamp；这些 stamp 仅用于失效，不是第二套作者 revision。Geometry 变化不重新运行全定义 validate 或库绑定 validate；完整定义只供显式编译/运行/导出物化。

### 5.2 一个写序列，有界并行读与后台作业

继续 ProjectTaskHost + 同一个 ProjectSession。实现有界队列和任务优先级：短接受/回执优先，当前视图切片其次，恢复同步/保存按耐久期限运行，预取/压缩/GC 最低。单写者顺序安装根；冻结根上的读取、编码、哈希、验证和 I/O 可以并行，不能持 Session 全局锁执行全篇 Serde、遍历历史或等待磁盘。避免无限 accept 饥饿 WAL，采用期限和配额调度。

初阶段保留严格 expected cursor/revision：下一个依赖编辑在收到小接受回执后构造。不能为消除 Busy 在发送时偷偷把旧基线改为 latest。更高级的快速确认队列若需要，显式使用“依赖前驱 command ID”的协议，前驱成功后核对原 read dependencies 与实际结果；这属于后续并发合同，不应混入第一阶段。尚未接受的预览始终是 Draft/待确认覆盖，不冒充作者事实。

切图/切文档取消可丢弃的读取或投影；写 future 一经发出必须消费结果。每份投影携完整来源身份、精确 root/cursor、权限 generation 和 view request generation；旧图结果不能安装到新图。读到旧 immutable root 可继续显示，但对它发出的写仍按原基线冲突。

保存冻结 cursor S 和不可变 root，后台准备/发布；S 后的编辑继续接受并保持 dirty。安装保存结果只推进 published root/saved-through 并保留后缀作者根，不重编码或重放全部历史到新大副本。保存的未知结果沿同一原 request 查询；原 publisher 原子性与租约仍为依据。

## 6. 图形、命中与大文档打开

已有 visible-only、wire hit cache 和 pan cache 不应推倒重写；应审计其失效来源并改用共享 graph projection。建立按图分开的空间索引和节点邻接索引，位置变化仅更新节点、相邻线段、旧/新 dirty bounds；连接变化只更新相应邻接记录。每帧先空间查询，再渲染可见对象与必要边界线；低缩放使用明确的 LOD，不生成看不清的 Pin/Text。选择、命中、GPU mesh、Inspector 共用同一投影 root/版本，避免画面新而命中旧。

超大图的缩略图、自动布局、搜索、全图编译都作为独立有界后台任务。不能让它们每次普通属性确认自动启动。渲染验收覆盖文字度量、glyph atlas、wire mesh 上传、pick、布局以及 UI 主线程，而非只测 reducer。

具备上述可信验证来源的新格式本地根打开读取：小 Head → 文档/图目录索引 → 活动图可见页与选中对象 → 按需加载正文/引用。项目浏览器不展开所有历史，图切换不解码其它图，Inspector 不加载所有函数实现。缓存 key 必须包含完整身份、root 与 schema；损坏缓存删除重建。

旧完整 JSON 首次接入允许后台全读/解析/验证，再生成当前 session typed root 或显式迁移候选。导入时可显示项目壳和进度，但只能在相应数据验证完成后开放编辑；不能从未完整验证的旧文件随意接受局部写。项目已有内容和外改仍经原 Provider/Adapter 正式接收，不能隐式改写旧项目。新格式的陌生来源也遵守此完整验证门禁，不因格式新就被视为可信。有可信旧基线的外改，由系统比较真实 Merkle 根/页并验证实际差异及必要依赖闭包，不能相信外部提供的 changed-pages 清单。

## 7. 内部持久格式与 Content 的迁移

建议采用逻辑字段/稳定 ID 分块的文档 Merkle DAG：小文档根记录 schema、asset/definition 身份和各索引根；图索引、节点页、连线页、声明页、presentation 页和大值 blob 独立。优先 32–128 KiB 目标页作为测量起点，具体大小由真实对象分布/IDB往返/SSD小文件开销校正；大型二进制可用更大的独立块。稳定页边界或持久树分裂避免插入一项使后续所有块偏移。

不建议把整个 JSON 做固定字节块作为唯一长期方案：字段顺序和插入偏移会造成连锁重分块；内容定义切块可作外部大二进制补充，但不替代语义索引。也不建议每个极小字段一个物理文件：哈希、元数据与 IDB 事务成本会反过来主导。逻辑对象与物理 pack 可分离；后续 pack 压实必须带稳定索引、读者租约与故障恢复，先有对象图与 GC 再评估打包收益。

沿用 db BlobId / 资源版本。需要显式扩展 `AssetRevision` 的正文描述为版本化 `LegacyBlob` 或 `ChunkedDocumentRoot`，并补齐可达闭包读取/验证/授权。不是每个 Blueprint node 都成为独立 Asset，也不让 storage 理解 graph。Catalog 同样拆成当前资产/目录索引页、精确版本表、长期版本列表；显示 message 不包含正文。否则正文分块后全 Catalog 保存/打开仍会随历史膨胀。

Content 有两个可选合同，建议按阶段实施并如实标注能力：

1. **兼容阶段**：Content 仍保持当前完整 JSON，与旧发布合同同步。编辑/恢复/Undo 可以先增量，但保存仍 O(B)，只能后台处理并注明未完成大正文增量保存。
2. **目标阶段**：新项目格式的 Content 采用可识别、版本化的文档描述文件或受管包根，精确指向权威分块根；所有内建读取经 Project。显式“导出完整源文件”产生原 schema JSON；可选完整 JSON 镜像带 materialized-through/root stamp，明确是派生输出。若产品坚持 Content 总是完整可手工编辑 JSON，则保留方案 1 的线性保存成本，不能承诺本方案的最终保存目标。

用户已批准目标阶段；具体强拒绝门遵循 P0 冻结合同，首次新 UI 作者 delta 在 P1 持久化前即须建立，P3/P4 追加各自必需能力。Manifest/Head/正文描述读写 capability 必须能使旧应用明确拒绝不支持的新格式，不能让旧程序把 descriptor 当正常 `.eui` 后覆盖。当前仓库明确“无旧格式迁移”的规则由本次批准的 ADR 和迁移合同明确替代，不能只修改个版本号绕过。

迁移一次独立 Project 生命周期 Command：核原完整根/租约 → 创建有预算 staging → 解码并校验所有当前正文和拟保留历史 → 写分块对象/索引并复核内容语义与身份 → 原子切换新格式根。迁移前保留可验证备份或旧只读根；失败仍打开旧格式，未知结果 reconcile。新格式提交之后回退旧应用需要明确导出/恢复备份，不保证原地二进制向后兼容。

不要迁移和清理同时执行：先迁移并证明当前作品、指定版本、Undo/引用均可恢复，再执行可审阅的 Retention Command。原始 Parabola 和 r11 zip 留作只读基线，验收使用 `/Volumes/App/codex` 下独立副本。

## 8. Undo、崩溃 WAL、长期版本各有职责

| 层 | 保留内容 | 生命周期 | 不能承担的职责 |
| --- | --- | --- | --- |
| Interaction Draft | 当前交互候选 | 确认/取消结束 | 已接受作品 Undo、恢复权威 |
| 作者 Undo/Redo | 有界不可变 transaction entry refs、分支栈根、确切 before/after 对象 | 会话及显式恢复策略 | 无限期版本档案 |
| Crash WAL | checkpoint root 后的连续 seq/command/effect refs、同步高水位 | 被新耐久 checkpoint 覆盖后退役 | 为每次保存复制全历史 |
| 正式保存版本 | 当前 published root、少量明确长期保留根及其 metadata | Retention policy 管理 | 每次自动保存永久多存一份全项目 |
| Publisher recovery/receipt | 未知事务的旧/新根和终态证明 | 待定直到确认，确认后有限期结果索引 | 永久固定所有历史内容 |

OperationHistory 继续是唯一作者 Undo 语义实现，存储从 `Vec<ProjectChangeSet>` 深对象演进为持久栈/分页索引 + `Arc/EntryId`。不可变 history entry 只存一次，含 forward/reverse effect 与必要对象 refs。多个 Undo 栈、checkpoint、恢复 epoch 引用它，不嵌套复制。保存元数据和文档效应分离；保存仅推进 saved baseline，尽量不重写每条已存在历史的 dirty/revision metadata。手动 Checkpoint/UndoSave 的现有语义单列回归，不以优化为由删除。

Undo/Redo 通过同一 reducer、原身份、精确旧值及当前权限运行，不能简单把整个 Project root 换回旧 root，从而误撤销后来无关修改或保存 metadata。可在同一上下文安全地复用 before/after 持久页，但必须遵守 Project 的当前关系与历史合同。已退休 ID 的复用防护存活于 compact 后的目录/tombstone 摘要；不能因为删除历史就允许旧 SemanticRef 指向新对象。

WAL v2 的 frame 仅含 seq、command ID、effect entry ref、必要新增对象 refs、CRC/长度和来源 epoch；真正新 payload 只写一次。首帧引用 `RecoveryCheckpointId/HistoryRootId`，不会携带整个 Undo/Redo seed。checkpoint 记录已验证作者 root、原 published root、原 edit cursor、历史分支根、receipt/dedup 范围和所需对象根。

checkpoint 不能为了变小擅自推进 saved-through：恢复同步只是 RecoverySynced，保存与发布依旧独立。按增量字节/帧数/恢复耗时阈值制作结构共享 checkpoint（建议先以 256–512 帧或 8–16 MiB 新增 WAL payload 触发测量），安全切换后旧前缀退役。用户做 1000 次改变，逻辑存储应近似“一个 live 基线 + 每次唯一小 effect + bounded checkpoints”，不存在“每个 epoch × 当前完整历史”项。

恢复：验证小 root/格式/租约 → 载入 checkpoint → 按 seq 重放最大连续完整前缀 → 核 command 与 effect 身份、旧值、对象摘要和权限 → 原子安装整个候选。损坏尾帧可以报告最后可恢复前缀，不能跳过中间损坏继续应用。缺块、未知 schema、撤销来源或错误引用保持原 published 项目可读，并隔离恢复材料供诊断。

## 9. 保留、GC 与磁盘有界

自动保存创建新的 published root 和恢复基线，但旧自动保存根默认不是永久用户版本。手动保存的 UndoSave checkpoint 与“命名长期版本”是不同产品操作；是否自动为每次手动保存创建长期版本需明确。建议默认滚动保留少量近期自动版本（例如最近 10 个或 24 小时，最终按字节预算裁剪），长期版本由命名/pin与明确保留策略决定。数字是初始产品参数，不是现有实现。

保留预算分别计数：作者 Undo 条数与唯一保留字节、WAL 未覆盖字节/恢复时间、临时对象、自动版本唯一字节、用户固定版本、当前内容、压实预留。GC 不能为了凑上限删当前 root、未决事务、用户固定版本或正被读取的对象；这些根超出配额时报告具体原因并在修改前拒绝或要求调整保留策略。不能在已接受后才发现没有最低恢复空间然后悄悄丢历史。

GC 是 Project/db maintenance 操作，复用原 writer lease，不在 Editor 或 storage 实现领域删文件。候选根集合至少包括：

- 当前 published root、全部 accepted author roots、Undo/Redo branches、命名/策略保留版本、精确 pinned AssetRevision 依赖；
- 活跃和待确认 Publisher journal、Unknown outcome、有效 Recovery checkpoints/WAL、未结 import/staging、SaveFlight；
- 活跃的读者/运行/导出/远端交付租约引用的确切根；临时引用有 owner 和生命周期。

不能通过 commit 的 parent 字段无条件递归保留所有祖先正文。需要区分“历史 metadata 边”和“内容强引用边”：已过保留期的 commit 可保留小型 ID/状态/摘要记录，正文根按 Retention policy 释放。精确资源 pin、用户版本和待确认请求仍是强引用。

最先实现可审阅的 mark 报告：哪些根保留、可回收对象及字节、阻止清理的租约、schema/完整性异常。执行时记录 root generation / retention plan，写对象后注册新根必须原子受 writer协议约束。标记期间新增对象有 nursery/epoch 保护；旧对象重新成为新根引用时要有写屏障、追加根日志或安全点复核，不能只靠“创建时间较新”判定安全。删除前复核精确当前根和租约，变化则追加标记或重做。

用两阶段 quarantine/sweep 和可恢复 GC journal；可采用存储后端支持的状态标记，不能假设所有平台具有 rename。每批删之前有预算，崩溃可重跑，不删除未知 schema 的对象。后台长任务绝不能长期阻塞输入。并发只读进程/Tab 必须有 broker 注册的 root lease 或采用短时间有界 snapshot handle；无租约的无限只读快照与安全 GC 不相容。pack 压实时旧 pack 必须等读 lease 退役才删除。

终态 publication archive 改成有界 commit-result 索引和必要摘要；Pending/Unknown 必须保留完整恢复根。保留结果窗口过期后，同 request 应返回明确 OutcomeExpired/Unknown 类结果并要求 reconcile，不能因记录被 GC 就当 NotApplied 重执行。外部写入幂等合同要与结果保留政策一并版本化。

磁盘公式应报告逻辑唯一字节和物理字节两套账。压缩去重不影响 root 身份，压缩率不是性能验收的通过条件。GC 达标以实际重新打开、读回保留版本、Undo/Redo 和故障恢复证明，不以“目录变小”判断。

## 10. Native/Web 对等实现

共享 typed reducer、transaction entry、schema、chunk codec、索引、预算、保留政策和恢复状态机。`cell_storage` 仍只懂虚拟路径和字节，不懂 UI/Blueprint/History；Project/db 调度对象图和生命周期。

Native 用 ProjectTaskHost 的 CPU worker / I/O 编排；Web 的长解码、摘要、校验、分块、编译优先在 Dedicated Worker 运行。不是增加一个独立 writer：可以把唯一 Session actor 移入 Worker，前端通过正式端口消息访问；不能在 UI 线程和 Worker 各开可写 Session。若某运行环境缺 Worker能力，分时执行与显式能力上限可用，但必须另报实际主线程响应门禁。

Web 使用小对象 IDB key/transaction 原子发布根，OPFS 只作可验证镜像或后端字节能力，不能成为第二个 Catalog/事务判据。避免把整个 session root serde + structured clone 跨 Worker 传输；小回执、可转移有界 buffer、页租约/请求 ID 即可。Web Locks/现有租约处理跨 Tab；存储配额/被驱逐/取消/后台节流均要实测。Native flush 与浏览器 transaction 的耐久定义如实分别声明，不能保证未同步 Accepted 编辑在断电后仍存在。

Remote 未具备同一会话与恢复协议时保持 Unsupported，不悄悄退回本地或独立 writer。

## 11. 分阶段落地与迁移门禁

具体35个工作包、负责人、依赖、并行调度及工作量见[实施计划（已批准）](../development/large-document-authoring-implementation-plan.md)。本节仅保留架构阶段摘要。

| 阶段 | 实施边界 | 退出门禁 | 仍未完成 |
| --- | --- | --- | --- |
| P0：测量与合同 | 统一真实 app profile，阶段 spans、逻辑/物理 I/O、全物化/全校验计数、原项目只读副本；确定 Content 目标合同、预算和保留政策 | Parabola 可重复基线、现有数据备份可恢复、与当前 debug/perf/web profile 一一对应 | 无优化结果承诺 |
| P1：普通属性全程增量 | 扩展 owning UI typed root；普通 UI 属性与 Plot相关安全子集；canonical codec；小回执；声明元数据 lease；清除全文 clone/validation 的热路径 | 属性→move→属性不回冷；GUI/CLI相同完整Diff；Parabola及现有合法规模普通操作无全文codec/全历史clone；5k/10k在P4显式格式与容量能力接入后补齐；真实界面回显 | 保存仍可 O(B)，结构编辑仍有受控回退 |
| P2：作者数据结构与视图 | 稳定ID分页/持久图；节点边增删、批量结构delta；可见投影、增量空间/邻接索引、有界调度与显式物化API；接入分层预算接口 | 现有合法规模的单图/多图、快切图、选择命中、Draft/取消、结构Undo与帧时间通过；内部更大压力数据不冒充正式容量支持 | 旧JSON首次打开和全量保存仍线性；生产5k/10k能力待P4 |
| P3：历史/WAL v2 | OperationHistory共享entry；checkpoint/root refs；保存与历史metadata分离；bounded WAL、schema升级恢复 | 1000混合操作/每10或1次保存/UndoRedo交错均无seed放大；kill恢复连续prefix；旧recovery迁移/拒绝路径明确 | 旧正式版本与archive仍可能占空间 |
| P4：分块发布与懒加载 | 显式新格式及统一容量capability，正式启用5k/10k与大正文；文档和Catalog页；新旧JSON边界；对象闭包、所有消费者/导入导出迁移 | 保存O变更页；可信根冷开只读必要页；Content新合同、正式容量边界、Native/Web保存重开、旧应用拒绝、原子迁移回退 | 保留根未裁剪前仍占旧空间 |
| P5：保留与GC | 命名/自动版本策略、预算报告、root leases、GC plan/执行、终态receipt索引和压实 | 清理后current/保留版本/Undo/恢复全部成立，失败注入零误删，达到磁盘稳态 | 性能调优与特定大资源扩展 |
| P6：联合验收 | 实际Native/Web/无窗口操作、跨消费者回归、文档、各阶段独立提交 | 第12节全部门禁分开报告；用户审阅后才正式切换默认格式/策略 | 未达项保持明确 |

本方案选择在 P4 随显式格式/容量能力正式开启5k/10k，不在P1/P2通过测试专用limits或静默提高旧默认常量绕过现有限制。P0先确定完整预算合同，P2准备其实现接口和受控压力测量。

历史去重/WAL 可与前端投影分线实施，但文件所有权明确，主代理复核集成；新格式和GC必须等其对象闭包/lease合同稳定。每阶段都可单独回退，不以一次大重写承诺零风险。fallback可暂留，但 must instrument 并从性能达标范围中明确排除；普通高频操作最终不允许静默fallback。

建议文件所有权按以下边界分工（具体文件新增名由实施PR确定）：

| 所有者 | 主要落点 | 交付接口与禁止越界 |
| --- | --- | --- |
| Project事务/恢复负责人 | `project/src/domain.rs`、`working_document.rs`、`change_set.rs`、`session_edit.rs`、`session_review.rs`、`session_save.rs`、`session_recovery.rs`、`session_restore.rs`及相应ports | 唯一作者接受/回执/原子安装/保存与恢复状态机；不依赖具体UI/Blueprint |
| 领域作者模型负责人 | `editor/blueprint/src/incremental_adapter.rs`、`embedded_incremental_adapter.rs`、`editor/ui/src/blueprint_incremental.rs`与UI typed root、`editor/scene`、`blueprint_definition/src/data.rs` | 统一schema、codec、局部effect、关系索引与预算；不直接写Storage/Head |
| UI投影/调度负责人 | `app/cell_editor/src/project_controller/blueprint_author.rs`、`editor_documents.rs`、`frontend/blueprint/src/inspector_metadata.rs`、`blueprint_surface.rs`及render/hit/lease代码、ProjectTaskHost | 小回执消费、只读切片、失效和可见渲染；不复制作者Undo/Revision |
| db格式/历史负责人 | `db/src/operation_history.rs`、Catalog/AssetRevision/对象描述及新分页索引、`project/src/publication.rs`、资源闭包/GC模块 | 共享历史条目、版本化根、可达性与发布；不执行领域图业务 |
| 平台存储负责人 | `storage` Desktop/Web后端、Native/Web TaskHost、Provider租约与读者lease适配 | 原子根、范围/块读、预算、flush、IDB/OPFS能力；不按平台分叉作品规则 |
| 格式消费者负责人 | `project`资源包与导入导出、`publish`、`cellapp`/运行加载、CLI查询/导出、Editor保存/外改入口 | 共同理解分块正文与exact revision闭包，杜绝直读Content旧JSON的遗漏 |
| 独立QA与设计整合 | 回归/故障harness、实际Native/Web/CLI应用与`docs/architecture`/ADR/模块README | 验证语义等价、尺度计数、实际交互、保存重开和空间；不由实现者单独自证 |

总体格式与保留政策已获批准；P1 首次新 delta、P3 历史/WAL、P4 分块格式都须通过各自兼容门，常规实现、测试与可逆迁移副本验证无需重复申请。原作品历史正式清理必须在明确政策和可审阅plan之内；当前 P0 不执行原件迁移或历史清理。

## 12. 量化验收矩阵

以下数值是建议初始验收目标，待 P0 在同一硬件、窗口、字体、图规模和真实 profile 基线上确认。硬性计数/正确性门禁优先于时间；时间要报告 p50/p95/p99、最大主线程 stall、输入到可见回执、样本数和置信范围，不能混用 unoptimized 独立 harness 与 app 对 sha2 的特定优化。

### 数据集

- 真实 Parabola r11/当前的独立 QA 副本；保留完整真实 Plot、18 graphs、附件和中文字段。
- 1k/5k/10k 总节点：一份单大图、一份多图（最大图同总量或约1/5），低度常见图与高扇出依赖图；连线约1.1N及密集约4N两档。
- 4096/4097节点、16384/16385连线/端口、64/65图的当前边界及新能力边界单列测试。5k/10k必须在目标策略被正式支持后测试，不能只在harness绕过默认校验；10k×4连线同样需要升级连接预算。多图节点数按整个definition累计，而非误按单图分摊规避。
- 正文 2/20/100 MiB，结构化文本/大字段与附件分开；新分块二进制另测 1 GiB流式资源。20/100 MiB作者正文是新预算/格式门禁，现行8MiB路径应明确拒绝，不能先越限再计时。
- 当前版本数10/100/1000；Undo保留1000条小操作且在64MiB试验预算内，以及主动超预算的大事务；整块大小、Unicode长字符串、巨大标签/日志单独预算测试。

### 工作负载与建议目标

| 场景 | 硬性/复杂度门禁 | 待测时间/字节目标 |
| --- | --- | --- |
| 1000次位置/标题/普通值/UI属性混合；typed与UI交替 | 每次完整encode/decode/全图validate/全历史clone均0；变化范围固定时10k相对1k成本不线性放大 | accept p95≤10ms、p99≤25ms；UI可见回显p95≤50ms；10k/1k p95比≤2（固定D/V） |
| Draft 120Hz更新5秒，确认/取消/无变化 | 600次Update为零作者revision/dirty/history/WAL；确认1次事务；取消0次 | 应用帧p95≤16.7ms、p99≤33.3ms；无>100ms主线程stall |
| 100/500/2000可见节点，固定总量与固定可见量交叉 | 非可见节点不生成完整mesh/text；移动只失效相关边；画面/命中同版本 | 500可见常规图60fps目标；2000可见允许LOD，但需明确且可交互 |
| 可信本地根冷开/OS warm/typed warm/切图 | 新格式首屏不读取无关图、全部历史或大字段；分别记录OS缓存与应用缓存；未知来源/验证依据缺失另行全验证，不计本行快速可编辑门槛 | 1k/5k/10k首可操作目标≤0.5/1/2s；warm切常规图≤100ms；100MiB页式正文首屏≤2s，不含显式全校验/导入 |
| 保存每10次、每次保存、后台保存与编辑交错 | 不复制全Undo seed；保存完成不回退后续作者root；大正文不重写未变页 | 保存中编辑延迟劣化≤20%；小事务实际新增页≤预定页路径预算；绝对保存p95另按平台定标 |
| 1000小操作，无save/每10次/每次save | WAL/frame总逻辑字节随唯一effect线性；同一history entry实体只写1次；checkpoint不嵌套history | 小字段每条WAL含effect摊销≤16KiB；1000条新增WAL/effect逻辑量≤16MiB（不含新独特大值/首次基线/分块发布页） |
| 1000操作后保留策略+GC | `live+retained unique roots+预算+压实预留`上界可计算；无“操作数×全文”项 | 单标量改动后新文档持久数据≤实际脏页+索引路径预算，先以≤512KiB/次作为32–128KiB页试验上限；GC后无不可达对象超过策略宽限 |
| 空闲关闭重开，Undo/Redo，跨Save checkpoint | 同ID/顺序/refs、精确current与saved状态、完整Diff、可撤销行为一致 | 恢复后可编辑≤2s为待测目标；超时则≤2s提供进度及只读浏览/取消/恢复选择，完整连续前缀验证并原子安装前不接受作者命令；安装后可后台预取索引。1000条small WAL超目标应触发更早checkpoint |
| 故障矩阵 | 每个对象写、flush、root切换、journal归档、checkpoint切换、GC mark/sweep步骤kill或错误；旧/新完整状态可辨 | 正确性100%；未知结果绝不重复执行；坏块明确隔离；未同步Accepted风险窗口如实记录 |
| Native/Web/CLI/缓存删除 | 同命令语义/完整Diff/权限/错误/保存重开一致；Web真实IDB、OPFS失配、Tab租约、quota测试 | Web初始耗时门槛可另定2倍Native，但主线程帧/长任务门禁不放宽；所有数值分开报告 |

额外必须记录：解析/validation/hash/codec/diff/recovery/metadata/projection/render各stage CPU；alloc/free、峰值RSS或WASM heap、保留root数量、物化cache字节、读写请求数、逻辑/物理I/O、唯一/重复对象字节、GC剩余根。1000次重复改同字段后清理缓存及过期历史，内存应回到“live typed root + 现保留undo/版本 + cache预算”范围，不要求回到操作前相同RSS（allocator可保留页），但不能继续线性增长。

## 13. 需要用户审阅的决策与主要风险

已批准的新分块格式、Content 显式导出/派生镜像、保存与命名版本关系及默认预算，具体冻结于 P0 合同。原件正式格式切换与真实历史删除仍须有明确目标、已验证候选和保留/回退清单；常规实现选择在既定边界内推进。

主要风险：增量验证遗漏跨图/Plot/Shared依赖；schema迁移与第三方工具直读Content；分页树/根引用生命周期错误；save tail与UndoSave语义变化；GC与精确pin/活跃reader/Unknown写之间的竞态；Web实际IDB/Worker/配额行为；新格式被旧程序误写；大量细对象造成metadata放大。这些分别由完整来源验证、差分oracle、兼容拒绝、阶段门禁、故障注入、真实平台测试与回退副本覆盖，不能靠“使用不可变结构”本身保证正确。

本方案优先把现有架构从“少数操作内部增量”推进为“端到端增量”，并按已批准合同执行各阶段格式与保留迁移。P1/P3可以显著改善当前2.17MB课件，但只有P4/P5完成并实测，才能宣称大正文局部保存和长期磁盘增长得到系统性解决。
