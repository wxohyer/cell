# R4D 完整领域候选实施计划（G0 已批准）

> 状态：**G0 Accepted / 合同已批准，D1 实现与验收 NOT RUN**，2026-10-29。
> 合同源码基线 `3908fa3e7dbf1363e03ef37c32a7f6b1d8339931`，目标 checkout `86d3/Cell`。
> 用户已具体批准提案与本计划；[ADR-0049](../adr/0049-bounded-domain-full-candidates.md)冻结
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
| G0 合同定稿（本片） | ADR-0049、本文、提案、progress及格式设计导航；不改生产/registry/checker | 已批准合同可独立审阅；静态文档门由唯一QA另跑，不能记D1实现通过 |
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
