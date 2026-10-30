# 大文档 P2–P6 修订实施计划（已批准）

> 2026-10-30 接续调整：600～700 节点蓝图首个交付按
> [新实施计划](blueprint-storage-700-implementation-plan.md)推进，
> [设计与格式边界](../architecture/blueprint-storage-700-design.md)同步定义。
> 新顺序替代本文该目标的后续排程及必要 Blueprint 回显/GUI 后置安排；原阶段事实保留。
> 项目与领域作者文档采用单一当前格式，不增加旧格式读取、迁移或双写兼容。
> 2026-10-30 用户随后授权实施，当前从 S0 基线开始；其它领域/大容量扩展和通用 Preview 优化仍后置。

状态：**2026-10-26，用户已批准修订方案及作者 canonical 入库，恢复分阶段实施。**
2026-10-27 范围调整：用户将 UI 属性面板按行更新移出本次计划，后续统一规划界面刷新。
当前继续正常项目能力分片；不在 P3 后自动接 Inspector 刷新优化。
2026-10-29 用户批准 P4/P5/P6 复核后的细化：先独立提交本次合同，再并行启动 P4-A0 Full reader、
P5-A 只读准备和 P6 证据账本；R4D/E/F 继续分片。批准源码基线为 `cb2e7972`
（`codex/large-document-p1`，含蓝图界面 V3）；本次合同同步未重新运行其历史验收。
当前三条首片及未验范围见[P4–P6 进展](large-document-p4-p6-progress.md)。
本计划依据[修订设计](../architecture/large-document-authoring-and-storage-design.md)与
[源码审查记录](large-document-p2-p6-design-review-2026-10-26.md)。替换原 35 包/多线并进的
后续排程；已完成的 P0/P1、P2/P3 独立提交保留，不重复开发或重新计作本轮成果。
旧项目兼容迁移已由 [ADR-0035](../adr/0035-single-project-format-baseline.md)取消。

## 1. 已批准的执行规则

1. **一个阶段候选，一条主集成线。** 先对齐 Main/private 的已审源码、测试、文档差异，
   选定唯一实施候选；另一份只作参考。阶段验收期间冻结其相关源码，不交错拼接多个版本的通过。
2. **一次推进一个共享 Core 实施包。** 领域/Host 可在接口冻结后做独立文件工作；审查、
   fixture 设计和只读消费者清单可并行。不得同时扩展保存、格式、Inspector、GC 的生产路径。
3. **先便宜且直接的验证，再完整链。** first-fail 沿依赖图传播；无关已冻结检查可独立进行。
   零用例、未运行、被前置阻断、合成单测和真实持久链必须明确区分。
4. **阶段满足其退出条件即提交。** 用户可见接入须有同候选的真实应用门；纯内核/接口片
   可按自己的完整合同提交，但不能称产品启用。已耦合的新格式 WIP 不按文件机械拆成半成品交付。
5. **不恢复 PreviewDocumentSync 优化。** 2026-10-30 用户指定：方案设计、分析与困难问题
   使用 GPT-6 Astra/high；代码开发使用 GPT-6.1 Sol/high；测试、构建与无窗口 QA 使用
   GPT-6.1 Sol/low；Computer Use 使用 GPT-6.1 Terra/high。不因模型调整重跑已通过门。
   主代理负责整合与证据复核，
   独立QA负责唯一构建/运行调度，真实窗口同时只交一个操作者。
6. **workspace 独立缓存。** 当前 Main 使用任务目录 `build/p3-history`，private 使用
   `build/p3-history-private`；后续固定各自目录，不交替复用。检查实际 exe、测试名单及候选身份。
7. 所有可控构建缓存、日志、截图、QA 项目与下载物在 `/Volumes/App/codex` 的任务子目录；
   文档、正式源码与有意纳入版本控制的 fixture 按仓库约定。原项目不自动转换或删除。

## 2. 原计划调整清单

| 原安排 | 调整 |
| --- | --- |
| P3/P4 旧项目 reader、history/recovery 转换、capability 升级握手 | 删除；只支持批准的新基线，未知格式拒绝 |
| P4.4 legacy→chunk 迁移 | 改为新项目创建、受支持内容导入导出、外改经 Command 与失败恢复 |
| P6 旧 reader/旧应用回退演练 | 删除；替换新格式创建、损坏/版本拒绝、导入导出和原 plan 恢复 |
| 每次接受完成全部 CAS 元数据投影，超限再逐索引修补 | 调整为作者准入、可兑现预留、后台持久投影与显式维护分层 |
| Saved 由当前 ImageIndex 间接恢复字节 | 改为确切 Saved revision 的不可变表示锚点；作者 canonical 策略已批准，按ADR-0036实施 |
| Inspector 全 presentation 失效 | 设计保留，实施已移出本次；后续统一界面刷新方案再安排 Values/Structure/Context 与行级 ACK |
| P4 同时完成 IDB、OPFS、Worker、pack | Native/IDB 作为必需路径；Worker 按主线程门决定，OPFS/pack 按证据另立包 |
| P5 才开始考虑 roots/reader | 根/强浅弱边在 P3 定义，reader 生命周期在 P4 接入；真正删除仍在 P5 |
| 最后 P6 才集中做大矩阵 | 每阶段持续验证；P6 只做最终同源集成、长会话与交付判断 |
| 固定三条生产改造线同时推进，沿旧人日表推日历 | 改为有依赖的有限阶段；先关闭当前端到端阻塞，再按实际完成速度重估 |

取消旧兼容不等于取消新内容输入验证、原子发布、权限、Unknown、完整 Diff 或保存重开。

## 3. R0：冻结修订合同与实施基线

本次用户审阅已完成 R0 的设计批准。R0 先提交批准的合同与单一候选清单，不把已有 WIP 当作运行完成。

先完成一份可执行能力与来源矩阵：当前已提交、未提交候选、旧版本实测、当前失败、
未运行分别列出。对齐 A18/B13/QA 最新片与 Main 文档/工具，选择同一候选及构建路径。
旧缓存疑点记录和原失败均保留。禁止把 SourceReady 当成验收提交。

须先冻结四项决策：

- 作者热准入、待持久队列、后台投影与冷恢复各自负责什么预算；维护如何在无新编辑时运行。
- 新作者文档 canonical 规则、精确 Saved anchor、手动 Checkpoint/Preserve/UndoSave 语义。
- 原 CID 事实、详情/快照、Unknown 的保留与查询协议；no-op 作者成本与结果事实成本分别定义。
- 对象强/浅强/弱/验证依赖及未来 reader-root 合同；Full→Chunked 不改变作者和历史权威。

退出产物：已批准设计、具体能力矩阵、一个候选、分层 gate 清单与源码所有权。
该决策文档可独立提交；不能因此把现有未通过 Rust WIP 标为完成。

## 4. P3：先形成可长期使用的新格式内核

以下工作包按依赖串行推进共享 Core。每包如仍过大，只按可独立验证的接口边界再拆，
不得省去其实际消费者或恢复半边。

| 包 | 交付与主要代码落点 | 退出条件 |
| --- | --- | --- |
| P3-R1 接受与投影分层 | `reference_session`、`reference_format/runtime`、history projection/预算；原 EntryArc 与完整 Diff不变，派生索引/StateRoot/WAL投影逐步进入原worker | 小 effect 原子接受；原9/131/151负载可持续到维护边界；预算预留可兑现；合批不丢CID/顺序/历史；worker故障保原已接受状态；Native/Wasm定向检查与真实持久链 |
| P3-R2 Saved与冷恢复 | `reference_save/selection`、schema/load/load_save/save_witness；canonical输入及不可变版本anchor、共享验证cache、实际闭包计费 | 两次真实CP、跨Save的Undo/Redo/UndoSave/Preserve；Saved精确匹配经批准canonical化的冻结N版本锚，外部source原件独立不变，不要求当前M或外部raw等于Saved；完整history entry ID/顺序直接oracle；declared new_objects不能漏费；冷开失败不安装部分状态 |
| P3-R3 发布与结果生命周期 | publication lane、creation recovery、结果查询、Headless/GUI调度；复用现有原plan和writerguard | Create/Save/flush/CP原plan Source/Intent/Final可判定；Unknown不重发，迟到成功不丢；缺完成/重复完成幂等；详情过期不重做旧CID；真实Native/IDB故障边界 |
| P3-R4 正常项目能力与接入收口 | 实际领域descriptor/reducer/codec与Project操作，App/CLI/Agent同入口；移除只为首片存在的2-owner/无依赖限制或明确开发限定 | 当前合法规模下项目/资产/目录/设置、BP/UI/Scene及依赖的必需操作表齐备；真正不支持的项明确限制且不默认启用；同候选Native真实文件/Chrome真实IDB及CLI无界面新建、编辑、保存、冷开；GUI/属性/渲染按最新授权后置；文档与阶段提交 |

### R4 矩阵与阶段

2026-10-28已按`109e604e`源码核对[正常项目矩阵](large-document-p3-r4-capability-matrix.md)。
默认reference与旧命令/领域能力存在实质接入缺口，不把旧测试或可识别DTO当新producer。
执行按R4A设置/有效能力、R4B目录持久根、R4C资产生命周期、R4D有界完整领域候选、
R4E多owner/依赖、R4F导入/其余接入分片；具体依赖/退出门见矩阵，决策见
[ADR-0039](../adr/0039-reference-project-settings-and-effective-capabilities.md)。R4A的CLI/无界面核心门已通过，
R4B1已闭合目录三层持久根、正式CreateFolder与原Undo/Redo、保存和冷开核心门；
R4B2已收口纯空子树改名/移动及seed-only默认目录策略的核心门，详见
[ADR-0041](../adr/0041-empty-folder-subtree-rename-and-move.md)；R4B3接纯空目录删除/恢复与
完整目录bundle的三来源、Save/冷开，合同见[ADR-0042](../adr/0042-folder-trash-bundle-and-restore.md)，
本片CLI/无界面核心门已通过，分层验收与未验范围见[阶段记录](large-document-p2-p3-progress.md)。目录创建根合同见
[ADR-0040](../adr/0040-reference-project-folders-and-creation.md)。整体仍不称
normal_project_ready；GUI/属性/渲染验收独立后置，Preview不动。

R4C按`9d823632`重新核对生命周期矩阵，分为C1已有资产路径、C2含资产目录prefix、
C3普通birth、C4删除/恢复、C5完整copy。C3须补R4D必要的领域创建/canonical及无Saved
pin语义，C5结构/跨资产需R4D/E前置，不把同名DTO或trusted pair当普通资产创建。
C1已沿现有owner的窄路径操作、原来源proof与逻辑保存选择闭合CLI/无界面核心门，合同见
[ADR-0043](../adr/0043-reference-asset-paths-and-saved-selection.md)，当前退出门以
[矩阵](large-document-p3-r4-capability-matrix.md#8-r4c-当前资产生命周期缺口与阶段)和阶段记录为准。

2026-10-28用户调整后，C2–C5改为联合开发批次：C3创建、C4删除/恢复、C5复制并行，
先统一owner生命周期、稀疏Saved、一般Archive、身份/版本保留与同一保存恢复接口，
各producer只准备候选，不各建writer或保存模型。开发期间仅做必要编译/静态检查；
全部代码集成冻结后统一执行一轮受影响功能、Native真实文件、真实Chrome IDB及CLI
无界面验收，修复后只补受影响项，不按四个producer重复建矩阵或分别提交。
领域仍遵当前canonical准入，产品Blueprint先行，UI/Scene/Library和引用基础不暗中强开；
设计见[ADR-0044](../adr/0044-resource-lifecycle-and-sparse-saved.md)。

该联合批次已完成限定Blueprint核心的20项唯一功能门与实际CLI原项目恢复、两次
新PID冷开/正式关闭；修复后只重跑受影响7项，其余按源码分支继承，实际证据与
旧unknown/forced退出边界见[阶段记录](large-document-p2-p3-progress.md)。本片按一个
独立提交交付；后续R4D/E/F、GUI/属性/渲染与Preview保持原边界，不自动开放。

### R3 子片边界与当前进展

R3-D本轮从`1e0e45d2`接续，有限退出条件为：真实Save Source/Intent/Final三个进程
SIGKILL/冷开门；活owner拒接管/真实死亡后正式接管/畸形身份及完整owner字段fence；
真实IDB abort、已commit ACK失败、损坏必读材料拒绝/还原，以及同profile/origin不同
浏览器PID恢复原plan；短CLI NativeFacade确认杀死已同步会话后同CID/作者/历史恢复。
按实际受影响路径回归与同步文档后独立提交，复用R3-C等未变证据，不重复1000或GUI。
具体合同见[模块说明](../../project/docs/reference-wal-reservations.md#r3-d真实进程租约与idb故障边界)。

2026-10-28本轮上述三轴动态门通过：Native租约4与真实SIGKILL3、真实IDB故障3与
同origin/profile新ChromePID恢复1（fixture-only producer另计）、正式CLI接管短门1；
受影响旧lease12/R3-B creation4通过。当前格式检查通过，保护输入/规则逐字不变的
完整格式反例与portable31复用R3-C；最终静态/文档/独立提交按交付收据登记。没有
GUI、属性、渲染、硬件断电或全平台穷尽声明；不重复原1000/无关矩阵。

用户本轮进一步收窄：保留现有实现，以CLI/无界面大文档与事务核心流程收口；保留
Native真实文件及真实浏览器IndexedDB的必要底层验证，暂不运行Native/Web GUI、
属性面板或渲染交互。界面接入/验收另开阶段，不用本轮编译或旧GUI证据代替；UI整体
刷新后续统一规划，Preview暂停。复用未受影响证据，只重验实际变动的路径。

R3-C退出条件为：原CID/binding/终态fact在详情退休、Save/CP及冷开后保留且不重做；
CLI无界面编辑、Undo/Redo、Save、关闭新进程重开和失败恢复保持完整作者/Saved/历史；
NativeFs与真实Chrome IDB同合同；当前权限、额度、伪水位/缺必读材料与Host防重负例
通过；受影响回归、格式/文档/依赖门通过后独立提交。原1000混合序列只复验受新的
fact费用/cold carrier影响的Native单门，不机械重复Web1000、旧canonical或GUI矩阵。
无界面运行与UI接入分别登记。结果合同见
[ADR-0038](../adr/0038-command-result-facts-and-details.md)。

2026-10-28：上述R3-C核心功能门已通过：Native/真实Chrome公有结果链各2、Core安全/
费用3、Host生命周期/wire及真实guard共5、CLI分类2、错误映射1；受影响旧短回归3与
Native1000长门通过。实际CLI已用原项目/原作者CID完成恢复、Undo/Redo、reviewed
Save、正常关闭、新PID冷开，以及缺最新Save必读Request的拒绝/原字节还原闭环，
最终两host都真实exit0，HEAD/CAS不变。完整格式及wasm门通过，最终文档与独立提交
按阶段收据登记；GUI/属性/渲染未验，不构成本轮核心收口阻塞，也不冒称完整P3完成。

R3-A1先独立闭合完成回执收敛/owning lane隔离：KnownFailed丢完成可重交原失败，
foreign完成不污染接收者/原owner，maintenance waiter等原CID消费后唤醒。Native内核5、
真实Blueprint/Fs6及Chrome相关3门已通过，并补真实publisher Projecting取消与原plan
Source/Intent/Final ACK。纯内核片不扩称实际GUI故障、kill或全部IDB负例。

R3-A2已验证实际租约失效/异Head/原query额度耗尽，修复Unknown早期guard错误分类；
Native内核4、正式Blueprint/NativePort9及Chrome相关3门通过。它不扩称OS takeover、
kill或新的IDB故障。R3-B已实现独立RecoverCreation、原plan验证与Native/Web、Host/CLI接线，
Native真实文件7门、真实Chrome IDB 3门、公有Blueprint恢复1门和Host路由8门已通过；
实际CLI已用独立故障现场首恢复、释放后第二进程重复确认，原HEAD/CAS/作品字节一致。
同候选Native正式连接恢复/新PID冷开及Web正式恢复/新页面重开已验，Native原21个
非租约文件和Web20条IDB记录逐项不变；Native7/IDB3含严格权限/位置/缺材料/live拒绝。
本片实现、定向测试与限定实际验收已收口；原完整格式反例、portable31及fmt/deps/diff
门通过，最终文档与独立提交按阶段收据登记；设计见
[ADR-0037](../adr/0037-original-creation-recovery.md)。随后推进R3-C结果事实/详情生命周期，
R3-D同源真实后端/进程与Host验收。接口冻结后才并行薄接入，生产共享
Core不同时分给多个owner。该拆分不删除总R3退出门，也不把已闭的R2b/正常Saved门
机械重跑。证据与未验范围见[阶段记录](large-document-p2-p3-progress.md)。

R3-D旧待办中原plan实际kill/冷恢复、OS租约接管与本轮明确IDB故障已按上文有限门闭合。
未覆盖组合仍保留为扩展故障清单：worker重启失败、Create/flush/CP私有切点、更多IDB
损坏组合；创建后真实作者推进的later HEAD及交接竞态补门；CLI原
operation等待读的Attach/Operation grant轮转恢复；Native已观察的首帧项目视图滞后定位；
最终Web候选独立profile的新浏览器进程冷开。上述界面/呈现相关项转后续界面接入验收
阶段，不构成本轮CLI核心收口门；核心故障项继续R3-D。本片R3-B Web仅新页面重开，
不冒称新进程。整体界面刷新方案与Preview优化不在本轮。

### R1b-1：进程内来源与持久坐标分离

R1a 已提交 `59b2766e`。R1b 先完成一个有限前置片：以原 Session publication lane 身份、
Project、epoch 与已存在 event ordinal 表达进程内 LiveSource，不引入新的作者 revision、
可写 Session 或 wire。普通 ACK 不推进该来源；ResultOnly/no-op 即使作者 cursor 不变，
仍按其实际 event ordinal 改变来源。准备、维护与 Save 的来源检查共用这个含义。

已经编码的 PreparedEvent、Save witness/proof、结果和 flush 继续持有并校验确切 CAS
StateRoot／frame 映射。LiveSource 相等不允许忽略持久表示变化；若以后 checkpoint
重表示，必须重投影原固定事实或证明等价映射，才能复用原语义候选。当前 coverage-only
checkpoint 保留 exact StateRoot，本片验证这一事实，不将它描述为已有误失效缺陷。

最小门为同 cursor 的 ResultOnly 使旧 prepare 失效、普通 ACK 与 coverage CP 保持合法
映射、异 lane/epoch 拒绝、原 Save N/tail M 和完整双端公开循环。唯一 QA 在来源冻结后
运行定向 Native、wasm 与真实 Chrome 验证；内部来源片复用未改变的 Input/GUI 合同，
不声称 UI 性能或全面延后投影完成。下一片再移动派生索引/根的实际计算。

### R1b-2：先闭合投影承诺，再启用延后

R1b-1 已提交 `130ee6d0`。R1b-2A1 先在原不可变 Index 节点维护投影对象数、编码字节与
walk 访问上界，以及完整强 root 的类型/容量驻留模型。insert/remove/balance/load共用
checked构造；接受处读取摘要不递归扫描。stored确认可减少未来投影，但不能抹去强持有；
祖先旧摘要允许多计，不得低估。编码形状覆盖Envelope、转义key、ObjectRef与整数宽度。

A1只证明Index维度，不开放未投影接受、不增加预算。后续A2继续闭合StateRoot/WalFrame、
实际codec多遍work/items/stage及输出峰值，随后B才接原worker的Live→Projection前缀映射、
Save N准备投影和tail M真实帧链；这些必须一起通过，不能先承诺接受再因编码超限丢修改。
每片按其有限合同独立验证和提交，UI与Preview范围不扩展。

A1实际提交为`2815cdad`。A2直接实现普通事件投影承诺合成器：四Index和StateRoot/Frame
闭合费用、原quota slice、受控输出驻留政策，以及同原job投影/publication一次原子锁额。
原Control floor只保一份公式；SaveCompletion、外部history/cache/QuotaSet整体驻留、完整
Session峰值不由这项政策证明。代码先作为可调用内核独立测试/真实运行/提交；B接队列时
必须补具体carrier费用和根交接，再开放先接受后投影，禁止临时绕过Save消费者。


P3-R1/R2 的验证使用批准的有限操作集合先封闭核心，不据此宣称 P3-R4 通用能力完成。
若两owner/无依赖等首片限制仍在，只能标记 P3-core 受限候选，不能关闭 P3-R4、
宣称 normal-project 完成或默认启用。
正式 UI 创建、text 与 width producer 属于 P3-R4 必需作者能力，沿 Project Command 验证；
它们不再作为本轮 P2-I 刷新优化的前置交付，也不以模板捷径代替普通资产创建。

P3 的最终强门包含：1000 混合操作、无保存/每次保存/每10次保存、保留边界与有意义的
超过预算拒绝、Save期间tail、真实flush错误/kill/冷开和Native/Web一致性。
“最多1000条历史”与“编辑1000次均可正常维护”分开；历史淘汰不得改变已接受内容或CID事实。
这里的恢复 checkpoint 与手动 Save 的历史 checkpoint 分开：前者不推进选定 Saved 或
新增作者历史，后者按批准合同支持 UndoSave。两次CP回归指两次真实恢复 checkpoint。

用户已批准 canonical 新策略，raw-512 回归按新合同重定标并保留旧红灯：检查原外部源不变、
新Saved canonical anchor不漂移、同Image重新表示后仍能精确读取Saved、Undo/重开正确。
测试不得私自修改正式触发条件或伪造盘面绕门；若 R0/R1 批准新增维护触发机制，须按
新正式策略重新冻结两个真实 checkpoint 的验收，并保留原失败证据。

R1b-B已完成本片4Index/StateRoot/WalFrame派生投影、fixed-prefix及Save N/tail M/Host
接线，Native/Web测试、1000混合、实际GUI与进程冷开完成；具体限制与本片Git结果见
[进展记录](large-document-p2-p3-progress.md)。B退出时HistoryProjection/Ledger仍Hot，旧
pre-Review耗尽走None维护会重新domain准备，现由R1c接续：原语义候选只准备一次，
History精确投影/ledger/合法trim经owned任务在接受前完成，保原预算与身份，终态一次编码。
其Native40、Chrome16、Save6、两端public4/1000完整冷恢复及Web实际GUI/进程冷开已通过；
发现并修复逐state重建Ledger、旧结果重复解码、索引逐项查树的冷开预算红灯，原件保留。
用户解锁后Native实际GUI与新PID冷开已通过，本片可在最终文档/身份核对后独立提交，
不因此冒称整个P3完成。
History收口后继续R2 canonical/精确Saved锚点与保存恢复，再完成后续故障门，
各阶段测试、运行、文档和独立提交；Preview继续暂停，UI行级实施已移出本次计划。

R2a接续该基线，先在当前canonical Full Saved接受集内完成创建/冻结N实际内容规范入库、
AssetRevision唯一content精确锚点及reader/loader/witness/proof同片闭合。Native/Web专项
A/B/C、两自然CP/1000、受影响原Save/Port/短public和实际GUI/新进程冷开已验，旧raw512
oracle按ADR-0036保原并显式替换为新canonical短回归。R2b已完成实际new_objects覆盖、
角色闭包/声明计费与latest Save proof；接受前确切Arc字节证明免重复hash，冷开通过原
验证pass收集与已验证Index共享减少真实分配，所有原预算保持。Native86/Chrome43、
两端1000/自然CP及实际GUI/新进程冷开均已验；格式/原负例亦收口。剩余R3继续故障/
恢复与结果生命周期，不把R2b扩称整个P3、任意native allocator沙箱、nonFull或普通项目
能力。分轴收据、GUI限制与malformed IDB未验项见当前进展记录。

## 5. P2 界面刷新：移出本次实施，保留后续设计参考

2026-10-27 用户明确将 UI 属性面板按行更新移出本次计划，后续统一规划界面刷新。
下表的 Inspector 行级/依赖刷新，以及结构可见投影优化仅保留为设计参考，不列为当前
开发承诺、P3/P4硬前置或本次退出门；不在 P3 完成后自动启动。已提交的稳定身份/持久
集合基础保留。P3-R4必需的UI/Scene正式作者Command和结构/属性语义仍须完成，
移出的只是界面刷新策略，不撤销Input、Draft、Project权威和完整Diff等正确性要求。

| 包 | 可提交范围 | 必过门 |
| --- | --- | --- |
| P2-I1 最小UI行级闭环 | 正式UI创建/所需descriptor；text属性与width的layout/slot正式Command；统一原结果消费、field-selective投影、CID/draft世代ACK | UI单字段确认同值setter0；无关行投影/mutable/setter/remount0；Draft更新/取消不改权威；真实Native和Chrome text/width、Undo/Redo、Save/重开 |
| P2-I2 依赖与结构推广 | 来源/继承、选项、multi-select、颜色/公式、条件组、Context状态、行增删/选择切换 | 联动字段集完整；结构只reconcile相关区域；IME/焦点/光标/滚动不被背景Save或旧ACK重置；拒绝/冲突/Unknown保原候选与原结果 |
| P2-S 结构和可见投影 | 未完的稳定集合接入、节点/边/声明结构delta、空间/邻接/可见集合、mesh/hit同版本、显式物化缓存与任务取消 | 原身份/顺序/完整Diff、GUI/CLI结构等价与历史；固定可见量下计数不随总N线性膨胀；合法全局依赖成本单列；保存重开和双端真实交互 |

未来统一刷新方案仍须遵守真实权限撤销取消失效Draft。不能通过删revision比较、关闭恢复或保留错误值
来制造缓存命中。PreviewDocumentSync继续冻结，不把它的成本混进Inspector优化收益。

## 6. P4：读取、语义页与按能力开放容量

| 包 | 可提交范围 | 前置与退出条件 |
| --- | --- | --- |
| P4-A0 Full reader 与协议冻结 | 受限、默认关闭的只读 Full reader 适配；复用原 Session source/权限/root lease，登记全文/页请求、逻辑/物理 I/O、CPU 与峰值；冻结未来 Full/Delta/Chunked 的语义 identity、精确 Saved representation anchor、完整 canonical 导出的映射，以及 reader 作业累计账本 | 可在整体 R4 未闭合时提前启动；只依赖相关 Blueprint canonical Full/Saved、原 CID、Save N/tail M、身份/pin 的既有事实。保留完整正文 API、当前格式/配额；协议草案不等于新 wire。旧 revision/旧 root、撤权、预算/取消/关闭/迟到交付分别验证；全源线性计数如实报告，不计作局部页或容量通过 |
| P4-A1 Blueprint 首个语义页 | 按稳定 Node/Pin/owner identity 划页，大值独立表示；生产页的发布、load、Saved reader/witness/proof、closure/history ledger、原预算预留同片闭合 | A0 协议及相关 R4D Blueprint producer/身份/Save tail/恢复与读取权限事实稳定后推进；不要求无关 UI/Scene 全部完成。生产 writer 前先审具体 role/version/拒绝策略与 revision.content 映射。正式 Command 只写脏页/必要索引路径；完整 Diff/Undo/Redo/原 CID 不变；两次真实恢复 CP、UndoSave/Preserve 后精确 Saved 不漂移；Native 与真实 IDB 重开，陌生根完整验证与已验证根局部读分别验 |
| P4-B1 Catalog / Folders / Archive | 分页 Author、SelectedSaved、Published 三层元数据根与 selection；复用同 Publisher 和 Save tail | 依赖 A1 与 R4C 生命周期；大量墓碑/retired 身份、长 revision、prefix 改名/移动、删除/原身份 Restore、occupied path、稀疏 Saved、局部 Save/UndoSave、空活动集发布冷开；量测元数据页/编码量/峰值，不将现有 CAS Index 当作元数据已分页 |
| P4-B2 其它领域 | 批准的 UI/Scene/其它领域页 codec，逐域复用原 Project 权威与保存恢复链 | 各域相关 R4D producer 和 R4E 拓扑基线先成立；必要导入/外改依赖 R4F。只扩表示及已验能力的规模，不在页实现内首次解除两 owner/无依赖限制 |
| P4-C 消费者与平台闭包 | reader 协议在 A0 冻结、A1 即采用，实际接线随 A1 起逐项闭合；CLI/Agent 局部读，Run/Publish/export 显式物化，资源包/import/外改/媒体/缩略图及 root 生命周期 | [十类消费者](p4-document-reader-checklist.md)逐条标局部 reader、显式全源 materializer、Unsupported 或不可达证据；确切 source/pin、累计预算、撤权/缓存、取消/迟到/释放路径，Native/真实 Chrome IDB；不得用 descriptor 替完整正文或用 RAM lease 证明 GC 删除保护 |
| P4-D0 profile 冻结 | 按领域/拓扑列节点/边/图、单次操作、单文档/整项目字节、文本/大值/附件、历史/冷验证/Save/Run/export 与有效能力 | 当前 Blueprint 正文 32 MiB、单 delta 4 MiB、正反 Diff 8 MiB 保持；100 MiB 整项目含附件与 100 MiB 单正文分开，RawBody 对象 cap 不等于产品容量。1k 控制、5k/10k 及 2/20/100 MiB 是目标行，未运行不标通过 |
| P4-D1 按矩阵开放 | 只开放通过的领域/拓扑/规模与消费者组合 | 欲开放的相关 R4D/E/F、A/B/C 同候选闭合，特别是 R4E 多 owner、依赖 source/pin/权限/witness/replay 与全部必要消费者；越限在分配/解压/展开前拒绝。A0 准备不受此容量门阻塞，未通过的 profile 继续关闭 |

A0-1 首片只接已有 working_copy 的 ConfirmedAuthor Full author_root_lease；每次授权/
lifecycle、单调累计请求/逻辑字节/max_full_bound 与同步 materialize 前后取消。精确 Saved
凭证/更多消费者留 A0-2；首片不宣称物理分页、同步中途取消、精确实际 encode 或 deadline。
OperationContext 当前仅 cancel/priority/byte_budget，deadline 是目标/NOT_SUPPORTED。
A0 整体目标账本覆盖累计 work/I/O/pages/dependencies/decoded/resident/temporary，不能每页重置；
A1 同时量测全文 materialize、encode/hash/验证次数，不能凭脏页写字节下降推定 CPU/峰值已扩展。
精确 Full Saved anchor 已有实现；未来 Chunked 必须显式保留或改版 revision.content 合同，
不把 manifest 当 `.bp/.eui` 正文，也不从当前 ImageIndex 倒推旧 Saved。

当前资源包/发行 chunk、CAS 索引或压缩不等于作者语义页。Native 范围读与 IDB 整 value 获取
分别计物理成本；IDB 独立 page key 优先。OPFS/pack 按瓶颈另包，Worker 按主线程门决定，
不能把 spawn_local 计为后台 CPU。GUI/属性/渲染后置，Preview 继续暂停；对象只增不删。
旧项目转换、旧 history/recovery 迁移、双 writer 握手、旧客户端回退不恢复。
受支持源文件/资源导入、完整 JSON 或新封闭项目包导出、新格式拒绝和原 plan 恢复保留。

## 7. P5：根合同前置，真实删除分阶段开放

当前 `cb2e7972` 为 22 Role / 21 typed 对象（RawBody 按 exact bytes 单列）；精确 canonical
Saved anchor、R3-C 结果事实/详情退休已有实现。当前边与剩余缺口以
[生存期合同](../architecture/project-object-liveness-contract.md)为准，旧 20 Role 草案仅供追溯。
P5-A-prep1 首片仅当前 22 Role/边/holder 静态 inventory，可选真实 Native CAS 单 ObjectRef
字节探针，root_coverage=BLOCKED、deletion_authorized=false，不等于 P5-A 全图退出。
合同、独立 oracle/正负例及 dry-run 规格可提前并行；真实 CAS 只读接线若触及共享 Core，
仍须等当前包退出后排程。准备不等于全图 walker、reader/维护协议或真实 GC 已完成。
复用已有只读报告、旧受控 GC 测试和后端原语，不把 generic 扫描直接升级为删除器。

| 包 | 可提交范围 | 退出条件 |
| --- | --- | --- |
| P5-A typed retention dry-run | 按当前 22 Role 与使用上下文登记强/浅强/弱/验证依赖，补 Archive/Folders、resource effects、事实与详情边及全部 root holders；准备独立 oracle 和只读报告规格 | 全图实现后与独立闭包 oracle 一致；先 shallow 后 strong 可升级，未知 schema/缺块/身份冲突/不完整 lease 明确阻断；报告始终 deletion_authorized=false |
| P5-B reader与维护协议 | Native进程/Web Tab/Run/Export/CLI等确切root lease；发布写屏障、根代际复核、可恢复计划；明确冲突延期 | 读者存活期间对象保护；原writerguard与原plan身份有效；不能用TTL/窗口关闭猜测排他；必要并发/进程退出实测 |
| P5-C 有界quarantine/sweep | 明确保留计划、逻辑隔离、后端删除与逐批确认、崩溃reconcile、结果事实独立退役 | 同一维护fence内逐批复核并保护到确认，新根/旧对象复活/reader注册受同一屏障约束；Native/IDB真实删除故障及恢复；删后当前/保留版本/Undo/pins/包导出/重开完整；逻辑/物理字节账一致；无未授权原项目删除 |

用户pin、当前root、未决Unknown、活动读者不可为配额随意淘汰。保留参数明确后才允许
执行具体清理计划；root/lease变化使旧计划失效或重算。pack压实独立于对象GC，不在此阶段强加。

## 8. P6：贯穿式回归与最终冻结

每阶段建立同源测试与受控运行记录。P6-prep 可提前进行外围证据账本、候选输入治理、
增量影响映射和性能配方；不修改既有 verifier 的窄职责，见
[核验工具边界](acceptance-candidate-verifier.md)与[P4–P6 进展](large-document-p4-p6-progress.md)。

- P6-core：相关 R4D/E/F、P4 正式 profile/消费者及 P5 删除门闭合后，冻结候选，覆盖必需
  作者/结构/依赖、完整 Diff/身份/历史、实际 CLI、Native 真实文件、真实 Chrome IDB、
  原 plan/Unknown/kill/新进程冷开、容量/长会话/GC 后运行导出；可以先验有限核心片，
  不能把有限片命名为完整 P6-core PASS。
- P6-gui：当前后置，基于 core 候选或经 delta 复核的新候选，独立关闭 Native/Chrome
  真实 Input/Draft/属性/结构/选择/滚动/IME/颜色/公式、保存/退出/冷开及 CLI 等价；
  不恢复行级刷新或 Preview 优化，不以无窗口或 IDB 测试代替 GUI。
- P6-final：两组及 P4/P5 前置均闭合并关联最终候选，差异补门后才作交付和启用判断。
  继承只保原断言/平台/候选范围；不机械累加历史成本，不省掉受变化影响的端到端门。

| 维度 | 最终退出要求 |
| --- | --- |
| 作品与历史 | BP/UI/Scene、结构/属性、GUI/CLI/Agent；Draft/取消/确认、完整Diff、IDs/顺序、Undo/Save/Redo与依赖 |
| 持久与故障 | Native文件/真实IDB，flush/checkpoint/Save/create/导入/GC的错误与kill，Unknown原plan恢复，进程及浏览器冷开 |
| 容量与性能 | P4正式profile、长会话、冷热状态、逻辑/物理IO与空间、RSS/Wasm heap/峰值/长任务、输入回显 |
| 真实界面 | 实际Native窗口/Chrome的现有属性/结构编辑、选择/滚动/IME/颜色/公式、保存退出冷开；不以无窗口fixture替代；行级刷新优化不纳入本轮退出门 |
| 回收后 | 当前与保留版本/pins/历史/运行导出仍可用；读者/写者/GC竞态不删活对象 |
| 文档与启用 | 当前能力和限制、schema/codec登记、依赖/fmt/docs/diff、独立证据复核、阶段提交、明确默认开启范围 |

性能至少从多组独立、交错配对run开始（建议首轮5组，波动大则继续增加），每组有足够事件
形成目标分位；报告run级P95/峰值分布和不确定性，不能把所有事件混池稀释慢run。
现有Inspector/界面刷新成本仍如实计入测量，但行级失效、setter/remount等刷新优化指标
不作为本次硬退出门；相关整窗瓶颈单列归因和延期，交后续统一界面刷新方案处理，
不在本轮夹带实施，也不从总量剔除后宣称整窗目标已达成。
固定机器负载、profile、窗口、字体、数据、采样和冷热条件；测量时暂停竞争性构建。
功能回归是确定性错误；时延/分配变化只有在可比重复结果及阶段归因支持下才归为性能回归。
若整窗目标被仍暂停的 PreviewDocumentSync 路径阻断，应单列 BLOCKED 和归因证据，
由用户决定是否另行恢复该优化；不得偷偷实施，也不得从整窗总量中剔除它来宣称达标。

旧的18–24周/193–295人日表不再用于本次后续承诺。取消兼容降低了范围，但新增事实与
尚未闭合的协议使直接重报总工期不可靠。批准后以首个闭合包的实际实现、审查、编译、修复、
运行耗时重新估算剩余包；阶段状态始终明确PASS/FAIL/BLOCKED/NOT RUN。

## 9. 已批准顺序与停止扩展规则

2026-10-29 已批准任务图：先独立提交合同；随后 **P4-A0 Full reader / P5-A 只读准备 /
P6-prep 账本** 可按文件所有权并行，R4D/E/F 继续分片。P4-A0 是唯一可提前进入的受限
Full 读取实施片，不增加 writer/格式/配额/容量；共享 Core 仍一次一个包。
相关 Blueprint producer/身份/Saved/恢复基线稳定且 A0 协议冻结 → A1 → B1（另接 R4C）/
B2（逐域接 R4D/E/F）与 C 逐项接线 → D0/D1（相关 R4E 与消费者齐备）→ P5-B/C
真实删除门 → P6-core / P6-gui → P6-final。不再以整体 R4 阻塞 A0，也不以 A0 取代
normal-project 或容量前置。P5-B 协议设计可准备，删除仍不开。

P2-I 与界面/可见投影刷新移出当前链；GUI/属性/渲染验收后置，蓝图 V3 的限定 Native
交付事实保留，不能提升 Web/CLI/其它领域状态。Preview 不动。
[根读取合同](../architecture/document-root-read-contract.md)、[消费者清单](p4-document-reader-checklist.md)、
[生存期合同](../architecture/project-object-liveness-contract.md)与[阶段账本](large-document-p4-p6-progress.md)
共同记录前置；P6 工具提交 `789366cc` 仅证明其输入核验行为。10 月 26 日的
“R1a 唯一活跃包”已是历史，当前包与状态以阶段账本为准。前置不启用新 ABI/wire、
分页发布、容量或删除；生产页格式变更仍先审具体映射。

以下情况立即回到当前包设计，不再叠补丁：同一成本失败只后移位置；新增wire/强根/保存语义
却没有更新合同；普通操作只有降低样例或扩大预算才过；读取者尚未受保护就准备删除。
测试oracle与已批准语义矛盾时，先给来源证明再修期待，保原红灯；不删除关键断言凑通过。

每个包的交付顺序：冻结合同与源 → 有限实现 → 独立审查 → 定向/真实验证 → 文档同步 →
可解释且可回退的提交。一个包通过后不再无故扩大测试或追加新方向。

本次批准恢复按阶段实施。每阶段测试、实际运行验收、文档同步后独立提交；
不把开发候选的局部通过算作正式启用。PreviewDocumentSync 优化继续暂停。
