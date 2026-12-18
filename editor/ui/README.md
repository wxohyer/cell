# ui_editor

`ui_editor` 是平台无关的 UI 作者文档与 Project Adapter。当前唯一正文采用完整资源组合结构：
必填 `schema_id = "cell.ui"`、`schema_version = 1`，不写入格式代际标记。
正常 codec 拒绝缺失标识、错误领域、旧版本及未知字段，不进行隐式转换。
领域 schema 独立于[工程容器](../../app/cell_editor/README.md#工程保存与历史)；容器版本变化不表示 UI 正文能兼容旧结构。

`UiProjectAdapter::new/default` 新建当前格式，`encode_layout/decode_layout` 使用同一严格编码。
JSON 使用两空格缩进；紧凑的当前 JSON 可以读取，字段、节点顺序与持久身份在重编码后保持。
编码后的实际字节仍须满足预算。XML/CSS 属于 EUI 构建协议，不属于旧作者文档兼容入口。

## 当前作者根与 Project 命令

`UiOwningWorking` 是 Project 工作副本持有的不可变 UI 作者根。空文档由正式工厂创建，
根控件为 `OverlayPanel`，并包含一张可编辑的空蓝图。根控件与蓝图身份均由 AssetId 派生。
冷开先验证作者正文，再建立当前节点、
名称、父子位置、曲线、公开 Slot 与行为附件的索引。确认编辑只替换受影响的记录和索引路径。
UI 树与 Inspector 通过当前租约读取这些记录，保存、导出、运行冻结和显式完整读取从同一根物化。
设计、命令范围与独立验收记录见[统一局部作者合同](../../docs/history/ui-local-authoring-contract.md)、
[命令重建计划](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/parabola-command-rebuild-plan.md)和[验证记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/parabola-command-rebuild-validation.md)。

| 操作 | 修改与校验 |
| --- | --- |
| `ui.property_set`、`ui.properties_set` | 目标控件的 name、text、visible 或声明的普通字段。批量名称交换先释放原名，再检查候选集合的唯一性。受影响的父边、Grid 单元尺寸与绑定在最终候选上验证。 |
| `ui.widget_create`、`ui.widget_replace_content`、`ui.widget_delete` | 一次事务包含新生或退休的节点、实际入边、必需的默认内容及独占绑定与曲线的清理。新 ID 来自原 Project 命令、owner、cursor 和角色。 |
| `ui.widget_paste`、`ui.widget_duplicate` | 一次事务写入整批新节点与入边。多选按文档顺序处理，已选祖先覆盖的子树只复制一次。 |
| `ui.widget_reparent`、`ui.widget_reorder`、`ui.layout_set` | 完整父边以 child ID 定位，兄弟顺序由存活的前后身份核对。移动和撤销保留真实 Slot 字段及浮点符号。 |
| `ui.stylesheet_set` | 原样保存本地 CSS 源，按新旧样式的实际匹配范围检查控件、其入边及相关容器。资源 URL、导入和绑定须经各自的正式入口。 |
| 行为声明、事件、Slot 与单图编辑 | 宿主持有 Attachment、Slot 及目标映射，Blueprint 持有当前 Definition。声明和图记录可以与 Slot 变更在同一命令中接受。`behavior.graph_actions` 以单图为边界，最多 1024 个普通操作，用局部别名引用前一步新生对象。 |
| `ui.plot_curve_create/set/remove` | 创建只提交曲线参数，由确认命令分配 SeriesId。更新和删除要求同一 Plot 上的存活 SeriesId。函数 purity、输入／输出端口和参数变量按当前 Definition 检查。 |

v3 文档工程的内嵌图通过 `blueprint.library_call_create` 创建外部函数调用。Project 按包的
资源身份和保存版本授权读取，Blueprint 校验项目、函数契约与实现摘要，UI 用同一命令更新
附件和精确依赖。该资源操作会重建所选 UI 的作者根，只替换发生变化的附件页组。
撤销和重做同时恢复调用与依赖。执行仍需[本次会话授权](../../app/cell_editor/docs/function-libraries.md)。

控件输入先形成 Draft。GUI、CLI 和 Agent 在确认时提交同一个 Project Command。接受后通过
作者租约或返回的双向 Diff 回显。权限、作者修订、撤销／重做、恢复同步和保存发布由
ProjectSession 管理。未保存的 Accepted 数据可供继续编辑或运行，RecoverySynced 与 Saved
分别核对。见[输入与命令契约](../../docs/architecture/architecture-contract.md)与
[项目内存权威与可靠恢复契约](../../docs/architecture/architecture-contract.md)。

## UI 历史格式

2026-11-06 采用新的初始 UI 历史基线。作者正文仍为 `cell.ui`、整数版本 1；普通 UI 作者写入
只接受下列两种领域记录。Project 保存完整资源图像、导出和跨资源事务各有独立的校验入口。

| 领域记录 | 当前内容 |
| --- | --- |
| `cell.ui.property_records`，版本 1 | asset 和有界 edits，每项包含完整 WidgetRef、属性名及确切的前／后值。原请求、权限与 source cursor 由 Project 历史验证。 |
| `cell.ui.authoring_effect`，版本 1 | asset、revision、原始 request、经核实的紧凑 request 字节数（`request_bytes`，上限 256 KiB）、Project 出生上下文和领域 plan。plan 按稳定身份描述树、样式、曲线或内嵌行为。本地别名只在处理原始图操作时使用。 |

`ui.authoring_record` 的正反 Diff 记录实际作者字段及有序成员的存在或缺失。节点、父边、
曲线和 Blueprint 成员按稳定身份寻址。属性改名只改该字段；控件标签、可编辑合同和其它
派生展示由当前根重新投影。字段历史上限为 64 KiB；单属性／批量属性的成对 Diff 上限分别为
128 KiB 和 1 MiB。其它作者 effect／成对 Diff 的上限分别为 4 MiB 和 8 MiB；作者请求上限
256 KiB。相同值须通过正式的 no-op 核验才保持原游标。

旧 `cell.ui.structure_effect`、`cell.ui.property-effect.v1` 及其原富行 Diff、
`cell.ui.plot-safe-blueprint-effect.v1`、裸 embedded Blueprint 增量和普通 UI DomainFull
历史均已退役。未发布的通用 JSON patch 实验稿也不进入当前 reader。旧工程保留原文件；
本轮不迁移、不试写，成品通过命令从空项目重建。这一选择涉及原先已经提交的 1.0 UI 历史，
不能将使用这些历史的项目视作通过当前冷重开。旧阶段资料供追溯：
[资源创建与基础编辑](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/resource-creation-basic-editing.md)、
[完整领域候选计划](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/r4d-full-candidate-plan.md)。

## 收费与验收边界

准备与转移在各自的原作业中先锁定 Work、Stage 和 Resident。借用输入及索引报价本身要预付。
一次准备可在当前栈内复用 Blueprint 产生的真实候选供宿主校验；交给 Project 的作者结果是局部
Delta 和双向 Diff。累积临时分配、同一时刻的峰值、新根实际新增的 COW 路径、完整作者根的
留存上界分别计量。正向、反向和恢复原因检查按实际执行方向核对输入，撤销首次库安装或改变 Pin
的步骤要能支付恢复原始状态及核验原意图的全部工作。

冷开按原始来源检查 schema、完整资源图像、引用及权限，并构造本地索引。Ready、冻结保存、
Checkpoint 和精确 Saved 的同作业复用有各自的来源与规则约束；最后的物理读取、hash、HEAD、
权限和既有历史仍须通过 Project 校验。正式 Hot 预算为 Work 512 MiB、Stage／Resident 各
64 MiB。Cold 预算为 Work 64 GiB、Stage 8 GiB、Resident 2 GiB。有界 typed 作者根的留存上限与
Cold Resident 共用 2 GiB。存储层的通用职责见
[存储与具体类型解耦契约](../../docs/architecture/architecture-contract.md)。

新建课件已通过 Preserve Save、独立进程冷重开及实际 Native、Web 运行验收。原定
600／700 控件与各 1000 次 Undo／Redo 的压力验收已取消。实际覆盖范围与课件交付收据见
[命令重建验证记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/parabola-command-rebuild-validation.md)。

## 作者结构与布局

`layout_document::LayoutDocument` 保存稳定 `UiNodeId`、根节点、标题、CSS、公开 Slot 与行为
`attachment`。节点内容使用严格 `Builtin / ResourceInstance`。有序 `ChildLink` 唯一保存
`StoredSlot` 及调用方公开 Slot 身份，根节点没有 incoming Slot；没有另一套持久位置或尺寸。
新建文档使用 `OverlayPanel` 根节点，根尺寸来自预览宿主。

支持 Anchor、Overlay、Linear、Grid/UniformGrid、Dock、Wrap 与单内容边。
`slot_inspector` 发布稳定字段及解析校验，同一注册表约束 Palette、创建、父边布局与提交。
Grid 每格一个子项，Dock 每区域一个子项；重排保留显式位置。
单内容容器通过 `ui.widget_replace_content` 一次候选替换整棵子树，Undo 恢复完整旧内容。
`ui.properties_set`、批量布局、删除、重排和重设父级均发布一次完整 Project Diff。
容器和 Plot 的「渲染 → 离屏表面」通过同一属性命令写入 `attribute.render-surface`。
`cached` 启用离屏绘制，`direct` 关闭，`Null` 清除覆盖并恢复缺省直绘。
属性合同由 EUI 注册表判定；保存和发布保留节点身份与作品属性，GPU 缓存由当前视图重新建立。
当前文档工程可通过 `ui.widget_paste` 跨文档粘贴独立的 `ui.fragment`，或用 `ui.source`
在同一文档内复制现有子树到指定容器并采用其默认布局。`ui.widget_duplicate` 将副本插到各自源节点之后，
`ui.edits` 的位置覆盖仅作用于副本根。片段粘贴与生成副本保留源样式，遇到无法保留外观的目标样式时整批拒绝。
Grid 和 Dock 自动选择空位。片段自身上限为 8 MiB，文档工程仍要求完整序列化命令不超过 256 KiB。
此路径不复制资源实例、公开 Slot 和行为绑定，独立的 `ui.widget_clone` 仍返回 `Unsupported`。

Plot 通过共享注册表进入 Palette 和 Inspector。默认范围、轴平移／缩放和等比例策略使用普通
属性命令。`plot_curves` 保存系列、目标控件、附件、函数、端口和变量映射，空列表在作者 JSON
中省略。表单在 Draft 中选择函数和所有系数，点击“连接函数到 Plot”才发送一次
`ui.plot_curve_create`。删除 Plot 会在同一事务中退休其曲线。完整资源复制需要同时映射
控件、系列与来源命名空间中的行为身份。

## 按文档分页的作者正文

`UiProjectAdapter::encode_paged_author` 将已校验的 UI 分成文档信息、按稳定控件 ID 排序的
控件页和独立的行为附件。每页绑定 `AssetId` 和页角色，物理页上限为 64 KiB，长记录以有序
续页表示。控件记录保存完整的子边顺序和原 Slot，资源实例与行为附件沿用现行领域结构。
文档信息和单个控件页可独立读取，完整物化仍经原布局注册表和作者预算校验。

`prepare_paged_property_change` 以已校验的 `UiOwningWorking` 为来源，沿用原属性命令与
双向 Diff 规则，产出单控件名称、文本或可见性修改的候选和对应页替换。正式文档
命令通过 ProjectSession 接受，按已验证的语义变化选择控件、文档信息和行为页。
较大的私有内联蓝图与独立 Program 使用同一图和节点页编码，保留节点声明顺序及显示属性；
增加节点时尽量沿用原有页范围。共享行为保存原资源引用。当前首次进入一个 UI 文档会
物化该文档的正文。会话级撤销、关闭与恢复约定见[文档存储设计](../../docs/architecture/document-scoped-project-storage.md)。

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

## Memory-first 会话与只读投影

Cargo feature `memory-first-authoring` 转发给 `blueprint_editor` 和 `cell_project`。
编辑器组合根需启用 `ui_editor/memory-first-authoring`。UI 使用代码注册的 EUI 工厂与样式合同；
保留外部来源的操作必须取得授权 descriptors。挂载资源显示实际的 OverlayPanel 头，调用方
内容按真实 part 分区校验。完整 Inline 图使用 Blueprint 的索引子根；编译及运行通过独立冻结
的作者输入进行。见[Memory-first 作者状态决策](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0030-memory-first-editor-authoring.md)。

固定根的查询可按选中的字段、kind 或页投影当前 Widget。GUI 识别的字段与边记录按真实旧值
局部更新，无法完整解释的变更从正式租约刷新。完整快照、宽查询、导出或运行冻结可能遍历
全部作者数据。测试可用 `UiAuthorWorkCapture` 和显式同线程统计分别观察热准备、冷开、完整
编解码与物化次数。实现入口见[当前根](src/owning_working.rs)、[读投影](src/current_query.rs)
和[项目适配器](src/project_adapter.rs)。

## 复制、身份与验收

`LayoutFragment` 唯一当前 wire 同样使用 generation，`schema_id = "cell.ui.fragment"`，版本 1，
保存 typed node、外部资源引用、公开 Slot 与调用方边。粘贴重新分配节点、实例、公开 Slot 身份，
适配目标父边布局并保留 CSS 有效外观。源文档不存在后仍可粘贴；身份不依赖名称或 Revision。
全资源/包复制经完整 `ProjectDocumentIdentityMap` 重映射资源、Slot、定义与精确 pin；缺少内部
revision 映射明确拒绝，不降级为浮动版本。

```bash
python3 scripts/check_environment.py
cargo test --locked -p ui_editor --all-targets --no-fail-fast --features memory-first-authoring,all-widgets
cargo check --locked -p ui_editor --target wasm32-unknown-unknown --features memory-first-authoring,all-widgets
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

早期抛物线教案配方曾位于 `editor/ui/examples/parabola_lesson.rs`（历史基线 `cce021c8`，当前已删除），使用正式Project Command生成带普通Pure函数、
系数事件、受控Plot和通用函数画廊的可编辑作品；生成物目录与实际版本见
[Plot阶段记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/plot-implementation-progress.md)。它只在example/dev依赖中
读取真实builtin合同目录，生产作者模块不依赖或执行Player。

完整课件的通用 Reference 命令重建、独立进程恢复、Native 和浏览器验收按
[阶段验证记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/parabola-command-rebuild-validation.md)分别登记。
