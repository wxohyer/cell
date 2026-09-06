# eui

`eui` 是 Cell 的保留式 UI crate，负责 Widget、布局、事件传播、样式、文本和 UI
绘制描述。它不拥有窗口事件循环、GPU surface 或具体应用的业务状态。

由多个基础 Widget 组成、带有 Cell 应用级展示语义的控件位于
[`eui_components`](../eui_components/README.md)，不反向放入本 crate。

## 当前能力

- 以 `LayoutConstraints`/`measure`/`arrange` 为权威入口的两阶段布局与逻辑像素坐标；
- Pointer、Wheel、Key、Text、IME、Focus、Command 的捕获、目标、冒泡三阶段事件路由；
- 带异常流 Cancel 清理的指针捕获、FocusScope、滚动、IME 组合文字和剪贴板编辑命令；
- 统一 `OverlayManager`，让绘制、命中阻断和 Modal / Drawer 焦点读取同一浮层栈；
- `ApplicationLayerHost` 为全屏 Content 和应用级 GlobalOverlays 提供稳定根级 owner；
- 保序 `UiMesh` 绘制区段，正确交错几何、图片、文字与 Portal 浮层；
- 控件无关的 `UiAction` 应用输出流；`UiFrame` 不再复制控件专用 typed event 数组；
- 由 `animation` 提供的可反向 Hover/Pressed 缓动，以及动画完成后自动休眠的帧需求；
- 区分 Paint/Layout 的失效协议和统一子节点遍历，避免纯视觉动画重复布局；
- 可运行时切换的深色/浅色 Theme、语义令牌和 reduced-motion 配置；
- 通过 `FontManager`/`FontDatabase` 统一注册应用字体、Desktop 系统字体与 Cell 内置
  fallback，并按设备像素倍率生成 glyph atlas；应用字体加载与匹配使用可恢复错误；
- Badge、Button、Text、Icon、Panel、Menu、Dropdown、Select、AutoComplete、ColorPicker、Collapse、TimePicker、DatePicker、Message、Inspector、Modal、Drawer、Tree 等控件；水平 Menu 的 SubMenu 使用独立 Popup Overlay，支持命令激活、外部点击与 Escape 关闭；
- `Breadcrumb` 提供通用路径导航，按稳定 key 报告激活，支持静态声明式条目、禁用状态和键盘导航；
- Menu 支持按稳定 key 动态更新叶子项的 enabled/extra，供菜单灰态和快捷键提示与应用命令状态同步；
- `TabView` 支持应用稳定 key、`selected-key` 与隐藏页签栏，可作为外部导航控件驱动的保状态页面宿主；
- 由统一 `WidgetFactoryRegistry` 驱动内置与自定义控件的声明式 EUI XML/CSS 构建，并通过
  `WidgetDescriptor` 查询属性、样式、支持的绑定、Action 和 child policy；自定义容器通过
  `WidgetBuildContext` 构建子树，双向绑定通过随注册项保存的 `WidgetBindingAdapter` 扩展；
- Panel 与 ScrollView 共用滚动度量、滚动条布局和指针拖拽内核；Panel、线性/换行/网格容器
  支持运行时增删子节点，并用 `LayoutParticipation` 区分正常布局流与覆盖层；
- 由 `math` 提供几何、颜色和 UI 网格数据。
- 显式生成控件级 Mesh 快照并导出带层级、UV 与贴图的 glTF 诊断场景；常规帧仍保持合批。
- Frame 默认保持 analytic SDF；复杂皮肤可选命名 atlas 资源驱动的 16 顶点 NineSlice Brush。
- SDF NineSlice 是显式 opt-in 路径，atlas metadata、UI shader 和 CPU glTF 烘焙共享距离解码语义。

## 设计边界

- 布局容器只负责测量和放置；背景、描边和阴影由 Frame 组合提供。
- Widget 公共状态统一描述 visibility、enabled、FocusPolicy、TabIndex 与 Semantics；Scene
  可生成过滤隐藏节点并标记焦点/禁用状态的 `SemanticsNode` 树；
  Scene 维护稳定 ID 路径索引，并通过 callback-scoped `with_widget/with_widget_mut` 访问树节点；
  不改变 ID 或子树结构的高频状态更新可使用 `with_widget_mut_preserving_structure`，保留路径
  索引并依赖 Widget 的 Paint/Layout invalidation 更新输出。
- `UiRuntime` 消费已经归一化的输入，不直接拥有 winit 主循环。
- 控件通过稳定 key 和事件结构向业务层报告变化，不直接调用 Blueprint 执行器。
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

## 验证

```bash
cargo test -p eui
cargo run -p eui_test
```

编译通过只能确认接口一致；视觉、字体、拖动和滚动行为仍需运行 `eui_test` 检查。

## 详细文档

- [架构与帧生命周期](docs/architecture.md)
- [图层管理规范](docs/layer-management.md)
- [事件系统](docs/event-system.md)
- [组件统一契约](docs/component-contract.md)
- [内核验证基线](docs/verification.md)
- [主题、样式优先级与运行时切换](docs/theme.md)
- [字体注册、匹配与 fallback](docs/fonts.md)
- [复合控件参考](docs/components.md)
- [EUI Widgets 示例](../examples/eui/widgets/README.md)
- [统一输入、事件、图层与焦点内核 ADR](../docs/adr/0011-eui-runtime-foundations.md)
