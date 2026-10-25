# UI frontend

Owns the UI editor's registration, author canvas, widget palette, hierarchy, layout
Inspector, slot interactions and retained preview. The UI stays visually aligned with
the M0 current running screenshot. UI author document and Project Adapter remain in
`editor/ui`; ProjectSession, accepted commands and GPU submission remain in the shell/host.
Public entries are `DESCRIPTOR`, `UiAuthorViews`, `UiAuthorAction`, `LayoutPreview` and
`UiFontReceipt`. The Workbench Inspector shell is declared in
[`ui/inspector.eui.xml`](ui/inspector.eui.xml), with keyed field templates under
`ui/inspector_*_row.eui.xml`. `inspector_rows` owns transient focus and revision-bound
edit leases; `inspector_schema` projects stable keys, and
`ui_editor::slot_inspector` parses Slot fields. Alignment and anchor presets use
shared `eui_components` controls. Confirmed edits become one Host Project Command. Validate
with `cargo test --locked -p ui_editor_frontend` and the
Cell Editor integration tests. The app's UI ProjectController adapter is still pending
Shell slimming in M5; this crate must not grow a second author document or undo history.
Inspector confirmations keep bounded per-field Pending / Rejected feedback. Same-frame
Enter/blur duplicates are coalesced before dispatch; later Busy or stale candidates keep
their text and require explicit reconfirmation, preserving the original lease. Completion
must match the authoritative field projection (Slot values use the domain normalizer),
not merely an unrelated revision change. Editor cancellation discards only the focused
local candidate and preserves dispatched requests; Modal and Preview focus stay scoped.
Identical Inspector presentation reuses the retained controls without mutable Scene visits.
The comparison includes full target/value/permission/error, focus and visual theme data;
actions and receipts invalidate the disposable cache. Pending receipts still run their
existing reducer, while stable rejected candidates retain their text and diagnostics.
Selection round trips restore the title control binding even when the final snapshot is equal.
Sidebar rebinding compares the exact shared source before any mutable Scene lease.
A repeated source keeps the widget-path index and idle tree clean; a real source change
retains the existing replacement, stale-input retirement and search-focus handoff path.
`inspector_schema` now projects basic widget, parent, multi-selection, parent Slot,
Anchor preset and size-unit rows with stable keys and editor kinds. The fixed
Inspector background remains a retained leaf to preserve the current Workbench
appearance; editable fields are separate declarative controls in a scroll container.
Slot fields are mounted in a declarative `Collapse`, with a nested 边距 group
for the existing four `item.margin` values (the equivalent of parent Slot padding).
Its editable header displays one number for equal sides, or comma-separated
left, top, right, bottom values. Confirming one finite number sets all four sides;
confirming four finite numbers sets each side in one existing Slot command.
The header remains editable when folded. Overlay slots place horizontal and vertical
alignment immediately after the margin group; both use shared guide-and-bar icons.
Folding is presentation-only and keeps field IDs, values and command leases; root
widgets have no Slot group. The anchor picker shows the current preset icon and
opens a three-column, four-row vector-icon grid. Custom anchors and mixed selections
are displayed explicitly; selecting a preset still submits one existing layout command.
The live [`ui/document.eui.xml`](ui/document.eui.xml) mounts the typed author canvas
as the document root. The document has no local toolbar or floating tool hit region.
The Host's TitleBar presents grouped mode, save/history and zoom/fit tools plus the canvas-size control. `UiAuthorViews::mode` and
`activate_titlebar_mode` preserve the original preview interaction/clipboard
lifecycle; `toolbar_state` projects the original save capability and canvas-size
label. Typed `UiAuthorToolbarAction::{Save, ZoomOut, ZoomIn, CycleCanvasSize}` enters
`activate_titlebar_action`, using the current document state.
Saving still queues one revision-bound `UiAuthorAction::Save`; zoom and canvas-size
changes remain view operations. These tools are mounted only in the Host TitleBar.
`document::UiDocument` owns the applied author revision and is the sole installer
of its preview body/font patch. Sidebar rebinding and tab activation reuse that
preview; dropping the document releases it even if sidebar handles remain.
`hierarchy_intent` plans UI tree drops from the immutable LayoutDocument and
returns a typed reorder/reparent request for the Host's one Project Command.
`hierarchy::roots` projects the author widget graph into stable keyed TreeNodes
with the current component icons and ordered children. Each node reserves its
known child-link count before recursively appending available children; the
existing missing-link filtering and depth limit still apply. Validation and
Native/Web allocation comparisons are tracked in
[the hierarchy allocation record](../../docs/development/hierarchy-allocation-optimizations-2026-10-25.md).
The retained component library acknowledges only controls/cards rendered in the current
paint. Cleanup through an inactive sidebar cannot discard unpainted geometry or theme
debt; an intervening layout, filter rebuild or input retires an old snapshot's paint
acknowledgement. Shared author epochs change card appearance/input leases without
requesting layout. Filter results and real width changes still measure their new rows.
The live Workbench hierarchy and component-library mount points are declared in
[`ui/hierarchy.eui.xml`](ui/hierarchy.eui.xml) and
[`ui/palette.eui.xml`](ui/palette.eui.xml) and contributed by this frontend's
`REGISTRATION`; their complex tree/cards remain retained controls.

The default canvas-size mode is `UiCanvasSizeMode::Fullscreen`: the author preview
root receives the available author-canvas client size and resizes with its Host.
This is a viewing mode, not operating-system fullscreen or stored root dimensions.
The cycle retains fixed 800×600, 1024×768 and 390×844 frames before returning to
Fullscreen. `canvas_size_mode` and `toolbar_state` expose the mode and display label.
`zoom_factor` reports actual logical canvas scale (1.0 is 100%, one-to-one).
`set_zoom_factor` accepts finite 0.1–8.0 scale, anchors the canvas center, and cancels
view/author interaction candidates without a Project Command. `fit_canvas` centers
the host-sized root or fixed viewing frame in the visible client area: Design excludes
the 24-logical-pixel top/left rulers, while Preview uses the whole canvas. Fixed frames
retain their additional viewing margin. A canvas fully occupied by rulers cannot fit;
a small positive fit may be below 10%. Explicit
zoom persists through subsequent layout and resize; only an explicit fit changes it.
Initial Design placement reserves the rulers. Design/Preview transitions add/remove
their fixed 24px offset exactly once, preserving zoom and pan relative to the visible
client; repeated activation of the same mode does not accumulate offsets. A transition
retires the previous author drag even if both mode changes occur before the next frame.
Grid lines and ruler ticks use the exact content scale, including fits below 0.1%,
with adaptive world-space steps that keep their screen spacing readable.
Long or negative ruler values stay on one line, fitting the fixed gutter with a
shared 9px glyph raster LOD instead of wrapping their digits.
Relative Zoom Out below 10% retains the current fit as its lower bound instead of enlarging it.
Design ruler overlays exclude author hit targets and pinch anchors; wheel navigation
still pans the canvas. A captured author drag is retired if its canvas bounds move or
resize, so release cannot commit a Draft expressed in an old screen coordinate frame.
All these choices are per-document view state and do not enter author serialization,
revision, save format or history.

## 控件配置与外观

Inspector 在原身份、父容器和 Slot 后提供默认折叠的“控件配置与外观”组。
按真实注册能力及明确白名单开放 TextInput 占位文字、密码遮罩、禁用、只读、失焦提交和静态提示；
Label 字号、有限字重、字体族、对齐及颜色；Button 类型、启用与常用状态样式；Frame 装饰、内容边距和阴影。
外部尺寸、Anchor 与 Margin 仍在父 Slot。绑定、on-*、command 和业务校验入口不在本组。

每行标出默认/主题、CSS、此控件字面值、主题 token 或混合来源。文字/token 编辑和有限枚举选择
保留作者原始值；占位文字、静态提示的空格不被修剪。重置只删除该控件属性覆盖，重新使用作者
stylesheet 与主题优先级，不修改共享 CSS。只读字段只使用当前 `read-only`，不转换历史别名。
多选只显示共通能力；一次修改进入 `UiAuthorAction::SetProperties` 和正式 `ui.properties_set`，
整批纯校验、一次事务/历史。无效候选不改作者；现有 Busy、冻结基线、错误保留和显式重新确认继续适用。

Host Theme 透传内层 LayoutPreview，主题切换通过已有 style adapter 保留预览/Widget 身份和输入状态；
必要的布局更新由原几何 generation 观察，不改变作者 revision。字体族使用已注册字体及 fallback；
有限字重是 400/600，完整字体浏览、下载、系统自动填充与复杂 CJK 多权重回退另行规划。

## 预览语义访问

`observe_preview_automation` 只读观察当前成功预览，返回脱敏语义、来源与几何租约；
`preview_canvas_transform` 返回外层画布 bounds、pan 和实际 zoom，供 Host 映射坐标。
`perform_preview_automation` 要求预览模式、对应作者 revision 和真实 Host 焦点，
通过内层 UiScene 标准语义路径执行；UiFrame 平台效果进入原平台队列。ScrollIntoView 保留当前焦点。
基础 Label、Button、TextInput 提供原生 AX 代理，验证完整 source、预览/布局租约与裁剪边界；
复杂浮层动作仍明确拒绝。密码输入不暴露 value/selection。运行输入不改变作者文档或 Undo 历史。

## Layout / Logic 作者表面

`UiAuthorSurface::{Layout, Logic}` 是正交的文档导航状态，`UiAuthorMode::{Design, Preview}`
继续表示原布局作者/交互预览模式。`UiDocument` 仅持有 Layout 画布；App 组合根持有同一资产的
Blueprint 文档与显示/焦点切换，UI frontend 不依赖 Blueprint frontend，也不持有运行 UiInstance。
切表面先调用 `UiInspectorRows::cancel_focused_draft_for_transition` 恢复本地缓冲、清除 IME
并抑制取消后的 blur 提交，再调用 `UiDocument::prepare_surface_change` 清除画布 Draft，最后转移焦点。
已发送的 Pending/Unknown 作者请求与已确认的动作队列继续消费。

Inspector 事件入口由 `ui_editor::behavior::event_capabilities` 的真实宿主能力投影：根选择提供
挂载/移除，支持相应事件的控件提供激活/值改变/提交。Logic 表面不显示
Layout 事件按钮。Host 用 `set_author_project_context` 提供授权快照的精确 ProjectRevision，
`begin_action_batch` 与 Pressed 冻结项目、资产、ProjectRevision、根、作者 revision 和事件目标。
一次激活只排队 `UiAuthorAction::EnsureEventHandler(UiEventHandlerIntent)`。Host 先校验完整身份
与原版本：已有处理器显示“打开…处理逻辑”，直接导航到原图，不写作者正文或历史；缺失
处理器才进入所属 UI Asset Adapter 的一次正式 Project Command。前端不另建资源或 Undo。

运行前只读 `UiInspectorRows::has_unconfirmed_draft` 和
`UiAuthorViews::has_unconfirmed_canvas_draft`，在焦点改变前冻结启动判定。
只聚焦未修改的文字框不算 Draft；文本偏离作者/已发送候选基线或存在 IME preedit 才算。
Pending/Unknown 本身不算未确认编辑，新追加文字仍算。查询不推进作者 revision。

## 独立运行实例

`prepared_scene::PreparedUiDocument::from_layout/decode` 只读准备 UI 作者映像，
只接受当前完整 schema 1，保留节点身份、父边 Slot 和资源组合。
旧格式在只读准备时拒绝，不另走裸树 decoder，也不通过加载改写作者。作者预览和运行实例复用 `PreparedUiScene`
构建、来源索引、共享字体/图片及父边映射；构建失败不替换之前的实例。

`runtime_instance::RuntimeUiInstance` 独立拥有 UiScene、RuntimeUiState、来源映射与
输入租约，不持有 UiAuthorViews、作者 Tab、Project writer 或 Undo。应用宿主将
Run/Owner/区域挂载身份与 driver 的 generation/focus 租约组合；关闭作者 Tab 不等于
关闭运行实例。创建后默认 Paused，真正挂载并获准运行后设置 Running。

Label、Button、TextInput 和 Checkbox 的文字、TextInput/Checkbox/Switch 的值、
Slider/InputNumber/ProgressBar 的真实数值归一化有运行适配；不支持的操作明确报错。
模型初始化只从已构建的 UI 配置捕获一次，之后 Host GetText/GetValue 读取模型，
不读取 Widget。程序 setter 静默投影到 Widget，不产生用户 ValueChanged/Submitted；
每个数值 setter 使用 EUI 同一 normalize 方法，模型与显示不会各自 clamp。
数值函数库使用 `get_number`：先借用运行模型检查来源、敏感标记、数值类别及有限性，
只复制 `f64`，不会先克隆任意 `UiValue` 或文本。布尔、文字与无值控件不自动转换为数值。
调用方仍须持有 Runtime 当前调用签发的对象上下文并通过宿主授权与挂载/暂停/关闭门禁；
这个模型 getter 本身不授予任何库能力，也不修改作者状态。
运行 Visibility 在完成作者 CSS/元数据登记后包裹真实 Widget，能显示原本隐藏的节点，
不会增加 CSS 标签或改作者树。Theme/DPI 重投影保留运行值、Visible/Enabled 覆盖。

输入驱动只接受 EUI 已归一化的 UiInput/UiEventKind。Running/Paused/Closing 门禁、
实际窗口焦点和正 viewport 在编辑前生效。UiFrame.actions 通过同实例来源映射转换成
独立 RuntimeUiEvent 队列，按发生顺序捕获不可变载荷，外层平台 frame 的 actions 和
原始 ui_events 清空，不进入作者命令分派。密码 Getter 明确拒绝，事件只保留敏感标记，
不传正文；RuntimeUiState 的 Debug 同样脱敏。

`input_lease` 与 `update_with_lease` 检测重建、暂停、关闭及焦点代际变化。
`set_text_silent/retire_widget_edit_session` 取消旧 preedit、选择、剪贴板和一次程序 blur
提交。现有 InputCollector 的 IME commit 顺序是空 preedit 再 Text；driver 保留
composition origin，退役后的提交须有新的有效 composition。宿主在一批有序输入结束
调用 `finish_input_batch`，避免取消标记吞掉下一批普通 Text。退役后没有 preedit 来源的
IME direct commit 明确拒绝；未分类的直接 Text 保持普通键入含义，不能宣称已覆盖
平台丢失来源标记的所有提交。异步剪贴板结果继续由 UiScene 的 session/edit/focus 租约校验。

单运行值最多 1 MiB、每实例保有值最多 2 MiB，宿主可用内部
`retained_value_bytes` 控制总实例预算（不作为外部敏感长度查询）。输入超预算时整批
业务事件拒绝并回投先前模型，不保留部分修改。完整 Project 作者字节和历史不受运行输入影响。

密码 TextInput 的值改变/提交事件保留旧作者端口，但能力明确标为
`runtime_supported=false`，Inspector 禁用该入口并显示安全宿主未接通。
这不更改已有处理器格式，也不使密码值进入蓝图。

Runtime UI automation observes a bounded source hierarchy with actual retained
layout/clip geometry and runtime model values. Its opaque observation generation
includes instance, focus/input leases and sanitized state. Each observed node
also carries an opaque `input_generation`, which preserves the full input,
view, widget and target-state identity while allowing unrelated label or control
value refreshes. The existing full-observation generation remains strictly
compatible. Target semantics, geometry, availability, actual focus/view changes
and accepted input still retire the corresponding lease. User intents are
`Focus`, `Activate`, `SetText`, `Submit`, `Toggle` and typed `SetValue`; availability
is queried per actual widget. They use the same UiScene semantics/text commit
input and event collector as GUI input. Silent host setters remain separate and
emit no user events. Accepted automation retires older IME/clipboard input; stale
observations, hidden/disabled widgets and paused/closed instances are rejected.
Protected TextInput observations omit values and selection/length information;
this public capability supports only Focus/Submit for protected fields. Secret
input automation needs a separate future `SECURE_UI_HOST` capability. No runtime
frame, user-input text or author writer is exposed by the automation wire.

## UI 资源实例与公开 Slot

`PreparedUiDocument` 使用 UI5 的 `builtin_ir_parts` 一次分区作者布局。资源节点在父场景中
保留真实 OverlayPanel 占位，`resource_proxy` 仅投影独立子场景的尺寸、Mesh 和辅助功能；
引用资源的作者节点不会复制到父文档，也不会进入父 WidgetIndex。App 的唯一 Composite
安装器分配并注册子 UI Owner、行为实例与私有对象，Runtime Host 只消费冻结资源及安装计划。

公开 Slot 的调用方内容仍属于调用方 Owner。同一个 `RuntimeUiInstance` 为其持有多个
UiScene，所有片段共用一份 `RuntimeUiState` 和节点登记。内容通过代理放入资源场景，
Getter/Setter 和输入事件仍按调用方的原 UiNodeId 路由。切换有效视图会真实 blur 并退役
键盘、IME、剪贴板和捕获租约；焦点变更不退休仍有效的 AX 来源。布局、实例、挂载与关闭
变化则验证各自完整来源和几何身份。宿主使用真实 UiScene 命中顺序处理裁剪、滚动和遮挡。

装配限制为 64 个 UI Owner、20,000 个作者节点、32 层资源/视图结构及 64 MiB 的保守
来源/模型预算；尺寸收敛最多 8 次。源正文、IR/控件预留和运行值计入同一预算，多个实例
不会以内容 Hash 相同为由忽略独立分配。UI 值保留单字段 1 MiB、单实例 2 MiB 的上限。
实际挂载视图的动画和剪贴板回执经过统一输入 collector，静态视图不会永久请求帧。
每个物理视图独立记录 paint stamp；同调用方其它片段重绘不会通过代理形成绘制反馈。
共享代理尺寸变化会通知场景缓存失效，再用实际 retained 布局收敛和命中。

滚轮由统一 EUI 路由返回实际消费结果：显式停止传播或容器实际改变滚动位置才消费。
子视图未消费时，Host 沿真实内容/资源挂载祖先继续相同输入；遮挡和裁剪仍使用原命中路由。
无焦点子视图的指针输入不会转移键盘焦点、IME 或剪贴板租约，键盘编辑只给有效 leaf。

组合实例的 `rebuild_retaining_state` 明确要求 Host 重装冻结挂载租约并保持原视图，不能
借普通 Widget 重建静默丢弃子资源或 Slot 内容。普通独立 builtin 实例继续支持原重建 API。

运行表面的 Tab/Shift+Tab 使用统一 `FocusNavigation` 意图。Host 读取实际 UiScene 的
active focus order，按已挂载资源与调用方内容代理展开，不依赖作者树顺序或平台按键。
有效叶节点/区域边界允许继续外层焦点环，modal scope 保留内部循环；隐藏、禁用与关闭
目标不能接收导航。IME 来源使用有效叶节点完整租约，绘制刷新保留同批次提交回执。

### 可视颜色编辑

文字、背景、边框及其状态颜色提供 16 px 色块入口和原精确 HEX/token 字段。
色块打开全场景 Modal，在紧凑 Inspector/滚动容器外显示主题色板、色相、Alpha、
HEX/token 与 RGBA 数值。候选控制器与颜色同步复用 `editor_ui_shared::color_editor`，色板使用 EUI ColorPicker 的 inline palette；其拖动结束
只是候选更新，不是作者确认。深浅主题使用原语义 theme token。

Modal 在打开时冻结原字段的目标身份和作者 revision；所有拖动、HEX 和数值更新仅保留
本地候选预览，确认后经原 `submit_inspector_field` / `ui.properties_set` 接受一次命令，
由原作者投影刷新画布。取消、Esc、背景关闭、选择/表面或 revision 失效丢弃本地候选，
已派发的 Pending 请求仍消费回执；Busy/Rejected 保留候选，要求明确重新确认。
外层 HEX 字段继续使用原 Enter/blur 确认和同帧去重。打开关闭默认、CSS、token 或多选值
不隐式写入字面值。`none` 是颜色属性的显式无色覆盖；“重置”删除覆盖恢复 CSS/主题，
两者保留原序列化与作者校验，不能互相替代。

RGB 数值使用 0–255 整数，Alpha 接受 0–1 有限数；保存继续使用原 8 位
`#RRGGBB[AA]`，例如 0.5 量化为 `80`，读回约 0.502。非法数值或颜色不派发作者命令。
旧文档的普通颜色修改沿用其原 schema，未新建颜色格式或独立历史。

## 事件入口

Inspector 的“事件 Events”组位于属性之后，每行保留事件名和添加／跳转图标。
“⋯”菜单提供绑定已有事件与解除绑定；绑定选择器按需展开。折叠、菜单打开和选择
均是临时视图状态；确认仍经原事件 Intent 和正式 Project Command。图标按钮提供
独立辅助功能名称。当前 schema 1 的带参数事件保留类型化输出端口。

事件绑定主按钮使用截图对应的两种图标：未绑定为加号，已绑定为定位框与指针。
Dropdown 的真实 Activated(Text) 点击动作使用冻结命令上下文，选择菜单不会误创建事件。

## 蓝图控件引用入口

Logic 表面保留当前 UI Hierarchy；拖入蓝图和“添加到蓝图／获取值／获取文本”菜单由 App
转换为所属资源的正式 Command。UI frontend 不依赖 Blueprint frontend，不展开资源实例的私有
控件，也不新增作者文档或历史。新入口与旧宿主表单三操作完成等价验证后，旧 UI 表单已移除。

## 共享 Player UI

独立 UI 驱动、状态、输入 lease、IME/剪贴板退休、资源 Proxy 和实际场景物化已经迁至
`cell_player::ui`。本包的 `runtime_instance` 与运行 Proxy 只重导出同一份实现。
`prepared_scene::PreparedUiDocument` 是作者准备 wrapper：保留完整作者 codec、行为 Slot
身份与布局验证，再将中立节点和共享 lowering 结果交给 Player。发布端可以直接使用
`cell_ui` / `cell_ui_eui`，不依赖本作者 wrapper。

作者预览的只读资源占位 Widget 留在本包，通过 factory 注入共享物化器；运行模式创建真实
Proxy，不携带作者占位器、Project 写入、历史或编辑选区。

## 数学公式编辑

UI 工具箱提供“数学公式”（`MathFormula`）。Inspector 的“公式源码”打开多行编辑面板，
输入和换行只更新本地候选与24px公式预览；只有显式“确认”进入现有属性修改命令。
语法错误、超限和未完成 IME 组合文字不能确认；取消、无变化和过期候选不新增作品历史。
已发出请求继续由原 dispatch receipt 消费，不由面板补偿或丢弃。

源码使用节点 text，数学样式/字号/颜色沿现有属性发现与样式规则。
支持范围和验收见 [MathFormula](../../eui/docs/math-formula-implementation.md)。

## P1 小回执与属性投影

App 先消费 ProjectSession 的小接受回执，再通过原主体与确切作者 root lease 读取节点切片。
`UiPropertyReceipt` 只包含该来源下的前后节点与作者版本；它不准备 Command，也不成为作品正文。
`UiDocument::sync_property_receipt` 在独占展示缓存中更新已接受字段，避免复制整个
LayoutDocument 及其 Inline Blueprint。外部仍持有旧展示快照时，该热补丁拒绝修改共享缓存。
Blueprint 几何操作只重新绑定 UI 的作者来源与版本，使用空节点补丁保留 UI 预览和 Plot 声明投影。

保留预览沿 EUI 的原样式 adapter 更新已登记样式，直接更新 Label、Button、TextInput 和
MathFormula 的相应文字；Plot 参数复用注册工厂的纯配置解析。可见性使用共享 Player
物化器的 post-style Visibility 包装，保留内层 Widget ID、CSS 来源、父 Slot 和资源占位器。
不支持的展示字段走明确的完整预览重建；样式或布局投影失败会退休部分更新的预览，接受状态
仍由 ProjectSession 保留，前端不补发作者命令。实际 Native/Web 验收由
[P1 阶段记录](../../docs/development/large-document-p1-progress.md)单列。

嵌入 Blueprint 的受限节点内容修改通过 `UiEmbeddedContentReceipt` 更新独占展示缓存中的
受影响 NodeData，并携带真实 cursor 和 definition／graph 身份。它不重建整个 LayoutDocument。
原缓存不匹配或被旧快照强持时拒绝局部安装，Host 重新投影，不能用几何空补丁把旧正文标成新来源。
作者 Plot 预览只持 Widget 配置、曲线展示与声明来源选择目录，不缓存或求值 Blueprint 函数正文；
字面量修改可以复用这个声明目录。实际运行通过共享 author-input freezer 从当前 Project 来源
重新准备和编译，不读取这里的 attachment 展示缓存；已经冻结的运行保持其原运行来源。

## Inspector 精确失效的实施约束

后续属性投影遵守[行级失效契约](../../docs/architecture/editor-projection-invalidation.md)：
普通单属性确认只处理该行及实际依赖行；已显示最终接受值时只确认回执，保留焦点／光标／
IME，不按全局 revision 重查或可变访问全部行。字段结构与选择改变才局部 reconcile。
该契约已完成只读源码审计，仍待实现和 Native／Web 验收，不改变暂停中的 PreviewDocumentSync。
