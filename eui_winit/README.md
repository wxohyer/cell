# eui_winit

`eui_winit` 是 EUI 桌面应用的正式平台集成层，统一装配 winit、`input`、`render` 和
EUI。它负责窗口和 surface 生命周期、逐帧 `InputFrame`、逻辑像素转换、帧调度、
cursor、IME、字体/图片 atlas 同步与网格提交。

窗口激活/失焦同样只经 `InputFrame` 进入 EUI：Host 不另存 Widget 焦点。失焦时 EUI
保留逻辑焦点用于返回窗口后的恢复，同时停止 IME 平台定位并隐藏焦点视觉。

应用实现 `EuiApplication`，只接收语义输入快照和 EUI `UiFrame`。原始
`winit::WindowEvent` 不会穿过应用接口；应用专属快捷键和手势通过 `InputConfig`
声明并从 `InputFrame` 查询。

`EuiApplication::frame_policy` 提供三种前台绘制策略：`Dirty`、`Fixed { fps }` 和 `Max`。
Dirty 模式在输入、Widget 失效或动画期间继续绘制，树恢复干净后进入事件等待；固定帧率
使用单调时钟推进 deadline；Max 只在前台活动窗口使用最大速率，失焦窗口仍按后台帧率
节流。应用可以通过 `eui_control::UiFrameControl` 将这些策略注册成统一的 `ui.frame`
Control 命令。

每次 surface 成功提交后，Host 通过 `EuiApplication::observe_host_frame` 提供
`HostFrameStats`。其中包含相邻重绘间隔、CPU 侧本帧耗时和 EUI Renderer 的真实提交
计数；它不包含 GPU timestamp，也不代表 GPU 实际执行耗时。

## 边界

- `eui` 继续只负责 Widget、布局、事件传播和绘制描述；
- `input` 是全部平台输入的适配和语义化入口；
- `render` 负责 GPU surface 和 EUI mesh 提交；
- `eui_winit` 只组合上述正式模块，不拥有应用业务状态；
- Desktop 与 Web 共用相同 `FramePolicy` 语义；Web 由浏览器事件循环决定 Max 的实际上限。

## 验证

```bash
cargo test -p eui_winit
cargo run -p layout
cargo run -p widgets
```

窗口交互、滚动、IME 和高 DPI 仍需启动应用实际检查。
