# eui_components

`eui_components` 是建立在 [`eui`](../eui/README.md) 之上的应用级组合控件库。它把
多个基础 Widget 组合成可由 `app/*` 和 `arena/*` 直接使用的稳定界面单元，同时避免
把 Cell 产品结构和开发工具语义放入底层 `eui`。

## Plot 实施设计

- [通用 Plot Widget、函数采样与 Blueprint 接入](../docs/architecture/blueprint-plot-design.md)：
  独立点列/函数绘图、缩放平移与可选蓝图适配已实现；教案及本轮验收见[实施记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/plot-implementation-progress.md)。
  首个产品案例为[二次函数互动教案](../design/products/cell-parabola-lesson/README.md)。

## 当前组件

- [`VariableInspector`](src/variable_inspector/mod.rs)：独立的只读变量查看器，组合
  `eui::TreeGrid`、搜索、变化筛选和暂停状态。接受宿主授权后提供的展示模型，按现场
  身份请求延迟展开或续页。`set_context_with_type_markers` 和 `apply_page_with_type_markers`
  可按行 ID 附带类型色标。过期或被拒绝的页面不会改变当前色标。接入契约见[蓝图变量查看器](../design/products/cell-blueprint/screens/variable-inspector-v1.md)。

- `Plot`：独立点列/标量函数绘图，分段采样、网格/轴、缩放平移、锁轴、等比例与可选受控视图；
  [使用说明](docs/plot.md)，不依赖蓝图或项目服务。

- [`InspectorPanel` 与 `InspectorRow`](src/inspector.rs) 为属性面板提供按行键挂载的字段组。`inspector_panel_xml!` 将领域分组放入原生 Tab 和纵向 ScrollView。声明式 `<InspectorRow>` 接受标签和一个编辑器，默认行高为 32 个逻辑像素。双列行可通过 `label-width` 设置标签列宽，默认 74 个逻辑像素。设置 `stacked="true"` 可将标签放在编辑器上方，并让编辑器占满行宽。标签可用 `Tooltip` 包裹，字段仍保留原有的无障碍名称。分组内重排保留原控件，值更新通过已挂载行的元数据定位编辑器。字段依赖和比较由前端的[行级投影控制器](../frontend/shared/src/inspector.rs)处理。

  `inspector_styles!` 提供属性页标题、分组头、字段标签和常用编辑器的共用外观。单独构建的动态行也使用这套样式。分组头默认高 30，次级组头高 28，字段标签字号 12，尺寸单位为逻辑像素。

  各领域使用原生 `Collapse` 的默认尺寸等级。标题常态使用 `color.field`。悬停一级标题使用 `color.elevated`，悬停次级标题使用 `color.surface`，移开后恢复常态。展开与收起共用这组颜色。展开后的正文透明，沿用属性面板底色。

  当左列为 `Label` 时，原生数字、文本、选择、颜色、复选字段可从左列取得可访问名称；运行时改标签也更新同一输入节点，不改变焦点。复选框自身的非空文字优先。单子项的 SizeBox/HBox/VBox 不截断关系；在行内直接使用 `AxisTripleField` 时，三个编辑器分别读为「字段 X/Y/Z」。自定义复合控件保留自己的命名，不用同一名称覆盖内部按钮。已有有界语义支持的控件计入完整 UTF-8 名称预算；命名不为不支持有界观察的控件开放新入口。

- `AxisTripleField`：声明式 XYZ 组合输入；`labels="inside"` 把彩色轴标识放入
  三个等宽 InputNumber，随父容器拉伸。默认仍在输入外显示标签。

- `ImageViewport`：共享一个外部图像 ID 的可聚焦视口，输出左/右键拖拽、滚轮、点击和取消意图；
  4 逻辑像素拖拽阈值、越界捕获与释放由控件处理。相机、GPU 和领域编辑由宿主组合；
  `set_theme_background` 可为透明图像指定随主题变化的底色，默认透明。换色只请求重绘，外部图像身份和交互范围保持不变。
  声明式 `ImageViewport` 每次构建生成临时图像 ID，不能将 GPU 身份存入布局文档。
  `set_emit_gestures(true)` 可附加输出 `ImageViewportGestureAction`：无按压 Move 输出 Hover，
  Down 立即 Begin，Move 输出 Update，匹配按钮 Up 输出含最终坐标的 End；Escape、失焦、
  指针取消或非法坐标输出 Cancel。位置均为相对视口左上角的逻辑绝对坐标，捕获时允许越界。
  设置默认关闭，当前按压保留开始时的开关；旧 Action 和 4 px 阈值不变，宿主负责仲裁。
  `set_blender_navigation(true)` 启用 3D 视口的中键环绕、Shift 中键平移、Ctrl 中键缩放及普通滚轮缩放。
  macOS 精确滚动解释为双指环绕，可按 Shift 平移或按 Ctrl／Command 缩放。焦点在视口时，
  Home 查看全部，小键盘聚焦选中、切换六个标准视角和投影，反引号打开同一组操作的中文菜单。
  视口只发出导航意图，宿主决定对象边界、相机和投影。`set_emit_transform_keys(true)` 只追加暂态变换意图。
  `set_image_aspect_ratio(Some(ratio))` 可将固定尺寸图像居中等比显示，只有 Paint 失效，
  不改视口布局或输入坐标；比例需有限且为正。默认 None 保留填满视口的原行为。
- `ViewNavigation`：由宿主提供屏幕基向量、选中轴和投影模式，绘制六轴方向导航与投影按钮；
  六个原生 Button 保留键盘/辅助功能，按深度绘制与命中，控件不依赖 render 或持有相机。
  宿主可将再次点击当前方向解释为反向；模型更新可能改变子树次序，需失效 Scene 索引。
- `LogView`：虚拟化日志、类型样式、过滤、进度、跨行选择与复制文本提取；
- `CommandInput`：基于 EUI `AutoComplete` 的命令输入，提供应用受控候选、Tab 接受补全和
  有界本地历史导航；不拥有命令注册表或执行服务。它作为 AutoComplete 的透明包装，
  对 Scene 只注册一个外层 ID，子节点从内部文本编辑器开始，避免重复路由；
  历史浏览保留进入前的输入草稿，Down 退出后恢复；缩小历史上限会同步调整游标，
  当前历史项被淘汰时移到最早保留项，不越界或丢失草稿。
- `StatOverlay`：FPS、CPU 帧耗时和 EUI Draw Call/Mesh 快照展示；
- `ConsoleDrawer`：从状态栏向上展开的 Console portal，包含日志搜索、虚拟化输出和命令
  输入；只接收展示模型，不执行命令；
- `EditorWorkspaceShell`：菜单/工具栏、三栏工作区、页签、状态栏、附件、浮层和 Modal
  的应用工作区外壳。
- `Workbench`：VS Code 风格、与业务无关的完整工作台布局；包含可换侧的 Primary Side Bar、
  对侧 Secondary Side Bar、Bottom/Left/Right Panel、弹性 Editor Area、标题栏布局控制、
  可拖动分割线和可序列化布局状态。它与 `EditorWorkspaceShell` 是两个独立组件。
  `set_editor_maximized` 仅临时投影编辑区域，保留真实 Widget、标题栏和原布局快照；
  与运行独占表面、底部面板最大化分开。
- `WorkbenchViewGrid`：编辑区 View/Group 管理器；使用可嵌套 Split Tree，支持组内排序、
  跨组移动、拖到四边创建 Group、Drop Zone、Group sash、锁定和布局快照恢复。
  `set_transient_maximized_group` 临时隐藏兄弟组，不改持久分栏树或快照中的最大化状态。
- `ActivityBar`：VS Code 风格的 48 px 工作区导航栏，包含 Primary/Global 分组、SVG/Glyph
  图标、Badge、Tooltip、键盘导航、Overflow、右键固定/隐藏和状态快照；
- `ProjectBrowser`：Unity 风格的两列表现组件；组合可独立显隐的 Source Tree 与 Asset View，提供
  CurrentLocation、通用 EUI `Breadcrumb` 面包屑、前进/后退/向上、Tiles/List、选择和纯语义 Action，不依赖项目服务或
  存储；面包屑按稳定 source/entry key 输出导航，路径祖先计算与历史仍归 Browser；Tiles/List 按可见范围绘制，Tile 尺寸由样式配置，没有搜索或运行时缩放。
  重命名直接替换发起操作的树行、列表行或缩略图名称，Enter 提交、Escape/失焦取消；输入框跟随滚动，离开可见名称区域时取消。
  长名称单行省略显示，编辑保留全文。两栏之间的 6 px 分隔区可拖动，空间充足时 Source Tree 最小 120 px、Asset View 最小 160 px；到边界停止。
  拖动释放后保存宽度到浏览器视图状态，Escape/取消恢复原宽度；当前可选宽度未指定时使用样式默认宽度。
  Tiles/List 的 Image 与 Texture 条目支持宿主提供的共享 RGBA 缩略图，等比例显示、透明棋盘格与视口裁剪；
  未加载或失效时保留类型图标。`visible_asset_entries` 仅返回 Asset View 可见范围和一行预取条目，
  隐藏时为空；宿主用 `set_image_thumbnail` 安装图片，并用 `retain_image_thumbnails` 同步当前缓存快照、
  清理过期 Arc。读取授权、项目/资源/版本身份及缓存预算由宿主负责，组件不读取项目字节。
  右键“创建”子菜单提供蓝图、UI、场景和预构建的纯语义请求；目录作为创建目标，资源使用其父目录，
  Asset View 空白处使用当前目录。只读来源禁用创建，执行前重新验证来源与目录；资源正文由宿主的正式项目命令创建。
- `ProjectExplorer`：独立项目树组件，与 Project Browser 共用项目展示模型；它不能在应用中
  与 Project Browser 并列成为第二份项目状态所有者；
  资源拖拽只由真实树行目标启动，覆盖在树行上的滚动条保持 ScrollView 捕获，不建立资源拖拽候选。
  宿主可配置有界外部投放区域与允许资源 key，释放时重新命中并输出 `DropOnTarget`；
  坐标为 Scene 全局逻辑像素，实际写入仍由应用重新验证和执行。模型刷新清除外部区域配置。
- `SideBarHost`：由稳定 key 驱动的可折叠页面宿主，默认隐藏 `TabView` 并保留页面状态；
  `Workbench` 会显式启用紧凑单行页签。
- `AnchorPresetPickerWidget`：受控的当前预设图标与名称，弹出三列四行的九点／拉伸预设；
  鼠标与方向键共用网格，弹窗可越过属性行和滚动容器裁剪。只发出预设选择，
  真实锚点值、版本校验和命令提交由编辑器负责。

`FloatingToolPanel` 提供把手、方向、四角偏好、拖动暂态及单次提交/取消动作；方向改变把手位置，
内容横排/竖排由宿主决定。`ViewportTools` 组合内容和独立工具层，保留内容 WidgetId，
自动同步视口基准与 Anchor Slot。两者都是普通子树，不替代全局 OverlayManager。
`EditToolbarButton` 是声明式的原有紧凑图标按钮，接收 `text`、`icon-ref` 和
`on-click`；它复用 `edit_toolbar_button` 样式，不拥有领域命令或项目状态。
`add_anchored_tool` / `set_tool_slot` 可在同一 AnchorPanel 增加和调整多个固定工具区；
原主工具条的拖动、ID 与偏好合同不变。工具区阻断输入，透明空白保持内容交互。
组件不持久化偏好或操作相机；宿主只消费提交动作保存用户状态。声明式组合使用
`<ViewportTools><Content>…</Content><Tools>…</Tools></ViewportTools>`。

## 边界

`eui_components` 负责：

- 可复用的复合布局、视觉结构和交互状态；
- 与具体领域对象解耦的 ViewModel，例如 `LogEntry` 和 `StatSnapshot`；
- 对外暴露稳定 Widget ID、属性、样式和事件所需的组件接口。

`eui_components` 不负责：

- `ControlService`、权限判定、命令执行、持久化 Console 历史或领域对象所有权；
- winit 事件循环、系统剪贴板、窗口生命周期、GPU surface 或帧提交；
- 持久化、网络、认证以及 `app/*` 的组合根职责。

`ConsoleDrawer` 直接组合 EUI 正式 `Drawer` 的 Bottom placement：进入边界只布局一次，
动画阶段复用 Portal mesh 平移，并通过 viewport bottom inset 保留 22 px 状态栏。它不显示
遮罩，指针只在抽屉矩形内被阻断。命令栏使用 `CommandInput`，应用通过
`set_command_suggestions` 更新候选，并可通过 `accept_command_completion` 接受当前补全。
Tab 补全由有焦点的 CommandInput 在候选展开时处理，并保留输入焦点；无可接受候选时
Tab 正常前移，Shift+Tab 正常后移。应用不应注册永久消费 Tab 的全局补全快捷键，
否则控制台关闭时也会阻断其他控件的键盘导航。
应用负责把
`cell_console::ConsoleLine` 转换成 `LogEntry`，并在打开时把焦点交给命令输入框。

`StatOverlay` 激活后使用 `PassThrough` Portal，不参与指针阻断；高频统计刷新只更新浮层
mesh，保留基础场景 checkpoint。
全部统计组关闭后只保留最新快照，数据更新不产生可见 Paint；重新打开显示最新数据。
通过 `style_mut` 修改首选宽度需要 Layout；颜色、面板间距及统计数据变化保持 Paint，
同宽度赋值不升级布局。宽度的布局债仅由实际 layout 消费，不能由 mark_clean 提前清除。

依赖方向固定为：

```text
app/* 或 arena/* -> eui_components -> eui
```

箭头表示编译期依赖方向。本 crate 不依赖 `app/*`、`arena/*`、`cell_console` 或
`eui_winit`。应用通过适配器把领域数据转换为组件 ViewModel，并消费组件输出。

完整分层见 [UI 分层与组合控件边界](../docs/architecture/ui-layering.md)。

## Activity Bar 与 Side Bar

侧栏折叠子视图或隐藏容器后，正文退出活动帧、浮层与焦点路径，原控件 ID 和内容仍保留；
重新显示恢复当前内容。工具条及浮动工具面板区分自身几何变化与子控件 Paint，
滚动和纯绘制变化不升级成窗口布局。同值宽度、锚点和展开状态先只读比较再修改。
`AlignmentStripWidget` 与 `AnchorPresetPickerWidget` 的受控值和交互反馈只更新 Paint，
固定外部尺寸由父布局管理。Activity Bar 相同标题与图标源不重复失效；
`EditorWorkspaceShell` 状态文字、分隔线 hover 只更新 Paint，实际栏宽和结构变化才布局。
标题栏、状态栏的同值样式不重复失效，颜色只 Paint，标题栏槽位尺寸变化仍布局。

`ActivityBar` 只维护工作区入口状态，不拥有业务服务或持久化。应用消费
`SelectionChanged`、`Expanded`、`Collapsed` 和 `ViewChanged`，或将它与
`EditorWorkspaceShell + SideBarHost` 组合。再次点击 active 项会折叠 Side Bar；空间不足时
active 项优先保留，其余入口进入 Overflow。工作区组合保留 4 px VS Code 风格 splitter，
可拖动调整 Side Bar 宽度并输出 `Resized` Action。

Primary Activity 入口支持按下拖动重排：越过 6 px 阈值后图标和标题跟随指针，目标插入位置
显示 Accent 标记，释放只产生 `Moved`，不会误触发页面切换。Activity Bar 在 Pointer Down
即捕获完整指针流，因此经过 Workbench splitter 时 splitter 不会收到 Down/Move。
Workbench 不会在 Pointer Up 抢走 Activity Bar 内部的排序事件；只有拖出 Primary、进入
Secondary 或 Panel 的有效外部落点时，才接管并执行跨区域移动。

声明式 `width`、`item-height` 和 `icon-size` 通过 `ActivityBarStylePatch` 覆盖，不再调用
`style_mut` 接管整份样式；因此只调整尺寸后仍会随 Workbench 的 Light/Dark Theme 更新颜色。

```rust
use eui_components::{ActivityBar, ActivityIcon, ActivityItem};

let mut activity = ActivityBar::new();
activity.add_item(ActivityItem::new(
    "project",
    "Project",
    ActivityIcon::glyph("P"),
));
activity.set_active_key(Some("project"));

let state = activity.state();       // 由 app/* 序列化和保存
activity.restore_state(&state);     // 恢复顺序、固定、隐藏和 active 状态
```

状态 I/O 仍属于应用层；`eui_components` 不依赖 `cell_storage`。

`SideBarPage` 同时携带稳定 key、标题、可选 SVG 图标和完整 Widget 内容。Workbench 中的
Primary `SideBarHost` 使用单标题模式，并由 Activity Bar 显示页面图标；Secondary
`SideBarHost` 与 Bottom/Left/Right Panel 使用 35 px 紧凑单行文字 Tab。页面可在 Primary、
Secondary 和 Panel 三个 Host 之间任意移动，自动切换 Activity 图标、单标题或文字 Tab 表现，
不复制或重建内容。Secondary/Panel Tab 越过 6 px 阈值后显示跟随指针的 View 图标/标题浮层，
可投放区域使用 Accent 覆盖和边框反馈；Primary 页面则可直接拖动对应 Activity 图标到
Secondary 或 Panel。
这三个 `SideBarHost` 共同组成 Tool View 拖放域。Editor Area 的文档/View Group 属于独立的
Editor View 拖放域，只能在 Editor Area 内重排、拆分或请求浮动窗口，不能落入 Primary、Secondary
或 Panel。应用需要给三个 Tool View Slot 都提供 `SideBarHost`；空的 Bottom Panel 也必须保留空
Host，不能用普通 `VBox` 代替，否则该区域没有可注册的 View 落点。
落到 Activity Bar 或文字 Tab 左右半区时，页面作为独立 View Container 插入到准确顺序；落到
Primary/Secondary 当前页面内容的上半区或下半区时，页面内容会并入目标 Container，成为纵向排列
的 View。Panel 位于 Bottom 时，内容落点改为左半区或右半区，合并后的 View 横向排列并使用竖向
sash；Panel 移到 Left/Right 时恢复上/下落点和纵向排列。合并后只保留目标 Container 对应的
Activity 图标。这些落点共享同一套拖拽优先级与预览层。
同一 Container 内有多个 View 时，每个 View 使用紧凑标题栏和展开箭头：点击标题折叠/展开，
拖动相邻 View 之间的水平 sash 调整高度比例，按住标题越过拖拽阈值则把单个 View 再次拖出。
拖出的 View 可在 Activity Bar/Tab Bar 重新成为独立 Container，也可投放到其它 Container 的
上半区或下半区。拖拽开始后标题点击和内部 sash 会被统一取消，避免一次指针流产生两种行为。
Container 的稳定 key 不随子 View 顺序变化；外层文字 Tab、Primary 单标题以及 Activity Item 的
label/icon 始终镜像 Stack 最上方 View。顶部 View 插入、移出或重排后，这些显示信息在同一次
操作中同步更新，因此后续点击和拖拽仍通过稳定 Container key 路由，不会出现显示与数据错位。
一旦存在 Tab 拖拽候选，Workbench 会在 Capture/Target 阶段优先消费后续 Move；即使指针进入
side bar、panel 或 editor splitter 热区，也不会并发启动 resize、选择或其它按压交互。
拖拽开始时会统一清除残留的 splitter/layout-control hover 与 pressed 状态，避免仅视觉高亮仍然
响应。未越过阈值的 Activity Pointer Up 保留普通点击语义，用于切换 Primary 页面。
所有 Activity、Side Bar 和 Editor View 拖拽预览统一进入 EUI `DragPreview` 全局层，位于
splitter、Popup、Modal 和 Message 之上，同时保持 `PassThrough` 让目标区域继续计算落点。

Workbench 主区域的分隔条在主键按下时捕获指针，越出热区或经过折叠阈值时继续追踪。
同一次拖动可以从折叠位置拉回，释放时按最终坐标更新尺寸。取消终止捕获并清除高亮。
悬停颜色随布局后的热区变化，单纯悬停只触发重绘。

Workbench 固定状态栏的 `set_status_left` 更新只 Paint，同文字不失效；
ViewNavigation 的固定轴端点 hover 标签局部重新居中，不要求整个工作区重新布局。

`ProjectBrowser` 的 Source Tree 和 Asset View 共用一份纯展示状态。两列同时显示时，Tree 只渲染
source root 与文件夹，Asset View 只渲染 CurrentLocation 的直接子项；隐藏 Tree 后由面包屑和
Asset View 导航，隐藏 Asset View 后 Tree 可以退化为包含资源叶子的一列模式。Tiles/List 共用
Selection；单击资源只输出选择，双击或 Enter 才输出打开请求。两列显隐、位置历史、视图模式与
滚动不进入项目 Undo。

文件夹和资源类型使用正式 `IconRef` 图标：Source Tree 的文件夹随展开状态切换闭合/展开版本，
蓝图、UI 场景、3D 场景各有独立标识；Asset View 的 List 使用 16 px 图标，Tiles 默认使用居中
48 px 图标，名称（含截断后的长名称）在图标下方居中；音频使用扬声器声波图标。选中后采用主题 Accent。两种模式按可见区域声明图标请求，绘制复用 EUI 已准备的
图集资源；应用须向 `UiScene` 注册 Cell 图标包，缺失来源采用 EUI 标准后备图形。
Tiles/List 只为与实际视口相交的条目生成绘制数据；文字、图标、缩略图分别裁剪，屏外内容不做
文字测量或 raster 准备。`visible_asset_entries()` 的额外一行仅供资源预取，不参与屏外绘制。
相同像素 Arc 与尺寸的缩略图同步、无变化的保留集合不触发失效；真实缩略图变化只请求 Paint，
不改变行布局。叠加滚动条由 ScrollView 捕获，按下滚动条不会启动其下资源行的拖拽。

Project Browser 默认由应用放入 Bottom Panel。最大化属于 `WorkbenchLayoutState`：同一个 Panel
内容实例占满整个 Workbench bounds，TitleBar、StatusBar、ActivityBar、Side Bars 和 Editor 都变为
零几何；还原时恢复同一运行态此前区域几何。它不是操作系统窗口全屏。Browser 只镜像最大化按钮
状态，不拥有 Panel 高度或权威布局，也不能复制 ProjectSession、Selection 或 History。

Asset View 当前会输出选择、激活和上下文请求；Browser 已实现受 capabilities 约束的重命名输入、
F2/菜单聚焦、取消与成功收起、一次触发的删除和实际右键菜单，也提供复制、程序化
`begin_drag/drop_on` 和导入 Action 辅助方法。Tiles、List 与隐藏 Asset View 后的资源 Tree 已接入
真实指针拖放；Browser 与旧 Explorer 共用 6 logical px 阈值、捕获接管、取消和完成意图队列。
可写项目的文件夹右键菜单还输出携带原文件夹身份的“导入 3D 资源”意图；资源叶子和只读来源不显示该项。
Asset View 的 Tiles/List 共享虚拟 ListItem 语义与真实 item bounds，Focus/Activate/ShowContextMenu
复用同一选择、打开和上下文意图。语义身份绑定实际 source、项目根 key 和 source generation；
切项目或资源快照更新后旧目标失效，纯显示模式与相同条目排序保留身份。切换来源上下文同时关闭旧菜单。
节点右键菜单提供“导入资源包…”与“导出资源包…”：导入目标为当前节点文件夹/项目根，资源叶子则使用其父目录；
导入须来源可浏览、可修改且允许导入。导出支持只读来源与同来源多选，菜单打开时冻结完整节点身份，执行时再次校验；
右键已选资源保留多选，跨来源或已失效成员会拒绝整批导出。两项分别输出 `ImportPackage` / `ExportPackage`，
资源依赖收集、压缩格式、系统文件选择和项目事务均由宿主负责。
选择文件及执行 Project Command 由应用负责，Browser 不读取来源文件，也不写工程。

宿主可用`set_file_manager_host(source_id, label, host_generation)`为有本机路径的来源提供
“Show in Finder”等菜单标签。标签与epoch仅属于瞬时展示，不进入BrowserState或作品。
节点和空白处菜单输出`RevealInFileManager`，携带右键目标、source root/generation与host epoch；
只读来源也可使用，未配置能力则隐藏。模型generation或host epoch变化关闭旧菜单；执行不改变
多选集合。组件不解析路径、不启动进程，应用重新授权并定位实际资源。
拖动未选中条目时使用实际按下的条目，已有多选完整保留，后续选择变化不会替换拖动 payload。
预览进入全局 `DragPreview` 层，内部文件夹目标优先，释放后不会触发原条目的双击打开。

应用通过 `ProjectBrowserDropTarget { id, bounds, accepted_entries }` 与 `set_drop_targets` 注册外部目标。
目标 bounds、`entry_bounds` 与完成动作 position 均采用 Browser.bounds 所在的逻辑布局坐标；
无祖先 children translation 时等于 UiScene 坐标。`entry_bounds` 已处理 Browser 内部滚动和裁剪；
嵌入外层滚动宿主时应用须转换目标坐标，本接口不自动转换任意祖先滚动容器的坐标。
目标与条目使用完整 `source_id + entry_key`，释放时重新检查当前边界和整批资格；目标 ID 集变化、
来源模型真正变化、Browser 位置或尺寸变化、任一成员失效会取消手势；取消后须重新按下。
相同来源数据或相同布局的重复设置不打断手势。模型变化后须重新
注册目标授权。配置最多 32 个目标、每个 ID 256 字节、总接受条目和单次 payload 各 65,536 项；
非法配置原子拒绝。完成意图队列最多 64 项，满时拒绝开始新手势，取消不会删除已完成的意图。
`actions_from_ui` 按顺序且仅消费一次，外部完成动作沿 `ProjectBrowserAction::Explorer` 输出
`DropOnTarget`，内部文件夹沿 `DropEntries`。应用必须再次验证目标身份、来源、版本、权限和预算，
通过同一 `ProjectSession` 执行领域事务与 Undo；组件不解释目标 ID 的权限含义。
外部操作系统文件拖入仍未接入。

Asset View 用索引计算条目几何，只绘制与 viewport 严格相交的内容；overscan 仅用于资源预取，键盘选择会滚动到目标。
Source 更新比较目录骨架和当前目录子项，避免无关变化重建可见视图。实现拆分为 model、projection、
navigation、commands、intents/reducer、layout/render 和 asset_view。`UiAction` 先被只读地解释为
带 source 身份的 Intent，再由 Reducer 校验目标、更新状态并输出应用副作用；10k/100k 基准位于
`benches/project_browser.rs`。
搜索、真实缩略图、用户缩放属于后续能力。Source Tree 可复用现有条目状态 Badge，但 Browser 专用的完整路径/类型 Tooltip
与 Asset View 状态表现尚未完成。

组件模型已经支持多个 source、Library/Package origin 和只读 capabilities；测试模型可以浏览和打开
只读 source，并阻止修改与导入 Action。`eui_components` 不负责类库发现、发布、下载、版本解析或
挂载；存储层存在 Package backend 不代表这些产品能力已经实现。

声明式应用先调用 `register_declarative_factories`，即可使用 `ActivityBar`、`SideBarHost`、
`CommandInput`、`ConsoleDrawer`、`LogView`、`StatOverlay`、`EditorWorkspaceShell` 和
`Workbench`、`ProjectBrowser`。业务页面
仍通过共享 `WidgetBuildContext` 构建，因此页面内部的 ID、绑定和命令会进入同一份声明式索引。

## Workbench

`Workbench` 只管理空间，不注册文件、搜索、终端、Git、调试或编辑器服务。应用提供
Primary Side Bar、Editor Area、Secondary Side Bar 和 Panel 四个 Widget，可选提供一条
`ActivityBar`。`WorkbenchLayoutState` 记录位置、尺寸、显隐、Panel 最大化和 Centered
Layout；应用可自行序列化 `snapshot()`，再通过 `restore()` 恢复。

外观采用“Theme 基线 + `WorkbenchStylePatch` 字段覆盖”协议。默认颜色全部来自
`Theme::palette`，Light/Dark 切换不会残留固定深色；调用 `apply_style_patch` 只接管显式字段，
未设置字段继续继承后续 Theme。`with_style` / `style_mut` 仍表示调用方接管完整样式。

```rust
use eui_components::{Workbench, WorkbenchPanelPosition, WorkbenchSide};

let mut workbench = Workbench::new(primary, editor, secondary, panel);
workbench.set_primary_side(WorkbenchSide::Right);
workbench.set_panel_position(WorkbenchPanelPosition::Bottom);
let saved = workbench.snapshot();
workbench.reset_layout();
workbench.restore(&saved);
```

分隔条捕获期间，工作台仍重新计算全部区域和热区几何。分配矩形和字体测量环境
相同、且活动子树没有布局失效的区域可以沿用已有排列。浮层和模态继续按正常路径布局。

声明式根节点使用 `<Workbench>`，四个必需 Slot 为 `PrimarySideBar`、`EditorArea`、
`SecondarySideBar` 和 `PanelRegion`，可选 `ActivityBarSlot`、`TitleBar` 与 `BottomBar`。完整可运行组合见
[`examples/eui/workbench`](../examples/eui/workbench/README.md)。

`TitleBar` 是独立 Widget，提供 `LeadingSlot`、`CenterSlot` 和 `TrailingSlot`。应用可分别放置水平
`Menu`、`AutoComplete`/`CommandInput` 和页面级动作；TitleBar 不绘制应用名，左侧先放
Primary Side Bar 折叠按钮，再布局 Leading Slot，并避开原生窗口拖动区域。
`BottomBar` 同样是独立 Widget，提供 `LeftSlot`、`CenterSlot` 和 `RightSlot`。
未提供 Slot 时继续显示 `WorkbenchChrome` 的默认命令提示和状态。

真实 `CenterSlot`（或 `Workbench::set_command_center`）按 Widget 的 `measure` 结果取宽高，
优先对齐整个窗口中心，并避让 Leading、Trailing 和系统布局按钮。窄窗口把剩余宽度交给
center 控件，由该控件实现省略或溢出呈现；TitleBar 不换行。子控件按实际高度垂直居中，
通用默认高度仍为 35 px，应用可通过 Workbench 样式配置更高的标题栏。
拖窗命中只排除实际 center 几何；`ChildrenOnly` 容器中的空白仍可拖窗。
未提供 center 时保留原搜索占位的尺寸和命中行为。子槽位的布局失效会向标题栏传播，
因此内容尺寸变化无需重建槽位子树。

macOS 菜单使用系统全局菜单栏，应用只移除 TitleBar `LeadingSlot` 中的菜单；Center、Trailing 和
三个系统布局按钮保持与其它平台一致；左侧按钮位于原生窗口按钮之后。
Windows、Linux 和 Web 将同一命令菜单放进 Leading Slot。
声明式标题内容使用 `TitleBar` 的 `LeadingSlot` / `CenterSlot` / `TrailingSlot`；状态附加内容使用 `BottomBar` 的 `RightSlot`。

在 `TitleBar` 内用 `LayoutControl` 声明布局按钮。每个 `target`（`primary-side-bar`、`panel`、`secondary-side-bar`）至多出现一次，`placement` 为 `leading` 或 `trailing`。含有这些声明的标题栏只显示列出的按钮，同侧按声明顺序排列。工作台负责切换分区与更新图标状态。

标题栏左侧的按钮控制 Primary Side Bar；macOS 上与系统红黄绿按钮保持相同的中心间距，
其它平台与默认 48px Activity Bar 水平居中。右侧两个按钮依次控制 Panel 和
Secondary Side Bar。图标采用
Codex/Lucide 风格的圆角窗口轮廓：区域展开时显示完整分隔线，折叠时改为对应边缘上的短实线
标记；Panel 移到 Left/Right 后图标方向会随位置同步变化。

```xml
<TitleBar>
  <LayoutControl target="primary-side-bar" placement="leading"/>
  <LayoutControl target="panel" placement="trailing"/>
  <LayoutControl target="secondary-side-bar" placement="trailing"/>
  <LeadingSlot><Menu mode="horizontal"/></LeadingSlot>
  <CenterSlot><AutoComplete placeholder="Search workspace"/></CenterSlot>
  <TrailingSlot><HBox/></TrailingSlot>
</TitleBar>
<BottomBar>
  <LeftSlot><HBox/></LeftSlot>
  <CenterSlot><Label text="Ready"/></CenterSlot>
  <RightSlot><HBox/></RightSlot>
</BottomBar>
```

声明式 CSS 可覆盖标题栏、Activity Bar、状态栏和最小尺寸，以及所有工作台表面、文本、
边界、splitter 和布局控制样式；`token(color.*)` / `token(metric.*)` 保留为动态来源，
`DeclarativeUi::set_theme` 验证后原地应用字段 Patch。LogView、ActivityBar、ProjectExplorer、
ProjectBrowser 和 SideBarHost 也注册了样式适配器；换肤保留内容与运行时显式覆盖。
详见 [EUI 主题契约](../eui/docs/theme.md)。

Workbench 外层 Primary/Secondary Side Bar 和 Panel 使用 4 px 结构 sash：相邻区域各自由
1 px 边框勾勒，sash 保留背景色缝隙，并在中点绘制沿拖动轴排列的三点手柄；悬停或拖动时
整条 sash 使用 Accent 高亮。Editor View Group 属于内容内部切分，只使用无额外缝隙的
1 px splitter，避免文档组之间出现粗分栏。
向内拖动已展开的 Primary Side Bar，宽度恰好达到 `primary-min-size` 时保持展开，
再向内拖即收起。若窄窗口分配的起始宽度已小于该值，则从实际起始宽度向内拖即收起。
Secondary 和 Panel 仍按原始拖动尺寸与 `splitter-collapse-threshold` 判断收起。
对应的 Activity 与布局显隐状态同时更新，重新打开时保留拖动前的首选尺寸。
分隔条热区优先于相邻标题的折叠点击与面板拖放。外层 sash 和侧栏内部视图分隔条均从
标题命中中排除；外层尺寸拖动期间保持指针捕获并独占事件，移出热区也不会切换为
标题拖动或停靠。开始尺寸调整时退休旧标题候选，正常标题区域的拖放能力保持不变。
Primary、Secondary 和 Panel 的内部面板标题使用同一折叠箭头规格：8 个逻辑像素、
1.25 线宽，与 EUI Collapse 默认值一致。展开／收起箭头均以质心对齐实际标题栏的
垂直中心，不使用固定顶部偏移；视觉尺寸不改变原标题命中区域。
Primary Side Bar 隐藏后，Activity Bar 与 Editor 的边界仍保留一个不占布局宽度的 sash 热区；
悬停显示 resize 光标，向外拖动可逐步恢复 Side Bar。释放位置仍低于收起阈值时重新吸附隐藏，
越过阈值但小于正常最小宽度时吸附到 `primary-min-size`。
Workbench 显隐状态会在同一操作中同步到 `SideBarHost`，因此从隐藏 sash 拉出时会在当前帧完成
Host、Tab 和内容布局与 mesh 重建，不需要后续鼠标事件触发第二次刷新。

Primary、Secondary 和 Panel 的最后一个页面移出后不会销毁或折叠宿主。空 Host 保留原区域、
显示 `Drop a View here`，并把 Tab Bar 与内容区都作为 Insert Drop Zone；页面重新拖入后恢复活动
页签和原有内容状态。显式的布局隐藏命令仍会真正折叠对应区域。

外层 Primary/Secondary Side Bar、Editor 和 Panel 共用 `region-border-width` 与
`region-corner-radius`；Activity Bar 和 Status Bar 保持无框。外框只由 Workbench 绘制一次，
SideBarHost、Panel TabView 与 View Group 不重复描边；Editor Group 之间只保留单条 1 px
splitter。

当宿主使用透明 Overlay Title Bar 时，可通过声明式属性 `title-bar-leading-inset` 为 macOS
交通灯或其它平台窗口按钮预留水平空间。该属性只移动 Workbench 标题文字，不改变命令中心
和右侧布局控制的对齐方式。

### Editor View Grid

`WorkbenchViewGrid` 只管理 View Widget 和 Group 布局，不解释文件、代码编辑器、预览或
终端语义。布局是一棵 `ViewLayoutState::{Group, Split}` 二叉树，因此可以表达“右侧 Group
贯穿全高、左侧再上下分组”等非规则网格。Tab 拖到目标 Tab Bar 会组内排序或跨组移动；
拖到内容的 Left/Right/Top/Bottom Drop Zone 会创建相邻 Group。空来源 Group 自动折叠，
splitter 比例、View 顺序、活动 View、活动 Group 和 Locked 状态进入
`WorkbenchViewGridState`。

每个文档组的页签栏在溢出时支持触控板左右滑动和鼠标滚轮横向浏览，滚动不切换文档或移动正文。
选择页签及组宽度变化时会将活动页签移入可见范围；关闭页面后夹紧滚动边界。
页签拖放期间暂不处理栏内滚轮，保留拖放落点与页签几何的一致性。

```xml
<WorkbenchViewGrid id="view-grid">
  <ViewGroup key="main" selected-key="rust">
    <View key="rust" title="workbench.rs"><CodePreview/></View>
  </ViewGroup>
  <ViewGroup key="right" target="main" placement="right" ratio="0.6" locked="true">
    <View key="preview" title="Preview"><Preview/></View>
  </ViewGroup>
  <ViewGroup key="bottom" target="main" placement="bottom" ratio="0.65">
    <View key="output" title="Output"><Output/></View>
  </ViewGroup>
</WorkbenchViewGrid>
```

`target + placement` 按声明顺序对已有 Group 继续分割；运行时调用 `snapshot()` / `restore()`
保存或恢复用户手工布局。完整拖放场景见 [`examples/eui/workbench`](../examples/eui/workbench/README.md)。

第二阶段高级状态：

- `toggle_maximize_group` 临时让一个 Group 占满 Editor Area；兄弟 Group 只隐藏、不销毁；
- `toggle_expand_group` 将目标路径上的比例偏置到 82%，再次切换精确恢复原布局；
- Pinned View 固定在 Tab Bar 左侧且不显示关闭入口；每个 Group 最多保留一个 Preview View；
- `WorkbenchView::split_with` 为同一 View 提供第二份 Widget，支持 Split-in-Group 显隐、
  Horizontal/Vertical 切换、内部 sash 和状态恢复；
- Alt/Option 拖动产生 `ViewTransferKind::Copy` 请求。Widget 不可任意克隆，应用创建新的
  `WorkbenchView` 后调用 `complete_copy`；
- 拖出 ViewGrid 产生 `ViewTransferKind::Float` 请求。组件在宿主接受前保留原内容；宿主成功
  创建窗口后调用 `detach_view`，再把返回的 View 放入新窗口的 ViewGrid。
- 编辑区 View 拖动超过阈值后显示跟随指针的 View 图标/标题浮层；Group Tab Bar 或内容四边的
  Drop Zone 同时高亮，释放时才执行移动、分组、复制或 Floating 请求。

Copy/Floating 使用两阶段协议，避免组件假装拥有业务内容工厂或平台窗口生命周期。

## LogView 示例

```rust
use eui_components::{LogEntry, LogKind, LogView};

let mut log = LogView::new();
log.set_rows([
    LogEntry::new(1, LogKind::Info, "runtime connected"),
    LogEntry::new(2, LogKind::Success, "build completed"),
]);
log.set_filter("build", Vec::new());
log.append(LogEntry::new(3, LogKind::Info, "incremental row"));
```

`LogView` 内部组合正式的 EUI `ScrollView` 与私有固定行高 `LogBody`。过滤结果、规范化搜索
文本、序号标签和稳定 sequence 索引只在数据变化时更新；绘制阶段根据 Renderer 当前裁剪
直接计算可见范围，不再扫描全部日志。`set_rows` 替换完整行集，实时输出使用 `append`、
`extend`、`upsert`、`truncate` 和 `clear`。
同一行仅更新 progress 时复用文本缓存和过滤索引；内容改变时只在过滤成员改变后重建索引。
固定行高下，可见行数改变才更新布局，其余可见内容变化只 Paint。绘制严格按行与裁剪区域
相交判断，完全屏外文字不进入排版；键盘滚动只改变偏移，不重新排列窗口。

默认启用智能追尾：用户仍在底部时，新日志自动保持到底部；用户向上滚动后不会抢回视口。
可通过 `set_follow_tail`、`scroll_to_end`、`is_at_tail` 和 `scroll_by` 控制。选择以
`sequence + UTF-8 byte` 表示，追加后仍稳定；过滤隐藏选区端点时才清除。

获得焦点后，`Command+A` 与 `Command+C` 由组件直接通过 EUI Command/clipboard 输出处理；
应用无需再次读取 `selected_text()` 写剪贴板。`selected_text()` 继续保留给自定义宿主。

声明式应用注册 `register_declarative_factories` 后可创建空的、由应用填充数据的 LogView：

```xml
<LogView id="output" follow-tail="true"
         row-height="22" message-font-size="11"/>
```

性能基准：

```bash
cargo bench -p eui_components --bench log_view
```

## 验证

```bash
cargo test -p eui_components
cargo test -p cell_eui_console
```

编译和单元测试不等于视觉验收。修改工作区布局、日志选择或浮层后，还需要运行使用它的
桌面应用检查实际绘制、拖动、滚动和焦点行为。

## Inspector 对齐适配

Inspector 的 `AlignmentStripWidget` 是 EUI `SegmentedControl` 的受控图标适配器，
只负责轴、`Start/Center/End/Stretch` 和原 `SelectionChanged(Text)` 协议的映射。
六个起点／居中／终点图标复用正式对齐资源，横／纵拉伸图标也来自正式图标包；组件不再
自行命中、捕获、解释键盘或绘制选项。`None` 表示混合值，四项均不高亮；用户操作只发意图，
命令接受后的作者投影才更新选中项，拒绝后可重新选择，不产生先选中再补偿回滚。
方向键循环切换、Space 确认、取消、禁用、焦点、主题、动画和虚拟 Radio 语义全部使用基础控件。
原未被生产调用的 `AlignmentStrip` 几何／绘制 helper 已删除；声明式标签和 Widget API 保留。


## ViewGrid 快照恢复

`WorkbenchViewGrid::try_restore(&state)` 返回 `Result<(), ViewGridRestoreError>`。
恢复前验证布局叶子、分组、View 唯一归属、活动项、固定/预览项、Split in Group 与比例。
快照必须包含当前全部 View 且各出现一次；应用应先准备缺失资源的占位 View。
缺失分组按快照创建，已有 TabPage 和内容 Widget 原地移动，保留 ID 与未提交编辑状态。
所有失败发生在移动内容之前，原布局不变。空快照可用于没有 View 的宿主。

视图快照中的固定/预览/分割项与最大化/展开偏好是当前合法可选字段；未指定时为空。
Project Browser 的多选项与栏宽偏好同样可省略，默认无多选和使用样式栏宽；
这些 DTO 默认值不接纳旧格式头，持久化仍由宿主当前基线信封约束。

分割比例必须为有限的 0.1—0.9，恢复不会静默修正非法值；展开前布局同样验证。
已有分组容器尽量复用，已删除分组会获得新的容器 ID。
Split in Group 隐藏的第二视图保留身份和内容，但退出活动帧、焦点及浮层路径，
再次显示时按当前内容重新排列。重复固定、激活或显隐投影不重排；同值固定不会改变页签顺序。
拖动 Split 自身分隔线时隐藏会终止当前手势，重显后不会继续用旧捕获修改比例。

`LogView::apply_style_patch(LogViewStylePatch)` 只覆盖指定字段，未覆盖的颜色继续跟随主题。
声明式 LogView 的尺寸属性使用同一字段覆盖路径；`style_mut` 仍表示显式接管完整样式。

Workbench 的私有实现按布局与 splitter、工具视图拖放、chrome 同步及测试分离，
`Workbench` 的公共 API 和应用业务边界保持统一。

## 工作区独占内容

`Workbench::set_exclusive_body` 临时用一个控件覆盖标题栏以下的全部空间，含原状态栏。
标题栏保持可见，即使原 Panel 正处于最大化。原布局状态、控件身份和编辑内容不被替换。
独占期间默认只激活标题栏与新内容。可通过 `set_exclusive_primary_sidebar` 保留主侧栏导航，并用 `set_exclusive_auxiliary_region` 打开一个辅助工具区。其余底树不参与布局、绘制、输入、辅助功能和动画遍历。
`visit_all_children` 保留底树可寻址，用于权威项目回执和数据绑定；旧正面积bounds不能当作可见性。
关闭独占内容恢复原几何和最大化状态。应用仍须单独停用被遮挡预览的GPU编码、时钟、缩略图
和提前于Widget树的命令路由；本控件不拥有这些业务。
