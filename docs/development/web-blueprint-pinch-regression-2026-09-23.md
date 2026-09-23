# Web 蓝图双指捏合缩放回归

2026-09-23，源码基线 `main@9d2b98e`。问题：Web 蓝图画布的 pinch 缩放不生效。

回归发生在输入路由：`691f910fd` 之后 PixelDelta 被绑定为画布平移，并抑制同帧 EUI
Wheel 的缩放。浏览器把双指捏合送为带 `ctrlKey` 的像素 WheelEvent；winit 0.30.13 Web
宿主只转发为 `MouseWheel`，未保留该标记，也不发送 `PinchGesture`。因此捏合变成平移，
winit 又阻止浏览器默认页面缩放。原生 macOS 的 `PinchGesture` 路径与此不同。

修复在 `eui_winit` Web canvas 的捕获阶段区分 `Ctrl+Wheel`，转换为统一
`InputEvent::TouchpadPinch`，请求下一帧；同一 DOM 事件不再进入 winit 的像素 Wheel
处理。普通 Wheel 不拦截，应用现有的蓝图/UI 缩放语义不变。监听器在宿主释放时移除。

验证：

- Web 与 workspace/all-targets 编译通过；`eui_winit` 捏合方向/边界单测通过。
- 在本机 Chrome 的独立 `Blueprint latency acceptance` 项目，用 CDP 模拟 `Ctrl+Wheel`
  对蓝图画布放大、缩小，节点尺寸与锚点随之变化；无 Ctrl 的像素 Wheel 保持节点尺寸，
  只移动画布。没有修改蓝图作品正文。
- 既有 Blueprint 语义导航测试验证滚轮缩放、重复 Wheel 抑制及文档不被相机修改；
  InputManager 的触控板/滚动绑定测试验证事件归一化。

本机合成事件覆盖 Chrome `Ctrl+Wheel` 路径；用户在实际触控板及公开 Site 上仍需确认。
