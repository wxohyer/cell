# Blueprint frontend

Owns the Blueprint editor's registration, author intents, canvas, palette, node and Pin
painting, interaction Draft, GPU pan projection, and runtime message presentation. Author graph and Project Adapter remain in `editor/blueprint`;
ProjectSession, accepted commands and GPU submission remain in the shell/host. The
public modules are `blueprint_actions`, `blueprint_surface`, `blueprint_palette`,
`blueprint_messages` and `inspector_rows`; internal paint/cache modules are public
only where the host's existing integration tests require geometry inspection. Validate
with `cargo test --locked -p blueprint_editor_frontend` and Cell Editor host tests.
`document` mounts [`ui/document.eui.xml`](ui/document.eui.xml) into the existing
Workbench UiScene. The document root is the retained canvas leaf.
Document commands, view navigation controls and runtime status are presented by
the Shell's TitleBar; the canvas has no duplicate floating toolbar.
The Shell passes read-only capability/status values and keeps the sole
ProjectSession and author command path.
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
input/IME buffer. The old Inspector field painting and click handler are removed.
Canvas inline edits still use their existing Draft and the same command queue.
Disconnect mode paints only the registered icon on a transparent background.
Compatible Pin wire fusion has a narrow bright rim and bounded colored glow;
its SDF geometry and GPU paint share the same radii, while hit testing and
command submission remain independent.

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

## Runtime node author presentation

The node palette preserves the original 17 templates and groups. New templates follow
`NodeTemplate::ALL` and the shared category registry; all 52 templates have canvas and
hierarchy presentation. `Handle` and `Resource` Pin colors distinguish typed runtime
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
the existing function/property/event visual groups (41 runtime templates).

## 声明表单与运行调试

`author_members::BlueprintAuthorForm` 是声明表单的 retained 投影，名称、受约束类型选择和
端口/字段/枚举项只构成临时 Draft。确认返回完整目标引用和正式行为操作，由组合根交给
Project Command；成员改名携带原 Port / Field / Variant 引用，不能用名称替换稳定身份。
图局部变量单独绑定 GraphTarget，与实例变量分开。作者版本变化重建表单并退休旧控件来源。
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

`author_members::BlueprintAuthorForm::new_variables` 按完整资源/图上下文投影现有声明，
区分实例变量、图局部变量和函数参数。标量输入使用本地 Draft，Array/Struct/Enum
默认值复用 SlotInspector 的受约束值树；子项编辑不提交作品命令，顶层确认才提交一次
原 variable_set/local_set/interface_set。资源或来源变化退休旧选择及按钮，Busy 保留候选。
名称、类型与引用风险遵守[变量作者契约](../../docs/architecture/blueprint-variable-authoring.md)。

## 当前 UI 控件引用

App 从当前 UI Hierarchy 提交控件引用意图；引用节点菜单按精确作者/画布租约提供获取值与文本。
Frontend 只输出请求，不维护作品正文或运行 Widget。控件名和未绑定提示来自宿主只读投影，
重命名不改变 Binding / Widget 身份。旧 UI 宿主表单已退场，Scene / Prefab 表单保留。
