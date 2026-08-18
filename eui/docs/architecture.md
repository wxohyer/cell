# EUI 架构

## 职责

EUI 维护保留式 Widget Tree、布局状态、交互状态和绘制描述。应用负责平台生命周期，
render 负责 GPU 资源与提交。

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
还包含显式指针捕获/释放；旧 `UiFrame` 控件事件数组仅由独立兼容适配器从 Action 流派生。

Pointer、Wheel、Key、Text、IME、Focus 与 Command 共享 Capture/Target/Bubble 路由。
Widget 还通过通用协议声明命中可见性、子节点裁剪、表面优先命中、浮层 viewport、IME
光标矩形和活动/全部子节点遍历；因此 Scene 的生产路径不需要识别具体控件 Rust 类型。
尚未迁移的拖动控件暂时保留 pointer down 自动捕获的兼容回退；显式 `EventContext`
捕获是新控件的权威入口。pointer up 始终由 Scene 兜底释放；若指针流异常结束，Scene
先向捕获目标发送 Pointer Cancel，再清理捕获路径和控件瞬态状态。
统一事件内核的后续迁移约束见
[ADR-0011](../../docs/adr/0011-eui-runtime-foundations.md)。

`OverlayManager` 是 Popup、`Window`、Popover/Popconfirm/ContextMenu、`Modal` 和
`Message` 的权威浮层栈。每个条目记录 owner、边界、指针策略、关闭策略、焦点作用域和
堆叠上下文路径；绘制顺序、最高层命中阻断和 Modal FocusScope 都读取同一份栈。
Window/Modal 内的 Popup 排在所属表面之上，但整个上下文仍低于后打开的同级表面。

`UiMesh::draw_ranges` 保留几何、图片和文字的原始提交顺序，GPU 按这些区段逐段绘制。
浮层不再删除其矩形下方的字形，Portal owner 在普通树绘制时被延后，并只在全局浮层
阶段绘制一次。

滚动量、指针位置和控件尺寸统一使用逻辑像素，高 DPI 转换应在平台适配层完成。Panel 与
ScrollView 都通过 `Widget::handle_scroll` 接入，并共用滚动度量、thumb 几何、轨道点击、
拖拽和取消状态机；两者只保留多子垂直容器与单子视口的结构差异。

声明式 XML 的内置标签和应用自定义标签统一由 `WidgetFactoryRegistry` 查询。
`WidgetDescriptor` 同时声明默认绑定、属性、样式、Action 与 child policy，并提供按标签
查询和确定性全量枚举；构建器不再维护独立的 binding tag match。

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
`Frame`/`FrameContainer` 组合，避免容器根据具体 Widget 类型分支。

`Theme` 聚合语义色、共享尺寸、Frame 视觉和 `MotionTheme`。运行时主题切换沿统一
Widget 遍历调用 `apply_theme`；显式 typed style 和声明式 CSS 高于主题默认值，不应在
切换时被静默覆盖。详见 [Theme](theme.md)。

## 与其他模块协作

- `math`：提供几何、颜色、描边、Path 和 UI mesh 类型。
- `input`：产出平台无关的 `UiInputFrame`；`eui` 直接依赖并以单帧入口消费它，`input`
  不反向依赖 `eui`。
- `render`：消费 EUI 产生的网格与绘制状态。
- `eui_winit`：为桌面 EUI 应用复用事件循环、InputFrame、帧调度、IME 和 GPU 提交。
- `app/*`：拥有业务状态同步；特殊平台生命周期可继续由应用组合根负责。

EUI 只负责 ui 开发，是 UI 界面库，为其他项目交互界面提供服务。
