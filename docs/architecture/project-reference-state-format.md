# 项目引用状态格式（历史）

> **历史格式与封存对照。** 下文“新建”和“当前”指 Reference 代当时的行为，不是正式
> 文档工程的打开、保存或兼容承诺。Reference 的多轮设计和对应证据保留供追溯；随后 Packed
> 工程亦已封存对照。现在从[格式基线](format-baseline.md)和[文档分区设计](document-scoped-project-storage.md)入手。

## 旧版 Reference HEAD 读取协议

新建工程写入 HEAD `version: 2` 与 `reader_protocol: "object_collection_v1"`。
该协议为支持本机对象读者隔离和回收的版本建立持久边界。尚未实现这种隔离的旧版程序
读取 HEAD 时拒绝新工程。1.0 工程的 HEAD 保持 `version: 1`，省略 `reader_protocol`，
仍可打开、保存和恢复。普通保存、WAL 刷写和未决发布恢复沿用源 HEAD 的协议。
`project.json` 和 CAS 对象继续使用 1.0。回收需要新协议，以及宿主对读写者的排他保护。

## 2026-11-06：1.0 基线

2026-11-06 用户确认统一重置全部文档与关联持久化格式。Reference Bootstrap、Manifest
投影、Head、typed Envelope 和 ObjectRef 统一采用整数 `1`；角色集合、当前字段、
引用图、完整来源校验、预算及发布／恢复规则保持。领域 canonical codec、working
schema 与 delta version 同步采用各自当前 1.0 基线，仍逐轴校验，不与作者 revision
或 storage generation 混同。旧格式不兼容、不迁移，旧项目及保护材料保留原字节。

旧格式兼容、P1 迁移计划／执行／查询／恢复、capability 协商及升级回退 API 与实现
已移除，不保留退役 API 壳。Reference 不将未引用的旧迁移残留用作恢复输入，也不
改写或删除这些材料。当前映射见[格式基线](format-baseline.md)，本轮验证见
[重置记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/document-format-reset-2026-11-06.md)。以下日期段落记录早期
设计与阶段验收，其中 v3／v4 等数字及“当前”不覆盖本节，也不证明重置后的运行结果。

## 历史设计与实施说明

> 2026-10-29 主线集成更新：用户批准保留现有 typed UI、资源创建及蓝图第四版能力，
> 在此基础上补齐 D1。Full 首片限制仅用于合法 None 后的 Full 路径；当前实现和验证状态
> 以[集成记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/domain-full-d1-main-integration.md)为准。下文原阶段状态保留，不回写历史通过。

2026-10-29 G0 已具体批准[DomainFull / Reference v3](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0051-bounded-domain-full-candidates.md)
及[实施计划](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/r4d-full-candidate-plan.md)：Reference Envelope/ObjectRef/Head 与
Bootstrap/Manifest 新基线3、22Role不变、manifest无capability握手；DomainFull完整source/
allocation key/无delta、确定身份和全消费者同片。**当前集成候选的源码和机器登记已切换到 v3，
D1 整体验收尚未完成**；具体通过项和冷恢复预算限制见集成记录。本文下方既有版本／历史
段落只保留阶段决策，不能覆盖当前源码／registry，也不能作为新版能力通过证明。
旧项目兼容/迁移及旧writer握手不恢复，RawBody/领域codec/API/IDB版本不一律改3。

2026-10-28当前补充：C2–C5联合资源生命周期候选已统一ResourceArchive与稀疏Saved；
具体字段、原预算及兼容拒绝边界见[ADR-0044](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0044-resource-lifecycle-and-sparse-saved.md)。
下文保留早期纵切片设计，不能以旧owner等集或Folders trash约定解释当前候选；
本批实施与实际验收状态以[阶段记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/large-document-p2-p3-progress.md)为准。

2026-10-26 重审说明：本文记录实现候选所依据的阶段格式设计。用户已完成 P2–P6
整体方案审阅并批准恢复实施；新的[总体设计修订稿](large-document-authoring-and-storage-design.md)与
[实施计划](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/large-document-authoring-implementation-plan.md)已批准。
下文候选 wire 与实现事实保留；canonical/Saved anchor、热冷职责按
[ADR-0036](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0036-canonical-author-documents-and-staged-persistence.md)分阶段调整，不能冒称已实现。

状态：2026-10-26，设计已通过独立审查，实际纵切片实现中；当前生产实现尚未切换。范围依据
[ADR-0035](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0035-single-project-format-baseline.md)，实现与验收见
[P2／P3 记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/large-document-p2-p3-progress.md)。新格式只设一个基线，
不提供旧项目 reader、转换器、双 writer 或能力迁移握手。未知格式在任何作品写入前拒绝。
预览优化保持暂停，正式容量仍由 P4 单独验收。

## 单一权威与布局

ProjectSession／Project Command 继续拥有作者、历史、保存和恢复。GUI、CLI、Agent 使用
同一路径；领域 Adapter 拥有正文／delta 校验与完整 Diff，Storage 只提供字节及平台能力。
内存已接受状态与 RecoverySynced 分开，只有经验证的持久前缀才获得同步确认。

| 位置／对象 | 责任 |
| --- | --- |
| `project.json` | 唯一 `format=cell-project-refs`、`version=1` 与 ProjectId，引导身份 |
| `.cell/HEAD.json` | 唯一可变持久根。Ready／Intent、storage generation、发布 commit、checkpoint、WAL 位置及可选 pending plan。新建工程 HEAD v2 另带必填的读取协议。 |
| `.cell/objects/<sha 前两位>/<sha>` | 全部不可变对象的单一 CAS；ID 为精确逻辑字节 SHA-256，物理压缩不改变身份 |
| Content／导出路径 | 如保留，仅为派生投影，不能成为第二作者或保存权威 |

引用携带 typed／bytes 类别、role、version、project、hash、逻辑长度。typed 对象使用
闭合的 role／version／project 信封，拒绝未知字段、重复字段、未知版本及越界分配。
raw 正文／资源叶为唯一无信封例外，其精确字节 hash 保留；所属 typed ImageRecord 或
Catalog 必须绑定 owner 与 canonical codec。不能把 bytes 引用强转为 typed 对象。

## 对象与引用方向

| 对象 | 内容与边界 |
| --- | --- |
| StateRoot | Catalog、Settings、Author、History、ImageIndex、SavedContext、ResultIndex 和作者坐标组成的一份 Core 状态 |
| Catalog／Settings | 完整目录／身份边界／literal pins 与项目设置，保存选择从 SavedContext 解释，不逐旧 effect 改写 |
| AuthorRoot | AssetId 到当前 ImageId 与可见作者 revision 的持久映射；不是另一份正文或 revision 服务 |
| ImageRecord／ImageIndex | owner、canonical codec 与 Full／Delta 表示；Delta 通过真实领域 reducer 校验前值、反向及引用身份 |
| HistoryEntry／Sequence | 不可变 producer、effect 与共享序列节点；移动复用 Entry，逻辑 ID、CID 与对象 ID 分开 |
| SavedContext | 当前选定的各 owner ImageId／AssetRevisionId 与保存解释；只更新冻结 K，不回退物理出版事实 |
| TerminalResult／ResultIndex | 原始请求 binding、终态、完整 actual Diff、独立历史／owner 证据；明确过期而非替换成当前 Saved |
| WalFrame | 独立于作者 cursor 的 WAL sequence、前帧 digest、前后状态、原始请求、entry／move／结果引用 |
| Checkpoint | 完整可验证状态及覆盖 seq／frame；结构 fence 不等于完整 checkpoint |
| PublishedCommit | 独立已发布内容、版本及父 commit；不引用 StateRoot、History、ResultIndex 或自身保存上下文 |
| PublicationPlan | 原 operation／CID、确切源 Head 与最终候选 Head、原／候选强根；不引用包含自己的 Intent Head |

Core 在真实语义修改时分配 ImageId，已证明 no-op 保留，Undo／Redo 恢复原端点。
磁盘上的 ID 不自证正文身份；冷开验证 hash／长度／role／project、owner／codec、delta
旧值／反向及完整语义端点。canonical wire、working schema、作者 revision、cursor 和
storage generation 分轴。Full 重锚必须验证同一语义端点，保留必要领域 sidecar 或 lineage，
不能由 JSON 空白、数值 revision 或新进程 root pointer 推断相等。

SavedOwner 必须分别保留语义 ImageId 与选定 revision 的确切 RawBody 引用；后者的 hash／
length 必须与 literal pin 中的 content blob 一致。读取 Saved 从该 raw 引用取原始字节，
再由领域 canonical 校验其与 owner／Image 语义一致，不能从当前 Image 的新 Full 表示
推测历史 Saved 字节。两个 raw 文本可表达相同语义，checkpoint 对同一 ImageId 的规范
重锚不得改掉原 Saved pin、字节或 clean／dirty 含义。

SavedSelection 的 before／after 同样冻结各自 raw 引用；UndoSave／RedoSave 恢复原选择，
不会采用当前物理发布的 raw 代替。选中及历史选择所需的 raw 是显式强引用，纳入实际
闭包去重计费；只有验证过的当前物理 Full baseline 才按原规则获得信用。此处是新的
正确性要求，当前候选尚在通过非规范初始 raw、冷 Undo 与普通 checkpoint 的真实回归
定位缺口，不能把设计要求写成实现已通过。

引用图禁止内容哈希自环。PublishedCommit 只指可独立完成的内容；TerminalResult 不引用
包含自己的 after-StateRoot／ResultIndex／WAL／Head。构造顺序为领域数据、effect／entry
与独立 published content／commit、image／author／saved／history、terminal／result index、
StateRoot、WAL、checkpoint、候选最终 Head、plan、Intent Head、Ready Head。任何对象
不得用占位 hash 完成后再补写。

## 单 Head 发布与保存交错

所有 Flush、Save、Checkpoint、ResultOnly 和 reconcile 共用原 Session 内一个 publication
lane。它在持续独占 writer guard 下比较确切源 Head，再进行原子替换及读回，称为 guarded
replace；普通 Storage 的 atomic replace 本身不提供比较交换。Native 租约仅回收已死亡或
进程身份不符的 owner，不按心跳 TTL 抢占；Web 保持非抢占 Web Locks promise，缺少锁能力
时拒绝可写打开。非协议 raw writer 不在此保证内，失去／无法确认 guard 后停止发布。

从 Ready generation g 写完整子对象和 plan，读回确认后发布 Intent g+1，再发布确切
Ready g+2。最终 Ready 没有 pending plan，plan 不回指 Intent，因此无 hash 环。Create
从无 Head 写 Intent 1／Ready 2，确认后才登记可见；不能覆盖已有项目创建空替代物。

| 事件 | 改变 | 保留 |
| --- | --- | --- |
| RecoveryFlush | durable WAL 前缀与 storage generation | published commit／ProjectRevision、Saved 与更晚内存 tail |
| Save | 物理 commit／ProjectRevision、K 保存解释、完成事件、checkpoint | 原命令／image 身份、未选 owner、已接受 tail |
| Checkpoint | 完整覆盖边界及表示 | 作者语义、HistoryEntry 与发布 revision |
| ResultOnly | terminal／index／state 与 WAL seq | 作者 cursor／ImageId／history／发布 revision |
| Unknown 查询／恢复 | 只确认或完成原 plan | 原 CID、源／候选／tail 保护根；不盲重试、不设过期删除 |

Save 长准备期冻结 N／K 与原请求，允许有界内存 tail，并暂停独立 recovery flush。
末尾短暂 seal 在任何修改前向新作者确认返回 Busy，冻结实际已接受到 M 的有限 tail。
按因果顺序保留这些原事件，再以一个 Save completion 事件计算 M 前后实际保存解释和
完整 Diff，继承原 CID／image／entry，不重新执行作者命令。冻结正文用于选定保存，当前
作者保持 M；经过确切 Head 发布、读回和安装后释放 gate。

可能已替换 Head 的错误保持 Unknown 和保护根。读取确切 Source／Intent／Final 分别
证明未推进、完成原候选或交付原 Applied；其它字节／失去 guard 停止写入并保持未知。
Intent 在重启后指向完整 plan；不得因视图已切换丢弃迟到成功或覆盖后来已接受状态。

## 索引与预算

ImageIndex 使用不可变 keyed AVL：叶最多 16 个有序唯一 key／record，branch 记录两子树、
split／min／max、count／height，校验不交叠、计数、高度及平衡。Author／Saved／Result
复用闭合 key／value 种类的持久映射。单次修改只复制变化路径并写新对象；缓存只作派生
投影，不持有第二条历史。普通 flush 不重新序列化整张 ImageIndex 或遍历全部 H。

| 轴 | 限制 |
| --- | --- |
| Control | 每对象 1 MiB、depth 32、items 100000、字符串 4096、ref fanout 4096 |
| Data | 独立 role 默认 64 MiB／安全硬限 512 MiB、depth 至多 127；领域限额更严，BP 正文 32 MiB、move 4 MiB／paired Diff 8 MiB |
| Index | reachable records／base closure 最多 262144，叶 16、高度 32 |
| Hot | node visits 256、新投影 node／object 512、旧节点 cache miss 0、Work 512 MiB、Stage／Resident 各 64 MiB；超限在接受前显式 NeedsCold／背压 |
| Cold | visits 1000000、delta lineage 4096、逻辑 IO 2 GiB、modeled staging 8 GiB、decoded Resident 2 GiB；work 默认 64 GiB／硬限 256 GiB |
| History | Undo＋Redo 1000，实际验证 charged closure 64 MiB，不能信任磁盘自报数字 |
| WAL | uncovered 256 frames／8 MiB 触发 checkpoint，64 MiB payload 硬背压 |
| Results | 完整已终结详情 4096／16 MiB，binding／expiry markers 最多 262144；Unknown 不淘汰 |

冷开按实际闭包重建可信派生 ledger；运行时沿验证过的新边、trim 与变化路径更新，shared
positive reachability 可停止递归。ImageId 外键同样计入闭包。越过 hot 预算的级联清理／
重锚在显式 cold 任务进行。有界 typed 作者根的留存上限与 Cold Resident 共用 2 GiB。
IO、Stage、Work 和 Resident 各自计量。进程 RSS 通过实际运行测量。

## WAL 声明与实际覆盖合同

`new_objects` 表示 writer 原受控 batch 的完整 typed 引用清单，允许包含已有或重放中的
对象。它不等于后态传递闭包差集，也不等于 CAS 首次物理写入清单。普通帧与 Save 都须
校验实际需要的对象是否由确切前态库存、先前未覆盖帧的有效浅层声明或本帧声明覆盖；
Save 已进入 checkpoint 的 latest proof 仍须校验，不能随普通 uncovered 帧循环跳过。

前态库存只来自同一项目、确切 source 和 WAL epoch 下已成功验证的强及浅强对象。
本帧成功读取的对象可避免同一声明项重复解码，但不得回填前态库存、抹去遗漏声明。
Image/History 的语义强边、索引节点和值、显式 Save N/tail/M 材料由各自真实消费者提供；
weak source、sibling、header audit 引用不递归产生信用，不能用所有读取过的对象替代强闭包。

每个声明项必须实际存在，完整 project/role/version/digest/length 与字节相符，并按
具体 role 的正式 DTO 解码。RawBody 仅校验原始字节；Delta 沿其正式 opaque DTO，
不能据此授予领域语义信用。允许合法的中间或冗余声明，额外声明只证明其自身字节，
不能顺带证明其后代。帧内重复 typed key 拒绝；跨帧重复去重。同 role/digest 的完整
身份冲突须在 batch 或 pending 容器被覆盖前拒绝；跨 role 的相同 digest 仍分别计费。

未覆盖 WAL 仍对完整声明与 frame 自身的 typed union 计逻辑字节，不能扣除已在
checkpoint 存在的声明，也不因 byte cache 命中免除费用。CP/Plan/HEAD 沿原 control
预留，不并入普通帧费用。同次 checkpoint 立即覆盖的 Save 自段也计算完整声明与 frame
的 typed union、身份及逻辑账，但不套用普通 uncovered WAL 的 64 MiB／513 refs 门。
它仍受原 Save publication job 的有限各轴、每 role 上限和 1 MiB frame 约束，实际补充
读取、解码及库存 metadata 消耗同一个原预算；不另建逻辑预算池，已验证 payload 不重复解码。
Save 的普通 tail 仍沿原 uncovered WAL union。派生库存只在本次验证中使用，不新增
wire 权威或另一预算池。
该合同的实现与分阶段验收状态见[当前进展](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/large-document-p2-p3-progress.md)。

进程内证明复用也须保确切身份：接受前incoming字节证明绑定原不可变batch的Arc和
Project，每次仍核当前pending的完整引用及别名长度。冷开Index复用只接受原成功验证
状态中同列完整tree ref与count，且先核原source/context；D的浅层字节库存不提供这种
资格。changed Index沿原加载验证pass收集引用，批量库存合并只分配实际变化节点。
这些是实际工作/分配减少，不能通过抹去已发生费用、提高cap或追加CP让候选通过。

## 首片实现与验收

首片使用正式生命周期／Provider 创建新项目。验收可由可信 Host 模板产生独立 A／B 蓝图，
各自经真实 Blueprint Adapter 生成默认 BeginPlay program；普通空项目仍合法。模板在正式
创建事务内校验，不从外部 JSON 接受任意初始权威或通过 QA 旁路写目录。

首批复用 `blueprint.nodes_move` 与完整 owner／definition／graph／node 身份，固定成员及
空 groups。canonical 为 `cell.blueprint_program/1`，working 为
`cell.blueprint.program-working.v2`，MoveBatch 为 schema 1。真实 reducer 验证完整前值、
反向、权限、依赖和 actual Diff。相同位置必须有精确 presentation／size／groups／wire-float
no-op 证明；空 Diff 不足。未支持操作在接受／安装 ID frontier 前拒绝。

必须实际完成 create → Command edit → reference WAL flush → 不 Save 正常释放并重新打开
→ 当前作者／历史恢复而 Saved 保持原基线 → Undo／Redo → scoped SaveA／UndoSaveA／
AutoSaveA／SaveB／RedoSaveA → 再重开。比较完整作者／Saved／pins／Diff／历史／image
端点与 entry 复用。Native 文件与真实 Chrome IDB 跑同一逻辑；新连接、进程冷开、浏览器
reload 分开记录，IDB transaction／读回不冒称磁盘 fsync。GUI／CLI 使用同一正式能力。

本文件是设计与退出要求；不代表这些新格式路径已实现。完整 flush 故障、kill、Unknown／
迟到成功及 1000 混合操作另按后续阶段实测，codec 或纯内存测试不能替代。

## 前端投影消费

持久层保留完整 target／property actual Diff、原 CID 与来源；小回执和强引用不把变化降级为
统一 docChanged。Inspector 依[属性投影精确失效契约](editor-projection-invalidation.md)只消费
受影响行；本行已显示最终接受值时仅确认，不重置输入。Widget、焦点和行缓存不进入项目
格式。该要求不恢复暂停中的 PreviewDocumentSync 优化。
