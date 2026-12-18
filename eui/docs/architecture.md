# EUI 架构

## 职责

EUI 维护保留式 Widget Tree、布局状态、交互状态和绘制描述。应用负责平台生命周期，
render 负责 GPU 资源与提交。

公开控件、布局、标签别名与内部模型的完整清单见[中文控件总表](component-catalog.md)，
专题导航见[文档索引](README.md)。源码模块数、Widget 数与 XML 标签数使用不同口径。

## 帧流程

```text
归一化输入
    -> 命中测试与事件传播
    -> Widget 状态更新
    -> measure(LayoutConstraints)
    -> arrange(Rect)
    -> 绘制描述与 UiMesh
    -> render 提交
```

Widget 通过 `WidgetInvalidation` 区分 `Paint` 与 `Layout`：纯外观变化跳过布局，只重建
绘制网格；尺寸或结构变化会重新布局当前活动树。容器通过 `visit_children` 暴露活动
子节点。所有内置交互控件（包括 Picker、菜单、列表、树、浮层、Window、Modal、Message、
Inspector 与 DockPanel）均使用 Widget 级运行时协议，`ScrollView` 通过同一协议消费滚轮。
Action、布局、焦点、剪贴板和光标等场景输出由 `WidgetUpdate` 或路由阶段的
`EventContext` 统一回传，`UiScene` 不再以具体控件 downcast 决定交互行为。直接事件输出
还包含显式指针捕获/释放；`UiFrame` 只保留统一 `UiAction` 输出，不再复制控件专用事件数组。

Widget 通过 `WidgetState` 暴露 visibility、layout participation、enabled、命中、
FocusPolicy、TabIndex、失效和 Semantics。`Collapsed` 节点从活动树与布局中移除，`Hidden`
节点保留布局空间但不绘制、不命中；`Overlay` 子节点覆盖父容器，不消耗普通布局流。
Scene 为活动树和全部拥有节点分别维护稳定 ID 路径索引；焦点顺序、作用域和
按 ID 访问不再重复扫描整棵树，重复 ID 会被拒绝。节点访问使用 callback-scoped
`with_widget/with_widget_mut`，生产构建不把树内引用逃逸到调用方。
`UiScene::semantics_tree` 从同一状态生成平台无关的 `SemanticsNode` 层级，隐藏/折叠节点不
进入快照，enabled、focused、bounds 与角色/名称/值保持同帧一致。平台宿主只负责把该树
映射到操作系统的 accessibility API，不重新推断控件类型。虚拟条目和可执行请求见
[无障碍语义与动作](accessibility.md)。
有界观察使用 `semantics_subtree_bounded(id)` 从干净活动索引读取指定子树，按完整路径继承
可见性、禁用、焦点作用域、逻辑坐标平移和 clip；未知控件、过期索引、歧义身份和预算不足
均拒绝，不回退到普通整树遍历。`with_widget_bounded` 只验证结构与身份，不提供几何。
Collapse 使用固定潜在槽 `2i`（HeaderExtra）与 `2i+1`（正文），扫描前计入全部潜在槽；
缺少 HeaderExtra 或 motion 为零的正文槽为合法空槽。Visibility 有 child 时保留单个潜在槽，
只有 Visible 状态暴露活动 child。关闭再打开保留原 WidgetId。
有界观察时，Visibility 提供默认容器语义。Collapse 返回分组及展开状态，
计算展开状态前先按条目数扣除扫描预算，子槽遍历另行计费。

受保护分发与快照共用扫描预算。聚焦与激活在产生副作用前沿已验证的槽路径定位
滚动视口，仅为这些视口预留目标几何查询与可变访问。执行时按同一列表由内向外
滚动，每次使用内层滚动后的目标位置。设置值不请求滚动。所有动作都为可能发生的
祖先编辑通知、拥有者访问和焦点路由预留费用，预算不足时不滚动、不转移焦点。

`Widget::bounded_semantics_child_clip(slot)` 是常数时间、只读的逐槽额外裁剪，rect 位于父节点
保留坐标空间。收集器先按父级继承 translation 将父 clip 和逐槽 clip 移到窗口逻辑空间并求交，
再对子节点累计 `children_translation`；祖先定位与子树递归共用该规则。Collapse 正文直接读取
绘制使用的 item body rect，未绘制正文返回空区域；HeaderExtra 不受正文 clip。该 clip 不声明
新的可滚动视口，也不改变普通 pointer 路由。宿主仍须结合当前 client rect、已接受帧与输入目标
验证实际可见交集；快照不证明任意兄弟像素遮挡。绘制 visible/clip 也不独立证明每一点
可交互：硬 Slot overflow 可以超出祖先布局 bounds，而普通 pointer 路由仍检查这些 bounds。
窄 Host 取点必须通过同帧实际 hit_test／输入 target 核验，否则拒绝该点。

InputNumber 提供 bounded 单叶只读观察，数值和错误文本遵守字符串预算；普通辅助功能
语义通过同一描述实现保留原 SetValue 行为。有界观察的语义可达性不扩大 guarded dispatcher 的
动作支持范围，SpinButton 的 guarded 数值写入仍拒绝。观察不改变值、焦点、滚动或作者状态，
宿主的项目身份、Draft、权限、Revision 和 Command 校验继续由原路径负责。

场景根保存为通用 `WidgetRef`，普通 Rust 根可直接传给构造函数，声明式或插件生成的动态根
使用 `from_boxed*` 构造函数；Scene 始终以视口紧约束安排根节点。声明式运行时不再要求根
`SizeBox`、约定 ID 或按类型缩放，背景只通过零边距 `FrameContainer` 组合。

窗口激活状态由平台输入的 `UiInputFrame::window_focused` 进入 Scene。窗口失焦时保留逻辑
Widget 焦点以便恢复，但隐藏键盘焦点视觉、暂停 IME 定位，并在 Semantics Tree 中撤销
focused 标记；重新激活后向原节点恢复焦点视觉与 IME，不由宿主保存第二份焦点状态。

Pointer、Wheel、Key、Text、IME、Focus 与 Command 共享 Capture/Target/Bubble 路由。
Widget 还通过通用协议声明命中可见性、子节点裁剪、表面优先命中、浮层 viewport、IME
光标矩形和活动/全部子节点遍历；因此 Scene 的生产路径不需要识别具体控件 Rust 类型。
`EventContext` 是指针捕获的唯一 Scene 入口；尚未重写状态机的控件由 Widget 默认事件
适配器在 Target 阶段提交同一请求，Scene 不再维护自动捕获分支。pointer up 始终由 Scene
兜底释放；若指针流异常结束，Scene
先向捕获目标发送 Pointer Cancel，再清理捕获路径和控件瞬态状态。
统一事件内核的后续迁移约束见
[ADR-0011](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0011-eui-runtime-foundations.md)。

`OverlayManager` 是 Popup、`Window`、Popover/Popconfirm/ContextMenu、`Modal` 和
`Message` 的权威浮层栈。每个条目记录 owner、边界、指针策略、关闭策略、焦点作用域和
堆叠上下文路径；绘制顺序、最高层命中阻断和 Modal FocusScope 都读取同一份栈。
Scene 在普通树布局完成后把完整 viewport 传给每个浮层 owner；Modal 必须据此重新安排
全屏遮罩，不能沿用父容器的局部 bounds，否则侧栏、Inspector 等兄弟区域会漏出交互。
Window/Modal 内的 Popup 排在所属表面之上，但整个上下文仍低于后打开的同级表面。
outside-click 与 Escape 由管理器选中最上层合格 owner，再调用 Widget 的通用关闭协议；
关闭按压保持阻断，不能在同一事务中点击到底层。Modal scope 打开后自动获得初始焦点，
关闭后在同一帧恢复 owner 之前的焦点。

`UiMesh::draw_ranges` 保留几何、图片和文字的原始提交顺序。render 在上传前按这些区段
编译一条严格保持 painter order 的索引流；常规 UI 使用同一 pipeline、字体图集与图片
图集，因此整个流只提交一个 GPU draw call，而不是为每个文字/几何交替区段各发一次。
浮层不再删除其矩形下方的字形，Portal owner 在普通树绘制时被延后，并只在全局浮层
阶段绘制一次。层级职责、Descriptor 字段、指针/关闭/焦点策略和新增浮层准入规则见
[EUI 图层管理规范](layer-management.md)。

Scene 缓存以 `Arc<UiMesh>` 共享给应用与 GPU 宿主；干净帧只复制句柄。Portal 动画保留
静态场景的 mesh checkpoint，仅截断并重建浮层尾部。GPU vertex/index buffer 按容量复用，
内容变化时只写入首尾公共区间之外的字节；字体和图片 atlas 同样只上传合并后的脏矩形。
失效、缓存、合批与统计约束见[性能架构](performance.md)。

滚动量、指针位置和控件尺寸统一使用逻辑像素，高 DPI 转换应在平台适配层完成。所有公共
布局尺寸在边界处归一化为有限非负值；父容器用约束宽度执行真实测量，因此 Wrap/Grid 在
窄视口下返回与最终换行一致的高度。Panel 与
ScrollView 都通过 `Widget::handle_scroll` 接入，并共用滚动度量、thumb 几何、轨道点击、
拖拽和取消状态机；两者只保留多子垂直容器与单子视口的结构差异。

声明式 XML 的内置标签和应用自定义标签统一由 `WidgetFactoryRegistry` 查询。
`WidgetDescriptor` 同时声明默认绑定、属性、样式、Action 与 child policy，并提供按标签
查询和确定性全量枚举。工厂、Descriptor 与可选 `WidgetBindingAdapter` 属于同一注册项；
绑定运行时按 Widget ID 使用注册适配器，不再维护具体控件 downcast 链。自定义复合工厂
通过受限 `WidgetBuildContext` 递归构建子节点，子节点仍进入统一 ID、binding 与 command
索引。Descriptor 在注册时拒绝重复标签和不完整绑定元数据，构建前统一校验 None、Single、
OptionalSingle 等 child policy。

## Mesh 诊断快照

正常帧继续将 Widget 绘制输出合批为一个 `UiMesh`，避免为了诊断破坏 GPU 提交性能。
只有显式请求 `UiScene::mesh_snapshot` 时，`Renderer` 才记录绘制调用对应的具体 Widget，
并生成带 UUID、具体类型、父节点和独立 Mesh 的快照。无绘制输出的布局节点也会保留，
因此 DCC 导出可以重建活动 Widget Tree，而不是从合批结果猜测控件边界。

`UiMeshSnapshot::write_gltf` 输出 glTF 层级、控件 Mesh、原始 UV/Shader 属性、字体与图片
图集，并用当前 UI Shader 的 CPU 对应逻辑生成烘焙外观贴图。该接口属于显式诊断路径，
不参与常规帧缓存，也不改变 `UiMesh` 的合批契约。

## 布局与外观

`Panel`、`VBox`、`HBox`、`GridPanel` 和 `WrapBox` 专注于布局。视觉装饰通过
`Frame`/`FrameContainer` 组合，避免容器根据具体 Widget 类型分支。动态容器提供
`remove_child`、`pop`、`clear` 和受控的可变子节点访问，结构变化统一请求 Layout 失效。
`DockPanel` 的 splitter 使用 4 px 默认 sash 槽和独立扩展命中区，hover/active 采用编辑器
强调色；视觉宽度不再等于可拖拽宽度。

`ThemeDefinition` 聚合作者 sRGB 语义色、共享尺寸、排版和 `MotionTheme`，经验证后解析为
运行时 `Theme`；Frame 视觉由当前 Theme 即时派生，GPU 上传边界统一线性化颜色。运行时主题切换沿统一
Widget 遍历调用 `apply_theme`；显式 typed style 和声明式 CSS 高于主题默认值，不应在
切换时被静默覆盖。主题进入 Scene 前验证有限尺寸、不透明语义色和正文对比度，失败不会
替换当前主题。详见 [Theme](theme.md)。

默认字体属于构建必需资源：`build.rs` 在 Rust 编译前拒绝 Git LFS pointer、空壳文件、
无效 SFNT/TTC 目录与越界表记录。编译进 EUI 的默认字体因此可安全构造；应用动态提供的
字体资源通过 `FontManager`/`FontDatabase` 注册和匹配，Scene 的测量与绘制共享同一个字体
上下文。`FontAtlas` 只维护 glyph cache 和灰度纹理；字体缺失时按应用、系统 UI、系统
fallback、Cell 内置 fallback 的顺序解析。公开注册 API 返回 `FontLoadError`，不得 panic。
完整设计见[字体系统](fonts.md)。

## 与其他模块协作

- `math`：提供几何、颜色与 Path 等数学基础。
- `cell_graphics`：提供平台无关的 UI mesh 数据。
- `input`：产出平台无关的 `UiInputFrame`；`eui` 直接依赖并以单帧入口消费它，`input`
  不反向依赖 `eui`。
- `render`：消费 EUI 产生的网格与绘制状态。
- `eui_winit`：为桌面 EUI 应用复用事件循环、InputFrame、帧调度、IME 和 GPU 提交。
- `eui_components`：组合基础 Widget，提供工作区、项目浏览器、绘图和 Console 等展示单元；
  组合控件也可实现 Widget，但不属于本 crate 的控件目录。
- `eui_control`：提供 Control 适配；命令注册与宿主调度不进入基础 Widget。
- `app/*`：拥有业务状态同步；特殊平台生命周期可继续由应用组合根负责。

EUI 的通用 Inspector 不拥有领域对象或项目历史。作品宿主将连续编辑保留在临时 Draft，
确认后执行正式 Project Command；UiAction 和 ViewModel 同步不构成作品提交。
完整边界见[输入、命令与作品权威合同](../../docs/architecture/architecture-contract.md)。

文本命中、光标、选择和输入法位置的共享几何见 [文本编辑与排版几何](text-editing.md)。

Scene 的私有模块按索引与查找、焦点、事件路由、图层合成和语义/剪贴板协议分离；
`UiScene` 仍是统一入口。声明式 builder 内部分离 registry、builtin factories、bindings
和 style adapters，原注册、构建和绑定 API 继续由同一入口导出。

## 已构建 Widget 的包装入口

`UiDocument::build_with_theme_and_widget_transform` 在真实控件完成构造、CSS/主题样式、
ID、绑定与 SourceElementKey 登记后，且在挂入父控件之前调用通用 transform。
它不改 UiDocument 或 CSS 的选择器来源；普通 `build_with_theme` 行为不变。
回调可返回包装器，但必须保留原 source WidgetId 恰好一次，替换或重复该身份会拒绝构建。
Factory 合成节点也可能进入回调，调用者需要按作者源 key 集合筛选；DockItem 等仅布局元数据
不成为源 Widget。原控件和内层身份继续接收样式/绑定/语义，外层包装器接收父 Slot。

`BuildOutput::attachment_widget(source_widget)` 返回实际挂入父控件的 ID。`slot_parent`、
`slot_style_source` 和 `style_source` 的 Slot 查询接受源 ID；主题 Slot patch 始终应用实际
挂入父容器的边。包装器须实现正确的布局、遍历、可见性和 invalidation，不得用运行派生
属性写回作者正文。隐藏包装器保留内层身份；再次显示后恢复正常语义、焦点与几何。

## 声明式应用与作者验证

`DeclarativeUi` 组合 UiRuntime、构建索引与 ViewModel，统一执行 XML/CSS 构建和绑定同步。
新应用优先使用 `new_with_theme` 或 `with_shared_resources_and_theme`，使 CSS `token(...)`、
组件默认值和根 Canvas 从首帧起共享 Theme。profiled 构造函数分别观察 xml_parse、css_parse、
widget_build、root_setup、resource_setup 和 scene_bindings 阶段。

`UiDocument::validate_authoring` 复用正常构建器的结构、source-key、节点／深度预算、工厂、
样式与绑定检查，只返回验证结果，不向 Runtime 交付临时 Widget 树。私有 font measurement
context 使用无字体 database 的逻辑测量服务，不初始化平台字体、解析轮廓或进行真实 glyph
测量；派生几何被丢弃。作用域在嵌套和 panic 时恢复，没有公开的 global bypass 开关。
正常 build、Scene 和 Runtime 仍使用正式字体资源与测量，详见[字体系统](fonts.md)。

静态属性、标准绑定、Action 与布局 Slot 分开声明，不存在“有 Rust setter 就自动可 bind”的规则。
数据条目和内容包装器由父工厂解析，不能作为独立 Widget 工厂使用，见[总表](component-catalog.md)。

## 外部图像与宿主资源

`ExternalImage::new(ExternalImageId)` 将宿主 GPU 图像画入父布局安排的矩形，支持 tint、
期望尺寸和无障碍描述。Renderer 的外部图像及旋转绘制保留当前裁剪与绘制顺序。
EUI 不持有纹理或 GPU 对象；ID 是临时引用，不写入声明式作品文档，因此没有内置 XML 工厂。
该控件不捕获点击，相机交互、图像生产、资源退役与持续刷新由 Host 或外层组合控件负责。
生产与生命周期见[eui_winit GPU 回调](../../eui_winit/README.md#gpu-图像生产回调)。
