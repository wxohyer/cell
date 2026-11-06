# ui_editor

`ui_editor` 是平台无关的 UI 作者文档与 Project Adapter。当前唯一正文采用完整资源组合结构：
必填 `schema_id = "cell.ui"`、`schema_version = 1`，不写入格式代际标记。
正常 codec 拒绝缺失标识、错误领域、旧版本及未知字段，不进行隐式转换。
当前完整作者结构即初始 1.0 格式；旧格式 reader、能力升级、迁移和回退入口均已删除。格式契约见
[当前格式基线](../../docs/architecture/format-baseline.md)。

`UiProjectAdapter::new/default` 新建当前格式，`encode_layout/decode_layout` 使用同一严格编码。
JSON 使用两空格缩进；紧凑的当前 JSON 可以读取，字段、节点顺序与持久身份在重编码后保持。
编码后的实际字节仍须满足预算。XML/CSS 属于 EUI 构建协议，不属于旧作者文档兼容入口。

## 普通 Reference 资源创建与基础编辑

`UiProjectAdapter` 提供正式 persistence descriptor、原 owning canonical codec 和
64 KiB 初始工厂上界。空 UI 仍使用原 `OverlayPanel` 根和 AssetId 派生的稳定根 ID，
直接进入既有 `UiOwningWorking`，不制造 Blueprint 附件或另一套会话／历史。

Reference 基础作者操作包括 `ui.property_set`／`ui.properties_set`，以及
`ui.widget_create`、`ui.widget_replace_content`、`ui.widget_delete`、
`ui.widget_reparent`、`ui.widget_reorder`、`ui.layout_set`。属性保留原稀疏路径；
结构编辑使用 `cell.ui.structure_effect`、版本 1 的可逆载荷，冻结原请求与完整
canonical 前后像。冷准入、确认与 Undo 共用原完整 reducer，精确比较全部结果；
结构新增 Widget 及 Single 默认 AnchorPanel 按原请求、owner、作者修订和角色派生，
存活 ID 不变，删除后新建不复用原 ID。

结构 delta 最多 4 MiB，正反 Diff 最多 8 MiB，正文仍为原 8 MiB；超限拒绝且不写
作者状态。正式结构 Diff 的 `ui.structure_record` 完整记录 canonical 正文变化，
包括 Slot 显式默认值及浮点正负零，不能因数值 `PartialEq` 相同而遗漏实际修改。
结构路径会完整校验、编码和重建 owning 索引，不宣称大文档结构编辑的稀疏性能。

同值结构先完整校验，再生成不可持久化的小 no-op 证明。证明验证只检查当前不可变
root 的私有一槽 witness 与完整请求（最多 256 KiB），不编码作者正文；新 root 不
继承旧 witness。它不拥有作者内容、历史或 Revision。真实保存和恢复仍由 Project
统一处理。

复制／粘贴、绑定、Plot、资源实例和公开 Slot 声明等其它 Reference producer 不因
本阶段开放；既有完整 Adapter 与嵌入路径保留其原合同。特别是跨资源引用，不能把
普通空 UI 创建成功当作依赖拓扑已经接通。实际 App／Native 验收由组合根交付记录
单列，以下历史领域实现描述不等于本阶段所有操作都已开放。当前结果与未验门见
[资源创建与基础编辑交付记录](../../docs/development/resource-creation-basic-editing.md)。

作者 codec 的构建校验调用 EUI 正式 `UiDocument::validate_authoring`：保留结构、预算、
style/binding 与 factory 诊断，但不加载运行字体或测量真实 glyph。此验证不产生作者几何或
可用于 Runtime 的树；UI 预览/运行仍使用正常真实字体构建路径。

## DomainFull 完整候选与既有 typed 路由

本轮集成保留上面的八项 typed 操作、4 MiB 结构 Delta／8 MiB 正反 Diff 和原完整
canonical 校验。typed prepare 优先，合法 `Some` 使用原 Delta，原 `Err` 原样拒绝；
只有合法 `None` 且 Adapter 显式支持该操作时，才进入同一 Project Command 的
DomainFull 准备。不能用 Full 吞掉 typed 校验或预算错误。

Full 首片仅接受无外部来源／附件／公开 Slot 的 Builtin 文档，操作集合为
create／delete／reorder／reparent／layout_set 和 text／name／visible 的 property_set。
这些限制通过 Full 专用准入执行，不缩窄 typed 批量属性、内容替换或原属性范围。
Full 正反 Diff 合计最多 1 MiB；它独立于仍有效的 typed 8 MiB descriptor 上限，
正文继续使用同一 8 MiB UI 格式和原完整 reducer，不新增简化作者树。

原 owning root 同时缓存已有完整 snapshot、CSS、类名及节点数的数值投影。typed 属性
按真实旧／新行更新，typed 结构与历史 transition 经原 root opener 重建；这些缓存
在可证明 Builtin profile 中用于独立 typed 尝试 A 的原池预收，不创建第二份作者正文。
Full F、profile 或其上界失败不参与合法 typed Some 的准入；合法 None 后再按同一冻结
A 的差额和 F 扣费。A 同时覆盖候选 class 的 CSS 匹配扩张：单属性仅 class 计入新
class 输入，批量保守计入请求字节，create／replace 最多加两行；原／候选投影逐轴取最大，
普通 text 不被误当作 class。宽 typed 在计算 A 之前返回 None，保持 main 原有受控路径，
不因新 A 溢出或 cold history 逐条 burn 而收窄已有编辑／保存恢复能力。

本片新的 root-open escrow 只对流式预检可证明的普通 Builtin profile 开放；metadata
提供结算投影的资格与该预检一致。附件、公开 Slot、Plot、资源实例、caller Slot 边、
敏感绑定／来源属性或 CSS URL 等宽 typed 文档保留原作者模型和受控路径，返回 None
而不取得新 typed A／root-open／Full 退款信用。本片不宣称证明整个嵌入语言的 root-open 上界，
也不因 Full profile 将这些已有 typed 编辑改为 Unsupported。

当前 UI Adapter 显式开启受控 retained-cause validator 结算：通用准入沿原默认 Ok，
Full validator 只读取缓存的 Builtin 资格、完整当前请求的 schema 和本地 Ref 查找；
不执行 reducer、不扫描完整作者正文、不构造候选 Root／Diff 或新 retained 数据。

UI retained-opening 另有严格的进程内纯规则成功证明，仅覆盖全 visible 的
`OverlayPanel`／`AnchorPanel`／`HBox`／`VBox`／`Label` 实际 Native 工厂，且
CSS、作者 attributes、附件、public slots、Plot、资源与引用均为空。只有完整
Adapter opener 的不可替换输入通过原文档／Widget 检查、Root 构造全部成功，
再由原 canonical 测量写流逐字节等于原输入后发行；低层 open 与派生不发行。
证明不序列化，值 Clone／修改清除，同一不可变 Root 的 Arc 句柄保留。
命中仍核完整当前字节 hash／长度、owner、codec／schema、Budget、编译 recipe
与 ThemeDefault 规则身份；不匹配一律回原 A 重核。它证明相同纯语义规则的
可建性，不模拟临时 Widget UUID 或分配失败；通用可变 Adapter 的 Err／None
路径不变。物理鲜读／hash、当前权限、原 upper／work、Full reducer／双 Diff
均保留，新增定长证明元数据使用原预算计量，没有新池或持久成功标记。
Core 仍先锁定原 A 峰值，Full 另核当前 codec／输入输出／双 Diff 与 A＋F 原 Hot
可行性，并只在同一已证明 Builtin metricsSome 根上结算已执行的受控分项。
这个 opt-in 不扩大领域 profile；宽 typed 的 A／metrics None 仍保留原费用路径，
其它 Adapter 没有同样证明时默认关闭，不能通配使用 UI 的小费用公式。

普通结构编辑继续使用原确定性 typed 身份。Full create 的可信上下文才使用 Core
分配 nonce 派生 Widget 和必需默认内容身份；源码中的完整 reducer oracle 核对这条
路径，不能把默认结构操作的 typed 结果称作实际 DomainFull。正式生产可达 fallback
包括超过原 64 KiB typed effect、但仍满足 Full 双 Diff 和原总池的大文本修改。
超限仍原子拒绝，不扩大原 Hot／History 池。长 Full 配方也受原 result details
16 MiB 和历史 64 MiB／1000 项政策约束：普通 recovery flush 先独立观察自然 CP，
再正式 Preserve 退休旧展示详情，Save 自己产生的 CP 不计为自然证据；Preserve 前后
完整剩余 EntryRef／producer CID 保持。正常历史准入可裁旧前缀，原 CID 终态事实和
明确 Expired 状态独立核验，不把详情退休当作重新执行或丢失原事实。实现与验收门分别见
[完整领域候选计划](../../docs/development/r4d-full-candidate-plan.md)。

## 作者结构与布局

`layout_document::LayoutDocument` 保存稳定 `UiNodeId`、根节点、标题、CSS、公开 Slot 与行为
`attachment`。节点内容使用严格 `Builtin / ResourceInstance`。有序 `ChildLink` 唯一保存
`StoredSlot` 及调用方公开 Slot 身份，根节点没有 incoming Slot；没有另一套持久位置或尺寸。
新建文档使用 `OverlayPanel` 根节点，根尺寸来自预览宿主。

支持 Anchor、Overlay、Linear、Grid/UniformGrid、Dock、Wrap 与单内容边。
`slot_inspector` 发布稳定字段及解析校验，同一注册表约束 Palette、创建、父边布局与提交。
Grid 每格一个子项，Dock 每区域一个子项；重排保留显式位置。
单内容容器通过 `ui.widget_replace_content` 一次候选替换整棵子树，Undo 恢复完整旧内容。
`ui.properties_set`、批量布局、删除、复制、重排和重设父级均发布一次完整 Project Diff。

Plot通过共享可信注册表进入Palette和Inspector，默认范围、平移/缩放轴及等比例策略使用正式属性命令。
当前`plot_curves`保存稳定系列/目标/附件/函数/端口和系数变量映射；当前 writer 在空列表时省略该可选字段。
`ui.plot_curve_set/remove`原子更新绑定，语义快照包含完整列表，删除Plot随同退休其绑定。
Inline曲线源表单仅保留本地Draft，选择所有系数后“连接函数到Plot”才发送一次正式命令。
完整资源复制重映射UI、系列及实际来源命名空间中的行为身份；携带行为的局部剪贴板仍明确拒绝。
带曲线绑定的文档保留严格跨域签名约束；几何与显式当前 wrapper 内的安全 Title/固定
Float/Integer literal 使用同一 typed reducer，其它声明或关系修改走完整 owning 校验。

`author_commands::UiAuthorCommandPlan` 纯构造完整引用与语义参数；GUI、Agent、CLI 经
同一 `ProjectCommand::ApplySemanticAction` 执行。ProjectSession 管理工作副本、修订、权限、
事务、历史、保存和故障恢复。Editor 不拥有第二份作品或持久化入口。输入与 Draft 契约见
[强制契约](../../docs/architecture/editor-interaction-command-contract.md)。

`ui.property_set` / `ui.properties_set` 的完整字节候选显式接入 Project no-op 证明：
完整正文相等、正反 Diff 空、依赖和领域不变、关系与权限验证齐全时，保持原作者版本、
游标和历史。设置同值不会新增 Undo；空 Diff 本身不够，真实正文或依赖变化仍是正式事务。

字体单字段缓存仅是有界派生投影：保留当前 typed node、attachment、公开 Slot 与资源引用。
确认时编码完整候选，不把编码或发布宣称为常数时间；失败保留上次合法候选。

## 资源组合与公开 Slot

`ResourceInstance` 保存稳定 `UiInstanceId`、真实 UI AssetRef 与公开 Property 构造覆盖，
保留精确 pin，不复制来源树。`public_slots` 用稳定 `UiPublicSlotId` 指向实际本地容器；
调用方内容仍是父文档节点，通过 `ChildLink.public_slot + StoredSlot` 连接。
Single Slot 保留真实容器的必需默认空面板；Multiple Slot 追加内容，Grid/Dock 冲突整体拒绝。

正式操作包括资源实例创建/重绑定、构造 Property 设置、公开 Slot 声明/删除及内容挂载/卸载。
授权 Project descriptors 校验真实接口来源、资源种类、精确 revision、构造 ABI 与组合循环。
构造签名缓存只用于验证，不能代替授权声明来源。资源嵌套最多 32 层；作者正文最多 8 MiB、
10k 节点、depth 128，公开槽与每实例构造参数最多 256。

`to_ir` 返回本地 Builtin IR、来源映射和独立装配计划。资源 anchor 降级为空 OverlayPanel，
调用方内容独立降级；真正实例、运行装配、焦点与挂载事务属于 Frontend/应用组合根。

## 行为附件

唯一持久行为来源为 `BehaviorAttachment` 的 Inline/Shared 定义及稳定 `BehaviorSlotId`。
`EmbeddedBehavior` 只作为纯组合 helper；正文不接受旧 `behavior` 字段。
Shared 图/变量编辑进入真实 Library，Slot 编辑写宿主；`behavior.extract_shared` 经
`ProjectCommand::ExtractDomainArtifact` 一次创建真实 Library 并更新来源，Undo 同时恢复两项。
绑定私有 Widget 的外观子树复制仍拒绝逻辑闭包；删除/替换退休目标映射并保留定义与 Handler。

`behavior::UiBehaviorHost` 与实际 EUI WidgetDescriptor 共用事件能力与 typed payload 验证：
`ui.mount/unmount` 为所有者事件；`ui.activate` 为无参激活；`ui.value_changed/submitted`
支持 TextInput String、Slider/InputNumber/ProgressBar Number、Checkbox/Switch Bool。
密码值事件保留作者输入端口，但运行安全宿主尚未接通，能力查询明确标记不可运行。
能力查询描述当前支持事件，不发布旧 schema/epoch 或迁移入口。

## Memory-first 会话与 Inline typed shell

真实 Cargo feature `memory-first-authoring` 转发
`blueprint_editor/memory-first-authoring` 和 `cell_project/memory-first-authoring`。
组合根须启用 `ui_editor/memory-first-authoring`，不能仅启用 generic dependency 后以测试 wrapper
替代宿主 feature。ProjectSession 接受未保存编辑、Undo/Redo 和恢复；保存是独立的正式发布。
UI 和 GUI 不建立另一份作者正文或历史。

[UiProjectAdapter](src/project_adapter.rs) 的 `open_working_state` 为合法 UI 建立
[owning_working](src/owning_working.rs)，并将存在的 Inline 根附件接入
[blueprint_incremental](src/blueprint_incremental.rs)，复用
[EmbeddedBlueprintHost](../blueprint/src/embedded_incremental_adapter.rs)。typed shell 是冻结的宿主
结构；UI 字段与定义的 accepted overlays 由同一个 ProjectSession working state 唯一持有。
附件路径、slot 身份、bindings 与完整资源引用冻结，冷打开校验宿主及引用，引用授权仍由 Project 负责。

受支持的 Blueprint scalar、move、member delta 校验完整 owner/definition/graph/node scope、
声明类型及引用不变性；warm 编辑和 Undo/Redo 不做整宿主 codec/snapshot。
Shared 与无 Inline 附件的普通 UI 字段同样由 owning root 管理；它们的 Blueprint 修改及其它
未登记宿主修改走既有完整 Adapter 路径，不声称所有 UI 编辑均为增量。
Inline 函数库的 `blueprint.library_error_mode` 复用 Blueprint 的实际合同与签名 reducer；
宿主先核验冻结附件与完整 NodeRef，再委派模式切换或严格同模式证明。
同模式受理保持作者正文、Revision、历史与游标，不能用空语义 Diff 跳过授权或来源验证。
字节正文读取、保存或完整 fallback 才 materialize 当前定义与宿主结构，保留所有 Widget、CSS、
公开 Slot、资源实例与 settings。

当前 generic cold opener 仍有一次 `encode_with_definitions`，用于 canonical 字节预算上界；
这是明确的冷路径成本，不属于 warm 零 codec 承诺。不得将当前实现描述成任何情况下都只在保存时编码。
会话边界见 [Memory-first 作者状态决策](../../docs/adr/0030-memory-first-editor-authoring.md)。

## P1 普通属性 owning root

`owning_working::UiOwningWorking` 将冷校验的 UI 基线、稀疏不可变节点覆盖和既有
embedded Blueprint 子根组合成同一个 Project 工作正文。节点覆盖与唯一名称索引采用
持久 AVL 路径复制；普通字段不会克隆完整 LayoutDocument 或 Definition。冷开后的
`ui.property_set` / 有界 `ui.properties_set` 支持 text、name、visible 和确定普通属性；
MathFormula 使用正式公式语法/预算校验，Plot 的普通显示/数值字段复用正式工厂的原子关系校验。
父容器字段同时验证其真实 outgoing Slot 依赖闭包，保留 Grid 百分比 basis 等约束。
结构、Slot、binding、来源字段与曲线/声明关系修改继续走完整 owning Adapter，不能借普通字段
绕过其关系校验。

属性与 CSS 的局部校验复用正式控件类型规则：TextInput、TimePicker、Switch 的 `size`
按控件枚举解析，其他控件的 `size` 与外部几何字段仍由父 Slot 管理。持久 effect 的形状
校验不推断控件类型，实际应用与恢复必须对真实目标节点再次执行同一规则。

UI effect 使用严格 `cell.ui.property-effect.v1`，携带完整 owning WidgetRef 与精确 before/after；
反向回放复用同一个 effect。累计文本与 canonical JSON 字节按当前字段的精确差量维护，
Unicode、转义、属性增删与反复 Undo 不累计预算漂移。name或其它metadata改变保留完整
NodeUpdated；仅visible改变时输出NodeEnabledChanged与真实ui.visible属性变化，保留
所有未变关系和其它状态。其它字段保持完整PropertyChanged；密码属性同步其真实事件
能力投影。所有nested Diff使用严格cell.semantic_diff schema1，Snapshot仍1，见
[ADR-0053](../../docs/adr/0053-enabled-state-semantic-diff.md)。

当前完整结构即初始 1.0 格式。Reference 通过正式 persistence descriptor 与当前
领域 codec 校验；不存在旧 capability 握手、升级或兼容路径。
embedded Blueprint working schema 为 `.v1`，历史 delta 仍严格校验当前结构。UI 属性与 Blueprint move 交替后仍组合当前
两份子根，物化只由同一个 canonical writer 完成。effect 上限仍为 64 KiB；
单项 `ui.property_set` 完整双向 Diff 上限为 128 KiB，
原子批次 `ui.properties_set` 的独立完整双向 Diff 上限为 1 MiB。两者的正文仍为 8 MiB，
不改变节点与文本预算，不删除 NodeUpdated 的 affordance 等元数据。超出各自额度，
以及带Inline attachment的owning-root name/visible修改，仍明确登记完整
fallback，保留现行文档容量。`author_work_stats` 在显式 `reset_author_work_stats` 后提供同线程 QA 数值观察并单列
这些 fallback。默认关闭的 `UiAuthorWorkCapture` 覆盖原生 worker/wasm 的同一进程窗口；
start 创建新 capture ID，stop 只停止自身 epoch，snapshot 不重置旧 handle 的 totals。
完整 Layout clone 与 codec 在真实入口计数，冷 canonical sink 测量单列
`full_encode_measurements`；它们不替代真实 Native/Web/CLI 验收。

关闭项目历史的 `validate_persisted_delta` 只接受本包正式 working schema：严格解码旧
Blueprint delta 后返回空 capabilities；严格解码新 PropertyBatch 或 Plot-safe wrapper、核对
版本/owner/完整 Ref/内外配对/字段与局部预算后，才返回 `cell.project.ui-author-delta.v1`。
未知 variant、未知字段与错误 scope 拒绝，不能只看 schema marker 就授予能力。Project 使用
原信封能力检查 retained/recovery 等材料，不能靠显式升级洗白原先非法的新 delta。
该 codec 门不替代实际 transition 对 exact-old、宿主形状、模板与关系的验证，也不重放历史。

`UiWorkingLayout` 是只读共享投影；`node`/`nodes` 不编码正文。显式 `materialize`、保存、
完整导出与结构 fallback 是 O(body) 边界。Blueprint 只读 helper 通过 outer component 借到
当前 embedded 子根，不从冻结宿主的旧 wire 覆盖已接受 UI 属性。

## 复制、身份与验收

`LayoutFragment` 唯一当前 wire 同样使用 generation，`schema_id = "cell.ui.fragment"`，版本 1，
保存 typed node、外部资源引用、公开 Slot 与调用方边。粘贴重新分配节点、实例、公开 Slot 身份，
适配目标父边布局并保留 CSS 有效外观。源文档不存在后仍可粘贴；身份不依赖名称或 Revision。
全资源/包复制经完整 `ProjectDocumentIdentityMap` 重映射资源、Slot、定义与精确 pin；缺少内部
revision 映射明确拒绝，不降级为浮动版本。

```bash
python3 scripts/check_environment.py
cargo test --locked -p ui_editor
cargo test --locked -p ui_editor --all-targets --no-fail-fast --features memory-first-authoring
cargo check --locked -p ui_editor --target wasm32-unknown-unknown
```

运行预览接入见 [UI Frontend](../../frontend/ui/README.md)，统一编辑入口见
[Cell Editor](../../app/cell_editor/README.md)。

## 库类型公开构造参数

构造 Property 写入必须使用 `apply_action_with_sources` 的真实授权 descriptors。
Adapter 从实际 UI 端点与 Inline/Shared 代码来源重建完整 signature，核对 endpoint、Project、
code owner 和只读库合同，再按实际 Definition 归一候选。库类型的 f32、数值范围、正零与
有限 Color/Vector 复用函数库合同；有限 HDR 和负分量不钳制。查询同样使用带实际来源的
signature 生成器，`required_library_types.reference_owner` 不由 UI 端点猜测。

公开查询的 `ui.constructor_exports` 和 `ui.resource_contract` 是构造表单需要的完整操作合同，
不使用 16 KiB 展示摘要。单项合同复用 Project 正式查询的 2 MiB 上限，超限明确返回
`BudgetExceeded`；完整响应仍计入同一查询的 schema、节点与响应总预算。附件和实例正文的
只读展示投影保留原 16 KiB 摘要策略。应用收到截断、缺字段或畸形合同会显示错误并禁止
确认，不能把未知接口解释成“无公开属性”。

保存、重开、粘贴与整份正文替换对库构造 literal 使用同一个借用 canonical 校验；未舍入
Number32 或负零不能通过别的写入入口持久化。普通 Definition 的既有数值政策保持。
清除 override 核对完整原 member 引用；只有 ExportId 相同而 Definition 不同仍拒绝。
memory-first 未保存作者状态中已退休的覆盖可按原确切身份修复后再保存；正式发布仍拒绝
制造悬空构造覆盖。清除不用制造默认值或授予执行来源。

constructor set/reset 与资源 rebind 的来源发现使用临时关系投影：仅去掉本次 export 的
旧覆盖，或临时替换 rebind 的资源并保留 instance 身份；不会产生 Diff、作者 ID 或历史。
正式 reducer 仍从原 bytes 和 expected revision 执行并验证完整候选。UI 组合操作明确走
完整 Adapter，避免先检查旧增量缓存而挡住修复。GUI 复合 Inspector、窗口运行和磁盘冷重开
验收另行记录，这些规则不声明窗口验收完成。

## UI 数据下沉

稳定 `UiNodeId` / `UiInstanceId` / `UiPublicSlotId`、节点与父边、Slot 纯值、资源实例与公开
Slot 数据归 [cell_ui](../../ui/README.md)；本包以重导出和具体资源引用类型别名继续提供原路径。
作者 `LayoutDocument`、严格 codec、EUI 注册表/CSS/布局语义适配、行为与 Project Command
仍归本包。树结构校验委派 `cell_ui::runtime::validate_structure`，EUI 控件规则只有既有一套实现。

因中立 Slot 不依赖 EUI，EUI 值转换现通过 `layout_document::IntoStoredSlot::into_stored`
以及 `EuiSlotExt` / `EuiLayoutConvert` 扩展 trait 完成；存储枚举及 serde 形状保持。

## 数学公式作者字段

`MathFormula` 是内置 Slot 叶控件，默认源码为 `y=ax^2+bx+c`。公式源码复用 text，
通过既有 `ui.property_set` / `ui.properties_set` 修改；纯语法与预算校验由 EUI 共用解析器完成，
无窗口作者提交、保存和冷开不依赖真实字体或 GPU。布局/字形仅是运行派生结果。

属性发现公开数学样式、对齐、字号范围及语义标签长度，GUI 与 Agent/CLI 使用同一合同。
[实施与验收](../../eui/docs/math-formula-implementation.md)记录 Command、冲突、Undo/Redo 和保存冷开回归。

[抛物线教案配方](examples/parabola_lesson.rs)使用正式Project Command生成带普通Pure函数、
系数事件、受控Plot和通用函数画廊的可编辑作品；生成物目录与实际版本见
[Plot阶段记录](../../docs/development/plot-implementation-progress.md)。它只在example/dev依赖中
读取真实builtin合同目录，生产作者模块不依赖或执行Player。

### Plot 课件的蓝图历史

含 `plot_curves` 的 UI 也可对蓝图节点位置使用会话 typed delta；不涉及折叠组的自动排版、
对齐、等距分布复用同一 `nodes_move` 历史表示，避免每次移动重复记录课件附件全文。
Plot 的数值签名、变量默认值、Enabled、Library/context 与其它未证明字段仍走完整 owning
Adapter 校验，不会因几何或 literal 编辑优化而放宽绑定合同。当前 typed 路径仅放行 Title 与冷索引确认
模板及端口固定的 Float/Integer literal 值；它们使用严格
`cell.ui.plot-safe-blueprint-effect.v1` owning wrapper，不进行格式 capability 握手。
当前 unwrapped 几何 delta 只表示 moves，scalar 历史必须使用完整 wrapper。
该分类检查整个 owning UI 的 `plot_curves` 是否为空；并不按单个图、节点或调用依赖闭包
给予豁免。因此同一 UI 的普通事件图 Enabled 也会完整回退；同项目的独立 `.bp` 不受此
UI 宿主门限制。不能把回退分类调用次数当作作者 Command 接受次数，接受以原 CID/cursor 为准。
wrapper 完整配对 owner/target、严格字段、精确旧值和原 scalar 预算，由既有 Blueprint reducer
执行；没有复制另一套图规则。literal 改变当前函数正文和求值结果，必须更新来源及运行缓存；
只有声明/绑定 ABI 投影可复用，不能按 geometry-only 保留 evaluator。保存、重开和恢复沿用 ProjectSession 同一权威；
冷开后的历史 delta 也必须满足该几何限制。

## P2.1a 完整 ID membership

`UiOwningWorking` 的节点和名称表复用 `blueprint_definition::author_collections`。
冷开为每个 UiNodeId 建立 membership 基线标记，直接借用同一冷节点，不再深复制整张节点表；
已改节点保留共享 Arc payload。只有 live 基线标记可以解析冷节点，退役标记不得退回旧正文。
`UiWorkingLayout::node/nodes` 继续借用当前 root，节点编码保持 ID 顺序，父节点 ChildLink
业务顺序、Slot、Inline/Shared 与 canonical codec 不变。旧租约和旧 root 不随新字段变化。

`collection_edit_stats` 只返回最近 UI 属性 transition 的实际路径分支/entry 工作，
`node_count` 不遍历正文；它们不推算字节或未标记的 embedded 工作。当前只接入既有 P1
属性路径，未启用新结构命令、tombstone 持久化、正式容量或 Preview 优化。结构 delta 的
能力门、预算与消费者迁移继续在 P2.1b/P2.2 独立完成。
