# Blueprint frontend

Owns the Blueprint editor's registration, author intents, canvas, palette, node and Pin
painting, interaction Draft, GPU pan projection, read-only runtime presentation and messages.
Author graph and Project Adapter remain in `editor/blueprint`;
ProjectSession, accepted commands and GPU submission remain in the shell/host. The
public modules are `blueprint_actions`, `blueprint_surface`, `blueprint_palette`,
`blueprint_messages` and `inspector_rows`; internal paint/cache modules are public
only where the host's existing integration tests require geometry inspection. Validate
with `cargo test --locked -p blueprint_editor_frontend` and Cell Editor host tests.
`document` mounts [`ui/document.eui.xml`](ui/document.eui.xml) into the existing
Workbench UiScene. The document root is the retained canvas leaf.
Document commands, view navigation controls and runtime status are presented by
the Shell's TitleBar. The retained canvas organization strip provides graph-specific
organization and extraction actions; it does not duplicate document save, history or runtime controls.
The Shell passes read-only capability/status values and keeps the sole
ProjectSession and author command path.
Comment and group drags keep their view-only final-position overlay after release,
through temporary Busy/missing command context, until the matching authoritative
target and member positions arrive or the submitted action is rejected. Queuing is
not acceptance: an intent cleared before dispatch retires its overlay. Presentation
uses frozen coordinates rather than adding a delta to a newly delivered author
position; expected group coordinates come from the existing owner reducer so f32
rounding follows the actual command. A new gesture cannot reuse an old acknowledgement.
Declaration and nested-default forms compare each retained control before mutable Scene
access. Identical values preserve layout, mesh, focus and local Draft buffers; hidden
Workbench pages defer Widget projection while the Host still consumes author receipts.
The reuse/library page shares the already-qualified definition by `Arc` and presents
its final navigation/host-control policy once; it does not enable then disable the
same buttons on each frame. Its retained definition still requires the original
project revision, author cursor, session generation and permission proof.
`BlueprintDocument` explicitly delegates its disposable snapshot lifetime to its actual
canvas views: closing the last document canvas releases its
source, metadata and unissued presentation intents even when Shell sidebar observers
remain. Split canvases share ownership; independent UI/Scene embedded views retain their
own projection until their own last canvas closes. General `BlueprintViews` also supports
sidebar-only consumers and retains its source until the caller explicitly retires it.
ProjectSession continues to own all
accepted or in-flight author commands.

Graph trials use the Host's sole `ApplicationRun` / `RunSession` execution path.
The frontend does not compile or execute an author graph, own a Delay continuation,
or cancel a frozen run when the current author Tab or revision changes. The Shell
TitleBar reads actual application status and matches the trial's project, asset and
graph identity; runtime messages retain their authorized Run/Owner source through
the shared Host output dispatcher. `blueprint_messages` is presentation only.
`BlueprintViews::zoom_factor` reports the last presented logical-pixel scale
(1 means 100%, a 1:1 view). `set_zoom_factor` and `zoom_by` queue view navigation
for the canvas's next input/frame, centered on the current canvas and limited to
10%–800%; `requested_zoom_factor` distinguishes that pending intent from the
presented value. After an accepted request the Host calls `invalidate_changed_views`
on the retained scene; it projects navigation before any immediate render, while
pending navigation also requests a frame until consumed. Pointer drafts are cancelled before navigation; accepted author
commands and history remain owned by ProjectSession. Device zoom shares the same
actual-scale limits. `fit_canvas` retains automatic fitting and may report less
than 10% for a large graph.
`blueprint_actions` re-exports the core `BlueprintEditKind` intent; the semantic
target/argument mapping now lives in `editor/blueprint::author_commands` rather
than the application controller. Canvas/palette still own the interaction Draft.
`hierarchy::roots` projects the author graph into stable keyed TreeNode rows for
the shared hierarchy Widget without holding a second graph copy.
The live Workbench hierarchy and node-library mount points are owned by
[`ui/hierarchy.eui.xml`](ui/hierarchy.eui.xml) and
[`ui/palette.eui.xml`](ui/palette.eui.xml), contributed through `REGISTRATION`.
The tree rows and searchable node cards remain specialized retained controls.
The Workbench Inspector slot is declared in
[`ui/inspector.eui.xml`](ui/inspector.eui.xml). The core
`editor/blueprint::inspector_schema` projects typed node-family fields and parses their
values into one author intent. `inspector_rows` mounts retained TextInput, Checkbox and
Select templates by project/asset/node/field/editor identity; an ordinary author
revision changes values without rebuilding the widgets or overwriting an active
input/IME buffer. Canvas inline edits use their local Draft and the same command queue.
Function-library catalog cards carry the exact callable identity when searched or dragged;
replacing the catalog retires the old drag. Library inputs and parameters use the same
retained Inspector rows and revision-bound `SetProperty` queue. Text changes stay in the
local Draft; validation/revision rejection preserves its original lease until explicit
cancellation or acceptance. Reset removes only an explicit override, without manufacturing
zero/false for an absent default. Connected inputs are marked `已连线`; their editable
value is the fallback used after disconnect, never the upstream runtime value. Regression
coverage lives in `inspector_library_tests` and the palette tests; actual Native/Web
authoring and save/reopen acceptance is recorded by the application milestone report.

M4B nominal library types are readonly declaration choices. `SlotTypes::from_definition`
validates the actual Definition snapshot; `SlotTypes::from_public_signature` validates an
actual export contract for a resource constructor. Both retain whole `LibraryImport`
descriptors. `libraries` keeps direct library import identity; `imported_libraries`
additionally keeps the actual outer public ImportId. Nested Struct, Array and tag Enum
Drafts retain the corresponding `LibraryType` / `ImportedLibraryType` at every child,
using descriptor FieldId and VariantId choices. Library name, version and type name
are displayed without inferring that an implementation is installed.
The same SlotRequest / author member Command path handles confirmation; cancellation
discards the Draft. No library declarations are rewritten as local types or JSON text.
Wire hover, release and pending paint use Definition's source-aware compatibility rule;
library types without authorized metadata cannot acquire a compatible preview.
Typed Task execution/profile and compound defaults/parameters share the actual library
contract. Library Record/List/tag Enum, Color and Vector fields open the existing bounded
Slot form as a local Inspector Draft. Paths retain declared FieldId/VariantId and complete
library import addresses; finite HDR Color values are not clamped. Number32 leaves show
short f32 text while the candidate retains its canonical bits; ordinary f64 and Vector keep
full precision. Confirm validates/normalizes the whole candidate before the original
revision-bound SetProperty queue; Reset removes only the override. Busy, a rejected write
or a new revision preserves the original Draft lease, and cancellation never undoes a
submitted Project command. The form does not emit behavior.slot_* operations for these
function fields. Frontend tests and actual Native/Web GUI acceptance remain separate gates.
Disconnect mode paints only the registered icon on a transparent background.
Compatible Pin wire fusion has a narrow bright rim and bounded colored glow;
its SDF geometry and GPU paint share the same radii, while hit testing and
command submission remain independent.
Wire endpoints and Bezier handle lengths use the same canvas zoom. Cached drawing,
ordinary/routed wires, named stubs, drag previews and hit geometry share the
scale-aware curve sampler; zoom changes tessellation density, not curve shape.
Stroke widths and pointer hit tolerances remain screen-space interaction values.

## 当前画布组织入口

`blueprint_debug` provides independent read-only breakpoint presentation. The Host binds
`BlueprintDebugContext { project, asset, definition, graph, session_generation,
config_generation, source }`; `source: Option<blueprint::DefinitionSourceKey>` preserves
an exact frozen version, and `config_generation` is the personal breakpoint configuration
lease, not an author revision. A pinned canvas needs no `BlueprintEditContext`.
`BlueprintViews::{set_debug_context, debug_context, debug_canvas_widget, debug_node_ids,
set_debug_markers, take_debug_request, request_toggle_selected_breakpoint}` are the
integration entry points. Contexts and requests are re-exported from `blueprint_surface`.
The Host synchronizes the authorized graph, context and marker projection before input;
it refreshes configuration generations on both the main and pinned canvases without
discarding the pinned source. Hiding a view retires its menu and debug context.

`BlueprintDebugRequest { context, node, action }` uses `blueprint_editor::NodeId`
(the canonical author `BlueprintNodeId`, not the VM `blueprint::NodeId`). Actions are
`BlueprintDebugAction::{Toggle, SetEnabled(bool), Remove}`. The unified Input Host routes
F9 only to the focused canvas using `debug_canvas_widget`; this frontend only enqueues
the selected-node intent. Menus cover every visible real node, retaining event-once and
widget getter items where available. Context/configuration changes, graph projection
replacement and missing nodes reject delayed debug actions; each menu opening uses fresh IDs.
Synthetic group boundary visuals never enter the real-node set.

`BlueprintBreakpointMarker { node, configured, enabled, bound, current }` is a host projection only:
red filled badges are bound, amber outlines unbound, gray crossed badges disabled, and
gold borders indicate the current node. A pause cursor without a breakpoint uses
`configured: false`: it draws only the gold border and the menu offers add, not remove/enable.
Marker changes use a separate repaint generation
and are drawn after cached node/pan meshes. Equal projections do not request another
repaint. No breakpoint request enters author edits, document history or persistence.
Focused regression cases live in `blueprint_debug` and the canvas test module; runtime
binding, Native/Web interaction and new-project save/reopen acceptance belong to Host QA.

函数子图以唯一的“函数入口”和“函数返回”显示接口；输入参数是入口输出，返回值是返回节点输入。
两个节点由右侧函数声明管理，不出现在普通新增节点库中，节点 Inspector 的签名字段只读。
函数图的新建、抽取和声明确认直接使用新结构，不提供旧函数升级按钮或转换通道。
已有旧蓝图可废弃，但不会自动删除；事件入口不作为函数入口编译。

组织控件由 [`ui/organization.eui.xml`](ui/organization.eui.xml) 挂在 retained canvas，
右键点击画布打开组织菜单；右键拖动仍是视图平移。工具栏与菜单复用正式 `cell/editor/*`
图标及完整 `BlueprintEditContext`，旧选区、画布几何或作者租约不能被迟到事件重新解释。

- 多选节点后，工具栏提供左对齐和水平等距；右键菜单提供六种对齐、水平／垂直等距。
- “布局”预览选区；没有节点选区时预览整个图。菜单也可明确选择整理选区或整个图。
  “确认”才发出一次组织 intent；“取消”或 Escape 丢弃预览，不提交作者修改。
- “注释”使用选区创建带真实成员引用的注释框；拖动注释标题时，框与成员节点始终按
  同一画布增量平移，无需额外开关。拖动仅更新 Draft，释放通过一次 `TranslateComment`
  命令原子移动注释框、成员及完整包含的折叠组；逻辑节点与连接不变。
- “折叠”创建引用真实节点的组，隐藏组内节点并将跨组 wire 投影到边界 sockets，
  不创建运行逻辑包装节点。拖动组产生一条包含真实成员位置的 `MoveMany` intent。
  双击组进入其内部图视图，面包屑显示父链，“返回上层”离开；“展开”移除组容器。
- 区块内固定显示“输入”和“输出”两个边界节点，即使没有引脚也保留节点。
  已有跨边界执行／数据连线自动映射；选择内部节点后，右键菜单可添加各真实 Pin
  到输入／输出接口，或取消主动暴露。输出数量允许为零到多个，不强制执行出口。
  返回父图后可直接从卡片边界 Pin 接线，复用真实 Pin 身份和普通 Connect Command。
  区块内的边界节点是只读投影，未连接参数通过菜单绑定到真实内部 Pin，不通过
  新建运行节点或伪造连线建立第二套图；取消主动暴露不删除已连接的真实边。
- 双击真实 wire 创建或追加 route point；拖动 point 只更新本地 Draft，释放才发出
  一次 `PutRoute`。命名 route 使用原 `ConnectionData` 和稳定 `PresentationId`，
  以带名称的两端 stub 展示，不生成同名逻辑节点或通过名称重连。
- “抽取”产生普通函数抽取 intent；右键菜单还提供纯函数与异步任务选项。
  `BlueprintEditKind::ExtractFunction { nodes, name, task, pure }` 交给正式作者 Command，
  frontend 不自行复制函数正文或改写连接。

标题输入配合“改名”修改选中的注释、组或 route；“移除”移除选中 presentation 对象。
组织数据位于作者图的 `GraphData.presentation`，节点逻辑数据不存储绘制 position/size。
Canvas 使用 projected `BlueprintNode` 几何，缺省几何由作者投影提供。

`blueprint_editor::organization::OrganizationOperation` 是共享序列化操作契约。
GUI 排队 `BlueprintEditKind::Organize { operation }`，正式请求为图作用域的
`blueprint.organize`，参数 `blueprint.organization` 为 `Text(JSON)`。
`reduce_organization` 先生成并校验候选 presentation；`apply_organization` 原子安装候选。
真实节点的批量移动由 Command 适配器调用 `apply_member_move`，统一更新成员与随动组位置。
这些 reducer 不建立独立历史或持久化通道。

## 注释／组属性 Draft

选中注释标题或折叠组卡片后，点击工具栏“尺寸/颜色”，打开
[`ui/organization-properties.eui.xml`](ui/organization-properties.eui.xml)。
注释提供宽、高、ColorPicker 与归一化 RGBA 数值；组提供宽、高。
尺寸必须是 1–10000000 的有限值，RGBA 必须是 0–1 的有限值。

字段值只形成本地 Draft 并绘制预览，组尺寸预览同步边界 wire sockets。
“确认属性”校验候选后发出一次 `PutComment` 或保留原身份的 `Collapse` intent；
未改变的值不提交。“取消属性”或 Escape 关闭 Draft，不排队 Command。
未操作的 ColorPicker 不将作者浮点颜色量化写回；8 位色板选择才按所选值归一化。

同一对象被修改或删除时保留字段、文本和冲突提示，禁止自动 rebase 或使用新作者版本强行提交。
只有完整图身份不变且目标对象 readset 相同的刷新可以续租；图切换退休 Draft。
属性、布局和 route-point Draft 都计入 `has_unconfirmed_draft` 与 `has_active_interaction`，
由 Host 用于运行／自动保存的交互门控。Frontend 不直接写作者文档。

组合根可使用 `BlueprintViews::begin_organization_properties(context, id)`、
`confirm_organization_properties()`、`cancel_organization_properties()`。
控件由 canvas 创建、维护 source lease 并路由动作，无需 Host 另建作者属性模型。

## P4 调试现场展示

[`debugger_inspection`](src/debugger_inspection.rs) 提供纯展示 API，
同时从 `debugger` 重导出 `DebugInspectionModel` 和 `DebugValueRow`。
Host 构造 `DebuggerModel.inspection`；模型派生 `Default / Clone / Debug / PartialEq / Eq`。
旧 `DebuggerModel.stack / variables` 字段保留供现有 Host 构造，面板不再读取它们。

`DebugValueRow { group, name, type_name, value, state }` 的字段全部是 `String`。
`DebugInspectionModel` 字段如下：

| 字段 | 类型 |
| --- | --- |
| `frames`, `pin_choices`, `watches`, `trace`, `history` | `Vec<String>` |
| `selected_frame`, `selected_pin`, `selected_watch`, `selected_trace`, `selected_history` | `Option<usize>` |
| `frame_values`, `instance_values` | `Vec<DebugValueRow>` |
| `watch_detail`, `trace_detail`, `fault`, `status` | `String` |
| `trace_enabled`, `can_inspect`, `can_watch`, `can_record`, `truncated` | `bool` |

新增 `DebuggerIntent`：`SelectFrame(usize)`、`SelectWatchPin(usize)`、`AddWatch`、
`SelectWatch(usize)`、`RemoveWatch`、`ToggleTrace`、`ClearTrace`、`SelectTrace(usize)`、
`SelectHistory(usize)`、`InspectLive`、`RevealSource`。原控制与个人断点意图保持原入口。

[`ui/debugger.eui.xml`](ui/debugger.eui.xml) 将启动、目标选择、暂停、继续和单步置于固定顶部，
个人断点区移至可滚动内容底部；按钮行按 280 像素窄面板组织。
调用栈、Pin 候选、监视列表、轨迹和保留现场使用 retained `Select`，详情使用固定高度
滚动视口内的只读 `Label`。帧值和实例值使用原生 `TreeView`；组下按变量名列出值行，
类型显示为 secondary，状态显示为 badge，并提供独立的“类型／值／状态”子行。
刷新保留相同展示 key 的展开与选择，不把 Tree 的选择或激活转为修改意图。
帧值按 `parameters / locals / returns / temporaries` 分组，
按此顺序显示中文组名；其他 `group` 保留 Host 标题，实例值独立展示。
每个值区最多显示 16 行，名称、类型、值和状态分别有字符上限；详情最多 720 字符与 12 行。
Host 查询截断或前端展示截断均有提示。选择器标题最多 64 字符，选项仍保留原投影索引。
完整 typed ID 和 fingerprint 不应作为展示名称传入；名字、类型、标量和脱敏由 Host 映射。
此面板不求值、不解析私有 Value，不持有 VM、作品正文、用户配置或第二套执行历史。

Host 在调用、暂停、来源或保留现场租约退休时重建 `DebuggerView`，再挂载和同步；
模板实例为全部新增控件分配新 Widget source，旧来源事件不进入新视图。
同一有效租约内刷新使用 `sync` 保留控件，Host 仍须依据投影索引重新验证完整帧、Pin、
监视、轨迹或历史身份。空或非法 selection 不产出意图，越界模型选中值显示为空；
添加和移除监视要求对应有效选中值，能力布尔值仅控制展示，不能替代 Host 授权。
记录开关显示 Host 的实际 `trace_enabled`，不会在前端乐观翻转；清空和移除只发送意图。
轨迹和保留现场在 Completed / Faulted 后仍由 `can_inspect` 与 Host 字符串投影展示；
记录开关只要求 `can_record`，不额外要求暂停或存活调用帧，Watch 修改只要求
`can_watch` 和有效选择。故障历史选择仅发送 `SelectHistory`，不恢复或控制已退休任务。
运行启动前的默认 capture policy 由 Host/runtime 安装，不属于前端模型或持久配置。
调用帧选择器旁的“定位所选现场源码”（`debug-reveal-source`）发送 `RevealSource`，
仅以 `can_inspect` 门控。Host 根据所选调用帧、轨迹或故障现场验证实际 site 并打开
确切冻结源码；前端不创建暂停租约，模型无需新增字段。

新增包内回归覆盖事件路由、全部新增旧 source 拒绝、空选择、只读值区与展示预算。
本次前端交付未执行构建、测试、Native/Web 或当前格式项目验收，也未提交；
App/runtime/core 接入、身份与租约校验、记录预算、保留现场及实际应用验收由组合根负责。

## Event testing

Secondary click on an event node opens “触发此事件一次”. The menu retains the full
context and node identity, and retires on navigation or an input-draft transition.
The frontend emits `EventOnceRequest`; the Host validates and compiles it. Ordinary
node/blank secondary dragging continues to pan. Parameter input is not synthesized.
UI behavior testing belongs to the Host and runs the complete current UI continuously.

## Graph identity

The Host supplies `BlueprintEditContext.graph: GraphTarget`. Graph trials resolve the
same author identity through the application RunSession. The sole target,
`Definition { definition, graph }`, identifies a specific owned definition graph.
Canvas, Inspector rows, palette drops and pending edits retain that complete identity.
Execution keeps its independently frozen source; author navigation does not stop a run. A same-asset graph switch retires old input, geometry,
zoom requests and presentation receipts; already dispatched Project results remain
owned and consumed by the Host.

`BlueprintEditContext::view_key()` exposes the project/asset/graph navigation key.
Canvas pan/zoom preferences are locally retained per key (bounded to 128 entries),
without author Revision or history changes. Host user-state persistence can use
the same key. No graph switch creates or rewrites an author definition.

`BlueprintViews::inspector_identity` returns only the valid author context and
single selected node, using the same identity checks as the Inspector snapshot.
It does not construct field values or choices. `semantics_interaction_blocked`
checks the current Canvas through EUI's bounded structural reader; absent or stale
geometry, unsupported ancestors and an active interaction block admission.
The Inspector rows' `semantics_target_blocked_by_draft` permits an existing mode
Draft to receive its own choice/confirm/cancel, while other Drafts, a submitted
edit or selection navigation block it. These read-only helpers supply Host
admission checks; the Host retains source/permission checks and the original
Inspector actions still submit the existing Project Command.

## Runtime node author presentation

The node palette follows `NodeTemplate::ALL` and the shared category registry, with
canvas and hierarchy presentation for each registered template. `Handle` and `Resource` Pin colors distinguish typed runtime
values from the existing `Object` string. Dynamic Pins come from the authored
`dynamic_pins` signature, including owned labels, data types and `PortId`; the frontend
never fills a node with a fixed set of `Any` ports. Declaration rebinding, stable Pin
identity, connected-port rejection and node height belong to the shared author helper.

`inspector_metadata::BlueprintInspectorMetadata::new` validates a read-only
`Arc<BlueprintDefinition>` and actual `HostOperationSpec` catalog for the full
`BlueprintEditContext`. The composition root obtains them from the authorized owner
image, then calls `BlueprintViews::set_author_metadata` after synchronizing the author
snapshot and edit context. Metadata does not hold a second author document or history.
Delayed metadata for another asset, definition, graph or revision cannot provide choices.
Every current palette template uses that graph identity and the same write gate.
Pre-baseline documents are rejected by the owner codec rather than exposed as a second canvas format.

Reference, host operation/version, conversion and comparison fields use the shared
`inspector_schema` projection. Missing declaration metadata makes these fields read-only.
Declaration selectors display names and map opaque keys to exact typed values. Keys
include the metadata lease, node and field; stale keys and UUID text cannot create an
edit. Derived Host versions stay read-only. A valid choice goes through
`parse_typed_field` and the existing `BlueprintEditKind` queue / `BlueprintAuthorPlan`
into the Host's Project Command. Selecting the existing value does not submit a write. The shared `未绑定` option clears a
reference through a typed Null command; removing connected ports still requires an
explicit rebind.
The canvas inline editor remains for its scalar fields; runtime references use the
retained Inspector instead of a UUID text popover.

Graph trials use the current graph identity. Project `RunSession`, frozen input
resolution and runtime instances are owned by the composition root and runtime crates;
the frontend does not read a Widget to resolve execution state.

Public-interface nodes (`PublicCall`, `GetPublicProperty`, `SetPublicProperty`,
`SubscribePublicSignal`) use the owning definition's validated imports as typed
Inspector choices. The subscriber's receiving event is constrained by the import
signature; UUID text is not an authoring input. Their palette and painting share
the existing function/property/event visual groups.

## 声明表单与运行调试

`author_members::BlueprintAuthorForm` 是声明表单的 retained 投影，名称、受约束类型选择和
端口/字段/枚举项只构成临时 Draft。确认返回完整目标引用和正式行为操作，由组合根交给
Project Command；成员改名携带原 Port / Field / Variant 引用，不能用名称替换稳定身份。
图局部变量单独绑定 GraphTarget，与实例变量分开。结构变化需要重建时退休旧控件来源；
无关节点编辑通过下述 readset 校验保留控件、焦点和 Draft，而不是每个作者版本都重建。
Library 声明使用真实 Definition 上下文，图为可选；零图资源仍可创建函数、任务和类型，
图局部变量只有实际图可用时启用。新局部变量发送显式有界类型初值；已有变量改名保留原初值。
应用通过授权异步读取固定项目、文档、会话和作者游标租约，Busy 保留 Draft，确认仍只提交一次 Project Command。

`debugger::DebuggerView` 仅展示由 Host 授权的运行、实例和调用目录，返回暂停/继续/步进等
设备无关意图。应用持有 Runtime 的单调调试租约，按分帧调度推进原 Invocation，不建立第二
执行器。调用栈分别显示参数、真实图局部变量、返回值和临时值。文本默认隐藏，集合仅显示
类型标签，私有值不进入公共 `run.observe`。新租约重建控件来源，以拒绝旧按钮/选择事件。

`slot_inspector::SlotInspector` 编辑实际宿主的实例参数。值路径由已授权的类型/值元数据生成，
提供标量、向量、颜色、数组、结构体、枚举及已声明绑定的受约束输入；禁止输入任意类型 ID
或 JSON。路径切换、取消和结构变化退休旧字段控件。递归默认值构建限制深度 32、节点
16384，展示路径最多 4096，字段文本最多 16 KiB、整个值文本最多 2 MiB。
`default_value` 仅产生可丢弃的编辑候选，不代表资源默认值权威。

共享来源选择先读取实际 Library 的声明和宿主局部对象，再暂存完整 BindingRef / VariableRef
参数。点击“应用来源与参数”提交一条正式 `behavior.source_set`；不同代码来源需要明确
`behavior.rebind`，重新建立槽身份。参数缺失或非法时整条命令拒绝，不保存空的失效实例。
“打开共享库当前版本”经授权 metadata 读取后走正常资源导航；它不把历史 pin 冒充当前作者图。

## Color 常量

复用现有“数据 → 颜色常量”模板及 Color 输出，Inspector 色块打开与 UI 共享的
`editor_ui_shared::color_editor` 候选控制器和 EUI ColorPicker。RGBA 使用 0–1 有限数值，
文本四分量入口保持兼容；色板、RGBA 和 Alpha 修改仅更新本地 Draft，点击确认才经
原 `blueprint.value` 提交一次 Command。取消、选择或作者版本变化丢弃候选，已提交请求
仍由原 BlueprintViews/ProjectSession 消费回执。节点色块以棋盘显示全透明状态。

作者颜色保持 `NodeProperty::Color([f32; 4])` 的原 JSON 表示，数值编辑不先量化为 HEX；
8 位色板操作按所选颜色转换为归一化值。连接 Color 输出到 PrintString 的颜色输入使用
原 Color 类型及 Pin 身份。UI CSS 色编辑继续保留 HEX/token/none
和原 8 位保存规则。

## 当前变量面板

Workbench 右侧 Functions／Variables tab 使用 `author_members::BlueprintAuthorForm`。
声明列表是 `eui::TreeView`，行 key 采用稳定声明身份，选择后在同一面板的 Inspector 表单编辑，
没有可编辑 UUID 字段。

`BlueprintAuthorForm::new_variables` 按完整资源/图上下文投影现有声明，
区分实例变量、图局部变量和函数参数。标量输入使用本地 Draft，Array/Struct/Enum
默认值复用 SlotInspector 的受约束值树；子项编辑不提交作品命令，顶层确认才提交一次
原 variable_set/local_set/interface_set。资源或来源变化退休旧选择及按钮，Busy 保留候选。
名称、类型与引用风险遵守[变量作者契约](../../docs/architecture/blueprint-variable-authoring.md)。

## 当前函数／成员面板

`BlueprintAuthorForm::new_functions(context, definition, theme)` 返回 `(WidgetRef, Self)`，
列表仅包含 Function／Task，初始化时选择当前 graph 对应的声明。
Inspector 提供名称、参数及端口顺序、函数 pure 和 public/private visibility；Task 不允许 pure。
参数重命名和排序保持真实 `PortId`，不能用新名称重新解释既有 wire。

选中有实际正文 graph 的 Function／Task 后，“打开函数体”产生
`MemberFormEvent::OpenGraph(GraphTarget)`。Host 经正常 graph 导航切换 canvas，
保留完整 Definition／Graph 身份；这不是作者修改，不要求 edit 权限或新增历史。
旧 lease 的提交仍拒绝，导航不将旧表单重新绑定到无关声明。

组合根的 retained 刷新使用 `new_functions_shared`／`new_variables_shared`，传入
`Arc<BlueprintDefinition>`，避免每次节点编辑克隆整个 Definition。
`refresh_unchanged_context(new_context, latest_definition)` 仅在同一 project、asset、definition、graph
及相同声明 readset 下续租：interfaces、variables、types、imports、bindings、events 和当前图 locals
必须相同。成功时保留 tree、控件 ID、焦点和 Draft，同时更新到最新 Definition Arc，
不保留过期函数正文。脏 pure toggle 还保守比较全部 owned logical graph bodies，
防止选中函数或传递 effect body 改动被误判为无关更新。
验证不能续租的脏表单返回冲突并保留 Draft，不能任意替换最新 revision 绕过校验。

## 当前 UI 控件引用

App 从当前 UI Hierarchy 提交控件引用意图；引用节点菜单按精确作者/画布租约提供获取值与文本。
Frontend 只输出请求，不维护作品正文或运行 Widget。控件名和未绑定提示来自宿主只读投影，
重命名不改变 Binding / Widget 身份。旧 UI 宿主表单已退场，Scene / Prefab 表单保留。

## P4 验收更新（2026-10-12）

当前 P4 Native 验收状态以本节与
[实施记录](../../docs/development/blueprint-debugging-implementation-2026-10-11.md)为准，
替代此前验收待补的阶段说明。已通过真实三层帧选择、分组值与默认脱敏、Pin 未求值／
缓存／帧返回不可用、循环轨迹、冻结源码定位和故障历史再选择。App 调试页默认位于
右侧高侧栏，避免运行中的固定底部高度挤掉现场区域；用户已有停靠偏好仍保留。
两份当前格式新 QA 的作者字节及发布 HEAD 验收前后不变。Web 仅编译通过，
既有 GPU 测试仍忽略，未声称浏览器或 GPU 像素验收通过。

调试展示仅缓存上一份只读 `DebuggerModel`，相同模型同步不访问可变 Widget，
避免把无变化的状态观察变成 UiScene 失效。有效调试意图会退休该展示缓存，
使被 Host 拒绝的本地选择也能恢复到当前授权模型。Host 在调试视图隐藏、
切到其他工具或折叠时继续处理运行、授权和断点状态，只延后 Widget 投影；
重新显示时按当前租约恢复，变化的来源仍退休旧 Widget 身份。


M6B2a 的 LibraryCall Inspector 增加“对象绑定”Reference selector，选择当前定义真实
LocalTarget Binding，或清为空。选项保留 opaque selection key，沿原离散选择一次
`SetProperty` / Project Command；打开后取消弹出层不改作者。Value/parameter 的连续输入
仍使用原 Draft。运行模型或 Widget 当前值不成为选项或作者来源；具体 UI 类别、完整来源和
授权分别由 owning Adapter、Compiler 与 Runtime 再核验。

M6B2c 的同一 LibraryContext selector 也支持 UI 公开 Number 属性，选项只来自 owning
Adapter 已核验的 `LibraryBindingContext.public_ui_imports`，携带原 Definition ImportId。
标签为“公开 Number 属性”，未配置与清空仍使用 Null；只读属性不出现在写 Task 选项中。
接收者保持画布保留 Handle pin 的实际数据连线，Inspector 不读 Widget 当前值或制造运行实例。
选择沿原 opaque key、revision lease 与正式 Command 队列；同选不写，取消不产生作者历史。

LibraryCall 的业务错误 Inspector 选择器沿同一 `SetLibraryErrorMode` 作者意图支持
已声明错误的 Compute Task 和精确 `cell.sync-number-errors.v1` Function。
选择只修改本地 Draft，取消产生零命令；确认提交一次原 Project Command，待原回执推进投影。
同步捕获新增的执行分支和错误口来自 Definition 签名，不由前端创建端口或修改作品正文。

Declaration icons follow the actual interface kind and purity: Function, Pure Function, and Task
use the corresponding B-family function icons. Instance declarations use `instance-variable`;
locals retain `variable`. The retained member-tree comparison includes icon references so a
purity-only change refreshes its icon without changing author semantics. Delay/WaitEvent keep
their delay icon; HostTask/CallTask use the async-function icon.

## P1 声明与几何来源

几何投影由 App 从确切 Project root lease 读取当前节点/组。`BlueprintEditor` 持有当前图的
展示数据；Inspector 的 Definition Arc 是声明投影，几何变化可以复用同一份不可变声明。
切图读取新目标图的 typed slice，不从声明投影复制旧图的坐标，也不从 Widget 反推作品。
签名、成员或结构变化继续按其真实依赖失效；几何和普通 UI 字段不会把声明缓存冒充新作品正文。

`set_author_metadata_source` 把原来已验证的相同 Arc 绑定到新授权上下文。
验证备忘只弱持该 Arc，并比较项目、资产、图成员、Host 操作目录和库绑定来源；它不授予写权，
也不保活已关闭的作者 root。重新激活同一来源不再完整验证 Definition；不同来源仍完整校验。
声明表单对相同共享来源只续当前上下文，保留原控件及本地 Draft。确认仍走一次正式 Command，
取消不产生作者提交。实际构建、独立回归与真实 GUI/Web 结果见
[P1 阶段记录](../../docs/development/large-document-p1-progress.md)。

P1 的普通移动与 Undo/Redo 通过 `BlueprintGeometryReceipt` 更新 App 和画布各自独占的
可丢弃展示缓存，仅传坐标、尺寸、可选 presentation 的存在性和受影响组。
冷安装／切图单列一次完整图展示复制；普通几何补丁不会为取得可变引用而复制整个图。
App 先校验确切 lease 与完整 Diff；前端再核旧展示值以及真实新来源中的局部后像。
若外部仍强持旧展示快照，热补丁明确拒绝并重新投影，旧快照保持不变。
确切几何接受的 before／after、cursor 与 root 连续边会保留到该次完整投影；只有新来源与局部后像
实际匹配后才发布，让等待中的 pointer Draft 继续按原 exact-old 规则确认。接受尚未投影时不发布，
非本地跳变与内容变化不凭这条几何证据续租，也不会重发已接受的 Command。
Pan／Wire 派生缓存只弱持图来源，不保活作者或旧展示根。弱引用脱离后，用有界的纯几何
快照逐字段比较节点形状、连接、分组与路由；标量交付保留未变的连线和命中几何，实际几何
变化仍重建。快照不保存作者标量、声明正文或强图引用，超出预算时放弃复用证明。
实际 clone 次数及所复制节点／边数来自 `BlueprintEditor::clone` 的显式 opt-in 计数。
仍存在的线性节点查找与绘制遍历不属于零 clone 承诺，也不表示已实现 P2 分页／空间索引。
结构编辑仍可退回原完整 Adapter；其结果是字节工作根时，下一条受支持操作首次建立 typed 工作根
属于一次冷开启成本，需与该次结构修改单列。完成正式预热后的连续普通属性／移动／历史补丁
必须保持完整 Definition／Layout／图 clone 与全文 codec 为零，不能以反复冷开解释普通路径成本。

`BlueprintContentReceipt` 将同一来源协议用于 Title、受限 Enabled 与固定签名字面量：
Float、Integer、Boolean、String／Text／Name、Color、Vector；浮点与向量分量必须有限，
FunctionEntry／Return 的 Enabled 不进入此展示快路。Object、Duration、FormatText、
PrintString、LibraryCall、声明、引用、签名和结构编辑沿原完整语义路径。
App 以闭合 Diff、节点完整静态形状和确切新 root 证明补丁，画布以 before-source Weak、
实际 cursor 边及 after root 绑定旧展示来源；节点属性比较保留浮点零的符号。
内容更新脱离 Weak 来源并失效布局／连线／平移／命中派生缓存，不把旧 allocation 身份当成新正文。

内容编辑可复用已证明不变的声明集合，但原 Definition Arc 的函数正文资格会失效。
Functions 与 BehaviorReuse 保留 Dirty Draft，暂停刷新续租和确认；取消后显式重开，
从确切 Project 来源完整读取才恢复资格。几何及普通 UI 字段不触发这项语义资格失效。
