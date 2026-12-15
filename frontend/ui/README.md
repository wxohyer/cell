# UI 编辑器前端

`ui_editor_frontend`（`frontend/ui`）提供 UI 作品的设计画布、层级、组件库、属性编辑和作者预览。
它呈现作者状态、管理临时交互，将确认的编辑意图交给 Host 的正式命令路径。

作者画布在现有缩放与裁剪范围内绘制课件 Scene，并将容器和 Plot 声明的离屏表面交给外层 Scene
调度。标尺、设计选择框与手柄继续由画布合成。Inspector 的渲染属性走原项目命令；
接受回执更新原有控件的表面策略，保留稳定节点、布局、输入和 Plot 状态。
拖动工作台分隔条改变画布尺寸时，作者预览更新内层布局与命中几何，由外层画布生成最终绘制网格。节点的 `render-surface` 是[作品属性](../../editor/ui/README.md#作者结构与布局)，不是 [Editor 的全局离屏渲染偏好](../../app/cell_editor/README.md#系统设置)。

深浅主题均按当前预览的根边界绘制画板衬底，仅在设计模式显示。深色画布以细微的明度差分隔画板和外围区域，
组件卡片在悬停和按下时用底色与图标色提示交互。网格、标尺、对齐辅助线、浮动工具栏、组件库与属性面板
随工作台外观更新。换肤保留查询、选区和编辑草稿，作品显式指定的颜色保持原值，引用主题令牌的控件跟随主题。

属性面板的数值字段支持横向拖动和键盘输入。拖动更新留在控件草稿中，松开后通过原项目命令确认。统一边距可一次调整四边，四边值不同时仍可分别编辑。

颜色弹层与滚动条的当前验证范围见[验收记录](docs/inspector-color-scrollbar-acceptance.md)。
对齐控件复用 SegmentedControl 的职责、测试和实际运行结果见[对齐验收记录](docs/inspector-alignment-segmented-acceptance.md)。

## 职责与边界

- **负责**控件选择、画布变换、视图模式、层级投影、属性草稿、事件入口及预览同步。
- **作品格式与规则**属于 `ui_editor`；正文、权限、修订、Undo/Redo、保存和恢复由 ProjectSession 管理。
- **Workbench 装配、命令调度与跨域导航**由 Host 完成；Logic 蓝图文档也由 App 组合根持有。
- **运行实例与物化**复用 Player，前端仅补作者文档准备和资源占位显示。
- **展示缓存可丢弃**，不能用于替代作者权威、重新执行已发送请求或形成独立历史。

## 功能模块与核心类型

| 功能模块 | 核心类型 / 入口 | 作用 |
| --- | --- | --- |
| 文档与注册 | [`UiDocument`](src/document.rs)、[`REGISTRATION`](src/lib.rs) | 文档前端生命周期、已安装投影；贡献属性、层级和组件库模板 |
| 作者视图 | [`UiAuthorViews`](src/author_view.rs)、`UiAuthorAction` | 协调选择、交互草稿、模式和动作队列 |
| 设计与预览 | `UiAuthorMode`、`UiAuthorSurface` | 分别表达 Design/Preview 与 Layout/Logic，两个状态独立 |
| 作者预览 | [`LayoutPreview`](src/author_preview.rs)、`PreviewGeometry`、`PreviewGeneration` | 持有真实 EUI 控件、来源和几何投影，校验预览租约 |
| 组件库 | [`UiWidgetPalette`](src/ui_widget_palette.rs)（内部类型） | 展示注册控件、筛选卡片并管理输入资格 |
| 层级 | [`hierarchy::roots`](src/hierarchy.rs)、[`UiHierarchyMove`](src/hierarchy_intent.rs) | 投影有序控件树，规划重排和重新设父级 |
| 属性面板 | [`UiWidgetInspector`](src/inspector.rs)、`UiInspectorLease` | 保留属性行，管理焦点、冻结基线、确认/取消与 Pending/Rejected 反馈 |
| 字段投影 | [`UiInspectorFieldSpec`](src/inspector_schema.rs)、`UiInspectorEditorKind` | 描述字段、来源、混合值和编辑器种类 |
| 局部同步 | [`UiPropertyReceipt`](src/property_receipt.rs)、[`UiFontReceipt`](src/font_receipt.rs)、[`UiEmbeddedContentReceipt`](src/embedded_receipt.rs) | 安装已接受修改的有限切片，避免无关预览重建 |
| 运行适配 | [`PreparedUiDocument`](src/prepared_scene.rs)、[`RuntimeUiInstance`](src/runtime_instance.rs) | 前者包装作者准备结果，后者是 Player 运行实例的类型别名 |

## 界面入口

- [`ui/document.eui.xml`](ui/document.eui.xml)：作者画布；模式、保存/历史、缩放和画布尺寸位于 Host 标题栏。
- [`ui/hierarchy.eui.xml`](ui/hierarchy.eui.xml)、[`ui/palette.eui.xml`](ui/palette.eui.xml)：层级与组件库挂载点。
- [`ui/inspector.eui.xml`](ui/inspector.eui.xml)：坐标、Slot、边距、外观、渲染和事件分组。
- `ui/inspector_*_row.eui.xml` 与相邻 CSS：字段布局和样式。

## 属性面板

- [字段投影](src/author_view/inspector_projection.rs) 从已接受的作者状态与本地画布草稿计算变化。
  `inspector_frame` 提供选择、修订和权限，`inspector_structure` 描述可挂载的行，`inspector_field`
  按字段键读取当前值。读规模基准与测试使用 `inspector_snapshot` 获取完整快照。
- [`UiWidgetInspector`](src/inspector.rs) 通过共享 [InspectorPanel](../../eui_components/src/inspector.rs)
  保留行和 EUI 输入控件。行键包含面板、项目／资产／节点目标、字段和控件类型。
  [InspectorController](../shared/src/inspector.rs) 只读取订阅变更字段的已挂载行。
  选择或字段结构变化时重新协调行，来源切换或游标超过近期变更窗口时重新投影当前结构。
- 顶部标题显示所选控件的类型，同类型多选共用标题，混合多选显示「多种控件」。重命名聚焦「名称」输入框。
  Anchor 控件的「坐标」默认收起，收起时坐标行无订阅，展开后读取当前值。水平拖动更新横偏移，
  保留纵偏移控件，拉伸锚点按各边距的实际变化刷新。Slot 和边距折叠时保留原输入控件。
- [输入处理](src/inspector/interaction.rs) 从控件动作形成编辑意图。文字、颜色和公式草稿保留开始编辑时的租约，
  确认后由宿主提交 Project Command。取消恢复本地缓冲，`TextInput` 消费此次退役引起的失焦提交。
  已发送的请求继续由宿主消费回执。名称、文本、颜色、公式与多选提交沿用 UI 领域规则。

Native 设置 `CELL_INSPECTOR_TRACE=1` 可查看字段读取、控件更新、行挂载与移除、布局失效计数。
坐标拖动、焦点与 IME 保留、取消后的失焦行为由[属性面板回归](src/inspector_tests/mod.rs)覆盖。
跨编辑器的失效要求见[行级失效契约](../../docs/architecture/editor-projection-invalidation.md)。

## 关键行为

- **组件库**：选中布局容器时在该容器内添加，选中按钮或标签等叶子时在同一父容器追加。
  单内容容器已有可用的内容布局时，在该布局内添加；内容已占满且无法继续嵌套时，组件卡片禁用。
  创建成功后选中新控件，层级树展开它的祖先，Inspector 切到对应控件。Overlay 默认在起点叠放，
  需要平铺时可以使用 HBox、VBox 或 GridPanel。
  层级行、组件搜索框和组件卡片左右各留 12 个逻辑像素。竖向滚动条使用右侧留白。
- **画布**：平移、缩放、标尺、适配和尺寸预设都是视图状态。默认 Fullscreen 跟随宿主客户区，
  不改变操作系统全屏或作品根尺寸；显式缩放范围为 0.1–8.0，适配允许低于该范围。
  在设计态，双指拖动平移，按住 Command 双指拖动或捏合时围绕指针缩放。
  根容器边框始终可见，选中控件使用实线，指针下最近一层布局容器显示淡虚线。
  标题栏「显示布局边界」可展开全部可见容器的边界。布局预览隐藏这些作者辅助线。
  切回设计时，画布根据当前已确认的 UI 文档恢复控件内容。预览期间的输入不会写入作品或撤销历史。
- **布局属性**：父 Slot 决定尺寸、边距和对齐，根节点无父 Slot。多选布尔值不同时显示半选，而不是未勾选；多选文本框的“多个值”是占位提示，只聚焦再离开不提交。明确修改才整批校验、发送一次命令。
  共享 Slot 解析器负责单位和数值归一化，前端不另写一套布局规则。
- **层级**：`hierarchy::roots` 按作者子边顺序投影稳定节点；按已知子边数预留空间，
  仍保留缺失边过滤和深度限制。Native/Web 分配对照见
  [层级分配记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/hierarchy-allocation-optimizations-2026-10-25.md)。
  尝试移动根控件、向已变化的逻辑视图添加控件引用等操作被拒绝时，工作台通过 Message 提示原因。
- **外观**：显示默认、CSS、字面值、token 或混合来源；重置删除控件覆盖，恢复 CSS/主题。
  `none` 是显式无色，不能与重置互换。完整字体浏览和复杂 CJK 多字重回退尚不在当前能力内。
- **确认与取消**：Enter/失焦同帧去重；拒绝保留候选及原租约，明确重新确认才建立新请求。
  取消只丢弃本地草稿，已发出的 Pending/Unknown 请求继续消费结果。
- **颜色**：右列复用 EUI `ColorPicker` 的色块/RGB 组合触发器，点击在字段旁展开原生弹层，含八个常用色块。
  单色弹层直接显示色板，不额外放置顶部清空按钮或为它预留标题行。
  拖动与输入先形成 Draft，原生确认或明确清空动作才提交一次；Escape/关闭取消当前未确认候选。
  “源”和“重置”放在下方来源行，不挤占主颜色值；源码支持精确 HEX/token/none，重置删除控件覆盖，拾色结果沿用既有 8 位 HEX。
- **对齐**：`AlignmentStripWidget` 仅把轴、图标和对齐值适配到受控 `SegmentedControl`，
  不自行处理输入或绘制。HBox 子项的交叉轴使用上／下图标，VBox 使用左／右图标；多选跨轴或无法确定父布局方向时显示中性的「起点／居中／终点／拉伸」，不猜测物理方向。方向不同不等于值不同：仅在值混合时不高亮任何项。确认仍走原 `SetSlots` 命令路径，作者投影决定选中项。
- **公式**：模态内编辑只更新候选预览，明确确认才提交节点 `text`；无效或超预算候选不能确认。
- **事件与逻辑**：已有处理器直接导航，缺失处理器才请求正式创建；绑定/解绑仍走项目命令。
  密码 TextInput 的作者端口保留，但安全宿主未接通，运行能力明确禁用。
- **切换表面**：先取消属性本地草稿，再清理画布交互并交接焦点；不丢弃已发送的项目请求。
- **局部回执**：核对项目、资产、游标和前后修订后更新展示。失败回退重建，不补发作者命令。
  相同投影保留控件、光标和 IME；结构变化才增删对应行。
  后续 TimePicker/DatePicker 复用 EUI 自带触发器/弹层，经各控件窄事件与规范值适配进入统一字段 Submitted、租约和回执路径。
  三类 Picker 的确认事件不同，不能把 Opened/Closed 当作统一业务确认。
- **预览自动化**：只读观察脱敏语义；执行要求 Preview、精确来源及真实 Host 焦点。
  密码值与选区不暴露，运行输入不写作者历史。
- **Plot**：保存配置与声明来源，不在作者预览中编译或求值蓝图函数；运行从冻结的项目来源准备。

## 依赖关系

| 直接依赖 | 用途 |
| --- | --- |
| `ui_editor` | 作者文档、领域规则、字段解析与命令规划 |
| `editor_ui_shared` | 注册、模板、稳定字段行和共享颜色编辑 |
| `eui`、`eui_components`、`math` | 基础控件、组合编辑器、布局与几何 |
| `cell_player`（`ui` feature） | 共享运行实例、资源代理及场景物化 |
| `cell_project`、`db`、`cell_semantics`、`cell_id` | 项目上下文、身份、语义与回执 |
| `cell_icons` | 编辑器图标 |

`cell_ui` 与 `cell_ui_eui` 经领域层/Player 共享数据及转换，不是本包直接 Cargo 依赖。
本包不依赖 Blueprint frontend。运行类型在本包的同名文件中重导出，实现归
[`Player`](../../player/README.md)；组合 UI 的运行值、Owner、输入和装配预算不在此复制维护。

## 验证与专题

图标与容量基线的历史实测及范围见[收尾记录](docs/baseline-closeout-2026-10-27.md)。

```bash
python3 scripts/check_environment.py
cargo test --locked -p ui_editor_frontend
cargo check --locked -p ui_editor_frontend --target wasm32-unknown-unknown
```

作品能力修改需验证 GUI/无窗口命令等价、草稿确认/取消、冲突及保存重开；
编译、单测和实际 Native/Web 验收分别记录。
边界见[统一契约](../../docs/architecture/editor-interaction-command-contract.md)，
字段/格式见[作者领域](../../editor/ui/README.md)，
公式见[MathFormula](../../eui/docs/math-formula-implementation.md)，
局部同步见[P1 记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/large-document-p1-progress.md)，
验证入口见[矩阵](../../docs/development/build-and-test.md#验证矩阵)。

## 运行输入与来源契约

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

文字、背景、边框及其状态颜色复用单个 EUI ColorPicker 的色块/RGB 触发器，
在字段旁打开原生弹层；浮层仍通过全场景 Portal 绘制，避免被属性滚动容器裁剪。
“源”和“重置”位于第二行，单色弹层直接显示色板，不保留顶部清空按钮或标题空白。
当前实现、视觉与实际保存重开证据见[颜色与滚动条验收](docs/inspector-color-scrollbar-acceptance.md)。

编辑开始冻结原字段的完整目标身份和作者 revision。拖动、HEX/token 和数值变化仅更新
本地 Draft，原生确认或明确清空才进入原 Submitted/Project Command 路径一次。
重复 Completed 不再次提交；取消、Esc、关闭和选择/表面失效只丢弃未确认候选，
已派发的 Pending 请求仍消费迟到回执；Busy/Rejected 不自动重发。
打开关闭默认、CSS、token 或多选值不隐式写入字面值。

精确源码仍支持 HEX/token/none；`none` 是显式无色覆盖，“重置”删除覆盖恢复 CSS/主题，
不能互相替代。拾色结果沿用原 8 位 HEX，例如 Alpha 0.5 量化为 `80`、读回约 0.502。
非法数值或颜色不派发作者命令；颜色修改继续使用原 schema、序列化和项目历史。

## 事件入口

Inspector 的“事件 Events”组位于属性之后，每行保留事件名和添加／跳转图标。
“更多”菜单提供绑定已有事件与解除绑定；绑定选择器按需展开。折叠、菜单打开和选择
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
[P1 阶段记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/large-document-p1-progress.md)单列。

嵌入 Blueprint 的受限节点内容修改通过 `UiEmbeddedContentReceipt` 更新独占展示缓存中的
受影响 NodeData，并携带真实 cursor 和 definition／graph 身份。它不重建整个 LayoutDocument。
原缓存不匹配或被旧快照强持时拒绝局部安装，Host 重新投影，不能用几何空补丁把旧正文标成新来源。
作者 Plot 预览只持 Widget 配置、曲线展示与声明来源选择目录，不缓存或求值 Blueprint 函数正文；
字面量修改可以复用这个声明目录。实际运行通过共享 author-input freezer 从当前 Project 来源
重新准备和编译，不读取这里的 attachment 展示缓存；已经冻结的运行保持其原运行来源。
