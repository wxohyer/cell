# R4D 有界完整领域候选提案

> 2026-10-29 主线集成更新：用户批准保留现有 typed UI、资源创建及蓝图第四版能力，
> 在此基础上补齐 D1。Full 首片限制仅用于合法 None 后的 Full 路径；当前实现和验证状态
> 以[集成记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/domain-full-d1-main-integration.md)为准。下文原阶段状态保留，不回写历史通过。

> 状态：**Accepted / G0 合同已批准，D1 实现与验收 NOT RUN**，2026-10-29。
> 当前事实基线 `3908fa3e7dbf1363e03ef37c32a7f6b1d8339931`（`codex/large-document-p1`）。
> 用户已具体批准本提案与实施计划；版本、nonce、Full 路由和首片范围按
> [ADR-0051](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0051-bounded-domain-full-candidates.md)及下文 G0 精确冻结。
> 当前源码/正式 registry 仍是变更前事实；本稿不把批准的 VERSION 3 或新 producer 写成已交付。

## 1. 目标、范围与决策边界

在默认 Reference 项目中，为尚无 typed delta 的已登记操作提供有界完整领域候选，复用
Project Command、原完整 Adapter/reducer、Full Image、历史、WAL、保存与恢复。已交付的
Blueprint 节点、连线和受限属性仍走原增量 producer，不切换成全文编辑。

第一包 D1 为共享 DomainFull 基础与 UI Builtin 树、文本及真实父边布局的 CLI/无窗口闭环；
第二包为无外部资源 Scene 的普通创建、实体层级与 TRS。Prefab 和 Blueprint fragment
分别后置审阅。完整模型保持现状：不建立简化 UI 树、精简 Scene JSON 或第二套正文权威。

不在本提案开放跨资产/Library/Shared/exact-pin 拓扑、增加 owner/History/CAS 配额、
P4 生产页或容量、P5 实际删除、GUI/属性面板/渲染与 Preview 优化。
`normal_project_ready` 不能因新增 effect 或 descriptor 改为 true。

[输入与作品权威契约](architecture-contract.md)继续适用：GUI/Agent/CLI
共享 Command；连续交互仅更新 Draft，确认一次事务；Editor 不另建历史或持久化入口。
[实施拆分](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/r4d-full-candidate-plan.md)明确可先行的只读工作和批准门。

2026-10-29后续[Effect消费者审计](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/r4d-effect-consumer-audit.md)已把
当前六变体的热接受、冷重放、双栈、Save proof、闭包计费和权限重算落到具体符号；
实施清单据此补齐选择性 match/let-else 路径。该审计只提供源码事实；本次新 wire/profile 的批准来自本轮 G0，动态门仍 NOT RUN。

## 2. 当前事实与缺口

| 当前源码事实 | 正式入口 | 本片需要补齐 |
| --- | --- | --- |
| 完整领域结果含 bytes、正反 SemanticDiff | [domain](../../project/src/domain.rs)、[transaction](../../project/src/transaction.rs) | 复用完整 reducer、文档/引用与关系验证，不另写简化语义 |
| Reference 正式接受/preview 要求 descriptor 和 typed prepare | reference_session（`../../project/src/reference_session.rs`）、reference_lifecycle（`../../project/src/reference_lifecycle.rs`） | 仅扩大 operations 不形成完整 fallback；prepare/preview/accept 同准入 |
| `Effect::Domain` 强制 delta；Full Image 已有 RawBody 与 semantic_digest | schema（`../../project/src/reference_format/schema.rs`）、runtime（`../../project/src/reference_format/runtime.rs`） | 新增明确的完整领域 effect；不把缺 delta 的旧 Domain 猜成 Full |
| UI 已有可覆盖无附件正文的 owning root | [UI Adapter](../../editor/ui/src/project_adapter.rs)、[owning_working](../../editor/ui/src/owning_working.rs) | 复用真实 LayoutDocument/root，补 canonical、profile 与持久 producer |
| Scene 无 Inline attachment 时 opener 返回 None | [Scene opener](../../editor/scene/src/blueprint_incremental.rs) | 补真实 full-only immutable root；不能自动加 Inline 附件绕过 |
| UI 局部创建、Scene reducer 仍用 SystemIdGenerator | [UI model](../../ui/src/model.rs)、[layout reducer](../../editor/ui/src/layout_adapter.rs)、[Scene reducer](../../editor/scene/src/project_adapter.rs) | 注入原 CID 绑定的确定性分配上下文，支持 cold 原因重算 |
| UI root 按 AssetId 确定，空 Scene 无局部随机身份，Prefab root/transform 按 AssetId 确定 | [UI factory](../../editor/ui/src/project_adapter.rs)、[Scene](../../three_d/src/document/scene.rs)、[Prefab](../../three_d/src/document/prefab.rs) | 复用工厂；局部节点/实体创建的身份合同另补 |

普通领域修改不能伪装成 `ResourceTopology`：该 effect 拥有资产库存、目录、Archive 等
拓扑规则。也不在 Domain.delta 中新增“全文替换 delta”，避免平行表示与旧 transition
恢复假设混用。当前 Full 存储表示可复用，不等于新增 effect 不改变 wire。

## 3. G0 已批准的持久字段与单基线

新增 sibling `Effect::DomainFull`，Serde tag 为 `domain_full`；下表是 G0 冻结的 wire 字段。
after 正文仅由 Image→RawBody 持有，不在 Effect 再嵌一份。所有字段 key 必填；allocation 是
Option 但 key 不得缺失，非创建写 null，创建写派生 CellId，不能由 Serde 缺省成 None。

| 旧 `Domain` / 现有状态 | 已批准 `DomainFull` | 约束 |
| --- | --- | --- |
| owner | owner | 同一真实 owning AssetId，不借此改资产种类或库存 |
| before / after | before / after | before 可为既有 Full/Delta 链端点；after 必须为 canonical Full |
| before_revision / after_revision | 同字段 | 真变化 checked +1；核端点 author revision，project commit revision 不倒退 |
| saved_image_at_creation | 同字段 | 保留创建时来源事实；不充当当前 SelectedSaved 或 physical Saved |
| source: Option<FrozenResourceSource> | source: FrozenResourceSource，必填 | 首包复用原完整 verifier；核原 header/cursor、完整 active/sparse Saved membership、owner exact before |
| codec: CodecIdentity | 同字段 | 核 domain/canonical codec/version/working schema/delta version，不信任自报匹配 |
| delta: ObjectRef | 无此字段 | 禁止缺 delta 的 Domain 作为 fallback；新变体没有 Delta 对象 |
| 无受控局部分配字段 | allocation: Option<CellId> | 仅会创建局部身份的原请求允许 Some；与 Core 派生值精确相等 |
| forward_diff / reverse_diff | 同字段 | 完整 ProjectChange 列表，核 exact raw bytes 与预期编码 |
| after Image representation | Full { body, semantic_digest } | RawBody digest 与 semantic_digest 一致，owner/codec/revision 和逻辑 ImageID 重算 |

运行中沿 `ProjectChangeSet::from_domain_edit` 及既有正文/依赖操作安装候选。首 profile
要求非 owning Catalog/Settings/Folders/Archive、资产库存和依赖拓扑不变；严格核实际
operation 及前后状态，不接受 Adapter 随意返回的 ProjectState。logical change/image ID
复用原 `derive_change/derive_image` 的 project、原 command、author_binding、owner、before
绑定，不改用资源拓扑的 resource-image 分配规则。

新单基线冻结为 **VERSION 3**：`project/src/reference_format/schema.rs::VERSION` 与
`db::PROJECT_FORMAT_VERSION` 计划改为 3，Reference Envelope、ObjectRef、Head 及 db
ProjectBootstrap/ProjectManifest 均只接受新基线 3。format 字符串和 22 Role 保留；不新增 Role。
RawBody 原始正文没有额外信封，其 ObjectRef 跟随 reference version 3；领域 canonical codec、
working schema、delta version、Catalog 内部领域版本、API/IDB 版本不一律改成 3。

ProjectManifest 的 `format_version=3` 且 `required_capabilities=None`；现 helper 只新增
`(3,None)` 合法、`(3,Some(_))` 拒绝。历史 capability envelope v2 的常量、工具或 helper 可暂存，
但不重赋其语义，不作为新 Reference dispatch、兼容读取或迁移入口；旧 1/2 bootstrap 在安装前拒绝。
当前正式 registry 还未更新，D1 实现时与所有读写消费者、严格拒绝和绑定同候选同步。

沿[ADR-0035](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0035-single-project-format-baseline.md)，不读/迁移旧项目、不造双 writer、
旧客户端能力握手或旧 writer 拒绝演练门。这里的“拒绝”指新 reader/writer 对未知、旧、缺失/重复字段、
role/version/codec 的安装前严格拒绝，不对旧应用追加承诺。旧材料保持原字节，不覆盖、删除、
重建成空工程；验证使用独立新建 VERSION 3 项目。

## 4. G0 已批准路由、完整 root 与确定性身份

在原 Adapter 增加默认关闭的精确 Full-action 准入与有界准备接缝；具体 Rust 签名由 Core/UI
接口冻结记录，必须保持本节语义。Full opt-in 默认 false、费用 upper 默认 None，不能默认接完整回退。
有效能力须知道每个 operation 的 producer 路径，不能凭 descriptor.operations 通配放开。
优先走已支持 typed delta；只有原请求被 full hook 明确承认且 typed prepare 不适用/返回
None 时才走完整准备；请求被 typed 明确判不适用也必须经过同一合法准入，而非错误回退。
typed 的身份、参数、冲突或预算错误不得被 fallback 吞掉；Full upper 缺失在原 reducer/分配前拒绝。
preview、Checked prepare 与 accept 使用相同限制；正式 apply 安装同一密封候选。
Core 从现 transaction 抽窄私有候选构造接缝，使用原 `derive_change` 的固定ID，避免重进
重复 typed/no-op 路由或随机 ChangeID 分配；canonical 后同 owning root 形成完整
SetWorkingCopy/原 `ProjectChangeSet::from_domain_edit`。复用原校验与完整模型，不再写一套 validator。


原 Adapter 新增 `validate_persistent_action(asset, &dyn WorkingState, revision, request)`
进程内接缝，默认 Ok；仅 Reference prepare/preview/cold 在 typed/Full 分派前调用同一准入。
UI override 核完整 Builtin 首 profile、完整 Ref/revision 与 property_set 仅 text/name/visible，
不因 descriptor 的同名 operation 放开 attribute.*。不改变全局 supports_incremental_action，
保留原非 Reference/P1 路径；typed Err 仍不可 fallback。
准入需要的遍历、编码或扩张也须先按借用原 root/request 的 upper 在原预算预收，不能把
全树/profile扫描放进“纯准入”逃费；缺upper或超限在执行前拒绝。具体Rust签名非wire。

UI 继续使用 UiOwningWorking；完整候选 canonical 后重新打开同种 root，包含所有已接受
overlay，不退回旧 canonical baseline。Scene 新 root 应持有完整校验的 SceneDocument
或 canonical body、保守 encoded bound 与完整 referenced_assets；确定编码不分配身份。
root 仍由 ProjectDocumentBytes/working copy 唯一拥有，不是另一个作者仓库。

Scene 仅在 D2 登记真实 working schema 与封闭的 delta contract version，D1 不开放任何
Scene delta；prepare_action 返回 None，transition 拒绝所有未登记载荷。“有完整 root、
空 delta 语言”的方向已批准，具体 Scene schema/实现门在 D2 冻结；禁止假 delta、空 schema 或零版本绕过。
若改为拆开 descriptor 的 canonical/root/delta 轴，属于更大 API/格式调整，另案审阅。

Core 继续用 `ProjectDomainActionContext.allocated_identity` 传受控 nonce；只有原可信 Adapter
的 `requires_local_identity_allocation(request)` 承认创建才给 Some，否则必须 None。
nonce 的精确字节合同如下，客户端不能传入/选择 nonce，也不能用 JSON/Display 字符串替代：

```text
SHA256(b"cell.project.domain-full-allocation.v1\0"
       || project.UUID[16] || original_command_id.UUID[16]
       || author_binding.digest[32] || owner.UUID[16] || before_image.UUID[16])
raw = digest[0..16]
raw[6] = (raw[6] & 0x0f) | 0x80
raw[8] = (raw[8] & 0x3f) | 0x80
nonce = CellId::from_bytes(raw)
```

UUID 使用 `CellId::as_bytes/to_bytes` 的网络字节顺序，binding 使用 `BlobId::as_bytes`。
不走 `as_u128` 端序、不拼 typed ID 前缀或十六进制。原 `derive_image/derive_change` 仍是
project namespace 下的 UUIDv5 和现 `reference-image/1/...`、`reference-change/1/...` 文本域；
它们不是 SHA-256，也不因外层 VERSION 3 改 `/1` 身份合同。

Core/UI 共用 `derive_domain_local_identity` 的受信语义键派生：

```text
SHA256(b"cell.project.domain-full-local-id.v1\0"
       || nonce.UUID[16] || key_utf8_length.u32BE || key.UTF8 || ordinal.u64BE)
```

同样取前16字节并设上述 UUIDv8/RFC variant 位，再构造 CellId。key 由受信领域实现选择，
是有限 ASCII 语义键，非外部 action 参数；长度非零且可无损编码 u32，ordinal 为稳定 u64。
D1 仅 `ui.widget_create` 要求 nonce Some：主节点 key=`ui/widget/node`、ordinal=0；
若正式 registry 的 Single child policy 要求默认 AnchorPanel，则其 key=`ui/widget/default-content`、
ordinal=0；均转为真实 UiNodeId。没有默认内容就不分配该第二 ID。创建前核存量及彼此碰撞，
必须 `new_with_id`/等价受控构造，不先随机 `new` 再重写。其余 D1 操作 allocation=null。
初始 UI root 仍由 AssetId 和现 `ui/document/root` 工厂确定，不使用本 nonce。

prepare 计算一次；让出、history admission、投影、维护和确认保留原 nonce/request/body。
Undo/Redo 移动原 entry 并恢复原端点，不重跑创建工厂。cold 用原 source/request/context/
nonce 纯重算，逐字节核 canonical after 与双向 Diff，不另发 Command。Undo 后新 CID
创建必须产生新 ID；旧 CID 即使详情过期也不可再执行。普通 CreateAsset 的 owner 复用
现 CID 分配，初始领域局部身份只由 AssetId 决定；现 UI/空 Scene 工厂可复用。

## 5. 首个 UI profile 与后续领域

UI 首片仅 `Custom("ui")`、全 Builtin、无 ResourceInstance/public_slots/plot_curves/
attachment/资源 binding 或其它外部依赖。完整正文或请求不符即拒绝；不得先删字段/引用
再使其满足 profile。真实类型是 `ChildLink { public_slot, child, slot: StoredSlot }`，没有
单独持久 `ChildLinkSlot` 类型。布局写父边 slot，root 尺寸来自宿主；不加 node.position/size
或 attribute.width 旁路。[UI 模型](../../ui/src/model.rs)及[Slot](../../ui/src/slot.rs)不改版。

D1 开放普通 CreateAsset(UI)、widget_create/delete/reorder/reparent、layout_set，以及严格
text/name/visible 的单 property_set。创建包含正式必需默认内容面板；删除包含全子树和父边；
reparent 保留原 preserve/reset/explicit 和循环、父 child policy 校验；布局沿原 typed
StoredSlot 的 Overlay/Anchor/Linear/Grid/Dock/Wrap/Content 规则。properties_set 在本 D1 后置，不能扩成任意 attribute/source/binding。replace_content、
clone/duplicate/paste 在多 ID 分配/fragment 映射专门覆盖前关闭。新 born 无伪 Saved revision，
首次 Document save 仍 requires_SaveAll；copy/delete/restore 不因 descriptor 出现自动开放。

D2 Scene 次片仅真实无附件、无 prefab_source、无资源 AssetRef 的 SceneDocument；保留
entities/roots/components、Transform、main_camera/main_audio_listener 等完整字段。
拟开放普通 CreateAsset(Scene)、entity_create/delete/rename/active_set/reparent/reorder 和
完整 transform_set。entity+Transform 一事务确定分配，保原 TRS 单位/四元数/缩放与校验。
Camera/无资源灯光另列 kind allowlist 后再开；不通配 component_add 引出 Mesh/Audio/
Effect/Animator。Prefab 的单 root、不可删 root 与宿主路径另验，不与 Scene 自动共开。

Blueprint fragment 后续须使用正式 parser/schema、输入/work 预算、完整 Node/Pin/edge/
handler/local ID 映射和真实资源引用验证，一次 paste 一条历史；不删 imports/改 Inline
来绕过 profile，现 typed node/wire/property 保持原路。

## 6. 接受前预算、完整 Diff 与 no-op

原 `Budget::reference_preparation()` 仅一份总作业；semantic 使用原 Cold 池划出的 Hot
allowance，History 使用原剩余额度。超 Hot 不换 Cold、不重开额度池、不扩原 History
64 MiB/1000、owner 或 CAS 上限；拿不到 upper 在接受前拒绝，旧确认状态保持。

先核 request/source encoded upper、bytes/depth/lexical items/重复 key、节点/文本/扩张
上界，再预留 materialize、完整 AST、前后 snapshot、encode/canonical Vec、双 Diff、root、
Arc/树索引等实际临时峰值；len/capacity 分别核，Arc 共享不授予 CAS 存在或验证信用。
受控 native producer 不是任意 Adapter allocator 沙箱。同步完整计算的取消粒度也应如实记录。

| 预算来源 | 当前领域上限 / G0 批准参数 | 批准边界 |
| --- | --- | --- |
| UI 完整作者模型 | 现 8 MiB 正文、10k 节点、depth 128、4 MiB 文本、每节点128属性 | 现领域拒绝上限，不是新 Reference profile 已交付证明，也不等于逐次预收最大值 |
| UI Full paired Diff | 合计 1 MiB | **G0 已批准**；D1 实现/实测 NOT RUN，完整大子树超限拒绝，不能截断 |
| Scene 首 Reference profile | canonical≤1 MiB、实体≤1024、组件≤4096、depth≤128、request≤64 KiB、双 Diff 合计≤1 MiB | **G0 参数已批准，D1 不启用**；具体 root/schema/producer 在 D2，当前代码不冒称具备该准入门 |
| Scene fragment / runtime | fragment 输入/实体/输出与 runtime projection 各有自己的预算 | 不能移作普通作者额度，也不能照抄 Blueprint 额度 |

合法正文仍可能因原 Hot/History 准备额度拒绝；本文不承诺最大领域规模均可编辑，也不声称
常数热路径、P4 分页、零全文编码或 RSS 改善。数值不接受时先审预算政策，不暗中扩池。

Diff 复用现 `diff_complete_snapshots`，不能来自公开分页 Query/可见节点/Inspector。
D1 必须独立证明完整 snapshot/精确字段见证覆盖所有 canonical 持久变化：SemanticValue::Number
的 f64 PartialEq 会折叠 ±0，StoredSlot 的浮点位、显式默认/省略与 ChildLink 次序不能丢。
canonical 字节已变化而双 Diff 为空时拒绝该候选，不当作真修改放行或伪 no-op；需要时在
领域 snapshot/Diff 补精确持久字段见证，不修改全局 semantics 相等规则。
UI 已选最小见证为每父一次只读 `ui.child_links_canonical: Text`，值是原真实 children 的
`serde_json::to_string`，保 ±0/Slot字段/顺序；与原 snapshot 共同做完整字段覆盖。
这是公开 Query 增一个只读属性的明确语义 API 变化，不是新持久信封，不复制整正文到每个节点；
见证生成、转义及 Diff 编码容量计入同一费用上界，独立 oracle 仍须证明真实字段覆盖。
核完整 ProjectChange、源/目标 revision 和 exact raw 编码，保浮点位、文本、有序 ChildLink
及显式/缺省语义；snapshot 若不能完整表达持久变化，先补 snapshot。no-op 仅在完整权限/
Ref/revision、reducer、正文/引用验证后，字节相同、双 Diff 空、依赖/domain 不变、关系
Complete 且显式 opt-in 时走原 ResultOnly，无 entry/image/revision/cursor。首片可仅继承
UI property 的 opt-in；layout/reorder/TRS 不自动享有零历史，最大 revision 同值边界需专验。

## 7. 保存、冷恢复、权限与对象生存期

Save freeze N 固定原 author/image/revision/request/policy/scope；immutable revision.content
必须对应 N 的精确 canonical 字节。tail M 保留原 entry/nonce/after，Checkpoint 插入或
重放不能重写它们；原 cause 的 SourceSaved 与当前 SelectedSaved 可不同。cause 按原
source 重算，dirty 按当前 selection 重算。Checkpoint/Preserve、UndoSave/RedoSave、
Document/Settings/SaveAll 沿现选择模型；logical Saved、physical Published 与当前 Image
独立，跨 Save Undo 不回滚 Catalog revisions/updated_at 等单调事实。

cold 从严格 Envelope 和 Full bytes 打开同领域 root，用原 cause 复算 after/双 Diff，并核
Undo/Redo entry 身份、顺序和同一不变量。latest save proof 即使无 uncovered WAL 也要核
N→tail→M 的真实材料。缺块、假 codec/owner/source/nonce、canonical/Diff 不同、revision
不连续、未知 role/schema/version 或超预算在安装前整项拒绝，不清历史或安装部分状态。

完整 prepare 沿原 owned task/StorageHost/OperationContext，在 Native 锁/借用外驱动；
不在同步 Core block_on，不另开 writable Session。任务取出、返回、Checked apply 均核原
principal/request、scope、read-only、PR/cursor、physical Head/live source、policy/epoch/
pending lane；缓存和 worker 初始 grant 不替代当前权限。接受前取消丢弃未装候选，不清已
消费额度；接受后取消观察者不抹作者/WAL。迟到 Applied 按原 CID 消费，Unknown 保原
flight/source/final/plan/fence 做 reconciliation，不换 CID 重发。详情退休不退休 CID 终态，
fact 容量满继续背压。

新增实际强边为 before/after/creation Saved Image 谱系、双 Diff、entry origin.request、
after→RawBody，以及原 source verifier 确实读取的 header/metadata/member/value/witness
验证材料；精确 Saved 额外按 immutable revision.content 保活。witness membership 不等于
把无关 owner 全正文强展开，浅承诺也不降级其它用途的强边。首包若 verifier hydrate
Archive，照实保留/计费；窄 witness 改造另审。

同片枚举所有 Effect 消费者：runtime/stage、change_set/authorization、load、history_ledger、
save_replay/selection/latest proof、closure/declared、WAL/transport 及有效能力。维持
A−C⊆D、C∪A∪D 与完整 ObjectRef 身份核验；logical ImageID 不代替 exact ImageRef。
prepared/pending/projection/SaveFlight/Unknown/原 plan 是真实 holder，未写 journal 不等于 orphan。

按[对象生存合同](../history/project-object-liveness-contract.md)及[P5-A 工具](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/p5-typed-retention-preparation.md)
同步审核 `Role` 闭集和所有 effect variant/边；DomainFull 复用现 Effect/Image/RawBody
角色，不凭空增加 Role。现 closed Role 枚举、格式登记、P5 source-binding/inventory/checker
均需逐项复核；未知 variant/role 不能默认叶子，不能只刷 hash 让门转绿。P5 根覆盖仍 BLOCKED、
deletion_authorized=false；本片不接 remove、sweep、quarantine 或删除授权。

## 8. G0 状态、D1 风险与退出

G0 已批准本节列明的 DomainFull 字段、VERSION 3 单基线、精确 nonce/local ID、默认关闭
Full 路由、UI D1 profile 及后续 Scene 参数。具体入口与实现签名冻结后由 Core/UI 分工推进，
但尚无本新能力的编译、测试、Native/IDB/CLI、保存冷恢复或 GUI/视觉通过。
Scene/Prefab/fragment 本 D1 不启用；Scene root/schema 在 D2，Prefab/fragment 各自合同与
producer 继续分片，不能以 G0 或 D1 继承为已完成。改 CodecIdentity 轴/source witness 或
资源拓扑、预算政策仍须先列新范围，不能夹入本包。

主要硬门：新 effect 全消费者闭合；nonce/local ID/cold cause 精确复算；原池接受前 upper；
UI canonical 与全双 Diff 的持久完备性（含 ±0）；N/M、Preserve/UndoSave 与精确 Saved；
当前权限/取消/Unknown/原 CID。超限或缺 upper 稳定拒绝，保留已确认修改，不截断 Diff、
不清历史、不开第二 writer。执行和状态见[实施计划](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/r4d-full-candidate-plan.md)。


## 封闭内置 UI 的成功证明

同一次 Cold 作业仍完整读取并 hash 所有材料、执行当前权限与版本校验、独立验证
frozen 状态，以及逐条重放原 Full reducer 和核对完整双 Diff。Root 复用不是通用的
“相同 hash 就跳过 opener”许可；可变 Adapter、未知 profile 和当前输入／规则的
语义拒绝保持原完整算法。

仅对已经明确审计为固定纯作者规则的内置 UI 闭集，允许发行进程内、不可伪造且不
持久化的完整成功证明。证明必须在完整 Adapter opener、Root 构造和 canonical
全字节比较成功后产生，绑定完整输入、owner、codec、预算与全部规则输入；派生
作者根清除，任一不匹配或未知条件回到当前完整校验。它表示语义可建性，不重演
被省掉的临时 Widget UUID、分配失败或清理副作用，不扩大任何预算或权限。

完整闭集、发行／失效、费用与否证门见
[限定 UI opener 计划](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/r4d-full-candidate-plan.md#7-封闭-ui-opener-的进程内成功证明)。
这不是 GC Root 完成、删除许可或其它领域的默认证明能力。
