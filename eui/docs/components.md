# EUI 控件用法参考

本页介绍 eui 内部控件的组合用法与稳定语义；完整清单见[中文控件总表](component-catalog.md)，
全部专题见[文档索引](README.md)。此处的组合不等于 eui_components 应用级组件层，
后者见[独立模块](../../eui_components/README.md)。完整字段与类型以 Rust API 和源码为准。

## Typography

`Typography` 提供 Text、Paragraph 和 Title 1–5 三类语义排版，字号与行高采用
Ant Design Typography 的全局 Token：正文 14 px / 1.5714，标题依次为
38、30、24、20、16 px。`type` 支持 default、secondary、success、warning 与 danger，
并支持 disabled、mark、code、keyboard、underline、delete、strong 和 italic。

```xml
<Typography variant="title" level="2">编辑器标题</Typography>
<Typography variant="paragraph" type="secondary">
  Paragraph 会在父容器约束宽度内换行。
</Typography>
<Typography code="true">cargo test -p eui</Typography>
<Typography copyable="true">点击末尾动作复制</Typography>
<Typography editable="true" edit-max-length="80">点击末尾动作编辑</Typography>
<Typography variant="paragraph" ellipsis="true" ellipsis-rows="2"
            expandable="true" collapsible="true" suffix=" [doc]">
  长段落可按行省略，并由末尾动作展开或收起。
</Typography>
```

Rust API 使用 `Typography::text`、`Typography::paragraph` 或
`Typography::title(level, text)`。`TypographyCopyable` 可覆盖复制文本；复制通过
`EventContext` 写入宿主剪贴板并发出 `Completed`。`TypographyEditable` 支持最大长度、文本/
IME preedit、粘贴、Backspace、Enter 提交、Escape 取消与失焦提交；动作分别进入统一
`UiAction` 流。`TypographyEllipsis` 提供 rows、suffix、expandable、collapsible 和自定义展开/
收起文案。EUI 不复制 ReactNode、TooltipProps 或回调对象，而使用稳定数据配置与统一 Action。

strong/italic 通过 `FontRequest` 的真实 weight/style face 选择实现。桌面系统字体自动注册
Regular/Semibold 与 Normal/Italic 组合；WASM 使用应用注册的字体 variant，缺失时按既有
fallback 链回退，不通过重复描边伪造粗体。

Typography 禁用会静默丢弃未确认编辑、IME/preedit 和按下状态，退出焦点资格；
重新启用后，旧指针释放和旧剪贴板回执不能提交。色调、underline/delete/mark 等纯绘制
变化只请求 Paint；字体度量和实际留边改变仍请求 Layout。Badge 相同文字的状态色切换
同样只绘制，Processing 圆环不改变既有布局占位。

## Image 平铺预算

Rust `ImageStyle` 的 Tiled 平铺使用有界整数格子索引，不通过 f32 累加推进。
`Image::MAX_TILED_QUADS` 为 **16,384** 个候选格子；两轴数量及乘积在分配和绘制前校验。
参数必须有限、尺寸和步距必须为正，最终坐标必须能表达正面积。非法、超预算或精度退化时，
本次整幅图片平铺不提交任何图片 quad，背景仍按原独立样式绘制，不留下半幅图片。
正常负 spacing 的重叠、周期 offset、裁剪、透明 tint 与 UV 翻转保持。
接口、降级和回归见[Image 文档](image.md)。

## Menu

`Menu` 用于常驻导航，支持 horizontal、vertical 和 inline 模式。业务层通过稳定
字符串 key 读取选择、展开和点击事件。临时右键菜单使用 `ContextMenu`。

Menu / Dropdown 的 XML 条目使用 MenuItem、SubMenu、MenuGroup 和 MenuDivider 数据节点。
ContextMenu 的 Rust `MenuItem::with_children` 与 XML 嵌套 `MenuItem` 均支持级联；
XML 消费 key、label、disabled、icon-ref，未知字段或子结构明确拒绝。ContextMenu 选择
仍输出稳定 MenuItemId，可通过 key_for 查询业务 key；数据没有标准 ViewModel 值绑定。
Menu 可按 key 更新叶子项 enabled / extra。定位、样式与阶段状态见 [ContextMenu](context-menu.md)。

## Breadcrumb

`Breadcrumb` 是无项目依赖的路径导航控件。宿主提供有序的 `BreadcrumbItem` 数据，
每项包含稳定 `UiSelectionKey`、展示 label 与 enabled 状态。控件发出本体 ID 的
`UiActionKind::Activated`，其 `UiActionValue::Selection` 携带 index 和稳定 key；
宿主使用 key 决定导航目标，路径查询和项目服务仍由应用负责。程序化 `set_items` 静默更新。

```xml
<Breadcrumb id="location" on-activate="navigate" font-size="12">
  <BreadcrumbItem key="root" label="工作区"/>
  <BreadcrumbItem key="documents" label="文档"/>
  <BreadcrumbItem key="current" label="当前目录" enabled="false"/>
</Breadcrumb>
```

`BreadcrumbItem` 是父控件消费的数据条目，不是独立 Widget；key 必须非空且唯一。
`on-activate` 映射到统一命令索引，Action 中的 key 保留导航身份。条目列表需要动态变化时，
使用 Rust `set_items`；当前不提供列表 ViewModel 绑定，也不把路径字符串解析成项目语义。
空列表呈现空导航区；父控件及条目均可禁用。控件无浮层。

每级名称不超过 **18 个字符**时完整显示，超过时保留前 18 个字符并追加 `...`。
按 Unicode 字素簇计数，中英文使用同一阈值，组合字符和 Emoji 不从中间截开。
字号、缩放和可用宽度不改变省略位置；原始 label、导航 key 与无障碍名称保持完整。
布局必须容纳显示文字，`max-item-width` 仅作为首选宽度上限，不得缩短显示名称。
路径整体超出控件范围时沿用裁剪和键盘焦点滚动，不换行、不对短名称追加省略号。

默认样式跟随 Theme；声明式支持 `font-size`、`height`、`spacing`、`padding`、
`min-item-width`、`max-item-width`、`corner-radius`，以及 `text-color`、`muted-color`、
`hover-color`、`pressed-color`、`focus-color`。局部覆盖在主题切换时保持，其余字段继续继承主题。

## Dropdown

`Dropdown` 把命令收纳到临时浮层，支持 click、hover 和 manual 触发。它复用菜单
条目，但与用于选择值的 `Select` 保持不同语义。触发器始终是正常布局流中的唯一边界；
打开后的菜单由 `OverlayManager` 独立负责绘制、命中阻断和关闭，因此不会裁剪、遮挡失序
或推动触发器后的兄弟控件。菜单项激活后由触发器以 `UiActionKind::Activated` 和稳定 key
向上报告。

## Select

`Select` 是精简的单值选择器。每个 `SelectOption` 使用稳定 `value` 和展示 `label`，并可
单独禁用；核心支持搜索、清除、禁用状态和 Scene 浮层，不把多选、标签与虚拟列表塞进
当前契约。声明式 `bind` 读写稳定 value，而不是容易随排序变化的下标。

```xml
<Select bind="build.target" value="web" allow-clear="true" show-search="true">
  <Option value="desktop" label="Desktop"/>
  <Option value="web" label="Web"/>
  <Option value="soon" label="Coming soon" disabled="true"/>
</Select>
```

Rust 调用方可通过 `SelectOption::with_group` 关联稳定分组 key，并用
`Select::set_option_groups` 登记 `SelectGroup` 及其显示顺序。分组默认折叠，组头支持
指针、方向键与 Enter 操作；展开或折叠只影响弹层，保持选值。搜索会展开含匹配项的分组，
清空查询后恢复各组的展开状态。原始选项下标及稳定 value 继续用于选择 Action。
动态分组当前通过 Rust 配置，声明式 `Select` 继续使用平铺的 `Option` 子项。

## AutoComplete

`AutoComplete` 是自由文本输入的扩展，不是必须从列表中选值的 `Select`。应用根据当前文本
提供受控候选项；输入框保留用户键入的任意文本，候选为空时不显示空白弹层。中文 IME 的
预编辑文本由内部 `TextInput` 持有，只有提交后的文字才通过父控件的 `ValueChanged`
Action 交给应用刷新候选。

方向键移动高亮，Enter 默认选择候选，Esc 关闭弹层。`select-on-enter="false"` 可将 Enter
保留为 `Submitted`，供命令输入等组合控件使用。选择完成后输出稳定 value 的
`SelectionChanged`；声明式 `bind` 读写当前自由文本。

```xml
<AutoComplete bind="search.component" placeholder="输入组件名">
  <Option value="TextInput" label="TextInput" secondary="Data Entry"/>
  <Option value="TreeView" label="TreeView" secondary="Data Display"/>
  <Option value="Drawer" label="Drawer" secondary="Feedback"/>
</AutoComplete>
```

## ColorPicker

`ColorPicker` 提供单色与有界线性渐变编辑，包含触发器、二维色板、Hue、可选 Alpha、HEX/RGB/HSB 输入、
清除和分组预设色。单色保留 `Color32` API，完整值使用 `ColorPickerValue`；声明式 `bind`
使用规范化颜色／线性渐变 CSS 文本。弹层由 Scene 在普通内容之后绘制，复用正式输入子控件
及焦点路由。配置、资源预算、兼容边界与独立验收口径见 [ColorPicker 合同](color-picker.md)。

```xml
<ColorPicker bind="theme.accent" value="#3FB2FF" allow-clear="true"
             presets="#3FB2FF,#58D88B,#F2B84B,#EB5D64"/>
```

## Badge

`Badge` 在内容右上角覆盖数字或圆点，也可独立显示状态点。数字默认为 0 时隐藏，支持
`show-zero`、`overflow-count`、medium / small 尺寸、位置偏移和自定义颜色；状态语义为
success、processing、default、error 与 warning。声明式 `bind` 默认把数值写入
`count`，因此可直接与 `InputNumber` 等共享 ViewModel 路径。状态模式不包裹子控件，
数字或圆点模式最多包裹一个子控件。

`BadgeRibbon` 对应缎带变体，必须包裹一个内容控件，支持 `start` / `end` 位置和自定义
颜色；缎带带有越过内容边缘的折角，但不改变被包裹内容的布局尺寸。

## TimePicker

`TimePicker` 是输入框加时分秒浮层面板的单值时间控件，使用 `TimeValue` 保存小时、分钟
和秒。默认格式为 `HH:mm:ss`，支持 `format`、`hour-step`、`minute-step`、`second-step`、
`use-12-hours`、`show-now`、`need-confirm` 和 `allow-clear`。选择完成后从统一 `UiAction`
流返回 `ValueChanged` 或 `Cleared`，时间负载使用 `UiActionValue::Time`；声明式 `bind` 默认
使用 `UiValue::Text`，统一输出完整 `HH:mm:ss`；`format` 只决定显示与输入格式，
不截断绑定中的秒值。空值使用空字符串。完整规则见[TimePicker](time-picker.md)。

```xml
<TimePicker id="start-time" bind="schedule.start" value="09:30:00"
            format="HH:mm:ss" minute-step="5" show-now="true"/>
```

## Message

`Message` 是脱离普通容器裁剪的屏幕级消息宿主，默认在可用视口顶部居中显示。它支持
info、success、warning、error 与 loading，定时自动关闭、悬停暂停、`max-count` 队列、
按 `key` 原位更新、手动 `destroy`，以及 `Opened`、`Clicked`、`Closed` 事件。

```xml
<Message id="messages" duration="3" max-count="5" top="24"/>
```

宿主本身不包含业务状态。Blueprint `PrintString` 等调用方把领域事件转换成
`MessageConfig`，从而复用统一的屏幕反馈表现；自定义打印颜色可通过
`MessageConfig::with_text_color` 保留。

## Collapse

`Collapse` 是容器型复合控件：它管理 Header 的展开状态、手风琴约束、触发区域与动画，
每个 `CollapseItem` 的 Body 则持有一个任意 `WidgetRef`。收起时内容对象仍保留，因此输入值
等内部状态不会丢失；只有展开中或已展开的 Body 才参与布局、渲染和事件遍历。

```xml
<Collapse id="settings" active-keys="general" accordion="false">
  <CollapseItem key="general" label="基础设置" extra="已配置"
                icon-path="M12 2 L22 12 L12 22 L2 12 Z">
    <VBox><Label text="任意子控件内容"/></VBox>
  </CollapseItem>
  <CollapseItem key="advanced" label="高级设置" collapsible="icon">
    <VBox><Label text="只有箭头触发展开"/></VBox>
  </CollapseItem>
</Collapse>
```

`collapsible` 支持 `header`、`icon` 和 `disabled`；`show-arrow` 控制箭头；`size` 支持
small、medium 和 large；`bordered` 与 `ghost` 对应边框和透明样式。状态变化通过
统一 `UiAction` 流返回 `Expanded`/`Collapsed`，`UiActionValue::Expansion` 包含本次 key 和
完整 `active_keys`。标题图标可使用 `icon-path` 与 `icon-view-box` 声明简单 SVG path，
`icon-mode` 支持 `fill` 或 `stroke`。
每个可用标题具有稳定虚拟语义身份，可 Focus/Activate/Expand/Collapse；方向键和
Home/End 移动标题焦点，Enter/Space 操作当前标题，禁用标题被跳过。
点击禁用标题时，当前文本输入保留焦点和草稿。点击展开正文中的输入框或按钮时，焦点遵循该控件自己的规则。

Collapse 和 TreeView 的展开指示器以标题文字的可视中心为基准；展开和收起的箭头使用相同的
光学中心，避免在不同字体、行高或展开状态下显得上下偏移。

## Icon 与图标资源

应用选择图标包并设置资源上下文；EUI 不隐式加载全部内置图标。启用 cell_icons 的 builtin
feature 后可这样注册：

```rust,ignore
let mut registry = cell_icons::IconRegistry::default();
registry.register_pack(cell_icons::builtin::pack()?)?;
let resources = eui::IconResourceContext::shared(registry);
let icon = eui::Icon::from_ref(cell_icons::builtin::actions::SAVE);
let mut scene = eui::UiScene::new(icon);
scene.set_icon_resources(resources);
```

声明式通过 DeclarativeUiResources::with_icons 使用相同上下文。Icon 的 `icon-ref` 与
`icon-size="sm|md|lg|xl"` 对应 16/20/24/32 逻辑像素，也可使用明确 size；两种尺寸配置互斥。
资源引用与旧字符／SVG path 属性互斥。`bind-property="icon-ref"` 支持动态引用；空字符串
清空，非法 key 报绑定错误并保留原值。TreeNode 支持 icon-ref / expanded-icon-ref，
Tab、MenuItem、SubMenu、CollapseItem 支持 icon-ref；这些条目静态属性不等于动态绑定。

自定义 Widget 通过 collect_icon_requests 声明资源，Scene 准备后由 Renderer::draw_icon 绘制。
上下文按来源修订、DPR 与图集身份维护缓存，缺失／失败显示后备图形并提供诊断。
图标包格式、预算和维护见[Cell Icons](../../icons/README.md)。

`Icon` 支持字体符号、图片以及预解析的 `SvgIcon`。声明式界面可直接提供 SVG 的 path
数据，EUI 会在构建阶段解析一次，并在渲染阶段复用生成的几何：

```xml
<Icon svg-path="M4 3 H18 L21 6 V21 H3 V3 Z"
      view-box="0 0 24 24" svg-mode="stroke" stroke-width="1.5"
      size="24" color="#58d88b" background="none"/>
```

这里的“简单 SVG”支持单个 `path d`、`viewBox`、fill/stroke 与线宽，不负责 CSS、滤镜、
文本、外部图片或脚本。复杂 SVG 应在资源管线中预处理。

## Inspector / DetailsPanel

需启用 `eui/inspector` 或 `eui/all-widgets`；默认构建不导出类型或注册标签，见[按需编译](widget-features.md)。

`Inspector` 是编辑器属性控件，`DetailsPanel` 是其 UE 风格别名。属性使用稳定 key，
业务层消费 `InspectorEvent` 后写回自己的领域模型。控件不直接持有编辑器对象。

当前实现是组合控件，不再自行绘制分类和编辑器：

- `Collapse` 负责分类、展开动画与 active keys；
- `Typography` 负责标题、说明、属性名和只读值；
- `TextInput`、`InputNumber`、`Switch`、`Select` 分别编辑对应属性类型；
- `ScrollView` 提供稳定视口与滚动条；
- `Button` 提供收藏和恢复默认值操作；
- `SegmentedControl` 与 `Checkbox` 提供全部/已修改/收藏、高级属性和锁定选择过滤。

`InspectorProperty` 可声明说明、默认值、收藏、高级标记和 enabled/edit-condition 结果。
默认值存在时，属性行会计算 modified 状态并允许恢复；搜索匹配稳定 key、显示名和说明。
`set_locked(true)` 后外部选择变化不会替换当前分类，但属性仍可编辑，符合 Details Panel
锁定当前对象的语义。面板较窄时，高级和锁定换到第二行；表头的布局及命中范围包含两行。

`set_property_value` 按稳定 key 静默更新，未知 key、值类型不匹配或等价的值返回 `false`；
切换编辑器类型应重新提供分类定义。Choice 更新有序选项和选中下标：越界下标取末项，空列表
以 `0` 表示无选择。类型不匹配的默认值不会用于重置或“已修改”。程序与用户编辑都能更新
“已修改”的可见行集合；筛选变化只挂载或移除受影响的行，仍可见的行保留原控件与输入状态。

```rust
let property = InspectorProperty::new(
    "node.enabled",
    "启用",
    InspectorValue::Boolean(false),
)
.with_description("禁用后编译器会跳过该节点")
.with_default(InspectorValue::Boolean(true))
.with_favorite(true);
```

Scene 中的 Inspector 让真实子 Widget 参与焦点、IME、Overlay 和 Semantics；自绘画布宿主可
继续调用 `update_interaction`、`render` 和 `render_overlay`，两条入口共享同一组子控件状态。
结构参考 Epic 官方的
[Blueprint Editor Details Panel](https://dev.epicgames.com/documentation/en-us/unreal-engine/details-panel-in-the-blueprints-visual-scriting-editor-for-unreal-engine)、
[Level Editor Details Panel](https://dev.epicgames.com/documentation/en-us/unreal-engine/level-editor-details-panel-in-unreal-engine)
和 [Details Panel Customizations](https://dev.epicgames.com/documentation/en-us/unreal-engine/details-panel-customizations-in-unreal-engine)。

## ListView

`ListView` 用于稳定顺序的单选列表。每个 `ListItem` 提供稳定 key、主文字、可选辅助文字和
disabled 状态；声明式节点通过 `selected="key"` 设置初始选择，选择变化从统一 `UiAction`
流返回 `SelectionChanged` 与稳定 selection key。
根 `disabled` 进入统一输入、焦点与语义门禁。方向键和 Home/End 只移动可用条目的
键盘焦点，Enter/Space 才确认选择并产生 `Activated`；程序 `set_selected` 保持静默。
条目语义与物理输入使用同一可用性策略。

## TreeView

`TreeView` 用于层级数据。节点内容按 8 px 缩进，但 hover、selection 与命中区域覆盖完整行；
有子节点的行使用向右/向下 Chevron 表示折叠/展开，普通叶子节点保留类型图标。展开分支的竖线与其 Chevron 中心对齐，从第一个子行延续到最后一个可见后代。
静止时只显示选中项所在分支的竖线。选中已展开的容器时显示该容器的子树线，选中叶项或收起的容器时显示父分支线。
指针进入树后，其余展开分支的竖线以较淡的颜色显示。同级名称默认左对齐。
编辑器的树使用 `TreeViewStyle::compact_from_theme` 或声明式 `compact="true"`，用一个 16 px 槽显示分支箭头或叶项图标，槽与名称之间留 4 px。
需要同时区分分支类型时，可用 `TreeNode::with_icon_beside_toggle` 在该行箭头与名称之间增加一个图标槽。点击图标选中该行，点击箭头展开或折叠。叶项仍只占一格。
竖线位于分支箭头中心左侧 2.5 px，根分支省略竖线。行高为 22 px，名称字号为 13 px。
节点支持调用方稳定 `key`、前置 Glyph/SVG 图标、右对齐
辅助文字、Badge 和 Tooltip；`TreeViewState` 按 key 保存选择与展开状态。指针选择不显示 Focus
外环，只有 Tab 导航显示。

键盘 Up/Down/Home/End 移动选择，Left/Right 折叠、展开或进入父子节点，Enter/Space 输出
`Activated`。次键点击先选择目标，再输出 `ContextRequested`；应用负责打开菜单，TreeView 不
拥有文件或业务命令。选择和 Action 在节点声明 key 时使用 `UiSelectionKey::Text`，否则回退到
运行时 UUID。
`TreeNode::with_row_action` 在行末添加图标按钮。指针在同一按钮上按下并释放，或辅助技术激活该按钮时，树发出携带行 key 的 `Custom` 动作，并保留行选择。
TreeNode 的 `enabled` 仅限制该项，展开后的启用子项仍可通过指针、键盘和辅助技术操作；
真实控件 owner 或结构祖先禁用仍统一阻断输入。

## TreeGrid

`TreeGridRow::with_icon` 在首列文本前显示图标。`with_hover_action(key, icon)` 在悬停行的首列右侧显示操作按钮。
在同一按钮按下并松开后，`Activated` 的 `Item` 携带行 ID 和操作键。按钮不触发行选择、折叠或拖动。

通过 `UiScene::with_widget_mut` 调用 `set_inline_editor(Some(row_id), Some(child))` 可在指定行挂载
真实编辑控件；传入空行 ID 则在表头下预留新增行。正文不插入临时数据，不改变选择、行 ID 和
展开状态。编辑中表格暂停虚拟行导航，长内容由子控件内部滚动。Esc 或点击表格其它行发出
`EditCancelled`。草稿与确认属于宿主；退出时调用 `set_inline_editor(None, None)`。

`TreeGrid` 为有界视口中的树形表格。调用方提供列标题和宽度，以及带稳定 ID 的行和父 ID。
第一列绘制层级缩进及展开箭头；其它列按各自边界裁剪。行数据由一棵保留式 Widget 绘制，
表头固定在正文上方，滚动时只访问与可见裁剪相交的数据行。宿主可用 `set_columns`
针对较窄的容器调整列宽，保留当前行与交互状态。

`set_rows` 在校验身份和父子关系之后替换数据。调用方可用相同的 ID 保留现有展开与选择。
`with_children(true)` 可提前标记尚未收到子项的分支，宿主可在收到 `Expanded` 后加载
下一批数据。点击或键盘操作通过标准 `UiAction` 发出，并携带行 ID。应用可以据此查询
数据、切换面板或打开菜单。

通过 `set_row_drag_handler` 注册 `TreeGridRowDragHandler` 即可按行启用拖放。
`drag_label` 返回预览文本的行可以拖动，返回 `None` 的行保留普通点击行为。
超过拖动阈值后浮层跟随指针，松手时 `drop_row` 收到行 ID、释放位置和当时的修饰键。
展开箭头和滚动条不触发行拖动，取消时不发送释放回调。

视口内的行通过 EUI 的 Tree / TreeItem 语义提供列名、值、选中与展开状态，
以包含控件身份的稳定行 ID 路由辅助动作。

实际窗口示例见 [TreeGrid 验收](../../examples/eui/widgets/README.md#treegrid-窄界面验收)。

## TabView 页面宿主模式

`TabView` 的 `Tab` 可声明稳定 `key`，通过 `selected-key` 选择页面。设置
`tab-bar="hidden"` 后，页签栏不再绘制或参与命中，当前页面填满内容区域；这适合由
Activity Bar、Navigation Rail 或业务路由驱动的保状态页面容器。没有 `key` 的旧用法仍保留
随机 `TabId`，Selection Action 在存在 key 时输出 `UiSelectionKey::Text`。
页签使用手动激活：方向键与 Home/End 移动焦点并跳过禁用页，Enter/Space 确认。
`Tab disabled="true"` 只限制用户激活该页签，不隐式禁用已显示的内容；宿主仍可用
`set_active` / `set_active_key` 静默投影已有活动页。`TabView disabled="true"` 则禁用整个容器。

ListView/TabView 的 Descriptor 分别登记真实动作；ListView 为 Highlighted、
SelectionChanged、Activated，TabView 为 SelectionChanged、CloseRequested。
不登记不存在的标准值绑定；Menu 的静态模式/选择配置及 TreeNode 子数据各有自己的工厂，
不再复用 `items/selected/mode/disabled/bind` 伪通用属性集合。

`TabPage` 还提供 Pinned/Preview 标记：Pinned 页签隐藏关闭入口并由上层容器固定在左侧；
Preview 用于“每组一个”的临时打开策略。`take_page` / `insert_page` 会保留 TabId、key、标题、
标记和 Widget 内容，供 `eui_components::WorkbenchViewGrid` 在 Group 之间移动页面，而不重建
业务 Widget。

```xml
<TabView tab-bar="hidden" selected-key="explorer">
  <Tab key="explorer" title="Explorer"><Panel/></Tab>
  <Tab key="search" title="Search"><Panel/></Tab>
</TabView>
```

## Frame 与 FrameContainer

`Frame` 是视觉和边距值对象，`FrameContainer` 负责用它包裹一个子 Widget。受限尺寸下，
outer、widget、fill 和 content 四层矩形会逐层安全收缩；Margin 超过可用空间时对应轴折叠为
零尺寸，不产生反向矩形。运行时修改优先使用 `set_fill`、`set_stroke`、`set_rounding`、
`set_shadow` 和 Margin setter：颜色、圆角和阴影只请求 Paint，Margin 或 stroke width 变化
才请求 Layout。兼容的 `frame_mut` 仍保守请求 Layout。

`FrameContainer::themed(FrameRole, content)` 支持 none、group、window、canvas、surface 和
elevated 主题角色；运行时切换 Theme 时会重新解析角色，同时保留显式 setter/CSS override。
声明式 Frame 支持 `frame-role`、1/2/4 值 padding、`outer-margin`、shadow color/offset/blur/
spread 和 `clip-content`。四值 Margin 使用 `top right bottom left` 顺序。当前 clip 是矩形
fill rect 裁剪，不承诺圆角 stencil 裁剪。

复杂美术皮肤使用 `FrameBrush::NineSlice`，普通卡片仍使用默认 analytic solid brush。
`NineSlice` 位于公共 image 层，`ImageNineSlice` 保留为兼容别名。九宫格使用共享 4×4 网格：
固定 16 个顶点、最多 54 个索引和一个 primitive range；声明式应用通过
`WidgetFactoryRegistry::set_image_resource` 注册与共享 image atlas 对应的命名资源，再使用
`background-image`、`nine-slice`、`image-tint` 和 `fill-center`。

SDF atlas 条目通过 `UiTextureAtlas::insert_sdf_rgba8` 保存 distance range；声明式资源也可
提供 `sdf_distance_range`。存在有效 range 时，Frame 使用 `SdfNineSlice` shader mode，
从纹理 alpha 解码有符号距离，并以 `fwidth` 生成屏幕空间 AA。`sdf-fill`、
`sdf-stroke-color/width` 和 `sdf-glow-color/width` 分别生成可选 grid pass。该路径面向复杂
单色皮肤；普通 Frame 仍优先使用无纹理 analytic SDF。

## Retainer

需启用 `eui/retainer` 或 `eui/all-widgets`；只裁剪此包装控件，不关闭 Scene 的通用缓存，见[按需编译](widget-features.md)。

`Retainer`（Rust 类型为 `RetainerPanel`）缓存一个复杂子树生成的 UI mesh。声明式节点
必须包含且仅包含一个子控件；默认仅在自身或内容变脏时刷新，`clip-content` 控制是否
把内容裁剪到 Retainer 边界。它适合不随外围状态一起变化的预览或静态面板。
有界语义观察和受保护的输入分发直接访问当前子控件。即使复用网格，观察仍按一个
子槽计入扫描预算，并根据 `clip-content` 继承与绘制相同的裁剪范围。

## DockPanel splitter

`DockPanel` 将 splitter 的静态线宽、激活高亮和命中宽度分开：`splitter-size` 控制静态
分隔线，`splitter-highlight-size` 控制 hover/active 时以原边界为中心覆盖的 sash 宽度，
`splitter-hit-extend` 只向中心内容区扩展透明拖拽区域，不侵入相邻面板的滚动条与内容。
默认值对应 VS Code 的 4 px 静态 sash 槽、同宽蓝色激活态和中间三个分离的圆点手柄；
hover 与 active 颜色分别由对应 splitter 属性控制。

`Panel` 与 `ScrollView` 默认为实际溢出的滚动轴预留轨道空间，竖条不覆盖行尾控件，横条不覆盖末行。
无溢出时不保留空槽；出现一条滚动条后，内容按缩小的 viewport 重新测量，必要时再出现另一轴。
默认滑块在常态、悬停、拖动时的不透明度依次约为 38%、56%、69%。
布局、裁剪、命中与滚动范围使用同一内容 viewport。轨道只在指针进入容器或正在拖拽时显示，
但悬停显隐不反复增减预留空间。确实需要覆盖效果的 Rust 调用方可显式设置
`style.scrollbar.overlay = true`；常规属性面板使用默认非覆盖行为。

## Modal、Popover 与 Popconfirm

这些控件通过 overlay 显示，不要求布局容器识别具体控件类型。应用应根据控件事件
决定业务动作，不在控件内部执行外部写入。案例页应以按钮或目标控件触发显示，避免把
浮层长期作为普通布局内容展示；浮层打开时，场景会阻止指针和低层文字穿透。

## Drawer

`Drawer` 是从应用视口边缘滑入的单子树容器，默认从右侧打开，默认尺寸为 378 px；
`Drawer::LARGE_SIZE` 为 736 px，也可设置任意正数尺寸。`DrawerPlacement` 支持 left、right、
top 与 bottom。它以 Modal 层 Portal 绘制，不参与父容器的普通布局，也不会推动或缩放底层
控件。

```xml
<Drawer id="details" title="Component details" placement="right"
        size="default" open="false" mask="true"
        mask-closable="true" keyboard="true" closable="true">
  <VBox>
    <TextInput placeholder="Name"/>
    <Button text="Save"/>
  </VBox>
</Drawer>
```

遮罩、Esc 和标题栏关闭按钮统一发出 `UiActionKind::Closed`，关闭来源保存在
`UiActionValue::OpenSource`。打开期间 Scene 建立焦点作用域，Tab 导航不会越过 Drawer；
退出动效结束后恢复之前的焦点。`mask="false"` 时仅面板自身阻断指针，底层其余区域可继续
命中。

进入与退出只在状态边界执行一次布局；中间动画帧复用已安排的内容矩形，通过 Portal
平移面板网格，不重复 measure/arrange 子树。应用在处理上一帧 Action 后调用
`set_open` 时，宿主会重新检查 Scene 的待处理动画目标，保证 dirty-frame 模式不会在首个
过渡帧前休眠。

当前稳定范围包括四方向、默认 / large / 自定义尺寸、遮罩、Esc、关闭按钮、任意内容、
焦点作用域和可逆进入 / 退出动效。多级 push、拖拽 resize、loading 骨架以及完整 CSS
semantic region 定制尚未进入本阶段公共契约，后续可在不改变现有 Drawer 内容与 Overlay
语义的前提下扩展。

## 验证入口

新增或修改控件时同时更新 `examples/eui/widgets` 中的可视验证页面，并运行：

```bash
cargo test --locked -p eui
cargo run --locked -p widgets
```

## MathFormula

`MathFormula` 是只读 LaTeX 数学子集控件。支持上下标、分式、平方根、常用符号、
伸展定界符、两列 aligned/cases；支持表与限制见 [设计](math-formula-design.md)。

```rust,ignore
let mut formula = eui::MathFormula::new(r"x=\frac{-b\pm\sqrt{b^2-4ac}}{2a}");
formula.set_math_style(eui::MathStyle::Display);
let mut style = formula.style().clone();
style.font_size = 24.0;
formula.set_style(style)?;
```

`text()` 返回额度内源码，超长输入为 None；`diagnostic()`、`status()` 和
`formula_metrics()` 分别查询错误、当前准备状态及实际尺寸/基线。源码只接受数学内容，
不带外层美元符。`set_text` 静默更新，不产生作品 Action。

控件遵守 Slot，长公式在自身区域裁剪；用父 ScrollView 查看完整内容。不自动缩小字号、
折行或混入中文段落。空公式零尺寸，错误显示有界占位；字形资源错误沿宿主整帧失败协议。
根字号 8–128 逻辑像素，颜色改变仅 Paint，内容和字体改变 Layout。默认使用共享的衬线数学字体，Latin/小写Greek变量为斜体、数字和符号为直立；
显式font-family可覆盖，完整TeX排版不在支持范围。
视觉规则及证据见 [数学公式视觉优化](math-formula-visual-tuning.md)。

MathStyle::Text 是紧凑数学样式，不表示已有行内富文本。公式内部不可编辑；
UI Editor 的外部多行源码面板通过 Draft 和现有 Project Command 确认修改。

声明式标签和单向文本绑定：

```xml
<MathFormula text="x=-\frac{b}{2a}" math-style="display" font-size="24"/>
<MathFormula bind="lesson.formula" bind-property="text"/>
```

`math-style=text|display`、`semantics-label` 是属性；`color`、`font-size`、`font-family`
和 `formula-align=start|center|end` 支持声明式样式。数学源码用已有 text 字段存储。
静态非法源码会拒绝构建；运行绑定非法值显示错误，修正后恢复。
XML中的小于号和与号应转义为 `&lt;`、`&amp;`；当前不接受CDATA作为源码传入方式。
