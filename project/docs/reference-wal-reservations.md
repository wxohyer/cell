# 受限引用项目与 WAL 预留（P3-R1/R2）

状态：2026-10-28，R4C1已有资产路径的CLI/无界面核心门已通过，R4C其余能力仍按矩阵推进；
R3-A1完成回执/owning lane与R3-A2护栏/query内核片已完成Native、
真实Blueprint/Fs、NativePort健康事件及Chrome相关门；R2b实际声明/闭包计费及其GUI/冷开证据独立保留。具体阶段提交和限制见
[阶段记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/large-document-p2-p3-progress.md)。
下文保留 R1a/R1b/R2a 各片的合同及历史证据，不把历史退出状态当作整个 P3 的当前结论。
这不是整个 P3、normal-project 或 P4 容量完成；[批准计划](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/large-document-authoring-implementation-plan.md)
继续约束后续工作。

## R4C2–C5：联合资源生命周期候选

本批并行开发、整体冻结后统一测试，Core、Native真实文件、真实IndexedDB、Host及
实际CLI原项目恢复/冷开/正常关闭均已通过，独立提交与旧候选退出边界见阶段记录。原Command与
ProjectSession继续独占作者、历史、保存与恢复；producer只准备候选。Archive取代
Folders中的trash，Author/SelectedSaved/Published各有真实根。Saved index可稀疏，
同层活动最多2项，旧Selected与新Author之间最多4条变化；创建首次无pin且parent=None。

资源来源witness实际读取原StateRoot及完整库存，正文强proof仅覆盖操作真实所需材料；
历史Archive选择FULL hydration与真实闭包，完整Catalog表不隐式提升无关活动正文。
原job/History/CAS等限额保持，材料缺坏、冲突或超额拒绝不装半状态。已接受永久身份
不复用，Undo未发布birth留下的防复用身份不开放公共Restore。

逻辑选择与物理发布分别校验。即使Author等于Selected，实际Published不同仍须真实
保存及当前权限；无逻辑变化边不制造空checkpoint。恢复独立重算原CID对应历史身份，
不再次分配Create/Copy身份，不改原Entry。详细字段、scope与平台任务合同见
[ADR-0044](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0044-resource-lifecycle-and-sparse-saved.md)，
分层验收见[阶段记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/large-document-p2-p3-progress.md)。

## 范围

同一 ProjectSession/Command/OperationHistory 拥有作者、历史与保存解释。当前正式验证
profile 为 `cell.blueprint.scalar-pair.v1`，两个独立 Blueprint，固定成员/空groups，主要
producer `blueprint.nodes_move` 与其 Undo/Redo、Save 选择 replay/ResultOnly。

R1a 首次交付同时提交此前尚未提交的新格式 Core、领域 producer/template、Host/CLI 消费与独立
测试的完整依赖，共102份Rust；不能描述成只改一个WAL文件。新格式采用单一基线，未知
格式拒绝，旧项目不转换或自动重写。只有本表列出的能力得到本片验收，普通项目/资产/
目录/UI/Scene和复杂依赖的能力收口仍属于P3-R4；设置首片范围见下文。

## R4A：设置与当前有效能力

R4A 在默认空 reference 项目及原 BP pair 上复用正式 Command、History、Save 和恢复
入口，接入 name、author、description、version、raytracing_enabled；main/icon 保持原值。
`Effect::Settings` 保留原 cause、确切 before/after Catalog 与 Settings refs、正反 Diff，
Undo/Redo 只改变 metadata，保留后来加入的 revision 库存。Runtime 的 Catalog cache
仅绑定确切 raw ref；逻辑 Saved pin 不得混入该 payload，不能形成第二作者权威。

设置的 Author、SelectedSaved、Published 是三个明确来源。StateRoot 的
`selected_settings` 绑定可 UndoSave 的逻辑保存选择；Published 从实际 PublishedCommit
读取，UndoSave 不撤回物理发布。旧合法对象缺此字段时沿原标量语义读取原 settings；
新 writer 显式写 Some，后继 WAL/CP 不得退为 None。字段、effect、保存 witness 一并进入
原 typed closure、计数、预算和完整 cold 校验；不改全局 VERSION 或另建格式通道。

metadata-only SaveSettings/SaveAll 在 owner 集合为空时仍实际发布。保存冻结 N 后接受
M，保原 N 的物理发布与 M 的作者尾部；Save checkpoint 位于 N 与 M 的历史之间，
Undo 顺序必须先 M 再 UndoSave。Settings-only Save 在仍有 dirty owner 时不虚升全项目
saved_through；scope 的 frozen_cursor 与全局确认前缀分别验证。

有效能力绑定当前 project/PR/cursor 与可选 asset，区分 implemented、authorized、supported。
Host 在交付时再叠当前 grant，不能使用 worker 启动时的旧授权。canonical domain schema
的完整 fingerprint 保持原义，能力限制另作 metadata。正常项目矩阵尚未闭合，
`normal_project_ready` 保持 false；GUI、属性面板和渲染验收后置，Preview 不动。
设计见 [ADR-0039](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0039-reference-project-settings-and-effective-capabilities.md)，
动态结果与未验范围统一见[阶段记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/large-document-p2-p3-progress.md)。

## R4B1：目录持久根与正式创建

目录作品仍由唯一`ProjectResourceState.folders`持有。`reference_folders`复用原
CreateFolder纯候选与SetFolder，保原父存在、名称和路径冲突规则；一次一个leaf，
nested需先父后子。旧事务wrapper仍保时间策略，目录reference effect不改Catalog。
原History/CID/正反Diff与当前权限保留，取消或拒绝不安装候选。

Folders v1完整路径向量严格排序且唯一；总2048项含默认目录、UTF-8合计1MiB、
单path1024字节、512段，Role编码8MiB。解码先以目录专用lexical profile截断超大项数，
再预留typed节点开销，沿原总预算读取、编码和重放；先从 CAS 读取并验证目录对象，再记为已验证。
这是当前有限集合，不是P4分页容量结论。

StateRoot独立Author/SelectedSaved根，PublishedCommit持实际目录；terminal snapshot、
WAL/CP与latest Save proof均保这组身份。所有目录根都必须显式提供，缺失时拒绝读取或恢复。
目录查询直接读取对应根，不从 Catalog 推算。

仅目录dirty的SaveAll也真实发布并记目录选择Diff和冻结时间；Settings/Document scope
不隐式发布目录。Settings-only遇dirty目录不虚升全项目前缀，独立fullyPublished仍检查
所有作者维度。物理N、作者tail M与logical选择分别沿原SaveFlight/finite replay核定，
UndoSave不改作者或物理根。Checkpoint/Preserve沿原History合同，preview元素排序不
作为持久/actual Diff顺序合同，actual目录选择Diff保持在原owner/Settings变化之后。

Port/CLI提供明确的folders-only三来源查询，不用Catalog/Explorer猜空目录；命名saved
读SelectedSaved，Published为显式source。CreateFolder以外的目录生命周期仍未开放，
normal_project_ready保持false。合同见[ADR-0040](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0040-reference-project-folders-and-creation.md)，
运行/继承/未验范围见[阶段记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/large-document-p2-p3-progress.md)。

冷恢复shared state的嵌套future使用同原Budget的有界堆容器：调用factory前按实际
Future+PinBox大小（≤32KiB）收work/stage/resident，再构造/分配；后轴拒绝不回滚前轴
费用。所有平台同样保原读取/validator，未抬wasm stack/timeout。该边界针对本片已复现
的mixed cold-open栈布局风险；实际原候选、诊断及最终clean的证据分别登记，不扩成
全浏览器/深度容量证明。

## R4B2：纯空子树改名和移动

标准目录仅在初始化时创建。显式作者folders投影严格从集合出发，空标准目录也
可改名/移动，不按默认表补回旧路径。Folder-only原targets整批先验，循环/重叠/冲突/
含资产拒绝后再构候选；原Clock策略留在旧wrapper，reference/cold共用纯候选。
每个实际变化根使用原EntryRenamed/EntryMoved表示整棵子树prefix；完整SetFolder与
before/after roots核所有后代，反向事件用新路径。未变化根不产生事件，整批No-op用
ResultOnly，不改作者cursor/history；结果事实仍按原CID合同保留。

Save不能把warm durable-history cache当frozen N库存。最终Save对完整可达历史节点
metadata作有界fresh投影（最多1999节点），独立batch经merge_charged组装且最终D
显式保本次history实际keys，避免pending prefix差集抹掉重新需要的节点；实际编码、
ledger、D声明、CAS及读回验证
沿原预算；不放宽reader/ByteVerifiedCache或借全CAS存在抹漏项。普通接受保原缓存。
有限代价与后续优化边界见[ADR-0041](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0041-empty-folder-subtree-rename-and-move.md)。
GUI/属性/渲染和Preview仍不在本片；目录Delete/Restore、含资产子树后续收口。

## R4B3：纯目录删除记录与原路径恢复

现有Role::Folders将活动paths与可选trash作为同一快照；空trash省略保旧规范字节。
每条记录为原root和完整folders，内部排序/唯一/root闭包严格验证，跨记录及活动集合
允许路径复用。权威仍在ProjectResourceState，三来源的source token覆盖完整bundle；
正式查询增加deleted_subtrees，不能作为资产墓碑或完整Saved Explorer。

Delete/Restore复用共同纯候选与原Folder effect、Single cause、CID/Entry及正反Diff，
仅无资产Folder子树。13个标准逻辑目录继续seed-only普通策略，显式快照不重生旧路径。
Restore不覆盖占用、不补缺父，先删子后删父的记录按父先子恢复；旧trash不随活动祖先
rename/move重写，同root记录未恢复前不能重复删除。Host独立Restore路由及当前授权
与Core一致，prepare/cancel保持原权威和历史。

所有clone/encode/read/replay/Save检查均包含trash。总2048按活动加每条记录的路径
出现次数计，原root重复元数据计入1MiB，单path1024/深度512与8MiB编码上限保持。
Folders lexical depth5/items24602/string6144；serde前按实际词法项数乘64预留typed
开销，checked算术和原三轴预算不变，不为小对象固定收最大profile费用。

SaveAll、Checkpoint/Preserve、N/tailM与UndoSave保整个bundle；即使活动集合已相同，
trash不同仍dirty。部分scope不选目录；冷恢复hydrate完整活动集合与记录，不能用
Catalog或缓存补全。保B1有界future与B2 fresh History metadata/final D carry，原闭包
与字节校验不放宽。合同见[ADR-0042](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0042-folder-trash-bundle-and-restore.md)，
动态结果、证据继承和本轮未验范围见[阶段记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/large-document-p2-p3-progress.md)。

## R4C1：已有资产路径与保存选择

R4C当前矩阵重新区分Asset路径元数据与owner birth/death、墓碑和完整copy/remap。
首片只支持已有合法owner Asset Rename与全Asset Move，不增加2-owner/no-deps范围。
共同纯路径reducer生成完整候选；reference使用SetAssetPath窄可逆操作，不把后来保存
的revision pin、时间或Settings替换成旧整记录。原目标批次、权限、No-op与原CID保留。

AssetPaths effect复用Role::Catalog的before/after证明，StateRoot的可选
selected_asset_catalog只解释路径/名称选择；dirty按typed有序投影比较，不按整个
Catalog hash。Author/SelectedSaved/Published查询区分path token与raw Catalog token，
不能当完整Saved Explorer。仅SaveAll选择路径，局部保存隔离，path-only保存不造
无变化的内容revision。N物理路径、M作者尾部与UndoSave逻辑选择分别核验。

本片三个原source proofs必填：Folders.before_catalog、Settings.before_folders、
AssetPaths.before_folders。它们由原producer实际put声明并在cold实读，不以当前状态
猜旧源；leaf继续完整source候选与双Diff/requirements/原身份验证。两栈与WAL交叉核
路径投影、目录和设置维度，Execute更核raw来源；Undo/Redo保后发布元数据，不放宽
父闭包或empty-subtree。缺字段旧effect明确拒绝，不补猜/改写旧Entry，Role与全局
VERSION不新增。所有proof进入原RequiredCollector/ledger/Source C/D与三轴预算。

同步Undo/SavedSelection所需Catalog缓存绑定原完整ObjectRef并typed重编码核对，只
共享已验证Arc；尾重放token carrier有界并先预算，不提供CAS存在信用。保原有界
cold future、fresh History metadata与final D carry。设计见
[ADR-0043](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0043-reference-asset-paths-and-saved-selection.md)，实际测试、
CLI/Native/真实IDB与未验范围见[阶段记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/large-document-p2-p3-progress.md)。

## 接受与预留

R1a仍在接受前编码必要小对象，保即时Entry/Terminal/StateRoot/WalFrame坐标及现wire。
这避免先改变所有结果/Save N/source消费者。多索引及StateRoot的全面延后/LiveSource仍是
后续R1b，不由本片冒称完成。

- `WalReservation`从受控ObjectBatch的完整typed refs计逻辑预留，包含frame自身；以
  project/role/version/digest/length校验冲突，不以owning buffer数量代替WAL引用费用。
- owning payload与新持有metadata分轴归因，metadata包括batch模型、外层Arc、refs slice、
  队列节点等；合计受原64MiB待写上限约束。共享对象可保守重复收费，不暗开另一64MiB池。
- BTree/Vec/Arc/weak登记使用明确保守模型；外部author/history根和共享projection cache
  不在每个票据内展开。该模型不是RSS/分配器精确用量，也不声称全部Session驻留已计量。
- ControlReservation根据已确认canonical HEAD和封闭shape计数，并预留实际CP/Plan/HEAD
  发布费用。控制额从同一job预算锁定，reconcile/persist固定收费共享常量。

Prepare保存的语义候选/EntryArc/CID可以跨普通ACK保持有效；apply真正安装之前必须按
当前pending map重核新增payload总量。不能把prepare时的去重结果用在ACK移除对象之后。
预算不够时先不安装作者/history/IDs，也不把未接受维护误缓存成终态Rejected。

## 原作业、确认前缀与公共 flush

精确累计WAL union在原FrozenFlush/job中完成，避免每次作者接受遍历累计quota树。
作业More/Ready跨步保留同一来源、票据和总预算；Web通过TaskHost窄适配的宏任务让出，
Native沿已有后台线程。它不是新增writer或通用Worker，也不由async签名推导响应达标。

ACK以WAL/event ordinal核销原冻结前缀N，保留M>N的tail；no-op作者cursor不变但其事件
序号仍独立。重复ACK先核owning lane/project/epoch与真实已确认ordinal，同epoch同步水位
单调合入已验证回执，不能用请求target伪造成功或跨Session/epoch做max。

普通job最多513refs，包括frame；公共flush固定调用时的Session/epoch/目标ordinal，分批
消费真实publication plans直到原目标已确认，不追赶后来tail。最多257job界与capture时
256pending事件对应。每个新plan有自己的控制预留；同plan More/Unknown重入仍用原预算。
低于请求冻结点的partial ACK不能直接作为公共flush成功返回。

coverage-only恢复checkpoint保留已验证StateRoot/表示/历史/结果及最新Save proof，只
覆盖WAL前缀；不顺带全文materialize/reanchor、Image裁剪或结果退休。无新作者编辑时的
维护可以消费原checkpoint工作。它不同于手动Save的可撤销历史checkpoint。

## R1b-1：接受来源与投影来源

后续持久投影延后先拆开两种进程内凭证。`LiveSource` 绑定原 publication lane 的弱身份、
Project、WAL epoch 与原 event ordinal，不创建新的作者版本或延长 writer 生命周期。
普通 ACK 不改变这个接受来源；ResultOnly/no-op 也推进原 ordinal，不能仅因作者 cursor
相同就放行旧 prepared。`ProjectionSource` 保留确切 StateRoot 和有效 previous-frame
摘要，表达已经编码的计划依赖，不声称这些对象已耐久。

准备/维护/Save 同时复核两个来源，原权限、history、allocation、cursor 与 CID 检查继续
有效。LiveSource 相等不替代已编码 WalFrame source/previous、Save witness/proof 或结果
读取所要求的确切 CAS 关系。当前 coverage-only checkpoint 保持 exact StateRoot 与有效
前驱映射；未来重表示若改变它们，必须重投影原固定事实或拒绝旧计划，不能只删除检查。

ReadAuthority 额外绑定原 live 身份，保留原 head/state/revision/权限路径。Save N 与接受
的 tail M 保留原来源连续性，同时仍核确切 before/after/frame 链。类型仅在进程内使用，
不新增 wire、公开 ABI、第二 Session 或预算池。新增 Weak/坐标是有界捕获元数据，Save tail
仍受原256事件约束；原64MiB pending模型不代表已计量全部SaveFlight驻留。不声称本片
已移动派生索引计算或取得时延收益。
实现与实际验证状态见[阶段记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/large-document-p2-p3-progress.md)。

## R1b-2A1：Index 投影与强 root 上界

未编码事实未来必须在接受前承诺可兑现费用。首片只在原Index不可变节点维护保守摘要，
记录可能新增的IndexNode对象数、完整envelope编码字节和project walk访问数。插入、删除、
旋转及冷加载的节点构造共同维护，查询本身不编码、不hash或遍历整树；原wire保持不变。

root直接驻留模型覆盖整棵可达树、Arc布局与真实String/Vec容量，按每个票据可重复收费；
stored根仍被强持有，不能因磁盘确认变成零。这里是类型/容量政策模型，不是allocator
usable-size或RSS。stored只减少后续编码，保守祖先摘要在后续ACK后允许多计。

该片不改变当前即时投影/接受时机，也没有把此摘要直接加入准入。StateRoot/WalFrame
闭合shape、codec多遍成本、结果/历史及整个Session驻留另有边界；后续完整兑现后才能
启用原worker延后投影，不能用Index一项上界宣称整事件预算已证明。

## R1b-2A2：普通事件投影承诺与原作业划拨

普通`save=None`事件使用借用facts、四个不可变Index及明确Wal形状计算承诺。计数器
只表示封闭JSON形状，不Serialize、hash或发布占位对象。typed refs逐角色/长度计逻辑字节，
不因共享owning buffer免除引用费用；含新StateRoot/WalFrame后仍受513 refs与原64MiB限制。
SaveCompletion不属于该输入，不能把固定形状证明推广到保存完成或任意Serializer。

Index沿A1上界，当前封闭DTO逐项满足native字符串、native item及lexical item不超过JSON
字节，故真实put收费`S+N+4B+T`可由`7B`覆盖。StateRoot/普通WalFrame另逐字段计算bytes、
两种items、depth和单字符串上界；最大帧不能只用bytes代替100000 items门。codec stage、
原quota slice与facts metadata merge分别计费，测量本身在扫描前使用原预算收费。

驻留承诺按原类型/容量政策覆盖facts和四个强root、future output maps/Vec/Weak/refs slice、
累积Arc payload、当前Vec→Arc重叠、IndexNode临时clone及固定ID formatter scratch。
它不包含外部history/cache/已有QuotaSet根的全部生命周期驻留，不是整个Session、allocator
usable-size或实际RSS/峰值测量。B接入具体carrier时仍需计其持有和原根交接，不能由本片越过。

publication费用公式由原ControlReservation单份提供。投影与发布额度先checked合并，再
从同一个原job一次take_allowance，随后内部切分；不足/溢出不部分扣原预算，消费或丢弃
子额度不复活父额度。未知发布仍遵守原plan/job，不创建fresh Cold或退款重试路径。
该合成器尚未接入接受队列；B必须连同固定事实、前缀映射、Save N与tail M一起启用。

## R1b-B：事实接受与派生投影

实施候选将四个Index的project、StateRoot及WalFrame编码从普通接受前移到原作业。
原请求/权限、领域准备、EntryArc、完整Diff、history投影/ledger与结果fact仍在接受前完成。
`AcceptedEventFacts`只持原CID/binding、live前后ordinal、四个不可变Index、固定State字段
及已编码fact，不强持前一事件；其成功OnceLock仅存该事实的派生输出，不是新的作者状态。

`projection_source()`只在当前live的真实映射Ready时返回坐标，未就绪明确None，不借旧N
冒当前M。普通Deferred候选不依赖尚未生成的CAS坐标，保live/history/epoch/allocation/
policy/权限检查；Exact预备完成后继续守真实before CAS。未接受候选的输出仅归其facts
Arc，不能按相同ordinal提前占全局位置或覆盖另一个已接受命令。

原lane区分readonly Planning/Ready和实际publisher claim。Ready只代表CPU编码完成，不
改变HEAD、RecoverySynced或作者；原FrozenFlush仍需自己的真实persist/ACK。逐节点stepper
及State/Frame步骤保同预算，先fallible work后提交推进位置；More前归还材料/余额，再经
原Host让出。Native有一次可观察Pending，Web仍宏任务；不由async签名推导CPU已离开UI线程。

保存准备通过共享begin/resume step取得原N真实坐标，Host在await前释放Native Mutex或
归还Web owned Resource，await后重验外改与原ticket，不刷新expected。真no-op保存仅冻结
live，不造Root或占publisher；settled/Unknown仍先消费原事实/flight。Save启动后保留原
EntryArc与tail facts，seal M后在同原预算解析真实帧，核完整CID/entry/terminal/source/
previous/state/epoch/ordinal/cursor链，再走原witness、SaveCompletion和原发布。

无持久写的Save取消/失败将partial task与原余额move归还Session carrier，成功后才清lane；
已经Writing/Unknown不可demote或new Cold。Save真实确认安装后退休已确认carrier，晚到
Applied仍按原SavedReceipt消费。registry容量显式覆盖base1+最多256目标与retain后512容量。

队列仍256事件、logical和retained+metadata原64MiB；Deferred计四强root和未来输出，Exact
已编码队列不再额外保留四root。完整prefix的publication逻辑费用包括Ready但未耐久行，
codec只计missing；ordinary另计quota，coverage/SaveTail不机械重建quota，且同原job只锁
一份publication floor。空CP无任何数据时跳过空publication clone，不凭空向零codec额收费；
CP/Plan/HEAD仍走原control escrow，不增预算。

**有限边界。** history projection/ledger仍在Hot。旧pre-Review visit耗尽时尚未构造候选，
`Maintenance { prepared: None }`仍可能重做该阶段的domain准备；本片只保证已形成facts/
原候选的投影、维护和Exact续接不重做语义/IDs，不宣称整个热路径已完全分层。实际验收和
已通过/未运行项以[阶段记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/large-document-p2-p3-progress.md)为准。

## R1c：接受前的可续接历史准入

本阶段候选把HistoryProjection与HistoryLedger从普通同步准备拆出；这两项仍在接受前
精确完成，确保历史闭包字节与裁剪已经合法，不能先接受再发现无法保存。领域reducer、
完整Diff、EntryArc与局部IDs只准备一次，原request/CID、LiveSource、history根、权限、
epoch与allocation绑定随同一语义候选跨等待保留，完成后重新核验。

一个准备作业只建立一次有限总预算，从现有Cold额度中一次划出原Hot语义份额；历史
计算使用该作业剩余额度。原Hot上限、1000条/64MiB历史、pending与WAL硬上限均不提高。
More、裁剪和恢复同一任务不建立新Cold、不退回已消费额度；预算错误是错误，不伪装让出。
原语义完成后的预算不足不再丢弃候选并以`Maintenance { prepared: None }`重跑领域准备。
真正开始准备前的pending维护仍可使用None，该分支尚未执行领域语义。

历史树以拥有节点的只读lease逐节点编码；ledger按fact/edge续接，局部中间状态不安装
到Session。已有durable缓存仍只在真实持久化或完整冷验证后确认。未持久节点复用必须
带原pending中真实payload、完整ObjectRef和节点身份的证据；提案Ready不授予durable信用。
历史投影登记以节点弱身份为键。达到原容量门槛时，先按表容量从当前作业扣除扫描费用，
再回收已失去所有强所有者的登记；仍被当前历史、保存快照或未决作业持有的节点继续复用。
确认跳过已失效的登记，并在共享缓存满时跳过新增登记。该缓存维护只处理内存登记。
历史超限只裁剪原execute候选允许淘汰的最老undo，不改变新Entry、CID、语义或IDs，
保留64KiB可逆移动余量；最终history确定后才编码一次terminal与结果索引。

Native/Web端口先归还Mutex/owned Resource再驱动原任务，续接时重取同Session并重验
外改与原来源。内部节点步与Host让出分开计数；外层有限界覆盖原历史最多1000次裁剪及
原pending维护，预算继续约束全部工作，不拿增加循环次数代替预算证明。具体实现、
测试、运行与尚未验证项见[阶段记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/large-document-p2-p3-progress.md)。

### 冷开连续普通帧的已验证事实复用

R1c减少了旧Hot耗尽导致的自然维护，也暴露冷开逐帧从零重建账本、重复解码所有结果及
逐项查树的累计费用问题。只在同一次open、同Storage/Project/领域注册环境内，普通帧
精确接上前一已验证StateRoot后，才可复用该状态的HistoryLedger与结果事实。初始CP、
Save帧及独立Save proof仍走完整默认路径；不提高Cold额度或插入额外CP。

结果复用先核完整publication/generation、Catalog/Settings、epoch与单调cursor，再完整
归并前后ResultsIndex：每个旧key及完整ObjectRef必须原样保留，当前CID先前不存在，
唯一新增项恰为当前terminal。旧Terminal/Request/Diff的已验证结论和QuotaSet随真实Arc
拥有句柄共享；新增项仍执行原全部解码、binding/outcome/容量及frame验证。中间失败
不能更新下一帧的成功来源，也不复用ImageId或Entry digest作为语义证明。

旧payload不逐帧深复制；Arc容器和新metadata预收费，最终只在唯一拥有时move回原公开
收据类型。输出保持原ResultsIndex的CID字典序，历史仍保接受顺序，避免改变冷开后的
回执淘汰行为。完整Results与Execute Images的追加检查用有序归并代替逐key查树；
完整枚举、全部旧引用、唯一新引用/角色/count及所有图/领域/历史验证不减少。实际树
访问、比较和容器费用照账，未分页、未用摘要代替完整比较，也不重置已消费预算。

## R2a：规范内容与不可变版本锚点

正式trusted-template创建、Runtime初始化和冻结N保存把领域canonical输出实际写入
RawBody、revision的唯一content与Saved baseline，不再只用它计算语义摘要。原输入先
做领域/身份/长度校验，canonical不分配新ID，保声明/数组/文本/领域浮点语义；源原件
和二进制资源不改写。创建保原two-owner/64MiB aggregate输入门，另核规范输出aggregate。

Saved读取先从原授权Catalog中按完整revision/owner取得唯一content的digest/length，
派生完整RawBodyRef，再独立核Saved Image身份、author revision、descriptor及语义。
R2a仅接受canonical Full端点，content与Full语义digest/length一致，因此仍在原已计费
Image强闭包；不接受未保护的其它表示，不把当前ImageIndex当历史字节地址。logical/
physical Saved、history baseline、历史SavedSelection两端、public exact revision与
冻结witness/proof共用这项规则，原N/tail/CID/Entry及R1c prior/default守卫不变。

规范输出可能比原排版长，且Vec容量可能大于len。Caller沿原parent用`with_escrow`一次
原子锁定五轴上界，子scope按实际容量/metadata消费，成功或错误都只归还unused，合并
visit诊断；不足不执行callback，实际费用不退，嵌套仍守恒。成功encoder必须满足
len<=M、capacity<=2M+128，helper在输出validate/RawArc/baseline/写入前检查容量。锁定
可信serde producer的增长规则给出该界；不宣称为任意native代码内部或失败分配提供
allocator沙箱。原Cold/hardcaps未提高；R2a退出时实际new_objects完整闭包union留给
下节R2b，不由canonical输出证明代替。

## R2b：实际声明、覆盖与派生库存

`closure.rs`将已验证source库存C、本帧实际required A和原writer声明D分开。
普通帧必须在原source/epoch/ordinal、语义和D实际字节/具体DTO验证成功后，才能校验
A−C被D覆盖并推进C∪A∪D；observed不是前态C。额外D只给自身浅层字节库存，
不递归授予children语义。完整字段、角色、weak边及Save边界见
[引用格式合同](../../docs/architecture/project-reference-state-format.md#wal-声明与实际覆盖合同)。

`declared.rs`只补真实消费者尚未验证的声明对象，返回完整原D，cache不免逻辑费用。
RawBody核raw字节；Delta沿原opaque Value DTO；其余role使用对应具体DTO。同帧重复
typed key在额外读取前拒绝，跨帧重复可以去重。普通uncovered及Save tail继续原64MiB
typed union，含frame；即时CP覆盖的Save自段计算完整独立逻辑账，沿原Save job/role/
frame上限，不套ordinary 64MiB/513门或新建池。latest proof沿旧publication的真实
N→tail→M审计，CP无uncovered时也不得跳过。

ObjectBatch的put/raw/merge在容器修改前校完整身份、hash和双向role别名长度。
Runtime候选的字节证明绑定确切Arc allocation及Project；Weak使get_mut不可用，
make_mut或另一Arc不能复用。只有incoming首次完整hash可复用，每次接受前仍检查
当前pending，ACK后不沿用旧交叉结论。证明只属原候选，不是全局CAS或作者语义权威。
实际检查消费原Hot余量；耗尽直接返回BudgetExceeded，不能用维护CP重置。

冷开只在完整prior/source/context及同列IndexRoot的完整tree ref/count相等时共享
已完整验证的Index Arc；changed/default沿原load pass登记refs，省去第二次全树walk。
排序delta批量合并复用不变子树，实际新节点照原五轴收费；声明重复检测用借用Vec
排序，删除实际BTreeSet分配。没有改变任一预算上限、退款或隐藏新的Cold。

本片Native86/Chrome43 exact、两端1000与自然CP/完整cold、最终包实际Native/Web
GUI及新PID冷开均通过；具体binary/source/限制见[当前阶段记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/large-document-p2-p3-progress.md)。
Native AX toolbar、最终GUI新增Save entry与Web未暴露live状态不冒称通过，malformed
真实IDB仍留R3故障补门。普通项目、nonFull、UI按行和Preview不随本片启用。

## 失败、取消与 Saved

投影/发布失败保留已接受作者、pending事实与原prepared/job。Unknown不退款或重发命令。
原plan显式续接时，publication子预算不足只从同job父预算原余量原子划拨缺额；不创建fresh
Cold或清除累计收费。真正耗尽时保持Unknown及保护根；显式独立查询额度合同后续收口。

logical Saved与physical PublishedCommit分开。手动Save新增独立checkpoint但不推进
作者cursor；UndoSave后AutoSavePreserve可产生新physical pin，RedoSave仍恢复原manual
selected pin。公开Saved读取依logical overlay，不能把CAS物理Catalog.current_revision
强等于StateRoot.saved的选定revision。冷开分别验证两条链。

## R3-A1：原完成回执的收敛与归属

Save已确认的prepublication失败保留原Err、candidate、预算和flight；原publisher死亡后，
相同CID/输入可取得同一失败回执，不再执行codec或publication。外层publish不重新分类
该终态，Core消费后归还原carrier并退lane。恢复KnownFailed不等于重试一笔新Save，
失败CID没有因此成为持久结果事实。

完成回执必须先匹配原Runtime的project、exact lane、edit Session。foreign成功/失败
不得设置接收方recovery_required、操作原owner lane或利用同项目cached结果绕过归属。
同owner重复结果沿原cache；原owner真实已发布但来源不符仍保持RecoveryRequired。

WaitSaveLane是maintenance等待者，不拥有Save CID：needs_reconcile并不使它自动恢复。
同原CID消费失败/成功清lane后notify，原waiter才能Ready。只读测试实际验证了原future
的Pending→KnownFailed丢回执仍Pending→原结果消费→wake/Ready；不靠睡眠猜阶段。

原publication/flush写入算法没有另建。真实publisher的Projecting取消经自然CP的实际
Pending读取验证，原job/预算归还后继续；Source/Intent/Final故障沿同plan收敛，Final重ACK
同bytes不等于重新执行命令。本片5个Native内核、6个真实Blueprint/Fs及3个Chrome相关
门通过，具体分层与保留现场见[当前阶段记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/large-document-p2-p3-progress.md)。
租约/异Head/原query耗尽留A2；creation、详情过期、kill/真实IDB fault及GUI迟到结果
分别留后续R3，不由本片推定完成。UI刷新实施已移出本次总计划，Preview继续暂停。

## R3-A2：原Unknown、租约与查询额度

原flush的prepare和persist均在I/O前检查相同writer guard。原flight已经Unknown时，
护栏拒绝不能抹去既有未判定结果，对外仍报RecoveryRequired；首次Pending且无发布的
错误保原code。状态锁不可读保守待恢复，不能篡改phase、原plan、job、预算或作者根。

reconcile按原Source/Intent/Final精确字节判定，外来HEAD不会被覆盖。只有恢复原确切
Head后才沿同plan完成。query从同原job的parent补publication缺额，实际reconcile每轮
预收有限IO/work/stage；耗尽后保持Unknown及根，不重建Cold、owner或CID。Native实测
508次真实fund/读取后，第509次在原510有限界内拒绝，下一次仍不复活额度或新增I/O。

CoreRecoveryRequired与DesktopPortFaultedSession分层。真实Nativeworker检测到owning
record丢失后，Port准入先拒绝，不能把它强行解释为Core结果已KnownFailed。受控真实
lease释放adapter、Native后台sticky事件和OS takeover是三种证据，前两项本片分别实测，
OS takeover/kill仍未验；合法heartbeat sidecar与作品/HEAD/CAS写入分别统计。

Native内核4、正式Blueprint/Fs及Port9、Chrome相关3门通过，实际byte守恒与source
指纹见[阶段记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/large-document-p2-p3-progress.md)。没有新增wire、
生产fault开关或任何界面刷新。creation、结果expiry、实际kill/full IDB与GUI迟到结果
保后续R3阶段，Preview继续暂停。

## R3-B：创建的原 plan 恢复

`ProjectLifecycleCommand::RecoverCreation` 接收原失败回执中的
`ProjectCreationRecoveryContext`，沿 `ProjectStoreProvider::recover_project_creation`
进入同一个 ProjectSession。能力为 `project.lifecycle.recover_creation`。context 可以
传输和反序列化，但只是定位提示；当前授权、实际 writer guard、bootstrap、原 plan
和全部对象仍须验证。Recover 的 command ID 绑定原 publication CID，不使用原 Create
仅用于 Host 关联的 correlation ID。恢复不调用 Create 或 template factory。

共享内核读取并校验原 plan 的精确 Source(None)、Intent、Final 字节及完整初始资源、
领域与历史闭包。候选 HEAD overlay 只供完整 loader 只读验证，不代表已经发布。
单次显式恢复从验证到 ACK、Session 交接共用一份有限预算；交接再次检查原 guard 和
实际 exact Final，消费已验证候选，不能另开普通 open 完成外来的 Intent。foreign 或
advanced HEAD、缺块、身份/名称不匹配均保留原现场并拒绝。

Native 原创建在 staging 内写入并同步 16 KiB 上限的位置记录
`.cell/creation-location.json`，绑定原 project、target 和 retained origin。它不替代
发布证明或权限；缺记录不猜测路径。只有实际原 staging 且目标不存在才允许初始无
HEAD；已经到达 target 的工程缺 HEAD 不得退回 Source 重新创建。源与目标同时存在
不覆盖、不删除。跨 rename 保持同一个真实 lease ID，暂停并 join heartbeat 后移动，
按实际 owner 记录重新绑定和启动 worker；parent sync 不确定仍保留原恢复坐标。

Web 持有真实项目锁，核对规范数据库与实际 index。通知成功只表示浏览器接受派发，
index 成功要求实际 transaction completion 和读回，保留已有导航时间。活动 Session
返回 Busy，不能重 ACK 或建立第二 writer。正常释放 Session 后，同 context 可再次
确认原 Final；同 realm 的后续申请最多等待上一份本地锁释放 completion 一次，再走
原 `ifAvailable`，不排队等待外来 writer，也不把释放回执当作 grant。

Native 文件、真实 Chrome IndexedDB、公有 Blueprint 模板及 Host/CLI 路由的验收
分别登记在[阶段记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/large-document-p2-p3-progress.md)。生成外部
故障现场的 testcase 只证明真实 Unknown 现场可供接续，不计为恢复通过。实际 CLI、
GUI 与冷开有各自门禁；R3-C 结果生命周期和 R3-D 其余后端故障仍单独推进。设计决策见
[ADR-0037](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0037-original-creation-recovery.md)。

## R3-C：原结果事实与可退休详情

正式reference项目保留唯一`results → TerminalResult`持久索引。CID、输入binding、
原终态、ordinal/revision/cursor/history摘要作为小事实保留；RAM查找表由已验证Terminal
派生，详情账只计有效Request/Diff，事实另有4096条/16MiB上限，达到上限背压。
不清旧CID集合来接受新命令，不宣称无限去重或物理GC。

自然Save仍将原水位设为Save WAL ordinal；结果严格在`ordinal < watermark`时退休
详情，当前Save自身保留到下一Save。冷开只恢复水位之前的小事实，普通WAL保持水位，
Save/CP将其绑定实际producer及最新proof；原prefix/TerminalRef相等校验不变。
历史、未覆盖WAL与Save proof独立需要的材料仍须读取，不能借Expired绕过验证。

`query_command_result`同步核实际bound principal、项目、完整原Author/Save输入hash
及当前读权限，返回Unknown或Settled加Available/Expired；没有事实不是未执行证明。
同CID同binding的过期重交明确报ResultDetailsExpired并保原事实，同CID异binding在
副作用前拒绝。原详情分页同样明确Expired，不用空Diff或当前作品替代。
真空选择Save的Validated不新增持久fact，与Author NoOp的ResultOnly分别说明。

Host operation UUID与Core CID分开。正文TTL退休为PayloadExpired，显式ACK为
Acknowledged；小事实在startup内保留，4096预留背压，旧UUID不能到期后重新执行。
typed成功结果缓存经弱Session+CID复核当前权限/可用性，不能保活旧writer；Expired只
能交小事实，Unknown/Unsupported不授权正文。明确LegacySession沿旧缓存合同，外部
完整fact Query对legacy仍Unsupported，不新增旧格式持久账。

设计及CLI入口见[ADR-0038](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0038-command-result-facts-and-details.md)和
[CLI文档](../../app/cell_editor_cli/README.md#原命令结果与详情过期)。本轮退出门以
CLI/无界面编辑、Undo/Redo、Save、关闭重开与失败恢复，及Native真实文件/真实浏览器
IDB底层验证为准。界面接线保留但GUI、属性面板、渲染验收另开阶段；Preview继续暂停。

## R3-D：真实进程、租约与IDB故障边界

本片限定CLI/无界面核心，不运行GUI、属性或渲染验收，Preview暂停。Save三切点以
真实HEAD字节和原plan区分：Source和Final都可以是Ready，不能仅凭phase命名判定。
测试仅SIGKILL自己持有的child，并wait确认signal9；所有barrier在真实IO边界持久写出。

Source在首次HEAD写前中断，普通冷开只能保留已RecoverySynced作者/原fact与旧Saved，
不能凭孤立plan把新Save报Applied。Intent在第二次HEAD前中断，冷开须先完整验证原
plan、身份、hash/generation、WAL/历史/Save proof/领域及声明闭包，再续写原Final。
Final在真实delegate后中断，普通重开只读，不能再次写HEAD。显式reconcile重ACK原
Final与普通open零写是不同合同，不混用oracle，也不重发原Save/作者命令。

Native只接受当前平台实际OS探测器可产生的canonical start/boot身份。畸形/未知身份
和可选boot信息缺失不能充当进程不同的证据，合法PID复用仍允许证明旧owner已退役。
活owner即使停止heartbeat也不可只凭超时接管；真实child死亡并wait后才由正式acquire
回收。claim前后、heartbeat与清理均核acquisition时冻结的完整owner，不能只比leaseID。
变动展示用heartbeat时间不会改变该冻结身份。reclaim协调inode须保留，不能为文件
比较或清理把它删掉；运行租约材料另存，HEAD/CAS等作品材料仍逐字比较。

真实IDB测试分别核put delegate、request success、transaction abort和complete：真正
abort应留下Source；Intent/Final已经complete但客户端ACK失败仍保持Unknown/原plan。
缺失或损坏当前Intent必读plan时，冷开拒绝且不装部分Session、不新增project写；原
bytes还原后才恢复。跨浏览器进程门分为未恢复现场producer与consumer，同真实profile/
origin且不同Chrome主PID、前PID退出，不将导出JSON写回DB来冒充cold。producer本身
仅生成故障现场，不计恢复通过。

实际执行与有限覆盖见[阶段记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/large-document-p2-p3-progress.md)。
三Save切点不自动代表Create/flush/CP每个私有步骤、硬件断电或所有任意IDB损坏均已验。
未受影响的R3-A/B/C及1000/规范编码证据复用，新增失败只扩大相应受影响门。

## R1a 验收记录与当时限制

任务目录 `cell-large-document-p2-p3-20261025/p3-revised-r1a/` 保存逐版原始失败与最终收据：

| 范围 | 最终结果 |
| --- | --- |
| Native局部 | pending/projection6、retained5、allowance2通过；新ACK两例已包含在6中 |
| Native/Chrome正式链 | 同loop4通过：空创建、fullpair、32edit一次publicflush、1000混合自然维护；Native另2因果负例通过 |
| 1000 | 800edit/100Undo/100Redo；Native实际48positive CP；两端完整作者/Saved及800entry creatorCID/logicalID/digest顺序核验与freshProvider通过 |
| 实际应用 | Native CUA、Chrome隔离headed Playwright；Draft取消/确认/UndoRedo/manualSave/UndoSaveRedoSave/B不变通过；Native另验AutoSavePreserve插入；两端新PID冷开通过 |
| 补充响应 | Chrome1000中104次稀疏rAF observer响应，仅证明观察窗口事件循环响应，不是P95/逐步yield/GUI延迟 |

`qa-final-ack-r4/`、`qa-native-web-final-r4/`和`gui-acceptance-r4/overall-receipt.json`
绑定同一冻结候选。源码/配置111项与6工具以及签名Native/CLI/WebWasm在GUI前后匹配；
后续仅检查工具的静态profile更新不改变Rust/运行产物，原运行证据继续适用。

Native工具原子drag不能中途Esc，该子项NOTRUN；Native文字Draft取消和Web held-drag取消
分别PASS。Web鼠标File/Recent未呈picker不标PASS，真实Ctrl+O picker重开路径PASS。
观察器的物理/逻辑pin误判、字典key及Node realm错误保留原件，不记作Core失败。

KnownFailed与Projecting阶段取消两动态分支明确保留为P3-R3补门；R1a当时不声称全故障/
全取消、同项目epochrotation或完整Port并发通过。其退出时R2 canonical作者入库/
精确Saved锚点/raw-512重定标尚待后续；当前R2a/R2b状态见上文和阶段记录，不能把本段
历史表格当作当前总验收。UI按行、容量、GC和Preview优化均不在R1a片。
