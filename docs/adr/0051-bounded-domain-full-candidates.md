# ADR-0051：有界完整领域候选与单一 Reference v3 基线

> **历史格式决策。** Reference v3 已被后续格式取代；本 ADR 保留 DomainFull 批准范围和集成证据，
> 不作为现行项目格式或能力表。现行入口见[格式基线](../architecture/format-baseline.md)。
>
> 集成说明：本决策来自 WIP 分支原 ADR-0049，重新编号以保留主目录已有的注释编辑决策身份。
> 本轮获用户批准保留主线 typed UI 与蓝图第四版能力；Full 限制仅约束合法 None 后的 Full 路径。
> 实施与独立验收以 [D1 主线集成记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/domain-full-d1-main-integration.md) 为准。

- 状态：Accepted，用户于 2026-10-29 具体批准提案与实施计划；本次收口 G0 合同。
- 源码基线：`3908fa3e7dbf1363e03ef37c32a7f6b1d8339931`，`codex/large-document-p1`。
- D1：共享 DomainFull Core 与受限 UI Builtin producer；实现／动态验收均 NOT RUN。
- 具体映射见[批准提案](../architecture/r4d-bounded-full-candidates-proposal.md)、
  [实施计划](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/r4d-full-candidate-plan.md)与[进展](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/large-document-p4-p6-progress.md#16-r4d-domainfull-g0-合同已批准)。

## 决策与当前事实

Reference 的 typed delta、Project Command／Session、完整 Diff、History、Save tail、原 CID、
预算和恢复权威保留。对尚无 typed producer 的精确已登记请求，增加默认关闭的有界 Full
准备接缝，复用原完整领域 reducer；不另建正文、保存／历史或简化 UI／Scene 模型。
本 ADR 批准的是后续变更合同，当前源码／正式格式登记不会因文档落盘自动成为新版。

## 新持久 effect 与格式基线

新增 sibling `Effect::DomainFull`，Serde tag `domain_full`。字段 key 均必填：
`owner`、`before`、`after`、`before_revision`、`after_revision`、`saved_image_at_creation`、
`source: FrozenResourceSource`、`codec: CodecIdentity`、`allocation: Option<CellId>`、
`forward_diff`、`reverse_diff`。Option key 也必须存在（None 编码 null），严格 presence 校验
不能让缺失 allocation 自动成为 None。Some iff 原受信请求需要局部身份；source 不可缺省。
没有 delta 字段/对象；不能把缺 delta 的旧 Domain 猜成 Full。after 为 canonical Full
Image→RawBody，Effect 不嵌正文；before 可为原 Full/Delta 端点，owner/codec/revision/来源、
logical ImageID 和完整双向 ProjectChange 均精确重算。

单一新基线为 **VERSION 3**：Reference schema.VERSION、Envelope、ObjectRef、Head，
以及 db.PROJECT_FORMAT_VERSION、ProjectBootstrap、ProjectManifest 的基线均为3。
`format` 身份和 **22 Role／21 typed** 统计口径保持，不新增 Role。RawBody 原文没有新信封，
其 ObjectRef 跟随3；领域正文 codec/working schema/delta version、Catalog内部格式、API、
IDB版本和逻辑 ID 派生域不一律改成3。

新 Manifest 只接受 format_version3、required_capabilities=None；capability helper新增
(3,None)合法、(3,Some)拒绝。历史 capability envelope2 的 helper/常量/工具可留作历史未接路径，
不重赋旧v2语义、不成为新Reference dispatch/迁移；旧1/2 bootstrap在安装前拒绝。
沿[ADR-0035](0035-single-project-format-baseline.md)不读／迁移旧项目、不加旧writer握手、
兼容decoder或旧应用拒绝验收门。旧材料保留原字节，不覆盖或创建空替代项目；验收只用独立新项目。
新reader/writer仍需严格拒绝旧/未知版本、role/codec、缺失/重复/未知字段，registry/检查器绑定与
全部实际消费者在D1同候选审阅同步，不能只改常量或刷新hash。

## Full 路由、根与费用

`supports_full_action` 默认 false；`full_action_upper_bound` 默认无上界（Ok(None)），上界类型/
具体Rust签名由Core/UI按同一费用模型冻结。已适用 typed 先 prepare；只有合法不适用/返回None，
且精确 Full hook 承认该请求并提供可兑现 upper 才走原 `apply_action_with_context`。
参数、身份、冲突、权限或预算 Err 不能被 fallback 吞掉。preview／Checked prepare／accept
同准入、同冻结候选；不新增平行Full reducer。Core仅从原transaction抽窄私有构造接缝，
用原derive_change固定ID，跳过重复typed/no-op或随机ChangeID分配；canonical后同owning
root经完整SetWorkingCopy/from_domain_edit，原完整校验和领域模型不减。


原 Adapter 新增 `validate_persistent_action(asset, &dyn WorkingState, revision, request)`
进程内接缝，默认 Ok；仅 Reference prepare/preview/cold 在 typed/Full 分派前调用同一准入。
UI override 核完整 Builtin 首 profile、完整 Ref/revision 与 property_set 仅 text/name/visible，
不因 descriptor 的同名 operation 放开 attribute.*。不改变全局 supports_incremental_action，
保留原非 Reference/P1 路径；typed Err 仍不可 fallback。
准入需要的遍历、编码或扩张也须先按借用原 root/request 的 upper 在原预算预收，不能把
全树/profile扫描放进“纯准入”逃费；缺upper或超限在执行前拒绝。具体Rust签名非wire。

UI 重开真实 UiOwningWorking，保留所有已接受 overlay 与完整 LayoutDocument。费用使用原
reference_preparation总池、原Cold划出的Hot和History剩余额度，不换池／重开额度／提高配额；
source/request、物化、AST、双快照、canonical Vec、完整双Diff、root/Arc/索引及临时峰值在
接受前预留，无upper或超限拒绝，保留已确认状态。Full不宣称常数热路径、分页或RSS改善。

## 精确 nonce 与局部 ID

nonce输入依次拼接，域包含末尾NUL，字段没有字符串前缀或分隔符替代：

```text
digest = SHA256(b"cell.project.domain-full-allocation.v1\0"
                || project.UUID[16] || original_CID.UUID[16]
                || author_binding.digest[32] || owner.UUID[16] || before_ImageID.UUID[16])
raw = digest[0..16]
raw[6] = (raw[6] & 0x0f) | 0x80
raw[8] = (raw[8] & 0x3f) | 0x80
nonce = CellId::from_bytes(raw)
```

UUID取CellId::as_bytes/to_bytes网络字节序，binding取BlobId::as_bytes；不用Display、typed前缀、
hex或as_u128端序。原derive_image/derive_change仍用project namespace UUIDv5与原
reference-image/1、reference-change/1文本域，不声称其现实现是SHA256。

Core/UI共用公开受信helper `derive_domain_local_identity<T: TypedCellId>(nonce, key, ordinal)`，
返回Result，精确算法：

```text
digest = SHA256(b"cell.project.domain-full-local-id.v1\0"
                || nonce.UUID[16] || key_utf8_length.u32BE || key.UTF8 || ordinal.u64BE)
```

同取前16并设上述UUIDv8/RFCvariant，再转换类型化ID。key为受信Adapter选择的有限非空ASCII
语义键、长度可编码u32，ordinal稳定u64；客户端不能从semantic参数选key/nonce。
D1 widget_create仅分配主UiNodeId（key=`ui/widget/node`,ordinal=0）及正式Single policy要求时
默认AnchorPanel UiNodeId（key=`ui/widget/default-content`,ordinal=0）。两ID在构造前注入并核
存量/相互碰撞，不先随机后重写。仅widget_create allocation Some，其余D1 action=null；
初始UI root沿AssetId和原ui/document/root工厂，无本nonce。
prepare/yield/maintenance保留原nonce/request/body；cold原cause复算，Undo/Redo移动原entry
恢复原身份，新CID不得复用退休身份，结果详情退休也不允许旧CID重新执行。

## D1 UI 与后续领域

D1只支持Custom(ui)、全Builtin、无ResourceInstance/public_slots/plot_curves/attachment/
资源binding等外部依赖。普通CreateAsset(UI)、widget_create/delete/reorder/reparent、layout_set，
property_set仅text/name/visible；properties_set、replace_content、clone/duplicate/paste后置。
布局继续写真实ChildLink.slot:StoredSlot，保留完整Overlay/Anchor/Linear/Grid/Dock/Wrap/Content
语义，不加node.position/size或attribute.width旁路。初始born无伪Saved，首次保存保原SaveAll规则。

UI正文原8MiB、10k节点、depth128、文本4MiB、每节点128属性上限不扩；Full正反Diff合计
**1MiB已批准**，仍受原作业池更紧门约束。Scene参数canonical1MiB/实体1024/组件4096/
depth128/request64KiB/双Diff1MiB已批准，但D1不开Scene／Prefab／fragment；具体Scene root/
schema/空delta语言在D2，Prefab/fragment分别后片。normal_project_ready仍false，owner配额不变。

## 全 Diff、消费者与退出门

独立oracle必须证明每项canonical持久变化完整体现在全双Diff，不能拿分页Query或可见节点
作权威比较。SemanticValue::Number的f64 PartialEq会折叠±0；StoredSlot浮点位、显式默认/
省略、ChildLink次序要以完整snapshot或领域精确持久字段见证覆盖。canonical变而双Diff空时
拒绝候选，不作为真修改或伪no-op放行；不改全局semantics相等规则。
UI采用每父一次只读ui.child_links_canonical Text见证（真实children的serde_json::to_string），
保完整Slot字段/顺序与±0，独立oracle核全字段覆盖。公开Query增加该只读属性是明确语义API
变化，不新增持久wire/全文副本；见证生成/转义/Diff编码纳入原upper。

no-op仅原正文精确相等、双空Diff、domain/依赖不变、Complete关系验证与显式opt-in后走原
ResultOnly；真变化checked revision。stage/runtime/change_set权限、load双栈/WAL末尾、
state旧形状白名单、history/ledger、save_replay/selection/latest proof、closure/declared、
transport/能力与原预算全部同包覆盖；不能以编译过或新match穷尽代替实际保存冷恢复。

D1仍需Native真实文件、真实ChromeIDB、实际CLI、两次真实CP、N/tailM、Checkpoint/
Preserve/UndoSave、损坏拒绝、取消/迟到Applied/Unknown/原CID和完整历史/精确Saved门。
G0不将这些标通过；GUI／属性刷新／渲染后置，Preview暂停，P4容量与P5删除不开放。
