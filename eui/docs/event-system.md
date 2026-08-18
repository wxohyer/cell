# EUI 事件系统

## 传播阶段

指针事件先命中测试得到从根节点到目标控件的路径，然后依次执行：

1. Capture：从根向目标传播；
2. Target：只处理目标控件；
3. Bubble：从目标向根返回。

控件可以通过 `EventContext::stop_propagation` 终止后续传播。

当前 `UiEventKind` 只覆盖 Pointer。Button、Picker、文本编辑等内置控件仍由场景的兼容
交互分支驱动，并通过 `UiFrame` 的控件专用事件数组输出；这不是已经完成的统一事件模型。
Keyboard、Text、IME、Focus 和 Command 接入同一路由的目标与迁移约束见
[ADR-0011](../../docs/adr/0011-eui-runtime-foundations.md)。

## 指针捕获

Widget 在 pointer down 后可以捕获指针，直到 pointer up 或取消。Slider、Scrollbar、
窗口拖动等操作即使移出原命中区域也应继续收到事件，并在结束时可靠释放捕获。

## 焦点与文本

- `input::UiInputFrame` 把 Tab / Shift+Tab 转换为向前/向后的焦点导航，不把原始
  `WindowEvent` 暴露给 EUI 或应用控件。
- 场景分别维护逻辑焦点与 `focus_visible`：指针点击可以建立文本编辑所需的逻辑焦点，
  但只有键盘顺序导航显示焦点视觉；导航到末端后会循环。
- 文本输入由当前逻辑焦点控件消费，焦点描边只读取 `focus_visible`。
- 光标位置依据实际字体测量结果计算，不使用固定字符宽度。
- 窗口失焦时，应用适配层应清理按键、指针捕获和相关输入状态。

## 滚动

`UiRuntime::scroll` 接收逻辑像素滚动量，优先滚动指针下最内层可滚动容器。平台层
负责把鼠标滚轮和触控板事件转换为统一输入。
