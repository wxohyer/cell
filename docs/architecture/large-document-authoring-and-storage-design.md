# 大文档作者、持久化与读取设计（历史批准方案）

> **Reference 代历史方案。** 保留用户批准、设计理由和阶段证据；下文的 P2–P6 排程、容量
> 与旧格式不是当前承诺。当前工程从[文档分区设计](document-scoped-project-storage.md)与
> [格式基线](format-baseline.md)入手；长期作者/恢复边界见[强制契约](architecture-contract.md)。

> 2026-10-30：用户认可当前新格式 600～700 节点 Blueprint 优先交付，接续以
> [具体设计](blueprint-storage-700-design.md)和
> [分阶段实施计划](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/blueprint-storage-700-implementation-plan.md)为准。
> 保留本文的 Project 权威、Saved、事务与恢复边界；新文档替代该目标的后续顺序，
> 将必要的属性回显与实际 GUI 验收前移。项目及领域作者文档归一为各自唯一当前格式，
> 不保留旧格式兼容。用户已授权从 S0 基线实施，新增格式尚未改变源码或登记。

状态：**2026-10-26，用户已批准修订方案及作者文档统一规范编码入库；按阶段恢复实施。**
2026-10-27用户调整：UI属性面板按行更新移出本次，后续统一规划界面刷新；当前P3及
后续存储/容量阶段不以该刷新优化为前置。
2026-10-29 用户批准 P4/P5/P6 复核细化，当前源码基线 `cb2e7972`（含蓝图 V3）；
本次合同同步不复跑历史验收。先合同独立提交，再并行 A0 Full reader、P5-A 只读准备、
P6 外围账本，当前片与未验状态见[进展账本](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/large-document-p4-p6-progress.md)。
本次按现有代码重新审查 P2–P6，
替换旧方案中已经不适用的后续安排；不是新格式、容量或 GC 已上线的声明。
P0/P1 与此前独立提交的事实保留。旧方案可从 Git 历史追溯。

依据：[本次审查记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/large-document-p2-p6-design-review-2026-10-26.md)、
[修订实施计划](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/large-document-authoring-implementation-plan.md)、
[单一格式决策](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0035-single-project-format-baseline.md)和
[输入、Command 与作品权威契约](architecture-contract.md)。
用户已取消旧项目格式兼容。批准的 canonical / Saved 合同见
[ADR-0036](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0036-canonical-author-documents-and-staged-persistence.md)；实现状态仍由阶段证据决定。

## 1. 推荐结论、历史动因与当前基线

保留唯一 ProjectSession、领域 reducer、共享不可变历史、CAS 和受独占 writer 保护的
原子发布。调整作者接受与持久化投影的分工、Saved 精确来源、维护调度及读取/回收合同。
不再把每次预算失败都处理成一次独立索引替换；不另换存储引擎或另建作者仓库。

下表保留 2026-10-26 的历史动因；不能以其旧 producer、Saved 和预算状态判断当前能力。

| 当时观察 | 设计判断 |
| --- | --- |
| A18 在一次接受中构造 history projection、Request/Diff/Terminal、各索引根、StateRoot、WalFrame 及派生配额账 | 内存接受被完整持久化元数据路径约束；应分层，不只是局部换容器 |
| 已实施局部优化，各次实测拒绝边界为 cursor 9、131、151，仍耗尽同一 Hot256 | 长期编辑的完整准入合同尚未成立；性能改善须由可比配对测量证明，这些计数不是 CPU 时间 |
| cold loader 对每个 WAL frame 再调用完整 state 验证，Save proof 又加载其来源状态 | 须复用确切来源下已验证的不可变对象和子树，避免重复构造与验证全部历史 |
| 当前初始化最多两 owner、无外部依赖，正式新格式 producer 主要为 Blueprint nodes_move | 这是受限验证候选；一般项目能力不能被挪到“大容量 P4”后才补 |
| UI 行已有稳定键，但全字段投影早于缓存判断，全局状态变化会进入全行 mutable 访问 | 保留稳定行和 Draft，改成定向投影与行级 ACK |
| SavedOwner 通过 ImageId 关联当前表示，Full 表示可在 checkpoint 重锚 | Saved 必须锚定确切版本的不可变表示，不能从当前 ImageIndex 反推旧字节 |
| retention 目前是保守扫描，报告始终不授权删除 | P3/P4 先形成精确根与读者合同，P5 再做真实回收 |

当前 `cb2e7972` 已包含 R2 的精确 revision.content canonical Full Saved anchor、R3 的
原 plan/事实与详情生命周期，以及 R4C 生命周期和 R4D 蓝图节点/连线/V3 的限定交付。
源码与运行范围分别见[实施记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/large-document-p2-p3-progress.md)、
[能力矩阵](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/large-document-p3-r4-capability-matrix.md)与
[蓝图 V3](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/blueprint-ui-workflow-v3.md)；本次未复跑其外部收据。
22 Role / 21 typed、Folders/Archive/resource effects 与剩余根缺口见
[生存期合同](../history/project-object-liveness-contract.md)。整体 R4D/E/F、normal-project、页/容量和 GC
不能从这些局部交付推定完成。历史审查详见[原记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/large-document-p2-p6-design-review-2026-10-26.md)。
旧 Chrome、Native 并发和新 Native 结果属于各自候选，不能拼成当前版本总体通过。

## 2. 保留的权威与统一数据流

Project/Document 是唯一作品事实，OperationHistory 是唯一作者历史。领域 Adapter 负责
类型、身份、依赖、正反 effect 与完整 Diff；Storage 只处理虚拟路径和字节。
GUI、CLI、Agent 共用同一 Command。Draft 更新、取消不改变作品；确认只接受一次事务。

```mermaid
flowchart LR
    Input[统一 Input] --> Draft[本地 Draft]
    Draft --> Command[原请求与冻结基线]
    CLI[CLI / Agent] --> Command
    Command --> Prepare[领域准备 / 授权 / 预算预留]
    Prepare --> Accept[Project 原子接受]
    Accept --> Views[完整结果消费 / 定向投影]
    Views --> Rows[受影响行 / 同值 ACK]
    Accept --> Pending[有界待持久事件]
    Pending --> Worker[同 Session 发布与维护作业]
    Worker --> Head[CAS 对象 / 唯一 HEAD]
    Head --> Status[恢复与保存状态]
    Status --> Context[必要 Context patch]
    Roots[确切根与读者租约] --> Worker
    Roots --> Readers[查询 / Run / Export]
    Roots --> GC[P5 保留与回收]
```

图中的角色是职责划分，不要求新建同名 crate。Worker 不建立第二个可写 Session。
作者 EditCursor、WAL sequence、物理发布 generation、选定 Saved revision 保留各自含义。

| 用户事实 | 确认含义 |
| --- | --- |
| AcceptedInSession | 作者/历史已在会话原子接受；尚未同步的部分不被冒称断电耐久 |
| RecoverySynced | 确切前缀已完成该后端的恢复发布边界；Native目录确认与IDB事务完成分别说明 |
| Saved | 指定scope的Saved revision已发布；不能因此回退后来已接受的作者tail |

## 3. P3：先收敛热路径与持久化职责

### 3.1 接受、投影、耐久确认分开

推荐分两步改造，第一步尽量保留现有对象角色和 writer wire：

1. 接受前保留原请求、权限、精确前值、领域 effect、完整 Diff、原 EntryArc、身份分配与
   可兑现的预算预留。允许有界编码小型 Request/Delta/Diff/Entry；禁止全文正文或全历史复制。
2. 将可派生的多索引持久投影、StateRoot/WalFrame 组装、持久对象去重和 IO 调度逐步移到
   现有 flush/save 作业。接受时原子安装作者、历史、原 CID 事实与有界待持久记录。
   作业保留每个逻辑命令边界，可合批物理工作；不得合并掉用户历史或完整结果。

这不是把现有函数套一层 async。实施前必须列清 `Runtime.state_root` 的读取者、live
source 与 durable source 的映射、prepared 的旧源校验、原结果引用、Save 冻结 N 与 tail M。
若某步必须提前获得稳定 entry hash，可先保留该局部编码，只延后其派生索引和根。

接受成功表示 AcceptedInSession；RecoverySynced 只在确切前缀发布完成后推进。
作业失败保留已接受作者状态与原票据，不反向撤销、不盲重试。后续接受可因有界队列、
逻辑字节或内存预留不足而背压，但必须有可执行的维护/恢复动作，不能永久卡在一个阈值。
投影处理已接受的固定事实；发布仍检查原操作要求的来源、权限和实际writer guard，
不能把后台化解释成免授权或另建写入通道。

如不能证明实际持久开销受接受前预留覆盖，先异步准备该候选的持久预算，在原基线复核后
才接受。不得先承诺接受、再以“编码太大”为由丢弃已确认修改。预算预留不保证操作系统
永不发生 IO 故障；IO 失败仍遵守未保存与 Unknown 协议。

### 3.2 预算是分阶段合同

| 预算 | 必须限制什么 | 不应混同什么 |
| --- | --- | --- |
| 作者准入 | 实际修改 k、依赖闭包 d、共享历史路径、候选和必要 effect 编码 | 已经交给后台的完整持久索引投影 |
| 待持久队列 | 原事件数、唯一保留 payload、峰值预留、未同步前缀 | 物理文件大小或压缩率 |
| 持久投影 | 批次对象、索引访问、编码/摘要 work、staging、写入 | 一次输入回调的响应时间 |
| 冷恢复 | 验证对象、逻辑 IO、解码缓存、重放 work 与临时内存 | 磁盘自报 count/charge 或一项 hash 检查 |
| 历史/结果/保留 | 各自明确的强根、窗口与实际唯一字节 | 一个模糊的总内存数字 |

现有 Hot256、history 1000/64 MiB、结果详情 4096/16 MiB 等不是本提案宣布已达成的容量。
不直接增大数字消除失败；先验证阶段归属、操作总成本和维护协议。发生计费范围调整，
必须在实现前写明旧新口径，并保留各阶段硬限额、原失败输入及实际测量。

当前 QuotaSet 可保留作为派生去重结构；HistoryLedger 继续表达历史闭包。优先统一对象
引用语义和验证边界，不强行把不同保留政策合成一个万能账本，也不继续无证据新增容器。

### 3.3 维护必须能在无新编辑时执行

现实现 `freeze_flush` 在 pending_count 为零时返回 None，而 checkpoint 由帧/字节阈值触发。
当普通接受先遇到内部访问预算、阈值尚未到达时，需要明确的 maintenance 入口。

建议用类型化结果区分：可接受、等待持久空间/缓存维护、原发布待确认、真正非法请求。
维护可对已确认的当前前缀制作 checkpoint、压缩缓存或按政策退役详情，不推进作者 cursor、
不凭空插入作者历史，也不要求用户再做一次修改才触发。Host 调度原票据；恢复接受前
重验原基线和权限。Unknown 只确认原 plan，不能走普通重试分支。

### 3.4 冷恢复与对象闭包

保留连续前缀、完整身份、正反领域验证、Saved/历史端点和 Save proof 约束。优化手段是
一个 cold-load 内共享确切引用的解码结果与已验证子树，并逐步对受影响路径重验。
缓存键至少区分 project、role/schema、精确 hash/length 与必要领域/来源上下文。
解码缓存不等于语义或授权证明，不能只凭“本地文件”或磁盘 validated 标志跳过验证。

`new_objects` 是待核声明，不能成为 WAL 字节覆盖的唯一依据。实际角色依赖闭包必须与
声明对照并计费。根/边枚举应由统一的类型化规则定义，供校验、记账、包导出及 P5 使用；
独立测试 oracle 仍须独立实现。Unknown role、缺块、错误 owner 或断裂前缀拒绝原子安装。

## 4. 新作者格式与 Saved：推荐的明确调整

本提案建议**新创建、导入及保存的领域作者文档统一 canonical 表示**。先分配/验证所需
资产与域内 ID，由领域 codec 规范化并验证，再计算 Saved revision 和内容摘要。
数组语义顺序、持久 ID、显式/缺省区别和领域要求的 signed zero 不得被通用 JSON 清洗破坏。
图片、音频、字体、模型原件及其它二进制资源仍保存原字节；需要保留的外部作者源文件
可作为独立 source 资源，不覆盖原文件。
资源包和外部来源应先核原始封包的摘要、身份/版本映射、权限和预算，再规范化目标作者
候选；不能先重编码后省略原来源验证。

这是用户已批准的作者文件行为调整；当时候选保留输入 raw 的缺口已由后续 R2 canonical
Full/精确 Saved anchor 实现替代，实际范围见阶段记录。
原 raw-512 红灯保留，按新合同重新冻结 oracle：输入语义/ID不变、Saved 为批准的 canonical
表示、外部源原件不变、Undo/Save/重开和包导出一致，并保留原失败证据。

**Canonical 化不替代 Saved 的不可变锚点。** 优先复用 AssetRevision 的确切内容记录：
Saved 读取从所选 revision 的不可变正文/manifest 解析；不从当前 ImageIndex 的可变表示
倒推旧字节。P4 的 chunk manifest 沿同一锚点扩展。若为局部读取缓存 body ref，它只能
是可验证的冗余，不能与 revision 形成第二权威。

手动非空 Save 新增可撤销 Save checkpoint，作者 edit cursor 不因此前进；Preserve 不
新增该条目。UndoSave/RedoSave 改变选定 Saved 解释，不回退当前物理发布或其它 owner。

## 5. 发布、结果与能力边界

Save、recovery flush、checkpoint 和原 plan reconciliation 共用 Core 的 publication lane。
保留 Prepare(N)/接受 tail/短 seal(M)/写入/确认/安装的语义；把可观测阶段通过现有生命周期
查询或窄类型结果提供给 Host。Host 负责优先级、结果消费、取消请求与 UI 提示，不证明
SavedThrough，不维护另一套作者状态机。R12 共享 gate 是可复用的排序修正，不能替代
Save 失败、Unknown、迟到完成和创建半态的真实故障验收。

结果分三层：原 CID/输入 binding/终态事实；可过期的完整 Diff/诊断/快照详情；短期 UI
投影租约。详情过期应返回明确结果，不改成当前 Saved、不把旧 CID 当作新命令重做。
Unknown、历史、活跃读者所依赖的事实不能随详情窗口淘汰。达到 compact-fact 上限时的
行为必须显式定义，不能宣称无上限幂等。

No-op 不推进作者 cursor/历史或作者内容。若跨重开原 CID 查询需要持久事实，应使用有界
结果记录并可合批；它不能重新构造完整作者投影。是否产生操作日志记录须与“作者事务
WAL”区分并公开统计，不能同时宣称持久 CID 幂等和全部持久成本为零。
首步仍沿现有 ResultOnly 合同优化派生工作；独立结果流属于需单独审查的 wire 备选，
不夹入保 wire 的分层试验。

新格式默认启用前必须有通用能力矩阵：项目创建与打开、资产/目录/设置、BP/UI/Scene 的
既有合法常用编辑、资源依赖、保存/历史/导入导出及必要读取者。早期两 owner、无依赖、
only nodes_move 只属于当时验证切片，当前 producer 以能力矩阵为准；P4 的新增容量不能承担现有合法操作的功能欠账。
通用化时还须移除 Terminal 中全 owner 数组等首片便利表示，改用确切不可变根或有界
scope 投影，避免每次接受复制所有资产。涉及字段变化时单独审查 schema；不夹入首步保 wire 试验。

## 6. P2 界面刷新设计参考（实施移出本次）

本节原则保留，但不列当前开发承诺/退出门，P3后不自动启动。正式UI作者Command、
Draft/取消、完整Diff与结果消费的正确性不撤销；具体刷新实现由后续统一方案安排。

沿用[精确失效合同](editor-projection-invalidation.md)。完整结果先由原 Session 消费，再
派生三类临时变化：Values、Structure、Context；不能在事件派发处截断权威 Diff。

- Values：只投影受影响字段及明确依赖。单字段确认后值一致，只 ACK；其它行不查询、
  不 mutable visit、不 setter、不 remount。不能先生成全 fields 再过滤。
- Structure：选中目标、字段集合/类型、条件组变化时做相应区域 keyed reconcile，复用
  幸存行、滚动、焦点和有效 Draft。
- Context：pending、错误、权限、保存/恢复状态各自更新。背景作业不自动把全部输入设为
  read_only；真实权限撤销或目标退役仍按 Input 合同终止失效 Draft。

ACK 关联原 CID、完整 owner、view generation 与 draft generation。旧 ACK 不覆盖新输入；
外部修改、Undo/Redo 按实际 Diff 更新，活动 Draft 冲突显式呈现。颜色、公式、多选和来源
徽标都需列依赖，不以“只一行”漏掉真实联动。

用户交付目标是 **UI 控件 text/width 等属性**，BP X/Y 只能验证共享基础。当前 UI 新格式
Adapter 缺 descriptor/canonical 接入；width 属于 `ui.layout_set`/StoredSlot，不能冒用
被禁止的 attribute.width。正式 UI 创建与所选属性的 transition/inverse/完整 Diff 是
真实运行前置，不应等 100 MiB 分块完成才做，也不能用 Blueprint 用例替代 UI 交付。

P2 的结构 delta、可见图切片与 mesh/hit 同版本继续作为独立门。PreviewDocumentSync
优化保持暂停；本计划不顺带恢复该算法或 GPU 预览优化。

## 7. P4：语义分页、局部读取与完整消费者

保留 CAS 与发布协议，按领域稳定 ID/树边界分页。P3 的完整正文表示与 P4 的 Chunked
表示共用不可变文档锚点；不能让 chunk 成为第二项目仓库。Catalog/AssetRevision 也要
分页，单次普通修改只重写脏页和必要索引路径。32–128 KiB 仅作实验起点，不预先冻结万能页大小。

批准任务图细分为 A0 Full reader/映射与作业协议、A1 Blueprint 页、B1 Catalog/Folders/Archive、
B2 其它领域、C 消费者、D0 profile 与 D1 开放。A0 可提前，不等待整体 R4；首片 A0-1 仅已有
working copy 的 ConfirmedAuthor Full 受控 read job，精确 Saved 和其它来源/消费者留 A0-2。
当前 root lease/单次 materialize 可复用，不新加 Saved 凭证、writer、wire 或配额。
未来 Chunked 的 revision.content/role/version/拒绝策略先审，生产发布/load/Saved witness/
closure ledger 同片闭合；相关 Blueprint R4D producer/身份/Saved/恢复基线稳定后才进入 A1。
B1 接 R4C 生命周期与大量 retired/墓碑/revision，B2 逐域接 R4D/E/F；C 从 A1 起逐项接线。
读取协议与累计账本从 A0 起冻结，不等页写完才补。详见[根读取合同](../history/document-root-read-contract.md)。

| 消费者 | 目标边界 |
| --- | --- |
| Editor / Inspector / CLI查询 | 精确 source 下按字段、活动 scope 和页读取；保完整权限、分页结束及预算 |
| Run / Publish / 全源导出 | 可以显式、有预算、可取消地完整物化；不得进入普通属性确认路径 |
| ResourceReadPort / 媒体 | 保留 asset/revision/role 的原始字节语义；不把媒体等同作者语义页 |
| 资源包 / 导入 / 外改 | 新根闭包与 pins 完整；源内容经验证和正式 Command 接入；不靠替换 HEAD 写作品 |
| Thumbnail / 长期读取者 | 精确根、任务租约、低优先级和取消；缓存不授权 |

Native 复用现有字节/范围读，Web 首先用独立 IDB page key。当前 IDB range 会先获取完整
value，不能当流式大文档读取；当前 OPFS 只镜像 Content，不能当 CAS 已接入。
OPFS 扩展与物理 pack 从关键路径移出，只有实际测量证明必要才另立阶段。

`spawn_local` 不等于 Worker。先限定每页同步 CPU 与让出点；仍不满足主线程门的解码、
摘要、导入/编译进入明确 Worker 作业。共享原 Session 的协议，消息带 source/预算/取消
世代，不额外开可写 Session。

Reader handle 从 P4 接线时就注册确切强根和生命周期，供 P5 使用。先保证正确读取，
再优化可信根快开；未知来源必须完成所需验证后才开放对应作者 scope。浏览壳先出现与
可编辑必须分开计时，不能用未经证明的“本地可信”保证两秒可编辑。

当前 Blueprint 正文 32 MiB、delta 4 MiB、正反 Diff 8 MiB 不变；100 MiB 总项目含附件
与 100 MiB 单正文分别登记。5k/10k、20/100 MiB 是按 profile 的目标，不是已开放容量，
D1 仍要求相关 R4E 多 owner/依赖及全部消费者。领域节点/边/图、附件、文本与大值、历史、内存、
冷开、保存、消费者、Native/Web 均须通过。取消旧项目兼容，不取消新内容导入验证、
原子发布和未知结果恢复；不保留旧项目转换器、双 writer 或旧 reader 兼容矩阵。

## 8. P5：精确根、可审阅保留与安全回收

P3 就定义角色的强边、浅强边、弱承诺和验证依赖；实际冷开仍必读的对象必须受到保护。
P4 接入所有读者，P5 才执行删除。P5-A 可提前做当前 22 Role/边/holder 静态 inventory、
独立 oracle 与只读报告准备；prep1 不等于全图退出，root_coverage=BLOCKED、
deletion_authorized=false。R2 anchor 与 R3 fact/detail 既有实现不再标待开发；剩余是
全部用途 union、根交接、跨进程/Tab reader、维护代际及可恢复逐批删除。现有 retention 扫描及受控旧 GC 测试可作基础，不能
直接用于新 CAS 图；任意 blob 字符串扫描只可保守诊断，不能授权删除。

根集包括当前 Published、accepted author、Undo/Redo、选定 Saved、保留版本/精确 pins、
有效 WAL/checkpoint、SaveFlight、Unknown 原/候选根、导入 staging、活跃读取/运行/导出。
ResourceArchive 的 exact owner ImageRef 是 Restore 承诺，不能视为垃圾；current/selected/
history/result 用途独立 union。parent metadata 与终态事实不自动永久保留全部历史正文；
验证依赖解除前不能直接标弱删除。CID 事实与正文详情退休按前述合同分别处理。

推荐先交付 typed dry-run，再接完 reader lease，最后用现有 writer fence、原计划确认与
有界删除原语实现逻辑 quarantine/sweep。Native 删除后目录确认失败可能已有副作用；
Web 依其实际事务边界记录，不能假定都有 rename/fsync。首次版本可让冲突维护延期，
无须同时实现最高并发回收；不能以 TTL 或窗口关闭猜测读者已安全退出。

清理范围由明确保留政策与具体计划约束。执行前复核 roots/lease/source generation，
变化则重算。当前、Unknown、pin 与活动读者根超配额时明确报告阻止原因，不擅自删除。
每批删除前须在同一维护 fence 下复核 root/lease generation，并保持保护直到该批确认。
新根注册、旧对象复活和 reader 注册必须受同一屏障/epoch 协议约束；排他首版必须证明
复核与删除之间不能新增未计入的根或读者，不能只在执行前检查一次。
QA 隔离项目的删除演练与用户原项目的实际清理分开授权、分开记录。

## 9. P6：持续验证与最终产品交付

验证贯穿各阶段；P6 负责最后同一候选的联合验收和启用决定，不成为所有缺陷的终点堆栈。
P6-core 与 P6-gui 分组：core 保留实际 CLI、Native 真实文件、真实 Chrome IDB 和完整作品
语义、容量/故障/长会话/回收后消费者；gui 当前后置，独立验真实输入、属性/结构与界面冷开。
P6-final 仍要求两组和 P4/P5 前置闭合。外围账本关联 source→build→artifact→test→run/GUI，
既有[输入 verifier](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/acceptance-candidate-verifier.md)仍只核列出字节/名单，
不执行命令、不认证构建来源，也不把历史 recorded hash 当实际文件已核。
必须分别记录编译、合成单测、实际 CAS/Session、进程/浏览器冷开、真实 GUI/CLI、视觉与
物理空间。无窗口 CellEditor 输入测试不能替代 OS 窗口，fresh Provider 不能替代进程冷启。

性能采用重复、交错、配对运行，固定构建 profile、样本与冷热状态，测量期间停止竞争性
构建。先核硬计数和正确性，再报告每 run 的 p50/p95/p99、峰值、长任务、实际 IO/分配及
不确定性。旧“两轮整窗流量/P95”仍不足以唯一归因，不能改采样口径或省略慢样本求通过。
旧延迟目标需重新定标；不把旧人日表或代理数量直接换算为完成日历。

最终门含当前合法能力、P4 新容量、长会话、Save/Unknown/kill/重开、P5 清理后版本与
Undo、全部必要消费者、Native 与真实 Chrome。旧项目迁移/旧 reader 回退从 P6 删除，
替换为新建项目、受支持内容导入导出和新格式损坏/版本拒绝演练。

## 10. 已批准调整与执行边界

用户已批准：保留核心权威与已验证基础；分离接受/持久投影；统一新作者 canonical 策略与
独立 Saved 锚点；P3/P4 前置对象根和读者合同；P2 定向行更新保留设计但实施后置；P4 专注语义分页及消费者；
P5 独立授权删除；P6 贯穿式验证加最终同源验收。OPFS/pack/预览优化不进入当前关键路径。

这些建议不要求丢弃已有源码。具体保留/改造映射、阶段顺序和退出条件见
[实施计划](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/large-document-authoring-implementation-plan.md)。后续按相关依赖分片推进，
A0/P5-A 准备/P6 账本可并行，共享 Core 一次一包；不再使用历史 R1a 活跃指针。
每片按有限合同审查、验证、文档同步后独立提交；GUI/属性/渲染后置，不自动启动 UI 行级更新。
GC 对真实原项目的执行仍须落在已确认的具体保留计划内，Preview 优化继续暂停。
