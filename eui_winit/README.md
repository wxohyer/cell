# eui_winit

`eui_winit` 是 EUI 桌面应用的正式平台集成层，统一装配 winit、`input`、`render` 和
EUI。它负责窗口和 surface 生命周期、逐帧 `InputFrame`、逻辑像素转换、帧调度、
cursor、IME、字体/图片 atlas 同步与网格提交。

窗口激活/失焦同样只经 `InputFrame` 进入 EUI：Host 不另存 Widget 焦点。失焦时 EUI
保留逻辑焦点用于返回窗口后的恢复，同时停止 IME 平台定位并隐藏焦点视觉。

应用实现 `EuiApplication`，只接收语义输入快照和 EUI `UiFrame`。原始
`winit::WindowEvent` 不会穿过应用接口；应用专属快捷键和手势通过 `InputConfig`
声明并从 `InputFrame` 查询。

每次 surface 成功提交后，Host 通过 `EuiApplication::observe_host_frame` 提供
`HostFrameStats`。其中包含相邻重绘间隔、CPU 侧本帧耗时和 EUI Renderer 的真实提交
计数；它不包含 GPU timestamp，也不代表 GPU 实际执行耗时。

## 边界

- `eui` 继续只负责 Widget、布局、事件传播和绘制描述；
- `input` 是全部平台输入的适配和语义化入口；
- `render` 负责 GPU surface 和 EUI mesh 提交；
- `eui_winit` 只组合上述正式模块，不拥有应用业务状态；
- Web 生命周期暂不由本 crate 提供。

## 验证

```bash
cargo test -p eui_winit
cargo run -p layout
cargo run -p widgets
```

窗口交互、滚动、IME 和高 DPI 仍需启动应用实际检查。
