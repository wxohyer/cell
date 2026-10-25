# UI 编辑器前端

`ui_editor_frontend`（`frontend/ui`）负责 Cell Editor 中 UI 作品的可视化编辑界面：
设计画布、组件库、层级、属性、布局交互、事件入口和作者预览。
它把作者状态投影为界面，将确认的编辑意图交给 Host；作品正文、权限、修订、历史和保存
继续由领域适配器与 ProjectSession 管理。本包不建立第二份可写作品或 Undo 历史。

## 职责与依赖边界

| 模块 | 职责与本包的关系 |
| --- | --- |
| [`eui`](../../eui/README.md) | 基础 Widget、布局、输入路由、样式、文本和绘制描述；本包复用真实控件及其行为 |
| [`eui_components`](../../eui_components/README.md) | 对齐条、Anchor 预设选择器、Plot 等可复用组合控件 |
| [`cell_ui`](../../ui/README.md) | 中立 UI 身份、节点、有序父边、Slot、资源组合和运行树数据 |
| [`cell_ui_eui`](../../ui_eui/README.md) | 中立 UI 数据到 EUI 的共享转换与正式语义校验；作者和运行端使用同一算法 |
| [`ui_editor`](../../editor/ui/README.md) | 作者文档、字段解析、领域规则、命令规划和 Project Adapter |
| [`editor_ui_shared`](../shared/README.md) | 模块注册、模板实例、稳定键字段行、共享颜色编辑等前端基础 |
| [`cell_player`](../../player/README.md) | 共享 UI 运行驱动、状态、输入租约、资源代理和实际场景物化 |
| [`cell_editor`](../../app/cell_editor/README.md) / Host | Workbench 装配、唯一项目会话接入、作品命令调度、跨领域导航与 GPU 提交 |

本包保留每文档的选择、画布变换、模式、焦点和交互草稿，不拥有作品持久化入口。
GUI、Agent 和 CLI 的作品修改最终走相同的领域能力与 Project Command，不能从 Widget
反推作者权威。约束见[输入、命令与作品权威契约](../../docs/architecture/editor-interaction-command-contract.md)。
本包不依赖 Blueprint frontend；Logic 表面的蓝图文档由 App 组合根装配。

## 源码与界面入口

| 入口 | 职责 |
| --- | --- |
| [`src/lib.rs`](src/lib.rs) | `DESCRIPTOR`、`REGISTRATION` 及公共类型；向 Workbench 贡献属性、层级和组件库模板 |
| [`document::UiDocument`](src/document.rs) | 文档前端生命周期、已安装作者来源与修订，以及预览和局部回执的安装 |
| [`UiAuthorViews`](src/author_view.rs) / `UiAuthorAction` | 作者视图、选择、设计/预览模式、动作队列及确认入口 |
| [`LayoutPreview`](src/author_preview.rs) | 保留式作者预览、真实 EUI 几何、布局与来源映射 |
| [`hierarchy`](src/hierarchy.rs) / [`hierarchy_intent`](src/hierarchy_intent.rs) | 层级树投影，以及拖放重排、重新设父级的请求规划 |
| [`ui_widget_palette`](src/ui_widget_palette.rs) | 组件库的保留式控件和卡片呈现 |
| [`inspector_schema`](src/inspector_schema.rs) | 按作者文档与选择投影稳定字段键、值、来源和编辑器种类 |
| [`UiInspectorRows`](src/inspector_rows.rs) | 属性行挂载、同步、焦点、版本绑定的编辑租约、草稿和提交反馈 |
| [`UiFontReceipt`](src/font_receipt.rs)、[`UiPropertyReceipt`](src/property_receipt.rs)、[`UiEmbeddedContentReceipt`](src/embedded_receipt.rs) | 消费已接受修改的有限展示切片，不构成新的作者正文或写入入口 |
| [`prepared_scene`](src/prepared_scene.rs) | 作者文档准备适配，将已校验的作者结构交给共享 Player |
| [`runtime_instance`](src/runtime_instance.rs) / [`resource_proxy`](src/resource_proxy.rs) | 重导出共享运行能力，并提供作者专用的只读资源占位控件 |

编辑器界面由以下生产模板组成：

- [`ui/document.eui.xml`](ui/document.eui.xml)：文档根及作者画布。
- [`ui/hierarchy.eui.xml`](ui/hierarchy.eui.xml)：层级面板挂载点。
- [`ui/palette.eui.xml`](ui/palette.eui.xml)：组件库挂载点。
- [`ui/inspector.eui.xml`](ui/inspector.eui.xml)：属性分组、滚动区及动态字段挂载点。
- `ui/inspector_*_row.eui.xml` 与相邻 CSS：具体字段结构和样式。

复杂画布、树和组件卡片保留为有类型的控件；普通字段使用独立声明式控件。
属性面板背景保留为固定叶节点，字段放在外层滚动容器中。
当前编辑器属性行由 `UiInspectorRows` 组合，未整体使用 EUI 通用 `Inspector`；
底层 TextInput、Select、Collapse 等仍复用 EUI，动态字段身份复用 `KeyedFieldRows`。

## 画布、层级与组件库

### 画布与标题栏

文档根直接挂载作者画布，不再自带局部工具栏或浮动工具命中区域。
模式、保存/历史、缩放/适配和画布尺寸控件统一位于 Host 标题栏。
`UiAuthorViews::mode` 与 `activate_titlebar_mode` 保留预览交互和剪贴板生命周期；
`toolbar_state` 投影保存能力及画布尺寸文字。
`UiAuthorToolbarAction::{Save, ZoomOut, ZoomIn, CycleCanvasSize}` 进入
`activate_titlebar_action`，读取当前文档状态；保存排队一次绑定修订的 `UiAuthorAction::Save`。
缩放、适配和画布尺寸模式只改变视图，不提交作品修改。

默认 `UiCanvasSizeMode::Fullscreen` 让预览根跟随作者画布可用客户区尺寸。
该名称表示宿主适配视图，不是操作系统全屏，也不写入根节点尺寸。
尺寸循环依次保留 800×600、1024×768、390×844，再回到 `Fullscreen`；
`canvas_size_mode` 和 `toolbar_state` 暴露模式与显示文字。

`zoom_factor` 是实际逻辑缩放比，1.0 为 100%。`set_zoom_factor` 接受有限的 0.1–8.0，
以画布中心为锚点，并取消当前视图/作者交互候选，不产生 Project Command。
`fit_canvas` 在可见客户区中居中宿主尺寸根或固定画框：Design 排除左上各 24 逻辑像素的标尺，
Preview 使用完整画布，固定画框保留额外留边。标尺占满画布时不能适配；有效适配比例可以小于 10%。
显式缩放在后续布局、窗口变化中保留，只有再次适配才重新计算。

首次 Design 布局预留标尺。Design/Preview 切换只增减一次 24px 偏移，保留相对可见区的缩放和平移；
重复激活同一模式不累加偏移。切换会退休旧作者拖动，即使同帧内切走又切回也不继续旧拖动。
网格和刻度使用真实缩放，低于 0.1% 时仍按世界空间自适应步长保持可读。
长数字和负刻度保持单行，使用共享 9px 字形光栅细节层级适配固定标尺槽。
小于 10% 的适配视图继续缩小时，以当前适配比例为下限，不反向放大。
标尺不参与作者命中或触控板缩放锚点；滚轮仍可平移画布。
画布移动或尺寸变化会退休已捕获拖动，释放时不会提交基于旧坐标系的 Draft。
这些都是每文档视图状态，不进入作者序列化、修订、保存格式或历史。

### 层级与组件库

`hierarchy::roots` 将作者图投影为稳定键 TreeNode，保留控件图标与有序子项。
递归前按已知子边数量预留容量，继续遵守缺失引用过滤和深度上限。
`hierarchy_intent` 从不可变 `LayoutDocument` 规划拖放，返回有类型的重排/重新设父级请求，
交给 Host 的一次 Project Command。相关验证和 Native/Web 分配对比见
[层级分配记录](../../docs/development/hierarchy-allocation-optimizations-2026-10-25.md)。

组件库只确认本次实际绘制的控件/卡片；非活动侧栏的清理不会丢弃尚未绘制的几何或主题更新。
布局、筛选重建或输入会使旧绘制确认失效。共享作者 epoch 可以更新卡片外观和输入租约，
无需请求布局；筛选结果和真实宽度变化才测量新行。

## 属性、布局与编辑确认

`inspector_schema` 投影控件身份、父容器、多选、父 Slot、Anchor 预设和尺寸单位等字段。
字段键与编辑器种类保持稳定；`ui_editor::slot_inspector` 负责 Slot 字段解析。
根控件没有父 Slot，因此不显示 Slot 组。

Slot 使用声明式 `Collapse` 分组，内嵌“边距”组展示四个 `item.margin` 值，
作为父 Slot 中围绕子项的留边。组标题可直接编辑：四边相等时显示一个数字，否则按左、上、右、下
显示四个逗号分隔值。确认一个有限数字同时设置四边；确认四个有限数字分别设置各边，
均进入一次既有 Slot 命令。折叠后标题仍可编辑；折叠只改变显示，保留字段身份、值和命令租约。
Overlay Slot 的水平、垂直对齐紧随边距组，复用共享对齐图标控件。
Anchor 选择器显示当前预设图标，展开三列四行图标网格；自定义 Anchor 和混合选择显式显示，
选中预设仍提交一次原布局命令。

属性确认维护有界的逐字段 Pending/Rejected 反馈。同帧 Enter 与失焦产生的重复确认在派发前合并。
后续 Busy 或过期候选保留文字及原租约，要求明确重新确认，不能静默换成最新作者基线。
完成判定必须匹配权威字段投影；Slot 值使用领域归一化，不能仅因无关修订变化就判定成功。
取消只丢弃当前聚焦的本地候选，已发送请求继续消费结果；Modal 与 Preview 保持各自焦点作用域。

相同属性呈现直接复用保留控件，不访问可变 Scene。缓存比较包含完整目标、值、权限、错误、焦点
和主题；动作和回执使缓存失效。Pending 仍经过原反馈处理，稳定的 Rejected 保留文字与诊断。
选择切走再返回时，即使最终快照相同，也恢复标题控件绑定。
侧栏重绑定在取得可变 Scene 之前比较精确共享来源；相同来源不破坏控件路径索引或唤醒空闲树，
真实变化才替换来源、退休过期输入并转移搜索焦点。

### 控件配置与外观

属性面板在身份、父容器和 Slot 后提供默认折叠的“控件配置与外观”组。
按真实注册能力及明确白名单开放 TextInput 占位文字、密码遮罩、禁用、只读、失焦提交和静态提示；
Label 字号、有限字重、字体族、对齐及颜色；Button 类型、启用与常用状态样式；Frame 装饰、内容边距和阴影。
外部尺寸、Anchor 与 Margin 仍在父 Slot。绑定、`on-*`、`command` 和业务校验入口不在本组。

每行标出默认/主题、CSS、此控件字面值、主题 token 或混合来源。文字/token 和有限枚举保留作者原始值，
占位文字与静态提示不修剪空格。重置只删除该控件属性覆盖，恢复作者样式表与主题优先级，不修改共享 CSS。
只读字段使用当前 `read-only`，不转换历史别名。多选只显示共通能力，一次修改进入
`UiAuthorAction::SetProperties` 与正式 `ui.properties_set`，整批纯校验、一次事务/历史。
无效候选不改作者；Busy、冻结基线、错误保留和明确重新确认的规则继续适用。

Host 主题透传至 `LayoutPreview`；通过既有样式适配器切换主题，保留预览/Widget 身份及输入状态。
必要布局变化由几何 generation 观察，不改变作者修订。字体使用已注册字体和回退字体；
有限字重为 400/600，完整字体浏览、下载、系统自动填充与复杂 CJK 多字重回退不在本模块当前能力内。

### 可视颜色编辑

文字、背景、边框及状态颜色提供 16px 色块入口和精确 HEX/token 字段。
色块打开全场景 Modal，在紧凑属性面板/滚动容器外展示主题色板、色相、Alpha、HEX/token 和 RGBA 数值。
候选控制与同步复用 `editor_ui_shared::color_editor`；色板使用 EUI ColorPicker 的内联调色板，
拖动结束仅更新候选，不代表作者确认。深浅主题继续使用语义主题 token。

打开 Modal 时冻结字段目标身份和作者修订。拖动、HEX 与数值更新只保留本地候选预览，
确认后经 `submit_inspector_field` / `ui.properties_set` 接受一次命令，再由作者投影刷新画布。
取消、Escape、背景关闭、选择/表面变化或修订失效丢弃本地候选；已派发的 Pending 继续消费回执，
Busy/Rejected 保留候选并要求明确重新确认。外层 HEX 字段沿用 Enter/失焦确认和同帧去重。
打开关闭默认、CSS、token 或多选值不隐式写入字面值。
`none` 表示显式无色覆盖，“重置”表示删除覆盖恢复 CSS/主题，两者不可互换。

RGB 接受 0–255 整数，Alpha 接受 0–1 有限数；保存使用原 8 位 `#RRGGBB[AA]`，
例如 0.5 量化为 `80`、读回约 0.502。非法数值或颜色不派发命令，不引入新颜色格式或独立历史。

### 数学公式与 Plot

组件库提供“数学公式”（`MathFormula`）。属性面板的“公式源码”打开多行编辑面板，
输入和换行只更新本地候选及 24px 公式预览，显式“确认”才进入既有属性命令。
语法错误、超限和未完成的 IME 组合文字不能确认；取消、无变化和过期候选不新增历史。
已发出请求继续消费原派发回执，面板不补偿或丢弃请求。
公式源码使用节点 `text`，数学样式、字号和颜色沿用属性发现与样式规则。
支持范围和验收见 [MathFormula](../../eui/docs/math-formula-implementation.md)。

Plot 作者预览保存控件配置、曲线展示与声明来源选择目录，不缓存或求值 Blueprint 函数正文。
字面量修改可复用声明目录；运行前由共享作者输入冻结器从当前 Project 来源重新准备、编译，
不读取本包的附件展示缓存。已冻结运行保持原运行来源。

## Layout / Logic 与事件入口

`UiAuthorSurface::{Layout, Logic}` 表示文档导航表面，
`UiAuthorMode::{Design, Preview}` 独立表示布局编辑/交互预览模式。
`UiDocument` 只持有 Layout 画布；App 组合根持有同资产的 Blueprint 文档并切换显示与焦点，
本前端不依赖 Blueprint frontend，也不持有运行 `RuntimeUiInstance`。

切表面时，先由 `UiInspectorRows::cancel_focused_draft_for_transition` 恢复本地缓冲、清除 IME，
并抑制取消后的失焦提交；再由 `UiDocument::prepare_surface_change` 清除画布 Draft，最后转移焦点。
已发送的 Pending/Unknown 作者请求与已确认动作继续消费。
运行前只读 `UiInspectorRows::has_unconfirmed_draft` 和 `UiAuthorViews::has_unconfirmed_canvas_draft`，
在焦点改变前冻结启动判定。仅聚焦未修改文字框不算 Draft；文字偏离作者/已发送候选基线，
或存在 IME preedit 才算。Pending/Unknown 本身不算未确认编辑，新追加文字仍算；查询不推进修订。

事件入口由 `ui_editor::behavior::event_capabilities` 的真实宿主能力投影：根选择提供挂载/移除，
相应控件提供激活/值改变/提交。Logic 表面不显示 Layout 事件按钮。
Host 的 `set_author_project_context` 提供授权快照的精确 `ProjectRevision`；
`begin_action_batch` 与 Pressed 冻结项目、资产、ProjectRevision、根、作者修订和事件目标。
一次激活只排队 `UiAuthorAction::EnsureEventHandler(UiEventHandlerIntent)`。
Host 校验完整身份及原版本后，已有处理器直接导航原图，不改正文或历史；缺失处理器才进入
所属 UI Asset Adapter 的一次正式 Project Command，前端不另建资源或 Undo。

“事件 Events”组位于属性之后，每行保留事件名和添加/跳转图标；未绑定为加号，已绑定为定位框与指针。
“⋯”菜单提供绑定已有事件、解除绑定，选择器按需展开。折叠、展开菜单和选择属于临时视图状态；
确认仍经事件意图及 Project Command。图标按钮提供独立辅助功能名称，当前 schema 1 的带参事件保留
类型化输出端口。Dropdown 的 `Activated(Text)` 使用冻结命令上下文，菜单选择不会误创建事件。

Logic 表面保留 UI 层级；拖入蓝图和“添加到蓝图/获取值/获取文本”菜单由 App 转成所属资源的正式命令。
前端不展开资源实例的私有控件，不新增作者文档或历史。旧 UI 宿主表单三操作已由这些入口替代。
密码 TextInput 值改变/提交仍保留作者端口，但能力标为 `runtime_supported=false`，
属性面板禁用并说明安全宿主未接通；不改旧处理器格式，也不将密码值传入蓝图。

## 作者预览与局部回执

`UiDocument` 记录已安装的作者来源与修订，是文档预览正文/字体补丁的安装者。
侧栏重绑定和 Tab 激活复用该预览；即使侧栏句柄仍存在，释放文档也会释放预览。

App 先消费 ProjectSession 的小接受回执，再按精确作者根租约读取节点切片。
`UiPropertyReceipt` 只包含该来源的前后节点、作者版本与游标，不准备命令，也不成为作品正文。
`UiDocument::sync_property_receipt` 仅更新独占展示缓存，避免复制整个 `LayoutDocument` 及内联 Blueprint；
外部仍强持旧展示快照时拒绝热补丁。Blueprint 几何修改仅重绑 UI 作者来源与版本，
用空节点补丁保留 UI 预览和 Plot 声明投影。

保留预览使用 EUI 样式适配器更新已登记样式，直接更新 Label、Button、TextInput、MathFormula 文字；
Plot 参数复用注册工厂的纯配置解析。可见性使用共享 Player 物化器的样式后 Visibility 包装，
保留内层 Widget ID、CSS 来源、父 Slot 和资源占位器。
不支持的字段明确回退到完整预览重建。样式/布局投影失败会退休部分更新的预览，
ProjectSession 仍保留已接受状态，前端不补发作者命令。
实际 Native/Web 验收见 [P1 阶段记录](../../docs/development/large-document-p1-progress.md)。

`UiEmbeddedContentReceipt` 在独占展示缓存中更新内联 Blueprint 受影响的 `NodeData`，
携带真实 cursor、definition 和 graph 身份，不重建整个布局文档。
缓存来源不匹配或被旧快照强持时拒绝局部安装，由 Host 重新投影；不能用几何空补丁将旧正文标为新来源。

### 预览语义访问

`observe_preview_automation` 只读观察成功预览，返回脱敏语义、来源和几何租约；
`preview_canvas_transform` 返回画布边界、平移与真实缩放，供 Host 映射坐标。
`perform_preview_automation` 要求 Preview、对应作者修订和真实 Host 焦点，
沿内层 UiScene 标准语义路径执行，UiFrame 平台效果进入原平台队列。
`ScrollIntoView` 保留当前焦点。基础 Label、Button、TextInput 提供原生 AX 代理，
验证完整来源、预览/布局租约与裁剪；复杂浮层动作明确拒绝，密码输入不暴露值或选择信息。
运行输入不改变作者文档或 Undo 历史。

## 共享 Player UI 与运行接入

独立 UI 驱动、运行状态、输入租约、IME/剪贴板退休、资源 Proxy 和实际场景物化属于
`cell_player::ui`；本包 `runtime_instance` 和运行 Proxy 重导出同一实现。
以下运行合同说明本包接入的共享能力，不表示本包另行拥有运行器。

`prepared_scene::PreparedUiDocument::from_layout/decode` 是只读作者准备适配，
使用当前完整 schema 1 的作者 codec，保留节点身份、父边 Slot、资源组合与行为 Slot 身份，
将中立节点和共享转换结果交给 Player。旧格式直接拒绝，不使用裸树解码旁路或加载时改写作者。
发布端可直接依赖 `cell_ui` / `cell_ui_eui`，无需依赖此作者包装。
作者预览与运行实例复用场景构建、来源索引、字体/图片和父边映射，构建失败不替换之前实例。
作者专用只读资源占位 Widget 通过工厂注入共享物化器；运行模式使用真实 Proxy，
不携带作者占位器、Project 写入、历史或编辑选区。

### 运行状态、值和输入

`RuntimeUiInstance` 独立拥有 UiScene、`RuntimeUiState`、来源映射及输入租约，
不持有 `UiAuthorViews`、作者 Tab、Project 写入端口或 Undo。Host 组合 Run/Owner/区域挂载身份与
驱动的 generation/focus 租约；关闭作者 Tab 不等于关闭运行实例。实例初始为 Paused，
真实挂载且获准运行后才设置 Running。

共享适配支持 Label、Button、TextInput、Checkbox 的文字，TextInput/Checkbox/Switch 的值，
以及 Slider/InputNumber/ProgressBar 的真实数值归一化；不支持的操作显式报错。
模型仅在初始化时从已构建 UI 捕获一次，随后 Host GetText/GetValue 读取模型，不读取 Widget。
程序 setter 静默投影，不产生用户 ValueChanged/Submitted；数值 setter 复用 EUI 归一化，模型与显示不分别截断。
数值函数库的 `get_number` 借用模型校验来源、敏感标记、数值类型和有限性后只复制 `f64`，
不先克隆任意 `UiValue` 或文本，不自动转换布尔、文字或无值控件。
调用者仍须持有 Runtime 签发的对象上下文并通过授权、挂载、暂停和关闭门禁；getter 本身不授予能力或修改作者。
运行 Visibility 在作者 CSS/元数据登记后包装真实 Widget，能显示原隐藏节点，不增加 CSS 标签或修改作者树。
主题/DPI 重投影保留运行值与 Visible/Enabled 覆盖。

驱动只接受 EUI 已归一化的 `UiInput`/`UiEventKind`，先验证 Running/Paused/Closing、
真实窗口焦点和正尺寸 viewport。`UiFrame.actions` 按同实例来源映射生成独立 `RuntimeUiEvent` 队列，
依发生顺序捕获不可变载荷；平台 frame 的 actions 和原始 ui_events 清空，不进入作者分派。
密码 getter 拒绝读取，事件仅保留敏感标记、不传正文，`RuntimeUiState` 的 Debug 同样脱敏。

`input_lease` 与 `update_with_lease` 检查重建、暂停、关闭及焦点代际。
`set_text_silent` / `retire_widget_edit_session` 取消旧 preedit、选择、剪贴板及一次程序失焦提交。
现有输入收集器按“空 preedit、Text”发出 IME commit；驱动保留组合文字来源，退休后的提交必须来自新有效组合。
Host 每批有序输入结束调用 `finish_input_batch`，避免取消标记吞掉下一批普通 Text。
退休后缺失 preedit 来源的 IME 直接提交明确拒绝；未分类直接 Text 仍视为普通键入，
不宣称覆盖平台丢失来源标记的所有提交。异步剪贴板结果继续校验 UiScene 的 session/edit/focus 租约。

单运行值最多 1 MiB，每实例保有值最多 2 MiB；Host 可用内部 `retained_value_bytes` 控制总实例预算，
不将其作为外部敏感长度查询。超预算输入整批拒绝并回投原模型，不保留部分修改，作者正文和历史不受运行输入影响。

### 运行自动化

共享运行自动化观察有界来源层级、真实保留布局/裁剪几何和运行模型值。
不透明观察代际包含实例、焦点/输入租约与脱敏状态；节点另有 `input_generation`，
保留输入、视图、Widget、目标状态的完整身份，同时允许无关标签或控件值刷新。
原完整观察代际保持严格兼容；目标语义、几何、可用性、真实焦点/视图变化及已接受输入仍使相应租约失效。

意图为 `Focus`、`Activate`、`SetText`、`Submit`、`Toggle` 和有类型的 `SetValue`，
按真实控件查询可用性，并复用 GUI 的 UiScene 语义/文字提交和事件收集路径。
Host 静默 setter 单独保留，不产生用户事件。接受自动化会退休旧 IME/剪贴板输入；
过期观察、隐藏/禁用控件和暂停/关闭实例均拒绝。
密码 TextInput 观察不包含值、选择或长度信息，公开自动化只允许 Focus/Submit；
敏感输入自动化仍需未来独立 `SECURE_UI_HOST` 能力，不暴露运行 frame、用户输入正文或作者写入端口。

### UI 资源实例与公开 Slot

作者准备通过 `builtin_ir_parts` 一次分区布局。资源节点在父场景中保留真实 OverlayPanel 占位；
运行 `resource_proxy` 只投影独立子场景的尺寸、Mesh 和辅助功能，不把来源作者节点复制到父文档或父 WidgetIndex。
App 唯一 Composite 安装器分配、注册子 UI Owner、行为实例与私有对象，Runtime Host 只消费冻结资源与安装计划。

公开 Slot 的调用方内容仍属于调用方 Owner。同一 `RuntimeUiInstance` 为其持有多个 UiScene，
各片段共享一份 `RuntimeUiState` 和节点登记，经代理放入资源场景，Getter/Setter 与事件仍按调用方原 UiNodeId 路由。
有效视图切换会真实失焦并退休键盘、IME、剪贴板与捕获租约；焦点变化不退休仍有效的 AX 来源。
布局、实例、挂载与关闭变化分别验证完整来源和几何身份；裁剪、滚动和遮挡遵从真实 UiScene 命中顺序。

装配上限为 64 个 UI Owner、20,000 个作者节点、32 层资源/视图及 64 MiB 保守来源/模型预算，
尺寸收敛最多 8 次。源正文、IR/控件预留和运行值计入同一预算，内容 Hash 相同也不能忽略独立实例分配。
单值 1 MiB、单实例值 2 MiB 上限继续有效。真实挂载视图的动画与剪贴板回执经过统一输入收集器，
静态视图不永久请求帧。每个物理视图独立记录绘制标记，同调用方其它片段重绘不会经代理形成绘制反馈；
共享代理尺寸变化使场景缓存失效，再使用真实保留布局收敛和命中。

滚轮仅在 EUI 明确停止传播或容器真实滚动时消费。子视图未消费时，Host 沿实际内容/资源祖先传递同一输入，
遮挡和裁剪仍走原命中路由。无焦点子视图的指针输入不转移键盘、IME 或剪贴板租约，键盘编辑仅交有效叶节点。
组合实例 `rebuild_retaining_state` 要求 Host 重装冻结挂载租约并保留原视图，不以普通 Widget 重建丢弃资源或 Slot 内容；
普通独立内置控件实例保留原重建接口。

Tab/Shift+Tab 使用统一 `FocusNavigation`。Host 按真实 UiScene 活动焦点顺序展开已挂载资源及调用方内容代理，
不读取平台键码或使用作者树顺序。有效叶节点/区域边界可继续外层焦点环，Modal 保留内部循环；
隐藏、禁用、关闭目标不接收导航。IME 来源携带有效叶节点完整租约，绘制刷新保留同批提交回执。

## 验证与修改入口

从工作区根目录执行；本节列出验证入口，不表示本次文档整理重新完成了运行验收：

```bash
python3 scripts/check_environment.py
python3 scripts/check_docs.py
cargo fmt --all -- --check
cargo test --locked -p ui_editor_frontend
cargo check --locked -p ui_editor_frontend --target wasm32-unknown-unknown
git diff --check
```

EUI 构建前先检查 LFS 资源实体化和锁定依赖。更改作者能力还需验证 Cell Editor 集成、
GUI 与无窗口 Command 等价、草稿确认/取消、保存重开；共享/Web 变化增加浏览器实际验收。
编译、单元测试、原生交互、浏览器与听觉证据分别记录，具体入口见
[验证矩阵](../../docs/development/validation-matrix.md)。

修改界面结构和外观优先从 `ui/` 模板/CSS 开始；新增字段先核对领域 schema 与注册能力，
再接入 `inspector_schema` 和对应字段模板。修改运行规则先定位共享 Player，避免在本包复制运行实现。
