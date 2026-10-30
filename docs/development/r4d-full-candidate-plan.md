# R4D 完整领域候选实施计划（G0 已批准）

> 2026-10-29 主线集成更新：用户批准保留现有 typed UI、资源创建及蓝图第四版能力，
> 在此基础上补齐 D1。Full 首片限制仅用于合法 None 后的 Full 路径；当前实现和验证状态
> 以[集成记录](domain-full-d1-main-integration.md)为准。下文原阶段状态保留，不回写历史通过。

> 状态：**G0 Accepted / 合同已批准，D1 实现与验收 NOT RUN**，2026-10-29。
> 合同源码基线 `3908fa3e7dbf1363e03ef37c32a7f6b1d8339931`，目标 checkout `86d3/Cell`。
> 用户已具体批准提案与本计划；[ADR-0051](../adr/0051-bounded-domain-full-candidates.md)冻结
> VERSION 3、字段、nonce/local ID、Full 路由和分片边界；当前登记/源码未因文档批准自动变更。

## 1. 与当前已批准工作的关系

普通独立 Blueprint 节点、连线、基础 GUI 和受限属性的实际完成范围继续以各自交付记录为准；
本计划不重开、替代或扩大这些证据。[P4–P6 进展](large-document-p4-p6-progress.md#16-r4d-domainfull-g0-合同已批准)
记录本轮具体 G0 批准；此前待审状态保留为历史。已批准 P4-A0 后续、P5-A 只读准备、P6-prep 可按自身合同继续，
不以本稿审批阻断无关工作，也不借并行推进授权新持久设计。

第一可运行交付是共享 DomainFull 与 UI Builtin producer 同包收口。纯 codec 可先做
设计 review，不能独立宣称 UI 作者能力完成。Scene、Prefab、fragment 分片，不通配放开。
所有作者操作经原 Project Command；Native/Web 共用领域和会话权威，StorageHost 隔离平台。

## 2. 可先独立完成的只读准备

| 准备项 | 产出 | 边界 |
| --- | --- | --- |
| Effect 消费者盘点 | runtime/load/history/save/proof/closure/declared/authorization/transport/能力列表，逐处记当前用途 | 只读审计，不先加 serde 分支再等后续补闭包 |
| UI/Scene operation 与身份映射 | 正式请求参数、完整 Ref、节点/父边或 entity/component 分配表；factory 当前行为 | 保留完整 Data 模型；不建立简化树/JSON 或随机后重写方案 |
| 费用与 profile 评估 | 原 source/Archive witness 的实际读取、AST/snapshot/Vec/capacity/root/Diff 费用上界，失败点 | 不在只读准备中运行新 writer，不修改 Hot/Cold/History/CAS 额度；批准数值仍须实施验证 |
| P5/格式登记影响清单 | closed Role/Effect 枚举与 source-binding 漂移点、真实强/浅边及 holder | inventory 不是完整 typed walker；根覆盖 BLOCKED，不提供删除集合 |
| 验收 recipe 设计 | 固定 source/CID/nonce/字节/Diff/entry/Saved oracle 与故障注入点 | 纸面 recipe 不是测试、运行或平台通过 |

[Effect消费者静态审计](r4d-effect-consumer-audit.md)已按9ce1a26e核对六变体闭集。
D1清单须显式包含load::verify_frame末尾Domain-only路径、双栈端点、state_with_prior旧
Settings形状允许列表、reference_session单delta Undo/Redo、history_ledger实际Full/source边
及change_set::requirements_for_history；同时覆盖save_replay、declared实际对象验证。
这些是 D1 具体实施/验收补点；批准来自本轮 G0，静态审计不构成 writer/profile 的动态通过。不能先写新 effect、后补冷恢复。

## 3. G0 已通过：本轮精确冻结

| 决策 | 已批准合同 | D1 必须证明 / 后片限制 |
| --- | --- | --- |
| 持久 effect | `Effect::DomainFull` / tag `domain_full`；原 owner/before/after/revision/creation Saved/codec/全双 Diff，mandatory `source: FrozenResourceSource`，mandatory `allocation: Option<CellId>` key（含 null），无 delta，after canonical Full→RawBody | Unknown/missing/重复字段拒绝，allocation Some iff 可信请求需要局部创建；同 logical ID/source/权限，全消费者同片 |
| 单一格式 | refs `VERSION=3`，Envelope/ObjectRef/Head3；db Bootstrap/Manifest `PROJECT_FORMAT_VERSION=3`，新 Manifest required_capabilities=None，Some拒绝 | 22 Role不变，无旧1/2项目读取/迁移/旧writer握手；历史cap2 helper/工具不改义且不作为新Reference dispatch；旧材料不写，registry/绑定按新实现同步 |
| Full 路由 | `supports_full_action` 默认 false；`full_action_upper_bound` 默认无 upper（Ok(None)）；完整 reducer 复用原 `apply_action_with_context`，不另建 Full reducer 权威 | 已适用 typed 先执行，合法 None 且精确Full承认才走Full；typed Err不可吞；prepare/preview/accept同准入；具体费用类型/签名由Core/UI冻结，不凭默认max开工 |
| nonce | 固定 allocation SHA256域，顺序 projectUUID16/CIDUUID16/author_binding32/ownerUUID16/beforeImageUUID16，取first16，设UUIDv8与RFCvariant | 精确算法见提案/ADR；原derive_image/change UUIDv5 /1不改；客户端不能选nonce，冷cause重算，任一字节不符拒绝 |
| UI 局部ID | 共用 `derive_domain_local_identity`：local-ID域+nonce16+u32BE keylen+ASCIIkey+u64BE ordinal；同UUIDv8映射 | keys `ui/widget/node`、`ui/widget/default-content`，各ordinal0；主node/必要默认AnchorPanel，构造前注入/碰撞核，仅widget_create allocation Some；asset初始root沿AssetId工厂 |
| D1 UI profile | Builtin无外部引用/attachment等，原8MiB/10k节点/depth128/文本4MiB/每node128属性，Full正反Diff合计1MiB | create/delete/reorder/reparent/layout_set、property_set仅text/name/visible；properties_set/replace_content/clone/duplicate/paste后置；所有预算仍受原总池更紧门约束 |
| D2 Scene | canonical≤1MiB、实体≤1024、组件≤4096、depth≤128、request≤64KiB、双Diff≤1MiB参数已批准 | D1不启用Scene/Prefab/fragment，Scene真实root/schema/空delta语言和producer在D2冻结实现，不把数值批准写成当前能力 |
| 费用 | 原reference_preparation总池/Hot切片/History剩余额度，无upper即拒，池不扩大 | 预留source/materialize/完整AST/snapshot/canonical/双Diff/root/索引与峰值；不能预算失败换Cold或重新开户 |

Nonce ASCII域为 `b"cell.project.domain-full-allocation.v1\0"`，local-ID域为
`b"cell.project.domain-full-local-id.v1\0"`；UUID使用as_bytes/to_bytes，不用Display/as_u128。
SHA256前16的 `raw[6]=(raw[6]&0x0f)|0x80`、`raw[8]=(raw[8]&0x3f)|0x80` 后 CellId::from_bytes。
Field order、key bytes、长度和ordinal编码均固定，不能以同义字符串或随机ID重写替代。


原 Adapter 新增 `validate_persistent_action(asset, &dyn WorkingState, revision, request)`
进程内接缝，默认 Ok；仅 Reference prepare/preview/cold 在 typed/Full 分派前调用同一准入。
UI override 核完整 Builtin 首 profile、完整 Ref/revision 与 property_set 仅 text/name/visible，
不因 descriptor 的同名 operation 放开 attribute.*。不改变全局 supports_incremental_action，
保留原非 Reference/P1 路径；typed Err 仍不可 fallback。
准入需要的遍历、编码或扩张也须先按借用原 root/request 的 upper 在原预算预收，不能把
全树/profile扫描放进“纯准入”逃费；缺upper或超限在执行前拒绝。具体Rust签名非wire。

D1执行复用UI原layout_adapter::apply_with_sources的完整reducer/snapshot/diff；Core从
transaction抽同私有候选构造接缝，用原derive_change固定ID，避免重复typed/no-op或随机
ChangeID，canonical后同owning root经完整SetWorkingCopy/from_domain_edit。不重写validator。
UI完整snapshot补每父一次只读ui.child_links_canonical Text（真实children的serde_json::to_string），
这项公开Query语义API变化和见证转义/容量一并审查计费；不以全局semantics eq调整掩盖±0。

G0 只关闭具体合同审阅门，不改变当前源码行为事实。以下 G1–G10 均 **NOT RUN**。
Scene fragment/runtime预算仍不代作普通作者预算；若拆descriptor轴、新source witness、扩依赖或改池，先另列范围。

## 4. 后续执行包与文件所有权

| 包 | 所有权/主要落点 | 接受标准 |
| --- | --- | --- |
| G0 合同定稿（本片） | ADR-0051、本文、提案、progress及格式设计导航；不改生产/registry/checker | 已批准合同可独立审阅；静态文档门由唯一QA另跑，不能记D1实现通过 |
| D1 共享 Core + UI 首片 | project domain trait、reference_session/lifecycle/owned prepare、reference_format schema/runtime/load/history/save/closure/declared；UI adapter/layout/factory/owning root | 同一原候选由 prepare 到 apply；真完整 reducer；普通 CreateAsset UI→树/text/StoredSlot→历史/保存/cold 继续写；全消费者与登记同候选 |
| D2 Scene 基础 | Scene adapter/full immutable root、canonical/bounded factory、ID 注入与具体working schema；Core 仅必要适配 | 无附件空 Scene 创建/保存/重开，entity+Transform 同 CID 复算；实体层级/TRS 全 Diff；不借 Inline opener |
| D3 Prefab | Prefab Adapter/factory/root/独立 profile | 单 root/根不可删/宿主路径与真实引用独立负例；本域保存/cold 后再报能力 |
| D4 Blueprint fragment | 正式 parser/identity mapping/原 reducer、显式 full profile | 全 Node/Pin/edge/handler/ref 映射、原 CID 一次分配、一事务及完整保存/恢复 |

共享 Core 一次一包；实施时可依仓库约定把独立审计/验证交子代理，但必须明确文件所有权，
避免同时改同一文件。主代理整合并复核原始证据，不由实现者的“已完成”代替验收。
D1 不拆成有新 effect 却缺冷恢复/闭包的可发布半成品。D2–D4 各自未通过继续 Unsupported。

## 5. 去重验收矩阵与退出门

先按锁定 toolchain/Cargo.lock、`--locked` 和验证矩阵准备候选；生成物统一放
`/Volumes/App/codex/cell-r4d-domain-full-20261029/`。以下是实施/实际验收门，当前全为 NOT RUN。

| 门 | 必须观察的事实 | 证据边界 |
| --- | --- | --- |
| G1 静态/编译 | fmt、受影响包/调用方、共享 wasm、docs/diff、格式与 P5 source-binding 登记；全 Effect/closed Role 消费者枚举 | 不能用编译/登记通过宣称持久语义或 P5 根覆盖完成 |
| G2 独立领域 oracle | 同完整source/context/nonce运行原reducer，比canonical after与全双ProjectChange原字节；大于公开Query一页仍完整；UI必须覆盖StoredSlot浮点位/±0、显式默认/省略、有序ChildLink等真实持久变化 | Number(f64) PartialEq折叠±0；canonical变而双Diff空拒绝，不作为真修改或伪noop；需要时补领域精确见证，不改全局semantics eq；不能分页snapshot自比 |
| G3 原子作者与身份 | preview/apply 同候选、maintenance/history yield 工厂仅一次；一 Command 一 entry/一次 author revision；Undo/Redo 原 IDs，新 CID 不复用退休 ID | Draft update/cancel 不改权威；typed→Full→typed/Full 保留所有已确认修改 |
| G4 准入/预算/权限 | 完整 Ref/owner/revision、循环/根删除、Grid/Dock/Content、只读/撤权/陈旧 source、unsupported 引用、body/request/Diff/History 超限 | 接受前拒绝，正文/历史/选中 Saved 不变；完整依赖发现不能过滤为空 |
| G5 no-op | 原正文相等、双空 Diff、依赖/domain/Complete；同值零历史与真变化分开，覆盖最大 revision/Unicode/相关浮点位 | 仅显式 opt-in；不得把所有 setter 同值视为 proof |
| G6 Save N/tail M | freeze N 精确 revision.content，Full tail M 原 entry/nonce；Checkpoint/Preserve、UndoSave/RedoSave、scope/新 born requires_SaveAll | Author/SelectedSaved/Published 分开核；dirty 随当前 selection，不重写原 cause |
| G7 冷恢复/持有 | 两次真实自然 CP/latest proof；完整历史顺序/身份；Native 新 PID 与真实 Chrome IndexedDB 重开继续写 | 仅 decode/open 成功不算通过；精确 Saved 和 latest proof 原材料不丢 |
| G8 去重/取消/Unknown | 原 CID 重复/异参/详情退休，接受前取消、返回时撤权、迟到 Applied、原 plan Unknown 续接 | 受影响故障定向复验；不换 CID 重发，不遗忘终态 fact |
| G9 损坏拒绝 | Full body/nonce/source/Diff/codec/owner/length/new_objects 改坏在安装前拒绝 | 原材料保留；不能通过清历史/旧格式 fallback 恢复可写 |
| G10 真实入口 | 同候选 Native 文件、真实 IDB、Host/实际 CLI 普通创建→编辑→历史→保存→新进程冷开→正常关闭 | 路径/commit/包 hash/CID/原日志分别绑定；测试进程重开不冒充实际 CLI 新进程 |

UI G2/G4 至少含 Overlay、Anchor、Linear、Grid/Dock 冲突、Content 单内容与父边重设、
单property text/name/visible，以及创建主node/必要默认AnchorPanel的两个稳定ID；properties_set本片关闭。
Scene 加 entity/Transform 联合身份、完整 TRS/层级、非法外部资源与无附件 root。Prefab/
fragment 只在各自执行包加入独立 oracle，不因 D1 通过继承身份正确性。

Native/IDB/CLI 可以在同一最终候选统一验收，避免每个 setter 重跑整套不受影响 R3 故障矩阵；
继承证据必须列基线与未变理由，新失败/未解风险才扩大验证。GUI、真实输入/Draft、视觉、
渲染与 Web GUI 留单独阶段；本片报告中明确未运行，不能称完整产品或全部 R4D 完成。

## 6. 停止条件、交付与可回退边界

偏离已批准 wire/版本/字段、费用无保守 upper、完整 Diff 不足、nonce 不可精确复算、真实 full root/
Saved anchor/闭包任一缺口未闭，均停止相应新 producer；继续无关已批准工作。超预算稳定
拒绝，保留已有确认修改。版本或身份策略改变先重审，不用小样通过抵消缺口。

每包交付说明记录源码/候选绑定、实际开放 operation/profile、关键拒绝、编译/测试/真实
Native/IDB/CLI/视觉分层结果、原失败及未验门。一个提交对应完整可解释边界；正式格式、
生存登记与有效能力按同候选同步。提交不自动构成用户对下一重大格式调整的批准。

当前 G0 合同已批准并落文档；本片不修改生产、registry、checker 或测试，不执行编译/
测试/应用/浏览器，不提交。文档静态门和阶段提交由主集成线另行复核；D1 需 G0 文件
冻结后才开始 Core/UI，完整消费者/身份/预算/Native真实IDB/CLI等门通过后再报本片能力。


## 7. 封闭 UI opener 的进程内成功证明

Native 长历史的实际冷恢复要求在原同一 Cold 预算内完成 current 与独立 frozen 的
650 次 Full 原因验证。只减少局部重复分配后仍未满足此门，因而增加以下严格限定的
UI 内部验证复用；不改变 Reference wire、版本、历史、命令、权限或任一总池。

此证明表达固定作者规则下的语义可建性，不重演被省临时 Widget 构造的随机 UUID、
资源分配失败或字体缓存清理副作用。普通 Adapter 的当前拒绝、可变规则、Err／None
继续原算法；未知条件必须实际校验或不返回证明。原 opening peak／完整来源 hash、
权限、nonce、每一条原 Full reducer 和完整双 Diff 校验均保留，work 不低于原费用。

只允许实际 Native 工厂的 Label／OverlayPanel／AnchorPanel／HBox／VBox；所有节点
visible，且 CSS、作者 attributes、附件、public slots、plot curves、资源实例和完整
引用列表均为空。规则输入包括完整 canonical 正文、asset、codec／schema／版本、
LayoutBudget，以及同进程固定的 registry／feature recipe、Theme 默认语义与对应原生
工厂规则。任何不能证明为静态的输入都不得纳入本例外。

发行与失效边界：

1. 只有原完整 Adapter opener 的私有 owned-input 路径可发行。它先实际完成 decode、
   tree／CSS／Widget 检查，再完成 root maps／snapshot／metadata／预算构造；同原
   writer 全字节 canonical 与原始输入相等后，才可在新 Root 内设置私有证明。
2. 低层 `UiOwningWorking::open`、结构 transition、直接 Doc 构造和测试低层调用默认
   无证明。不能从裸 Doc、旧 digest、指针相等、未验证 snapshot 或布尔标志铸造。
3. Root 的值 Clone 和所有派生修改清除证明；Arc 句柄只共享同一未改变的不可变对象，
   可保留证明。当前字段不变的派生 no-op 缓存不属于作者状态修改。
4. 每次复用仍比较当前完整输入 hash／长度、owner、schema、完整 descriptor 与
   当前规则上下文。miss、stale、非 canonical、未知或不满足闭集时，回到原完整
   retained 验证；该回退不能顺手补发证明。新的完整 opener 可重新发行。
5. 证明不序列化、不进入 CAS／History／权限，不成为第二份作品正文或 Revision。
   新固定元数据与检查费用须闭合；mint 优先复用原完整 canonical 测量写流进行
   Compare／Count，不能免费增加一份完整输出。原 Core 准入与错误烧尽不变。

实施先做发行／失效与原错误回退的独立回归，再对同四份实际 RawBody 观察是否真实
命中及费用，最后运行原完整只读冷开。任何静态 No P1 或局部命中均不替代完整
Cold、fresh 520、真实 IDB、CLI 新进程和最终 main 既有能力保留门。

## 8. 独立 frozen 验证后的双 Diff 数据共享

r37 实际只读冷恢复在 565／650 次 Full 原因验证后被 resident 峰值阻断：下一请求
25,030,328 B，剩余 24,726,044 B；stage 剩余 729,980,740 B。全部原项目文件保持。
当前差额不是剩余 85 次工作的总费用，不扩大池、不降低 upper，也不删独立 frozen
验证。后续限定片只研究／实现已经独立验证相等的 immutable Diff 数据共享。

| 所有权 | 源码范围 | 职责 |
| --- | --- | --- |
| Core | `change_set.rs`、`domain_result_allocation.rs`、`reference_domain_full.rs` | 私有双 Diff Arc、真实写入 COW、原临时 Projection 与新增 resident 分结算 |
| Cold | `load_save.rs`、`load.rs`、`load_domain_full.rs` 及邻近私有 helper／cfg | 同作业内只读借用 current 历史，在 frozen 原完整构造末端逐条匹配 |
| Format | 现有 P5／native ownership 来源登记 | 绑定新增实现与持有关系，不新增 wire／Role／池 |

每条 frozen entry 仍须实际完成原 constructor、原 reducer、当前规则、canonical after、
双 Diff 鲜读及 `expected_reference`。这些都成功后，才可核完整 EntryRef（含项目、Role、
版本、长度、digest）、logical ID、原 request、两份 DiffRef 与 native 两向 slice；
均匹配时，仅将私有双 Diff payload 引用替换为 current 已拥有的 immutable Arc。
operations、roots、principal、授权结果与验证流程保持独立。NaN 不相等保守回退，
正负零不能只靠 native 数值相等，完整 wire Ref 也必须一致。

公开 getter 继续返回 slice，持久 JSON 与原逻辑 history charge 不变。值 clone 只共享
不可变 payload；rebase、append、rebuild、merge 的真实写入须按需 COW，不影响旧值。
普通 state 入口不提供 data loan，找不到完整匹配就保留原构造及结算。loan 不赋予
EntryReuse 的校验信用，不省物理鲜读或完整独立历史验证，不建立新持久或全局池。

预算必须在 alias 之前保留 frozen 原完整构造 Projection（包含其实际 capacity），
以此支付原 work／stage、临时 Arc header 和原 peak。不能在共享后按 current 较小的
capacity 重算原临时费用；不能对已经消费的 resident 退款。只有真正不再独立保留的
payload 可从本条新增 resident 中排除；outer shell、operations、labels、requirements、
Arc handle／必要元数据仍收费。扫描／native 比较也须预付；非唯一 outer data 若会引入
未证明的 clone，则回原路径。唯一性必须以 Arc::get_mut 成功为准，不能只检查 strong
count 后 make_mut，Weak 同样可能导致额外分配。分享在本条 resident 成功结算前发生，
使后续仍执行原峰值守卫；不因期望分享而提前免除完整构造峰值。

结算入口先捕获原 Projection 并保留原成功 work，只将其余量放入既有 work-only
escrow。可选 lookup／比较／释放旧临时 payload／共享后 shell 计量只消费该余量；
不足则不尝试分享，原成功路径不能因为优化扫描而新增 work 拒绝。比较、释放原 N
payload、重计 shell 和固定引用操作的额外预付，使用原完整 Projection 中 work 与
bytes 较大值的四倍；bytes 包含短名称条目内完整 ID 等 inline 字段，不能只按字符串
访问量给 native 相等比较付费。lookup 的固定身份 gate 与完整扫描分别先付 work；
已消费的额外 work 不退款。lookup 使用现有 entries_for_backup 借用视图与索引 get，
按实际树路径预付
最多原 1,000 项的扫描；禁止有 front／back Vec 的 HistoryIter，避免在零 stage／
resident 的工作 scope 内隐含分配。不添加 DB API、强 sidecar 或持久索引。

先独立审查和专项覆盖 alias／COW／wire 等价、缺失／损坏／身份失配／当前规则拒绝、
容量差异及三个费用轴，再运行同一原项目只读冷恢复。实际通过前不赋予 Cold、fresh
520、浏览器或 CLI 信用。本节记录限定范围与实施边界，不是运行完成记录。


## 9. legacy None 冷恢复的单调目录累计分配计量

r42 的最终 fresh UI Full 520 门完整通过（391.46 秒，含冷开继续写）；独立
Core legacy/None 520 门在首轮 260 条接受后的 ReadOnly 冷开失败。stage 主要归因
是 `history_ledger/reuse.rs` 新 slot 预留：143,607 次调用，累计准入
1,971,835,888 B。它不是已有 key 重复误收，也不以另一个 profile 的通过抵消。

原 helper 对每个新 key 都收一整条最坏 BTree 分裂路径。锁定 Rust 1.99 的普通
成功插入只新增首个 leaf、split 右节点或升级 root；旧 root 继续作为 child，没有
临时 node 回收。对从空表建立、只插入／原位更新且所有新 key 都先预付的单张表，
累计 node 分配数等于当前保留 node 数。root 至少一个 KV、其它 node 至少五个 KV，
因此每个前缀满足 `nodes(n) <= 1 + floor((n - 1) / 5)`。沿既有 `Native.tree(n)`
节点字节上界，插入前累计支付 `N(n+1)-N(n)` 可以覆盖所有前缀的累计 node 分配。
某次差值为零使用的是该表先前已经收取的保守余量，不是退款或后续插入借款。

本片只允许以下三个从空表建立、没有删除／clear／clone 导入的内部目录采用此证明：

| 所有者 | 允许的变化 | 不变边界 |
| --- | --- | --- |
| `ReuseCauseScratch.visited` | 私有 append-only 容器，epoch 原位更新 | 原 epoch／strong、FACTS 限额、遍历与失败语义 |
| `EntryReuse.bytes_read` | 相同容器，每个新 key 先预付 | 原物理鲜读、完整 Ref／hash，不能抬升旧读信用 |
| `EntryReuse.facts_read` | 相同容器，已有 key 仅合并 strong | 原完整计划成功后再记本次事实 |

实现限定 `history_ledger/reuse.rs`、必要 reexport 的 `history_ledger.rs`、
`load_entry_reuse.rs` 及邻近专项。容器不能提供从已有 map 导入、Clone、remove、
clear 或底层 mutable map；新 state 仍新建空表并从零收费。原 work 保留
`one_node * worst_levels`，resident 保留原 `N(n+1)-N(n)`；只收紧三张表的累计 stage
上界，不降低总池、峰值、None／未知 profile 的原验证或错误烧尽。

`entries`、`causes`、`resolved` 与通用插入 helper 保持原算法；特别是 resolved
混有其它插入／计量入口，不能仅按 len 声称此前已完整预付。本片不增加跨 state 容量
缓存、epoch 事实池、持久字段、格式版本或验证信用。所有 fresh hash、当前 hooks、
原 reducer 和原断言均保留。

先审资金前缀与固定工具链源码，再覆盖首 node、多个分裂边界、已存在 key 更新、
不足预算不插入和新表重新收费。源码冻结后由唯一测试代理执行专项与原 B 门；通过
后在最终同源码重跑 fresh Full 长门并重新绑定 G7 来源，再继续平台门。旧 A、B、
所有首红和项目证据保留。本节仅记录下一限定片的合同，尚未计实现或运行通过。


## 10. 合并前收口范围（2026-10-30 用户补充）

用户要求先完成收口审查并尽快合并，全面代码审查和后续 P4／P5／P6 开发放在合并
之后。本轮据此停止扩展 mixed ledger、跨 state 缓存、全平台大矩阵等新审面。
已有阶段证据与所有失败原件保留；历史 G0–G10 计划不作为新的无限前置清单。

合并前只关闭当前已知的冷开预算阻断，先验证当时已在手的最窄候选：两张 ScratchVec
保留原增长 work／stage 和 FULL resident 峰值准入，成功只新增实际留存 capacity，
错误路径消耗原完整预留；mixed ledger、通用 helper、总池和原测试断言不变。
执行必要编译、十三项短回归与保留 520 真源的只读冷开；ignored 测试完成必须另外
核对 `result=ok`，不能用其 test pass 掩盖 `NOT_COLD_PASS`。

再完成 main 原能力的最小针对回归、受影响调用方／共享目标编译、fmt、docs／diff
与当前格式／来源快速检查，保护原 main 二十九份未提交修改后合并。未运行的完整
复审、长矩阵、真实 Chrome IDB、CLI 多进程和 GUI／视觉验收进入合并后清单，明确
不继承为已通过。本轮合并不宣称 P4／P5／P6 完成，GC deletion 仍保持禁用。

### 冷开阻断的最终限定修复

r46 两张 scratch 修正后，原 None 项目仍在 mixed `ledger_facts` 增长处耗尽
resident。用户明确选择先修该阻断再合并。最终限定方案不改变 mixed Vec 的任何
扩容收费，而省去向它复制已证明重复的完整 Object fact，须同时满足两个 no-op：

- 同一 prior HistoryLedger 已有完整且全字段相同的 Object fact；比较完整 ObjectRef、
  complete、全部有序边及 shallow。原 `define` 对该输入本来就不改图或计数。
- 同一 prior coverage inventory 已包含该完整 ObjectRef；当前 RequiredCollector
  正是借用该来源库存，原 `record_verified` 对该输入也不产生新引用。

省略仅发生在整计划实际鲜读／hash、全部成功后的本 state 强浅信用登记之后。缺任一
条件保留原追加，Image／ArchivePart／FullSourcePublication 和浅事实始终走原路径。
Map 查找、完整边比较和库存查找预付 work，原 define 的 visit 仍消费；无新增堆容器、
持久字段、预算池、费用退款或材料存在信用。两个独立源码复核确认此局部等价，
实际通过仍须由同一保留项目冷开与限定回归证明，不能从累计 Top 数字提前推断。

### 最新收口边界（2026-10-30）

用户进一步明确：“以快速安全收尾为目的，有问题，我后续统一分析，设计。”
据此停止扩大冷开优化与设计，采用已经完成源码复核、编译和针对回归的候选收尾。
未通过的 legacy／None 520 次长历史冷开作为已知容量问题保留原始项目、全部失败
收据及类型归因，交后续统一分析；不将它记为通过，也不据本次合并承诺该容量。

尚未编译验收的 R57 HistoryNode 复用源码及差异完整保存在本机任务生成物目录，
已从合并候选中恢复移出。合并前只补主线现有能力、受影响调用方与共享目标的最小
验证、文档和格式检查，保全主目录原有改动。完整代码审查、P4／P5／P6、平台长
矩阵及其它已知问题不再作为当前的新开发阶段；D1 整体验收状态仍按实际证据单列。
