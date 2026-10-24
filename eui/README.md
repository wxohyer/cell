# eui

`eui` 是 Cell 的保留式 UI crate，负责 Widget、布局、事件传播、样式、文本和 UI
绘制描述。它不拥有窗口事件循环、GPU surface 或具体应用的业务状态。

由多个基础 Widget 组成、带有 Cell 应用级展示语义的控件位于
[`eui_components`](../eui_components/README.md)，不反向放入本 crate。

## 当前能力

DatePicker 支持日期输入、年月快速导航、键盘、可选确认与范围限制，见
[DatePicker 合同](docs/date-picker.md)。

TextInput 的三档尺寸、四种形态、装饰、清除、Unicode 计数、长度与密码显隐见
[TextInput 合同](docs/text-input.md)；作者投影和运行输入仍沿同一个正式控件入口。

TimePicker 组合真实 TextInput，默认确认草稿；三尺寸、四形态、禁用候选、列滚动与纯作者校验见
[TimePicker 合同](docs/time-picker.md)。Text 绑定统一输出完整 `HH:mm:ss`，显示格式独立。

Switch 提供 medium/small、两态文字与图标、加载及只读门禁、幂等方向键和正式布尔绑定；
输入、声明式配置与作者校验见 [Switch 合同](docs/switch.md)。

SegmentedControl 提供三尺寸、横纵排列、block、胶囊形状、图标和稳定身份单选，
数字绑定、键盘、受约束布局与数据项作者边界见 [分段选择合同](docs/segmented-control.md)。

Splitter 提供保留内容的横纵分隔布局、相邻尺寸限制、折叠恢复、lazy 候选和键盘／取消；
typed Host 尺寸、声明式包装与正式作者边界见 [Splitter 合同](docs/splitter.md)。

Slider 支持单值／typed 双端区间、marks/dots、纵向与反向、区间整段拖动、提示和输入完成／取消。
[Slider 的接口、声明式绑定与平台边界](docs/slider.md)单列，旧标量默认保持兼容。

- 以 `LayoutConstraints`/`measure`/`arrange` 为权威入口的两阶段布局与逻辑像素坐标；
- `Checkbox` 提供独立半选视觉、Space 释放确认、实际字形对齐及受约束长文换行，
  布尔绑定与组合选择见[Checkbox](docs/checkbox.md)。
- Pointer、Wheel、Key、Text、IME、Focus、Command 的捕获、目标、冒泡三阶段事件路由；
- `MathFormula` 复用共享字体图集显示受限 LaTeX 数学公式，支持分式、根式、上下标和两列推导；
  [支持范围与实施验收](docs/math-formula-implementation.md)单列，完整 TeX 与段落行内混排不在本轮范围。
- 带异常流 Cancel 清理的指针捕获、FocusScope、滚动、IME 组合文字和剪贴板编辑命令；
- 统一 `OverlayManager`，让绘制、命中阻断和 Modal / Drawer 焦点读取同一浮层栈；
- `ApplicationLayerHost` 为全屏 Content 和应用级 GlobalOverlays 提供稳定根级 owner；
- 保序 `UiMesh` 绘制区段，正确交错几何、图片、文字与 Portal 浮层；
- Renderer 把当前祖先 clip 同时传给 polygon 与 mixed-corner 圆角阴影，填充及模糊环一致裁剪；
  ScrollView 的外层 viewport 补剪不会替代内容内部更窄的 clip，也不按 Widget bounds 省略子绘制；
- 控件无关的 `UiAction` 应用输出流；`UiFrame` 不再复制控件专用 typed event 数组；
- 由 `animation` 提供的可反向 Hover/Pressed 缓动，以及动画完成后自动休眠的帧需求；
- `Window` 可显式开启最大化／还原，保持内容身份并跟随父区域；标题副标题、图标及内容留边
  见[浮动窗口](docs/window.md)。
- 区分 Paint/Layout 的失效协议和统一子节点遍历，避免纯视觉动画重复布局；
- 活动子树用于帧推进、浮层与输入；隐藏／折叠内容通过完整子树保留身份和取消路径，
  不持续请求绘制。`Visibility::Hidden` 仍保留尺寸占位和必要的尺寸更新，
  `Collapse` 重复设置相同展开集合不再请求布局；
- 可运行时切换的深色/浅色 Theme、语义令牌和 reduced-motion 配置；
- 通过 `FontManager`/`FontDatabase` 统一注册应用字体、Desktop 系统字体与 Cell 内置
  fallback，并按设备像素倍率生成 glyph atlas；应用字体加载与匹配使用可恢复错误；
- 通过 `cell_icons` 的稳定 `IconRef` 统一小图标资源；Scene 在绘制前按逻辑尺寸和设备像素
  倍率准备光栅图集，Icon、Tree 和 Tab 复用相同来源与缓存；
- Badge、Button、Text、Icon、Panel、Menu、Dropdown、Select、AutoComplete、ColorPicker、Collapse、TimePicker、DatePicker、Message、Inspector、Modal、Drawer、Tree 等控件；水平 Menu 的 SubMenu 使用独立 Popup Overlay，支持命令激活、外部点击与 Escape 关闭；
- `ContextMenu` 的 `MenuItem::with_children` 提供级联子菜单；悬停或 Enter/右方向键展开，左方向键返回，子项沿根菜单 ID 发出稳定选择。跨父项边缘 padding 保持展开，递归命中实际子面板；
  只有释放在真实条目内才选择，子面板包围框的空白区域不会吞掉祖先条目。整组菜单复用一个 Overlay，按场景视口向左翻转或夹紧位置，外部点击和 Escape 一并关闭。
- `Breadcrumb` 提供通用路径导航，按稳定 key 报告激活，支持静态声明式条目、禁用状态和键盘导航；
- `Select` 辅助技术可展开／关闭，并激活当前弹层的稳定选项；与鼠标选择发出相同
  `SelectionChanged`。`SetValue` 使用 option key，禁用、隐藏／已关闭选项不接受激活。
- Button 可通过 `set_semantics_label` 给纯图标操作设置独立辅助功能名称，不添加可见文字。
- Menu 支持按稳定 key 动态更新叶子项的 enabled/extra，供菜单灰态和快捷键提示与应用命令状态同步；
- `TabView` 支持应用稳定 key、`selected-key` 与隐藏页签栏，可作为外部导航控件驱动的保状态页面宿主；
  页签溢出时可在栏内用触控板横向手势或普通滚轮左右滚动；滚动位置跨重绘保留，选择隐藏页签时自动移入可见区。
- `Collapse` 支持精确 Slot 拉伸排列；折叠保留内容身份。自定义锚定弹窗可通过
  `overlay_escapes_parent_clip` 使用完整场景边界定位，仍保留所属控件的滚动坐标转换。
  默认折叠箭头统一为 8 个逻辑像素、1.25 线宽，展开／收起及旋转动画的质心保持在
  标题栏垂直中心；箭头点击热区保持原有最小尺寸，不随视觉缩小。
- 由统一 `WidgetFactoryRegistry` 驱动内置与自定义控件的声明式 EUI XML/CSS 构建，并通过
  `WidgetDescriptor` 查询属性、样式、支持的绑定、Action 和 child policy；自定义容器通过
  `WidgetBuildContext` 构建子树，双向绑定通过随注册项保存的 `WidgetBindingAdapter` 扩展；
- `ColorPicker::set_inline_palette(true)` 在控件自身布局内显示色板、色相、Alpha 和预设，不注册 Popup；默认触发器/弹层行为保持。两种模式的 `Completed` 表示一次控件编辑段结束，作品确认仍由宿主的 Draft／Command 管理。
  颜色／渐变值、格式输入、绑定及性能验证边界见 [ColorPicker](docs/color-picker.md)。
- Modal/Drawer 等使用场景视口的固定浮层，在滚动祖先下统一绘制、命中、Capture/Target/Bubble 输入与 IME 光标坐标；Popup/Tooltip 继续保留所属容器的坐标和裁切。
- ScrollView 的正式声明属性包含 `background`，支持 `#RRGGBB`、`#RRGGBBAA` 与 `none`；透明背景不改变子控件颜色。
- Panel 与 ScrollView 共用滚动度量、滚动条布局和指针拖拽内核；Panel、线性/换行/网格容器
  支持运行时增删子节点，并用 `LayoutParticipation` 区分正常布局流与覆盖层；
- `VBox::reorder_children` 可按完整 WidgetId 集合移动保留式行，保留输入框对象、
  子 Slot 与焦点；无效顺序在修改前拒绝，供动态 Inspector 局部协调使用；
- `VBox::set_viewport_culling` 可显式启用有界表单行的可见区域绘制：使用当前 source-space
  clip，并为焦点环／阴影保留 32 px 外扩。屏外 flow 行不生成绘制内容，布局与输入树仍保留；
  Overlay 子项和 Widget mesh 导出沿原路径。默认关闭，超出该外扩的自定义 overflow 不应启用；
- 由 `math` 提供几何、颜色，`cell_graphics` 提供 UI 网格数据。
- 显式生成控件级 Mesh 快照并导出带层级、UV 与贴图的 glTF 诊断场景；常规帧仍保持合批。
- Frame 默认保持 analytic SDF；复杂皮肤可选命名 atlas 资源驱动的 16 顶点 NineSlice Brush。
- SDF NineSlice 是显式 opt-in 路径，atlas metadata、UI shader 和 CPU glTF 烘焙共享距离解码语义。

Slot 尺寸、锚点与局部叠放接口见 [Slot 布局](docs/slot-layout.md)。

## 作者结构验证与 Runtime 字体边界

[`UiDocument::validate_authoring`](src/declarative/builder.rs) 供领域 Adapter 校验作者候选，
复用正常构建器的结构、source-key、节点/深度预算、factory、style 与 binding 检查，并返回
明确诊断。它只返回验证结果，不交付可供 Runtime 使用的临时 Widget 树。

内部复用私有 font measurement context，在作用域内使用无字体 database 的逻辑测量服务；
构造控件时不初始化平台字体、不解析字体轮廓，也不进行真实 glyph 测量。派生几何被丢弃，
不成为作者事实。现有 RAII context 在嵌套和 panic 时恢复外层状态，没有公开的 global bypass 开关。
正常 `UiDocument::build`、Runtime/Scene 字体上下文与真实文本测量路径保持不变。

## 字体工作集与图集边界

启动／首次文字的独立进程基线使用[字体内存探针](docs/font-memory-probe.md)；
它与真实窗口、GPU 和浏览器验收分开记录。

默认 `FontManager` 只注册字体目录与 fallback 次序，不展开整个 face 的字形轮廓。
生产后端统一使用 Skrifa 的 cmap／metrics／按字形轮廓、Harfrust 的 run shaping 和 Vello CPU
的灰度像素准备；共享代码不再依赖 Fontdue。系统 TTC 字节仍由既有 fontdb Adapter 借用，
只访问布局真正需要的来源；应用显式注册同步校验必需表，并返回可恢复错误。

`FontId` 是 manager 局部身份，缓存另带不可变来源 UUID、TTC face index 与实例参数，
不能把两个 manager 的同整数 ID 当成同一字体。clone manager 不共享可变注册表。
同一来源的 backend owner 共享按需 shaper／hinting 状态；cache 将总 ready face 数向 4 的
软目标收敛，只回收空闲 owner，活跃租约可使总数超出目标。注册、测量、绘制及 manager 退役负责
收敛；`trim_unused_backend_faces` 在明确的空闲／内存压力边界回收可释放 owner。
`backend_cache_stats` 报告 metadata、source access、shaper、hinting、outline、raster 及
scratch 高水位，`backend_residency` 报告真实 owner/lease。旧 `FontCacheStats`、
`parsed_font_cache_stats` 和 `trim_unused_parsed_fonts` 已删除；统计直接使用 `BackendCacheStats` /
`backend_cache_stats`，显式回收使用 `trim_unused_backend_faces`。迁移边界见[字体 API](docs/fonts.md)。
探针逐 stage 写磁盘 spool，再用固定缓冲输出完整 schema 1 报告；历史 parsed 零字段仅留在
探针序列化出口，实际进程采样和旧失败记录继续独立保留。
第三方内部 heap 和分配器开销并非硬预算，不把逻辑额度冒称进程内存上限。

逻辑测量服务只保存 `Arc<MeasuredText>` 与共享编辑几何，不拥有像素图集。Scene 和 Renderer
使用同一目录／DPR 的 service；Renderer 已借用 atlas 时也不回退到另一份字体目录。
Scene 外的普通、带选项和编辑测量共用一份 2 MiB 逻辑 LRU；作者验证使用独立空服务。
纯 measure 可以按需准备 shaper／hinting／精确 ink，但不栅格化、不写 atlas、不改变纹理版本。
公开 `TextLayout` 继续表示可绘制 quads，首次 paint 才从同一逻辑结果准备像素。

字形像素仍仅由 `FontAtlas` 保存，不另建全局 bitmap 副本；唯一逻辑布局 LRU 和
TextureVersion 的多消费者上传协议继续使用。默认灰度图集最长边 4096、像素 16 MiB、
最多 65536 个字形；宿主可用 `FontAtlasLimits`／`set_limits` 对齐实际设备上限。
栅格化之前先取得 metrics，检查条目数、实际摆放、扩容尺寸、乘法和像素额度；返回的真实
metrics／bitmap 仍须匹配已准入计划。已知无法准入的字形不进行栅格化，失败帧后续请求
直接短路。`glyph_rasterizations` 供诊断实际栅格调用次数。失败不复用旧字形坐标；扩容临时同时持旧／新像素，额度指
保留图集像素而非整个进程峰值。`trim_glyph_cache` 是明确的空闲／退役操作，会提高内容代际，
保留布局在再次绘制时重建；不能每帧调用或用它破坏 GPU 在途纹理所有权。

`try_layout_text_with_request_and_options` 显式返回准备错误。旧同步接口保留返回类型，失败布局
携带 `error()`，Renderer 拒绝绘制，并通过 `FontAtlas::take_error` 向 Host 交付错误；有准备
错误的 Renderer 不发布部分 UI mesh。宿主必须将该错误接入整帧失败与输入／语义门，不能
保留旧画面却继续按失败的新几何接受操作。字体准备保持同步；不引入异步字体交换、换行
跳动或 Web 主线程阻塞等待另一个字体线程的协议。完整 Bidi、彩色 Emoji 与异步准备仍需独立设计。

## 设计边界

- 布局容器只负责测量和放置；背景、描边和阴影由 Frame 组合提供。
- Widget 公共状态统一描述 visibility、enabled、FocusPolicy、TabIndex 与 Semantics；Scene
  可生成过滤隐藏节点并标记焦点/禁用状态的 `SemanticsNode` 树；
  Scene 维护稳定 ID 路径索引，并通过 callback-scoped `with_widget/with_widget_mut` 访问树节点；
  不改变 ID 或子树结构的高频状态更新可使用 `with_widget_mut_preserving_structure`，保留路径
  索引并依赖 Widget 的 Paint/Layout invalidation 更新输出。
- `UiRuntime` 消费已经归一化的输入，不直接拥有 winit 主循环。
  `runtime::canonical_input_event` 对嵌入场景公开同一事件转换结果，直接复用 Runtime 原映射；
  宿主只补区域、顺序和生命周期策略，不复制键盘、IME、剪贴板及 Tab 解释。
- `UiScene::semantics_subtree_bounded` 从实际活动路径读取指定子树，继承根外祖先的
  可见性、禁用状态、平移、裁切和全局焦点作用域。Widget 必须显式支持有界结构与语义；
  索引未就绪、未知控件或超预算均拒绝，不自动遍历整树作为后备。
  默认上限为 256 节点、32 层、64 个选项、每串 4096 字节、累计字符串 32768 字节及
  1024 个扫描子槽；敏感控件不返回值、文字选择或选项。
  `with_widget_bounded` 仅提供同样有界的结构读取，供窄 Host 校验当前视图身份。
- `UiRuntime::perform_guarded_semantics_action_after_input` 使用单槽排队，原正常输入帧
  在真实消费点校验宿主授权与完整观察，再沿原控件事件处理。其它输入批次冲突时拒绝
  该项并保留原输入。取消只撤销执行许可；排队项实际排出之前仍占槽。
  `SemanticsDispatchTicket` 和对应 `UiFrame` 只证明控件输入消费结果，作品是否接受仍由
  应用原 Command 回执决定。授权、快照与输入冲突在聚焦或滚动前拒绝；`Unhandled`
  表示目标未完成动作，原路由仍可能已经聚焦或滚动，不能据此自动重放。
  此基础 API 不拥有项目、权限或作者事务。
- 控件通过稳定 key 和事件结构向业务层报告变化，不直接调用 Blueprint 执行器。
- 复合父控件接管 Tree 拖动时，可用 `TreeView::cancel_pointer_interaction` 清除未完成的
  点击/展开草稿；父控件继续持有并消费该次按下的剩余输入，选择与展开状态不被重置。
- GPU 提交由 `render` 或应用 runtime 完成。
- 日志视图、编辑器工作区壳和统计面板等产品级组合控件由 `eui_components` 提供。
- Console、帧率命令和宿主调度策略不进入基础 Widget 层；复合表现位于
  `eui_components`，Control 适配位于 `eui_control`。

声明式应用使用 `DeclarativeUi` 组合 `UiRuntime`、构建索引和 ViewModel。新应用优先使用
`new_with_theme` 或 `with_shared_resources_and_theme`，让 CSS `token(...)`、组件默认值和根
Canvas 从首帧起共享同一个 Theme。它统一负责
XML/CSS 构建与绑定同步；文档根可以是任意 Widget，`UiScene` 会直接按当前视口安排根节点，
不要求业务 XML 提供指定 ID 或 `SizeBox`，也不通过 downcast 处理窗口缩放。需要保留构建性能数据的应用
可通过 profiled 构造函数观察 `xml_parse`、`css_parse`、`widget_build`、`root_setup`、
`resource_setup` 和 `scene_bindings` 阶段。

## 注册图标

应用选择图标包并设置资源上下文，EUI 不隐式加载整个内置包。启用 `cell_icons` 的
`builtin` feature 后可这样接入：

```rust,ignore
let mut registry = cell_icons::IconRegistry::default();
registry.register_pack(cell_icons::builtin::pack()?)?;
let resources = eui::IconResourceContext::shared(registry);
let icon = eui::Icon::from_ref(cell_icons::builtin::actions::SAVE);
let mut scene = eui::UiScene::new(icon);
scene.set_icon_resources(resources);
```

声明式应用通过 `DeclarativeUiResources::with_icons` 传入相同上下文。`Icon` 使用
`icon-ref="cell/actions/save"` 与 `icon-size="sm|md|lg|xl"`（16/20/24/32 逻辑像素），
也可使用明确的 `size`；两种尺寸配置不能同时出现。资源引用与旧字符/SVG path 属性互斥。
动态 `Icon` 绑定使用 `bind-property="icon-ref"`；空字符串清空，非法 key 返回绑定错误并
保留原值。TreeNode 支持 `icon-ref` 和 `expanded-icon-ref`，TabPage、MenuItem、SubMenu 和 CollapseItem 支持 `icon-ref`。
Menu 的水平、垂直和弹出条目共用准备管线；Collapse 标题图标独立于程序绘制的展开箭头。
Collapse 的展开箭头采用居中的 90° 折线。`CollapseItem` 保留单子节点正文语法，
也支持 `HeaderExtra` 与 `Content` 两个单子节点包装器：前者的 `start` 为必填的
左侧预留宽度，`end` 为可选的右侧预留宽度。标题附加控件折叠后仍参与输入和绘制，
点击它不会触发折叠；它与 `extra` 文本互斥。
`arrow-stroke-width` 可独立调整箭头线宽；小箭头保留常规点击区域。Inspector
使用 10px/1px 样式。InputNumber 支持精确 Slot 排列，以及仅用于显示的 `prefix`、
`suffix`（例如度数符号）；数字编辑、复制与解析不含前后缀。文本区支持点击定位光标、
鼠标拖选、全选和替换输入，不承担数值拖动。右侧上下按钮在悬停时淡显，对应半区有放大微动画；
单击按 `step` 增减，按住按钮纵向拖动时每 8 个逻辑像素调整一个完整 `step`，向上增加、向下减少，
保留起点的小数部分。`spinner-width: 0` 隐藏按钮并关闭指针调数，文本编辑保持可用。
旧 `drag-snap-to-step` 属性和 `set_drag_snap_to_step` API 保留解析兼容；无论 `true` 或 `false`，
按钮拖动均按整步调整，不恢复旧的文本区连续拖动。完整契约见 [InputNumber](docs/input-number.md)。文本、程序赋值和归一化保留完整精度。
`format="roundtrip"`可显示可回读的完整有限值，极小/极大值使用科学计数法；默认显示最多六位小数，并随更细的 step 扩展（最多十五位）；显式小数格式仍按指定精度显示。
显示舍入在聚焦时保持稳定；没有实际编辑文本时，Enter 或失焦不会改写内部精度。数值变更不用固定epsilon吞掉微小非零值；非有限文本不会提交到运行值。


Tree 的展开指示器和节点类型图标使用独立槽位；没有展开图标时沿用普通图标。
Tab 页签切换、隐藏与移动保留图标和内容状态。`eui_components` 的 ActivityBar、SideBar、
ViewGrid 和 Workbench 在导航、页面转移与拖动浮层中传递相同引用。

自定义 Widget 通过 `collect_icon_requests` 声明自身图标，Scene 统一遍历活动子树；
绘制使用 `Renderer::draw_icon`。请求阶段考虑可见区域，解析与图集写入发生在 Renderer
借用图集之前。资源上下文跟踪源修订、设备像素倍率和图集身份；缓存失效随资源准备结果传播。
缺失或准备失败的图标显示后备图形，并可从资源上下文读取诊断。

旧 `Icon::from_svg` 等直接入口仍兼容，使用原有 SVG 实现。新注册路径的 SVG 能力和预算见
[Cell Icons](../icons/README.md)；通用 SVG 画布和三角网格化不属于本轮接入。

## 验证

```bash
cargo test --locked -p eui
cargo run --locked -p ui_showcase
```

构建前先按[验证矩阵](../docs/development/validation-matrix.md)检查 LFS 字体实体化。
编译通过只能确认接口一致；视觉、字体、拖动和滚动行为仍需运行 `ui_showcase` 检查。
图标还需在 16/20/24/32 逻辑像素、深浅主题和真实设备像素倍率下验收。

## 详细文档

- [架构与帧生命周期](docs/architecture.md)
- [图层管理规范](docs/layer-management.md)
- [事件系统](docs/event-system.md)
- [组件统一契约](docs/component-contract.md)
- [内核验证基线](docs/verification.md)
- [主题、样式优先级与运行时切换](docs/theme.md)
- [字体注册、匹配与 fallback](docs/fonts.md)
- [字体重构当前验收与限制](../docs/development/font-memory-refactor-acceptance.md)
- [LaTeX 数学公式 Widget 设计](docs/math-formula-design.md)
- [数学公式实施与验收](docs/math-formula-implementation.md)
- [数学公式视觉优化与浏览器对照](docs/math-formula-visual-tuning.md)
- [密码输入与可编辑外观参数](docs/password-and-author-fields.md)
- [图标包、规格与资源维护](../icons/README.md)
- [图标资源注册与准备 ADR](../docs/adr/0025-icon-resources.md)
- [复合控件参考](docs/components.md)
- [EUI Widgets 示例](../examples/eui/widgets/README.md)
- [UI Showcase](../examples/eui/ui_showcase/README.md)
- [统一输入、事件、图层与焦点内核 ADR](../docs/adr/0011-eui-runtime-foundations.md)

## 外部图像控件

`ExternalImage::new(ExternalImageId)` 将宿主提供的 GPU 图像绘制到父布局安排的矩形，
支持 tint、期望尺寸和无障碍描述。`Renderer::draw_external_image` 及旋转版本保留
当前裁剪与绘制顺序。EUI 不持有纹理或 GPU 对象；ID 是临时引用，不可保存进声明式文档。
该控件不捕获点击，摄像机交互和持续刷新由外层应用处理。生产与生命周期见
[eui_winit GPU 回调](../eui_winit/README.md#gpu-图像生产回调)。


InputNumber 和连续 ColorPicker 操作发出有序 `EditStarted → ValueChanged… → EditConfirmed`，
取消发 `EditCancelled`。数值拖动 Up 包含最后坐标；文本 Enter 与普通字段 blur 明确确认，
Escape、窗口失焦与指针取消明确取消。取消后的旧持键/指针移动不会重新取得编辑租约。
这些是通用输入语义：作品宿主必须把 Update 留在临时 Draft，确认验证后一次 Command，
不能以“当前鼠标是否按住”猜测提交。确认失败时宿主保留完整目标租约供修正/取消；
确认成功或无变化后退役租约，后续取消不回滚已确认作品。


InputNumber 的标准 `Submitted` 保留为有效显式 Enter 的数值事件，独立于编辑生命周期：
拖动 Up/普通 blur 仅确认编辑，不触发业务 Submitted；语义 SetValue 仅设置数值，不冒充 Enter。
运行 UI 将 Submitted 映射为一次 `ui.submitted` Number 输出，TextInput 对应 String 输出；
通用 EditStarted/EditConfirmed/EditCancelled 不进入 Blueprint 业务事件队列。

Window 的路由输入在真实移动、缩放、折叠/展开或关闭时，通过正式 WidgetUpdate 请求布局，
使当前帧在绘制前重新安排 content 与其托管的运行 viewport。几何变化不能仅更新窗口边框后
等待 dirty 标志，因为绘制清理可能先退休该标志；空闲或未改变几何的输入不重复请求布局。
Window 的 UiScene 回归同时检查实际子容器几何、同帧布局和后续空闲零布局。

- [Button 类型、状态与输入](docs/button.md)
