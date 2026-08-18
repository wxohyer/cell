# EUI 架构

## 职责

EUI 维护保留式 Widget Tree、布局状态、交互状态和绘制描述。应用负责平台生命周期，
render 负责 GPU 资源与提交。

## 帧流程

```text
归一化输入
    -> 命中测试与事件传播
    -> Widget 状态更新
    -> measure
    -> arrange
    -> 绘制描述与 UiMesh
    -> render 提交
```

Widget 通过 `WidgetInvalidation` 区分 `Paint` 与 `Layout`：纯外观变化跳过布局，只重建
绘制网格；尺寸或结构变化会重新布局当前活动树。容器通过统一的 `visit_children` 协议
暴露活动子节点，场景的交互更新、帧需求聚合和浮层遍历不再维护容器类型清单。

场景按普通内容、Picker/Dropdown popup、`Window`、Popover/Popconfirm/ContextMenu、
`Modal`、`Message` 的顺序合成浮层。每个高层浮层会剔除其覆盖范围内的低层字形，且
指针只分发给当前最高浮层路径；临时浮层的外部点击用于关闭浮层，不会穿透并激活背景控件。

滚动量、指针位置和控件尺寸统一使用逻辑像素，高 DPI 转换应在平台适配层完成。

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
- `input`：可选适配器把输入帧应用到 `UiRuntime`。
- `render`：消费 EUI 产生的网格与绘制状态。
- `eui_winit`：为桌面 EUI 应用复用事件循环、InputFrame、帧调度、IME 和 GPU 提交。
- `app/*`：拥有业务状态同步；特殊平台生命周期可继续由应用组合根负责。

EUI 只负责 ui 开发，是 UI 界面库，为其他项目交互界面提供服务。
