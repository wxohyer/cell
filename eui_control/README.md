# eui_control

`eui_control` 是 `cell_core::control` 与 EUI 宿主策略之间的正式适配层。它不包含 Widget、
窗口生命周期或 GPU 提交，也不让 `render`、`eui`、`eui_winit` 反向依赖 Control。

当前提供 `UiFrameControl`，统一注册并执行：

```text
ui.frame status
ui.frame fixed <fps>
ui.frame max
ui.frame dirty
```

- `fixed`：以前台目标帧率连续绘制；
- `max`：活动前台窗口以平台允许的最大速率绘制；
- `dirty`：输入、失效或动画期间绘制，空闲后休眠。

应用持有 `UiFrameControl`，把 `policy()` 返回给 `eui_winit::EuiApplication::frame_policy`。
命令仍通过 `ControlService` 执行，因此权限、历史和未来远程入口不会形成第二套系统。
