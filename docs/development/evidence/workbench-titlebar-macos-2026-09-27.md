# Workbench 标题栏 macOS 点击穿透回归

环境：Apple M4、macOS 原生 `Cell Editor` Overlay 标题栏、Retina 2×；
测试应用使用当前 `cell_editor_desktop` 二进制打包成临时 `.app`，未打开项目。

## 根因

修复前在右侧布局按钮双击：窗口从 2880×1800 变为 3420×2146。
宿主记录到两次按下均位于相同逻辑位置 `(1419, 17.5)`，应用命中都是 `Client`，
`OverlayTitleBarInteraction` 的结果均为 `None`。因此缩放来自 AppKit 对透明标题栏的
额外双击处理，单纯停止 EUI 事件传播或返回 `Client` 无法阻止。

## 最终验证

- 左侧 Primary、右侧 Panel 和 Secondary 按钮分别双击后，窗口均保持 2880×1800。
- Secondary 按钮单击折叠右侧属性面板，再单击恢复；窗口尺寸不变。
- macOS 原生绿色按钮的 Zoom 辅助动作仍能在 2880×1800 与 3420×2146 之间往返。
- 左侧按钮中心与系统第三个按钮中心在截图中相距约 24 逻辑像素，接近原生按钮间距。
- `eui_winit` 的 ZoomGate 只拦截同一交互区域 500ms 内、距离 5px 内的第二次点击
  所触发的一次 AppKit Zoom；普通 Client、超时点击和其它窗口不受影响。

相关源码：[macOS 适配](../../../eui_winit/src/macos_titlebar_zoom.rs)、
[Workbench 命中](../../../eui_components/src/workbench_bar.rs)。
AppKit 的窗口缩放代理合同见
[Apple `windowShouldZoom(_:toFrame:)`](https://developer.apple.com/documentation/appkit/nswindowdelegate/windowshouldzoom%28_%3Atoframe%3A%29)。
