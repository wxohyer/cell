# G1 通用作者费用与公共字段：实施合同

状态：2026-11-01 G1a/G1b 已完成限定 Native 交付门，含真实未预置 SDK、通用公共字段、原预算回归、实际 GUI／guest 运行、保存及新 OS PID 冷开。证据见[阶段验收](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-storage-g1-2026-11-01/README.md)。设计基线为`1160f2608e2222b73179ef1099caefb5ddb46eef` / file-storage加当时未提交Pin身份候选；历史专项收据保留。该结论不关闭后续结构局部化、S2、S3、S4或600／700长历史门。

必须遵守当前AGENTS、[存储与具体类型解耦契约](storage-type-independence-contract.md)及[输入、命令与作品权威契约](editor-interaction-command-contract.md)。r6b 的 allocator/正确性收据不证明该新契约合规；不能再把 Float/FormatText、54 个 Host、org.cell.plot 或某个函数名作为存储费用成立前提。

本文补充[700节点总体设计](blueprint-storage-700-design.md)，并遵守
[内存权威与可靠恢复契约](project-memory-persistence-contract.md)。2026-11-01修订后的
[实施计划](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/blueprint-storage-700-implementation-plan.md)按输入门推进：
G1b稳定后接续S2公共字段回显；G2–G4继续结构局部化；S3-P可提前审查和验证发布协议，
S3-D在通用记录与提交合同稳定后实现页/恢复。实施证据进入[阶段记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/blueprint-storage-700-progress.md)。

## 0. 本次选定的最小路线

真实Reference SDK验收已推翻“资源图导入当前可用”的只读假设：正式begin_import仍走旧HEAD，
Reference producer、依赖、多role及包工作根尚未闭合。按[通用Reference资源导入设计](reference-resource-import-design.md)
补齐这一G1前置，并将Reference统一当前基线改为v4；不加v3 reader或迁移。此项是通用
资源图模型扩展，不是为某个SDK库设特例。下文“G1不机械升版”指Blueprint正文/差量及Diff
仍各自保持当前版本，不能据此跳过本次必要的Reference格式调整。

保留 ProjectSession、原 Command、原 PrepareContext、原 Working owning root 及原迟到 Applied 消费流程。新增的 MutationPlan 只是一次已预付 prepare 内的局部计算结果，不是新的会话、作者副本、持久 token 或另一个命令入口。

G1 分成两个连续输入门，由同一 BP coder 顺序实施；G1a/G1b 均不能遗留新 WIP 固定业务费用的 active 接线。G1a 替换费用输入和定义接口，G1b 打通公共字段局部路径与真实 SDK 对照。未完成两门前不称 G1 可合入。

- **G1a：实际记录、实际目录、全部 TypeSource 的费用输入。** 消除固定 Host/Plot/Float 样本作为计费前提；保留既有合法操作及其资源上限，不改配额。
- **G1b：公共 title/enabled/move 一致的局部算法。** 内置和真实 SDK LibraryCall 共用原 NodeDelta / Move / Diff2 表达，按真实目标记录和影响行计价，不因节点名选择低费用路径。普通标量属性的描述接口一并统一，但复合 override 的专项操作矩阵可另列后续门，不能冒称已验。

G1 不机械升级格式：Program canonical1、working2、NodeDelta1、NodeInsert2、WireDelta1、PropertyTopology1、SemanticDiff2、descriptor6 维持当前候选协议，除非实现证明某个通用结构确实无法表达。G1 不引入 G2 的新批次格式。

G1 后仍有明确的既有缺口：Reference 内 library_call_create 未登记 producer；完整 PropertyTopology / NodeDelete 仍是明确有界的旧全图路径。后续G2–G4必须把这些结构编辑改成局部通用变更，才能关闭存储全链契约与600–700总目标。G1不能再增加业务特判，也不把旧全图路径伪装成通用局部优化。

## 1. 不变的两阶段预算生命周期

```text
原 Project Command + 原 expected cursor/revision
  → Core 先支付 request 输入扫描
  → typed_action_upper_bound：只查现 root 的派生 metrics、可信定义/字段描述和请求
  → Core 以原 work/stage/resident 上限锁定 A
  → prepare_action_with_context：此时才计算和分配 MutationPlan
  → 同一 prepare 内消费 plan，生成现 codec 的 delta、正反 Diff、临时 no-op proof
  → Core reserve_transition
  → 原 persistent validator + Working.transition + 原 cause/endpoint 校验
  → ProjectSession 原确认/发布/UndoRedo/Save；late Applied 必须照旧消费
```

### 预检允许做什么

- 借用完整目标 Ref、源 revision、当前记录/定义 lookup；读取已有数字统计及 Vec.len。
- 对 Core 已预付的请求输入作有界 visitor；不得先解码并分配一个候选 Definition、全图、快照或计划。
- 从可信字段/签名描述计算结构上界；不是相信请求中的 after.pins、客户端自报变更量或 provider 裸 bool。
- 具体数字可能不同，但算法只按操作类别、实际值/容器形状、签名组成和真实引用闭包选择。

### prepare 内的计划

建议 crate-private 形状（最终命名可按仓库习惯）：

```rust
struct MutationPlan {
    source: MutationSource, // asset + definition/graph + 原 author revision；非新 token
    changes: Vec<AuthorRecordChange>,
    effects: SemanticEffectSet,
    pin_birth: Option<PropertyPinBirth>,
}
```

`MutationSource` 来自现原上下文；fresh Pin 使用原 CID/cursor 派生。计划只在 prepare 调用栈内生存；不得放进新 Session、pending registry、第二份可写 Definition 或全局缓存。预检和 prepare 重新查同一不可变 root 的描述，不传一个预检时已分配的计划来“补收费”。

G1 的 AuthorRecordChange 只需现有 Title / Enabled / Presentation 的 typed 字段修改，编译回现 FieldDelta/Move；不要先设计支持所有未来记录的巨大公开 enum。G2 再扩展通用结构闭包。

计划必须重新核源身份/原值/权限和字段合同；其实际写集合不能超过预检合同。失败不能安装部分 root。no-op 对真实旧值精确判定，保留 ±0 和已批准 MAXrevision 行为；不能仅靠 Diff 空或 revision0。

## 2. 费用输入接口：没有业务名称

### 2.1 统一 ActualRecordMetrics

在现 `NodeIndexes.payloads` 内替换 `float_compact`，不用第二张 node map：

```rust
struct NodeRecordMetrics {
    native: u32,                 // 现 actual native 统计保留
    compact_bytes: NonZeroU32,   // 对所有合法 NodeData 构造；不是 Float Option
    projection: NodeProjectionMetrics,
}
```

NodeProjectionMetrics 只存实际语义投影的数字，例如 node row native/compact 上界、当前 Pin 数及结构计数。最终字段按 G1 所需最小集合确定，新增宽度必须用实际 sizeof/对齐更新 persistent map 布局与 Native/wasm断言。

- 统计从真正当前 NodeData 与其已验证定义/签名/字段描述构建，不从默认 Float 行复制一个模板。
- cold/open 在已有扫描预付之后构造；替换目标记录时在已锁定 A 内重算该目标统计；NodeInsert/Property/完整重建都使用同一工厂。
- title/enabled/move 不重新遍历其他节点或全部历史。允许按真实目标记录大小付费；大目标更贵的原因必须是实际数据，不是来源标签。
- `compact_count`、`JsonOwning` 等借用计数器可复用，但必须保留 accepted sequence/defaults、scalar 临时字符串等真实构造成本。不能先生成 JSON/完整 snapshot 再宣布它是预检。

### 2.2 字段合同属于领域规则，不来自 Widget

增加领域内的 `AuthorFieldContract` / `AuthorOperationShape`，由现作者定义与同一 reducer 生成；Inspector 以后消费该合同，不把现 UI `FieldSpec.value: String` 当权威。

```rust
struct AuthorFieldContract<'a> {
    field: AuthorFieldId,
    value_schema: &'a AuthorValueSchema,
    effect: FieldEffect,
    // 指向真实定义/声明及其经过验证的统计；无业务名白名单
}
enum FieldEffect {
    CommonTitle,
    CommonEnabled,
    Presentation,
    ValuePreservingSignature,
    SignatureChange,
    DefinitionChange,
}
```

CommonTitle / CommonEnabled 是 NodeData 公共字段语义，所有允许该公共操作的节点采用同一实现；FunctionEntry/Return 等由声明拥有的字段仍可因实际领域角色只读而拒绝，但该判断属于原语义准入，不能选择另一套存储预算。

**禁止实现** `if template == Float { cheap = true }` 后改名为 capability。通用 ValuePreservingSignature 必须由字段描述对签名依赖的实际约束证明，或执行计划对 Pin/依赖集合核验；不能由提供者自报免计量。外部 SDK 当前 LibraryCall 输入/参数覆盖的能力来自已验证 CallableSpec/AuthorValue schema。

### 2.3 签名上界与实际签名使用同一描述

删除预算中的 `property_fresh_bound` / `property_selector_bound` 对 FormatText、ArrayMake、Host 等字段/模板的手写数量表。不要只把同一费用 switch 搬到另一个 Adapter 文件。

最小替换是把 `blueprint_definition::node_signature` 的生成过程表达为可借用的 `PinLayout` / `SignatureRecipe`：

- fixed declared port slice；
- 输入/输出 declaration port slice；
- concat / conditional fragment；
- bounded repetition（count 来自已验证的字段值，key/label 生成规则属于定义）；
- exact referenced callable/interface/event/Host signature。

同一 recipe 提供 `shape_upper()`（只读预聚合 slice stats、长度和标量算术）与 `emit()`（在 prepare 已付费后生成 PinDefinition）。原 `node_signature(...) -> Vec<_>` 可成为这一个实现的 owning wrapper；不得保留另一套不同的 arity estimator。

FormatText 的 1..8、ArrayMake 的 count/max_items、库错误捕获端口、Host flow 端口等仍是合法领域语义，但它们由定义/签名 recipe 声明并参与实际求值；存储模块只收到 count、字符串/布局统计及依赖引用，不出现这些节点名。新增 SDK 函数只改变数据的输入/输出/参数/类型描述，不改预算算法。

全图 PropertyTopology 暂未局部化时，也消费这份真实最终 signature 上界；不能用全局16384 ports把所有合法小请求误拒来假装通用。

## 3. 实际 Host 目录与全部 TypeSource：G1a 必须替换

### 3.1 HostCatalogView / ActualCatalogMetrics

现 `BehaviorHost::host_operation_specs() -> Vec<_>` 在多层快照反复构造目录，连带第一次创建 nominal source，不能继续用固定54项兜底。

改为只读真实目录来源与计量接口：

```rust
trait HostCatalogSource {
    fn visit(&self, sink: &mut dyn HostCatalogVisitor) -> Result<(), DomainError>;
    fn identity(&self) -> CatalogIdentity;
}
struct ActualCatalogMetrics {
    // 实际operation/port/string/container/type-source数字；无固定业务数量
}
```

来源可以是已有 immutable owned catalog 的借用，也可以是内置声明的 borrowed provider。内置声明 provider 仍可枚举真实语义定义，但不能在预算前先构造整份 owning Vec 或首次 TypeSource Arc。Visitor 必须能在每次 append/copy前通过现opening preparation budget支付真实工作和分配；不得另开额度池。

`working_state_open_upper_bound` 是已有可逐步 reserve 的入口：先预付目录元数据访问，再测量实际目录；owning缓存/投影只在对应费用已经锁定后建立。默认内置 provider 若当前必须 `Vec`/`Arc` 才能表达，应窄改为 borrowed Spec/TypeSource 描述供 builder 消费，不能保留隐式初次 Plot OnceLock分配例外。

Working/Base只保留不可变目录 lease（若需要）和 actual metrics，绑定目录identity/schema/rules版本；它不是作者数据或权限来源。配置变化须显式重建/失效，不在暖请求中首次扫描全部目录。已有纯utility API可调用同一个内核，但正式Project读写/codec/保存恢复必须沿这条已预付来源；不能留一个默认无计量storage分支。

`host_operation_inventory` 改为消费这个目录view。其布局按实际每个Spec/port/string/nominal source统计，不再使用54/170/14478等golden作为生产前提。4份活跃/6次构造等控制流次数可以暂时保留，因为是当前算法次数，不是目录类型假设；golden改为多份未知目录数据与真实分配对照。

### 3.2 通用 TypeResolutionMetrics

删除 `nominal.rs/nominal_raw.rs` 中 org.cell.plot、固定namespace/version、唯一nominal port等前提。必须遍历实际目录中的所有不同 TypeSource，以完整来源和当前声明数据计费。

- 从真实 Host signature / author signature 取得 TypeSource；定义内类型和库类型用同一来源解析接口，仍保留各自合法性。
- 按实际 LibraryImportSourceKey / TypeSource 完整身份匹配，保留原来源、契约摘要、publication/package规则；不同来源不能按同名或同TypeId合并。
- 同一不可变库记录的 validate/type digest 可缓存数字结果或成功验证证据，key绑定该record内容身份、schema/rules与catalog身份。不能只按库名、裸hash或整个作者revision盲目复用；局部公共字段不应令未改库记录重新全量验证。
- 通用计量覆盖实际library validation、type/member/default访问、排序、owning JSON/JCS缓冲、hash以及缺来源失败。没有matching source时仍支付实际查找成本，不能猜签名。
- 冷raw predecode不能只导航某个库名。优先用schema visitor提取所有真实library record shape与来源标识，再与目录的来源集合匹配；不分配作者DTO或类型树来求费用。完整accepted map/sequence/defaults行为继续覆盖。
- source index只能引用真实作者记录/来源，属于可丢弃的派生查找统计；不存第二份LibrarySpec作者正文。若同一source多个候选，保留顺序/歧义/验证规则，不能为优化静默挑一个。

G1a结束时，任何生产预算文件都不再以 `plot_protocol::LIBRARY_ID/NAMESPACE/TYPE_DIGEST`、某个HostOperation variant或目录常数决定费用。Plot仅保留普通回归样本。

## 4. 公共字段局部执行：G1b

### Title

从同一current node record与已验证projection schema生成目标node row的前后像；不构造全图、所有Pin行、Host inventory或整个attachment record。输出沿现NodeDelta Title和Diff2 NodeUpdated/PropertyChanged真实行表达。保留完整Ref与元数据，不截断author comparison。

预检读取generic NodeRecordMetrics、当前field描述和request尺寸；post-prepare只刷新目标record/projection统计及已知persistent路径。不得再调用FloatTitleSource/FloatTitleProfile，也不以目标NodeData是否超过旧16KiB阈值触发全图fallback；按实际目标与实际delta/diff的原门判断。

### Enabled

复用已加入的通用NodeEnabledChanged：node与当前Pin states、公共属性及真实author witness按现语义完整记录；不复制不变outgoing关系。Pin数来自current root/actual signature，对任何节点一致。声明拥有的endpoint仍由语义规则验证。

### Move

继续原通用Move/Presentation路径，验证SDK节点尺寸/坐标与内置同口径。无新格式或专属reader；layout defaults由领域定义提供，预算只按真实字段/布局。

### Scalar / override边界

普通值若真实字段schema证明signature稳定，可复用同一局部字段通道。G1必须使其费用输入通用，不能留Float白名单作为免重建条件。复合default/override的大数据与特殊语义的完整操作验收若未完成，明确列门，不把“库节点有公共title”扩大成全部参数通过。

## 5. 当前文件删改表

| 文件/区域 | G1处理 |
| --- | --- |
| node_budget/float_title.rs、float_enabled.rs及float_* proof函数 | 删除生产接线及专属证明实现；已有样本转成通用字段回归，不能保留non-Float应拒的断言 |
| NodePayloadFee.float_compact、compact_float_node_bytes/float_compact_bytes | 改为所有记录的actual metrics，统一cold/update工厂；真实布局计费 |
| CreateProfile.title、title_profile_layout_upper、NodeTemplate::ALL作为费用目录大小 | 删除；creation如仍需prototype metrics，只能由实际definition/schema自动构建，按真实目录计数与来源失效 |
| node_budget/host_inventory.rs | 用ActualCatalogMetrics及通用Spec/port/TypeSource布局替换；无固定目录数或操作名 |
| node_budget/nominal.rs、nominal_raw.rs | 用全来源TypeResolutionMetrics/schema raw visitor替换；无Plot名称/namespace/唯一typed假设 |
| node_budget/property_growth.rs | 去掉Float row基线和业务最长label范例；消费实际projection schema与SignatureRecipe统计 |
| property_fresh_bound/property_selector_bound | 删除费用白名单，改读同一author contract/recipe的bound |
| node_budget.rs prepare/transition/cold | 按通用操作闭包与actual metrics统一求和；保留原cap和失败先拒；任何fallback显式且同来源同形状同规则 |
| semantics.rs/behavior.rs | 提供目标row/Pin投影的共享builder/view，metadata来源实际definition；公共字段不走三层全图snapshot |
| blueprint_definition/signature.rs、editor author_signature.rs | 同一SignatureRecipe负责bound与实际emit；保留具体语义，费用模块不再复制语义dispatch |
| property_pin_birth.rs及确认链 | 保留CID/cursor来源、两派生点统一规则、known碰撞检查、MAXrevision修复；接入新局部计划时不改算法 |
| property_topology.rs strict codec/scope | 正确性修复保留；预算输入通用化；G2局部PinShape替换后删除这个中间全图property producer/reader，不双读 |
| json_owning.rs、property_scope_budget.rs、property_relations.rs | 通用schema/结构算法可复用；去业务上界来源，保accepted shape、闭包及计费生命周期 |
| project/src/、storage/ | G1不新增Session/Command/作者root/token或后端分支；仅必要既有预算调用绑定/测试，不把BP类型移入Core |

## 6. G1真实SDK输入与验收

使用已经准备好的独立SDK包：`sdk-fixture/affine.cellfn`，真实库 `org.qa.generic.affine.qa20261101`，namespace `a71fd8d2-5b41-4cc1-93f8-1a635f68f0ae`，函数 `affine_mix`：3个Number输入、gain参数、Number输出；纯deterministic task。包SHA256 `9475756ccfd1c1dc0fcb56a09dfabddd86f62747b89bc4002df31ae9bcf4c730`，159792B。参见同目录fixture-manifest及sdk-qa-entrypoints。

该库名只出现在QA输入，不得出现在生产存储/费用源码。以后再换一个SDK库而不改生产代码，作为变形验收。

G1通过正式 `ImportResourceGraph` 导入SDK包及含真实LibraryCall的Blueprint作者资源；Blueprint源资源通过现领域作者规则/导出构造，不能用重命名Float或只手填假的NodeData替代。必须保存完整exact callable/package来源。该导入不计为Reference内单节点CreateLibraryCall命令通过。

源码事实：当前Reference descriptor.operations没有library_call_create；`sync_number_authoring`等旧测试的Session::create成功不能代替当前Reference producer。G2专门补这一缺口，不能以现协议reader不存在给最终矩阵免责。

G1矩阵：

1. 小图中内置与SDK LibraryCall执行title/enabled/move，GUI与无窗口Command相同结果；动态Pin清单原样保留。
2. 每次确认一次事务；Draft不改权威，cancel不产历史；Undo/Redo精确恢复；失败/stale/权限/缺来源保持原状态。
3. Save完成、退出、新OS PID冷重开，核Author/Saved bytes、Node/Pin IDs、cursor/history与继续编辑。
4. 100/600/700当前图公共字段费用对照；600/700长历史cold本身未过仍单列，不借本门关闭S3。
5. 记录Delta/Diff字节、访问节点/Pin/依赖数、全文物化次数（公共字段应0）、预留/实际分配；两个同形不同名称SDK库只因真实文本/定义差异改变费用。
6. 新Host目录或nominal来源数据注入测试改变数量/来源，不修改预算源码，Native/wasm一致；真实Web后端与Native分别验。
7. 库输入/参数普通值覆盖可以追加G1验证；若未做，明确未验证，不影响已完成公共字段的限定交付，不构成全契约完成。

## 7. G2以后（不是把当前违规留给未来）

G1已去掉所有active业务费用前提。后续继续消除通用结构操作的已知全图成本：

- G2：统一SDK与内置创建计划；NodeInsert依赖记录与真实来源原子提交。若当前NodeInsert2确实不能表达新增定义记录，独立设计一次通用记录批次delta，不按库名新增variant；新模型必要时才升descriptor，未来SDK数据不再升版。
- G3：当前node order与全部附属引用根，通用PinShape局部记录；复用本PinBirth身份规则、known owner、原cause和strict scope；替换并删除PropertyTopology中间全图property reader。
- G4：NodeDelete实际闭包（edges/routes/comments/groups/groupPins/events/handlers），完整反向身份与顺序；同一通用记录/预算层。
- S2输入门：G1b交付同源字段/effects、完整Ref/source/cursor/CID及内存读取入口；前端只补view/draft generation，GUI与automation共用原结果消费。可在G2–G4期间按所有权接续公共操作验证。
- S3-P/D输入门：G1–G4交付实际记录、身份、顺序、引用闭包与显式物化入口；P处理发布/回读/队列/关闭，D处理持久页与恢复，不重新解释节点语义。P可基于当前格式独立验收，不提前认定长cold通过。
- S4保护接口在P设计时前置，实际删除待P/D与typed闭包/lease通过；每步按实际记录/来源/闭包计费，不再引入业务节点分支。

## 8. 所有权与交付门

整合负责人负责范围、架构边界、格式与证据复核；Blueprint源码负责人拥有G1a/G1b的主接线，同一文件不并行修改；独立QA负责唯一Cargo调度及Native/Web/新PID，设计审查独立核输入上界、失效和来源。不能由编码者自己宣布通用性或GUI通过。

先提交G1a接口/删除清单实现，经过actual-schema/目录/来源布局及原正确性回归；再同一root继续G1b公共字段和SDK真实导入闭环。只在两门以及必需平台门有证据后将G1作为可合入限定阶段交付。期间不为例行操作向用户再次确认。

## 9. 源码审查后锁定的两项边界

- 实际NodeData计量与presentation分开：Move保持NodeData Arc不变，现payload更新会跳过相同指针。NodeRecordMetrics不缓存位置和宽高的实际数字；layout费用在当前presentation上O(1)计算，避免移动后复用旧字节数。
- Title的完整行必须与完整快照同源：抽取behavior完整路径中按真实definition与NodeData计算的作者行富化，尤其library error mode的mutable及affordance。完整快照、局部目标行和NodeInsert共用此规则。LibraryCall的完整property Text（含输入、参数覆盖和context target）继续保留，不能为变小而删字段。Diff2的完整NodeUpdated继续有效，不以本轮通用化顺带引入Diff3。
