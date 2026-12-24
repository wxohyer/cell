# EUI 中文控件总表

本页从正式源码盘点控件、布局、XML 标签和边界。字段细节以 Rust API、工厂与专题
合同为准；本页记录源码能力，不构成 Native/Web 运行或视觉验收。
下表覆盖完整源码全集；可选类型在未启用对应 feature 时不导出、不注册，见
[按需编译清单](widget-features.md)。

## 盘点口径

维护基线为 `3872ebaec` 加 `TextInput` 局部撤销／重做、`split_mesh_output` 默认拆分契约对齐；
源码盘点排除各文件内 `#[cfg(test)]` 探针后，共 **67** 个生产 `impl Widget` 块（62 个公开实现块 +
4 个内部辅助类型 + `DescriptionItem`），其中 **50** 处已引用 `LayoutSupport::Slot`。交叉核对
[`widgets`](../src/widgets/mod.rs)、[`layout`](../src/layout/mod.rs) 和
[`WidgetFactoryRegistry::register_builtins`](../src/declarative/builder/registry/mod.rs)。

| 口径 | 数量 | 说明 |
| --- | ---: | --- |
| 公开控件／布局入口 | **69** | 下文五类逐项列出；每项均实现 Widget（新增 Alert、Tag、Empty、Spinner、Form、RichText）。AnchorPanel、OverlayPanel 按两种具体现成布局分别计入 |
| 对应公开 Widget 实现块 | **68** | AnchorPanel、OverlayPanel 共用泛型 PositionedPanel 实现，其余各有一个 |
| 默认公开控件／布局入口 | **59** | 全集 69 项中有 10 项可选（9 个 feature）；不包含其关闭的实现 |
| 内置声明式注册标签 | 默认 **57**；全开 **68** | 全集含 65 个控件入口，加 Frame、Retainer、DetailsPanel 三个别名；FormItem 由 Form 专用解析 |
| 未作为独立工厂注册的公开入口 | **4** | ExternalImage、TreeGrid 为 Rust-only；SplitterPanel、DescriptionItem 在 XML 中由各自容器专用解析 |
| 生产内部 Widget 辅助类型 | **4** | ColorField、RevealButton、InspectorHeader、InspectorPropertyRow；不计入公开 63 项 |

`Frame` 是绘制装饰数据；XML `<Frame>` 构建 FrameContainer，不能再算一个 Widget。
DetailsPanel 是 Inspector 的 Rust 类型别名；Retainer 是 RetainerPanel 的标签别名。
公开泛型 `PositionedPanel<S>` 不在两个具体布局之外再增加一项。
测试探针、事件、Style、Id、条目模型、Scene、Runtime、Renderer 和资源管理器不计入控件数。

下表“绑定”仅指注册表已登记的 BindingProperty，不表示所有属性均可绑定，也不表示
控件一定回写 ViewModel。静态标签、Action、Rust setter 和动态绑定是不同能力。
`—` 表示未注册标准值绑定。具体读写和验证见
[绑定适配器](../src/declarative/builder/bindings.rs)，XML 结构见
[内置工厂](../src/declarative/builder/builtins/mod.rs)。

## 基础展示与装饰（12）

| 功能与边界 | 核心 Rust 类型／源码 | XML 标签；绑定 | 相关文档 |
| --- | --- | --- | --- |
| 基础文字绘制 | [Text](../src/widgets/text.rs) | `Text`；Text | [字体](fonts.md) |
| 单内容的装饰性流光边框；不表达业务状态、不接管内容输入 | [BorderBeam](../src/widgets/border_beam.rs)、BorderBeamConfig | `BorderBeam`；— | [BorderBeam](border-beam.md) |
| 带样式的标签文字 | [Label](../src/widgets/label.rs) | `Label`；Text | [用法参考](components.md) |
| 正文、段落、标题；复制、编辑和省略配置 | [Typography](../src/widgets/typography.rs) | `Typography`；Text | [Typography](components.md#typography) |
| 只读、有预算的 LaTeX 数学子集；无段落行内混排 | [MathFormula](../src/widgets/math_formula.rs) | `MathFormula`；Text | [用法](components.md#mathformula)、[设计与范围](math-formula-design.md) |
| 字体符号、图片、简单 SVG 与注册图标 | [Icon](../src/widgets/icon.rs) | `Icon`；IconRef | [图标](components.md#icon-与图标资源)、[资源库](../../icons/README.md) |
| 图集图片；fit、填充、平铺和九宫格 | [Image](../src/widgets/image.rs) | `Image`；— | [架构](architecture.md) |
| 显示宿主 GPU 图像；不持有纹理、不处理相机输入 | [ExternalImage](../src/widgets/external_image.rs) | Rust-only；临时 ExternalImageId 不存入文档 | [资源边界](architecture.md#外部图像与宿主资源) |
| 水平／垂直分隔线 | [Divider](../src/widgets/divider.rs) | `Divider`；— | [主题](theme.md) |
| 范围内进度显示 | [ProgressBar](../src/widgets/progress_bar.rs) | `ProgressBar`；Value 单向展示 | [Progress 合同](progress.md) |
| 数字、圆点、状态徽标；可选一个内容 | [Badge](../src/widgets/badge.rs) | `Badge`；Value（count） | [Badge](components.md#badge) |
| 包裹单个内容的缎带装饰 | [BadgeRibbon](../src/widgets/badge.rs) | `BadgeRibbon`；— | [Badge](components.md#badge) |

## 操作与数据输入（14）

| 功能与边界 | 核心 Rust 类型／源码 | XML 标签；绑定 | 相关文档 |
| --- | --- | --- | --- |
| 点击操作；类型、尺寸、图标、加载和禁用 | [Button](../src/widgets/button.rs) | `Button`；Text（文案） | [Button](button.md) |
| 布尔选择和独立半选视觉 | [Checkbox](../src/widgets/checkbox.rs) | `Checkbox`；Checked | [Checkbox](checkbox.md) |
| 独立布尔单选项 | [RadioButton](../src/widgets/radio_button.rs) | `RadioButton`；Checked | [Radio](radio.md) |
| 稳定键互斥组、方向键导航、圆形／按钮外观 | [RadioGroup](../src/widgets/radio_group.rs) | `RadioGroup`；Text（业务键） | [Radio](radio.md) |
| 即时布尔切换；加载、只读、两态文字／图标 | [Switch](../src/widgets/switch.rs) | `Switch`；Checked | [Switch](switch.md) |
| 稳定条目身份单选；横纵排列、尺寸、block | [SegmentedControl](../src/widgets/segmented.rs)、SegmentItem | `SegmentedControl`；Selected（数字索引）；Item 为数据 | [分段选择](segmented-control.md) |
| 单／多行编辑、选择、IME、密码、装饰、清除、计数与局部缓冲撤销／重做 | [TextInput](../src/widgets/text_input/mod.rs) | `TextInput`；Text | [TextInput](text-input.md)、[文本编辑](text-editing.md) |
| 数字文本、按钮步进与拖动；编辑生命周期 | [InputNumber](../src/widgets/input_number/mod.rs) | `InputNumber`；Value | [InputNumber](input-number.md) |
| 标量或 typed 双端区间；刻度、反向、纵向、完成／取消 | [Slider](../src/widgets/slider.rs) | `Slider`；Value；双端区间使用 typed Host API | [Slider](slider.md) |
| 稳定 value 单值选择；折叠分组、搜索、清除和禁用项 | [Select](../src/widgets/select.rs)、SelectOption、SelectGroup | `Select`；Text（option value）；Option 为数据 | [Select](components.md#select) |
| 自由文本与受控候选；允许任意输入值 | [AutoComplete](../src/widgets/auto_complete.rs)、AutoCompleteOption | `AutoComplete`；Text；Option 为数据 | [AutoComplete](components.md#autocomplete) |
| 单日期输入、年月导航、范围与可选确认 | [DatePicker](../src/widgets/date_picker.rs)、DateValue | `DatePicker`；Text | [DatePicker](date-picker.md) |
| 单时间输入、候选列、禁用规则、草稿确认／取消 | [TimePicker](../src/widgets/time_picker.rs)、TimeValue | `TimePicker`；Text（完整 HH:mm:ss，与显示分离） | [TimePicker](time-picker.md) |
| 单色／有界线性渐变；弹层或内联色板、通道和预设 | [ColorPicker](../src/widgets/color_picker/mod.rs)、ColorPickerValue | `ColorPicker`；Text（规范化 CSS 值） | [ColorPicker](color-picker.md) |

支持连续编辑生命周期的控件由宿主把 EditStarted、ValueChanged、EditConfirmed 映射到
Draft 和一次 Project Command；EditCancelled 取消当前草稿。各控件实际动作以专题合同为准。
Submitted 与编辑确认分开：InputNumber 的有效显式 Enter 才产生业务 Submitted；
拖动释放、普通失焦和语义 SetValue 不能冒充 Enter。

## 导航、列表与属性展示（11）

| 功能与边界 | 核心 Rust 类型／源码 | XML 标签；绑定 | 相关文档 |
| --- | --- | --- | --- |
| 稳定 key 路径导航；项目路径与导航服务由宿主解释 | [Breadcrumb](../src/widgets/breadcrumb.rs)、BreadcrumbItem | `Breadcrumb`；—；BreadcrumbItem 为数据 | [Breadcrumb](components.md#breadcrumb) |
| 常驻 horizontal、vertical、inline 菜单 | [Menu](../src/widgets/menu.rs)、MenuEntry | `Menu`；—；条目为数据 | [Menu](components.md#menu) |
| 临时菜单；Rust MenuItem::with_children 支持级联 | [ContextMenu](../src/widgets/context_menu.rs)、MenuItem | `ContextMenu`；—；XML 仅解析直接 MenuItem | [菜单边界](components.md#menu) |
| click、hover、manual 触发的命令菜单 | [Dropdown](../src/widgets/dropdown.rs) | `Dropdown`；— | [Dropdown](components.md#dropdown) |
| 稳定 key、顺序单选与辅助文字 | [ListView](../src/widgets/list.rs)、ListItem | `ListView`；—；ListItem 为数据 | [ListView](components.md#listview) |
| 层级节点、展开／选择、图标和上下文请求 | [TreeView](../src/widgets/tree.rs)、TreeNode | `TreeView`；—；TreeNode 为递归数据 | [TreeView](components.md#treeview) |
| 固定表头、树形分组与纵向虚拟滚动 | [TreeGrid](../src/widgets/tree_grid.rs)、TreeGridColumn、TreeGridRow | Rust API | [TreeGrid](components.md#treegrid) |
| 保状态页面；稳定 key、隐藏页签栏、溢出滚动和移动 | [TabView](../src/widgets/tab.rs)、TabPage | `TabView`；—；Tab 为内容包装器 | [TabView](components.md#tabview-页面宿主模式) |
| 只读字段描述、跨列与富内容；可选 descriptions | [Descriptions / DescriptionItem](../src/widgets/descriptions.rs)（两个 Widget 入口，Item 由容器持有） | `Descriptions`；字段内容／Extra 为真实控件 | [Descriptions](descriptions.md) |
| 通用分类属性展示；搜索、过滤、默认值、收藏、选择锁定 | [Inspector](../src/widgets/inspector.rs)、InspectorProperty、InspectorCategory | `Inspector` / `DetailsPanel`；— | [Inspector](components.md#inspector--detailspanel) |

Inspector 组合真实基础 Widget，不拥有项目对象、权限、作者事务或持久化。
应用的领域属性行与命令适配继续由应用负责；使用 Inspector 不能形成第二份作品状态。

## 布局与可见性（14）

| 功能与边界 | 核心 Rust 类型／源码 | XML 标签／结构 | 相关文档 |
| --- | --- | --- | --- |
| 多子节点垂直流与可选滚动 | [Panel](../src/layout/panel/mod.rs) | `Panel` | [Slot](slot-layout.md) |
| 水平线性布局；父拥有 LinearSlot | [HBox](../src/layout/hbox.rs) | `HBox` | [Slot](slot-layout.md) |
| 垂直线性布局、保留式重排、可选视口绘制裁剪 | [VBox](../src/layout/vbox.rs) | `VBox` | [性能](performance.md)、[Slot](slot-layout.md) |
| 约束内自动换行布局 | [WrapBox](../src/layout/wrap_box.rs) | `WrapBox` | [Slot](slot-layout.md) |
| 行列网格与单元格分配 | [GridPanel](../src/layout/grid.rs) | `GridPanel` | [Slot](slot-layout.md) |
| 等尺寸网格 | [UniformGridPanel](../src/layout/uniform_grid.rs) | `UniformGridPanel` | [Slot](slot-layout.md) |
| 顶／底／左／右／中心停靠与分隔拖动 | [DockPanel](../src/layout/dock.rs)、DockItem | `DockPanel`；区域为包装器 | [DockPanel](components.md#dockpanel-splitter) |
| 相邻面板尺寸约束、折叠恢复、lazy、取消 | [Splitter](../src/layout/splitter/mod.rs) | `Splitter`；仅接受 SplitterPanel 包装器 | [Splitter](splitter.md) |
| Splitter 的单内容面板 Widget 与配置 | [SplitterPanel](../src/layout/splitter/panel.rs)、SplitterPanelConfig | `SplitterPanel` 由父 Splitter 专用解析，不能独立作 XML 根 | [Splitter](splitter.md) |
| 显式尺寸／约束，可选单内容 | [SizeBox](../src/layout/size_box.rs) | `SizeBox` | [Slot](slot-layout.md) |
| 带局部变换的画布单子树 | [Canvas](../src/layout/canvas.rs)、CanvasTransform | `Canvas` | [Slot](slot-layout.md) |
| 点锚／拉伸锚定位；父拥有 AnchorSlot | [AnchorPanel](../src/layout/positioned.rs) | `AnchorPanel` | [Slot](slot-layout.md) |
| 同区域局部叠放；不创建全局 Portal | [OverlayPanel](../src/layout/positioned.rs) | `OverlayPanel` | [Slot](slot-layout.md)、[图层](layer-management.md) |
| 单子树 Visible／Hidden／Collapsed 包装 | [Visibility](../src/layout/visibility.rs) | `Visibility`；state 为静态配置 | [公共状态](architecture.md) |

本类均未注册标准值绑定。Slot 的主题 token 绑定属于布局／样式合同，不能据此推断
`bind` 可改写任意尺寸或子节点。布局负责测量和放置；外观由 Frame / FrameContainer 组合。

## 容器、浮层与反馈（12）

| 功能与边界 | 核心 Rust 类型／源码 | XML 标签／结构 | 相关文档 |
| --- | --- | --- | --- |
| 单内容边距、背景、描边、阴影与裁剪 | [FrameContainer](../src/widgets/frame_container.rs)、Frame | `FrameContainer` / `Frame` | [Frame](components.md#frame-与-framecontainer)、[主题](theme.md) |
| 保留内容的更新／绘制缓存策略 | [RetainerPanel](../src/widgets/retainer.rs) | `RetainerPanel` / `Retainer` | [Retainer](components.md#retainer) |
| 单内容滚动视口、滚动条、捕获／取消和背景 | [ScrollView](../src/widgets/scroll_view.rs) | `ScrollView`；单子节点 | [事件](event-system.md)、[性能](performance.md) |
| 根内容与应用全局浮层 owner | [ApplicationLayerHost](../src/widgets/application_layer_host.rs) | `ApplicationLayerHost`；Content 和可选 GlobalOverlays | [根级图层](layer-management.md#应用根级图层宿主) |
| 保留内容的折叠组、手风琴、标题附加区 | [Collapse](../src/widgets/collapse.rs)、CollapseItem | `Collapse`；CollapseItem 为包装器 | [Collapse](components.md#collapse) |
| 真实子控件的短文本提示；hover/focus、延迟、十二方位 | [Tooltip](../src/widgets/tooltip.rs) | `Tooltip`；—；恰一 child | [Tooltip](tooltip.md) |
| 文字提示弹层与关闭 | [Popover](../src/widgets/popover.rs) | `Popover`；无 Widget 子内容 | [浮层](components.md#modalpopover-与-popconfirm) |
| 确认／取消提示；业务执行由应用决定 | [Popconfirm](../src/widgets/popconfirm.rs) | `Popconfirm`；无 Widget 子内容 | [浮层](components.md#modalpopover-与-popconfirm) |
| 单内容模态浮层、遮罩和焦点作用域 | [Modal](../src/widgets/modal.rs) | `Modal`；单子节点 | [图层](layer-management.md) |
| 视口四边抽屉、遮罩、Esc、关闭和动画 | [Drawer](../src/widgets/drawer.rs) | `Drawer`；单子节点 | [Drawer](components.md#drawer) |
| 浮动窗口、移动／缩放／折叠、可选最大化 | [Window](../src/widgets/window/mod.rs) | `Window`；内容由工厂组合 | [Window](window.md) |
| 屏幕消息；类型、队列、计时、更新和关闭 | [Message](../src/widgets/message.rs)、MessageConfig | `Message`；初始配置，无 Widget 子内容 | [Message](components.md#message) |

本类均未注册标准值绑定；`open` 等静态属性不等于动态 `bind`。
Scene 统一负责浮层次序、命中、关闭与焦点；应用消费 Action 并通过 Rust API 更新状态。

## 不另计数的模型、包装标签与内部类型

以下属于父工厂语法，不能从注册表作为普通 Widget 根构建：

| 父控件 | 数据／包装标签 | 语义 |
| --- | --- | --- |
| Select、AutoComplete | `Option` | 候选数据 |
| SegmentedControl | `Item` | 单选条目 |
| Breadcrumb | `BreadcrumbItem` | 路径条目 |
| ListView、TreeView | `ListItem`、`TreeNode` | 列表／递归树模型 |
| Menu、Dropdown | `MenuItem`、`SubMenu`、`MenuGroup`、`MenuDivider` | 导航模型；ContextMenu XML 仅直接 MenuItem |
| Inspector / DetailsPanel | `InspectorCategory` / `Category`、`InspectorProperty` / `Property` | 分类、属性数据 |
| TabView | `Tab` | TabPage 数据及一个内容 Widget |
| Collapse | `CollapseItem`、`HeaderExtra`、`Content` | 正文与标题附加内容；HeaderExtra 的 start 为必填预留宽度 |
| DockPanel | `Top`、`Bottom`、`Left`、`Right`、`Center` | 停靠区域及一个内容 Widget |
| Splitter | `SplitterPanel` | 配置和一个内容；Rust SplitterPanel 已在 63 项计一次 |
| ApplicationLayerHost | `Content`、`GlobalOverlays` | 根内容与浮层区域；Content 恰好一个 Widget |

内部 [ColorField](../src/widgets/color_picker/fields.rs)、
[RevealButton](../src/widgets/text_input/reveal.rs)、
[InspectorHeader / InspectorPropertyRow](../src/widgets/inspector_composite.rs)
是复合控件的实现细节，不作为公开可选控件计数。

## 分层、扩展与验证

- `eui` 提供上述通用交互、布局与绘制；Widget 输出统一 UiAction。
- [`eui_components`](../../eui_components/README.md) 组合 Workbench、ProjectBrowser、
  ImageViewport、Plot、Console 等应用展示单元。
- [`eui_winit`](../../eui_winit/README.md) 和应用 Host 接入窗口、输入、IME、剪贴板、
  辅助功能、GPU、刷新与外部资源；EUI 不持有平台窗口或 GPU 纹理。
- 应用拥有领域模型、权限、ProjectSession、保存和历史；作品编辑遵守
  [输入、命令与作品权威契约](../../docs/architecture/architecture-contract.md)。
- 自定义标签通过 WidgetFactoryRegistry 注册工厂、Descriptor，按需显式提供绑定、样式和
  布局适配；自定义容器经 WidgetBuildContext 构建子树，不绕开身份、绑定与命令索引。

查用法先读专题，再运行 [Showcase](../../examples/eui/ui_showcase/README.md)。验证按
[仓库矩阵](../../docs/development/build-and-test.md#验证矩阵)与 [EUI 基线](verification.md)
分别记录源码、测试、Native、Web、视觉和性能。维护本表须同时核对公开导出、Widget 实现
和 registry；增加标签或数据条目不能只改一个总数。
