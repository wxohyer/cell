# ADR-0014：EUI Console 抽屉与宿主帧策略分层

- 状态：Accepted
- 日期：2026-08-19

## 背景

多个 Cell 应用需要 UE 风格的底部 Console，也需要在固定帧率、最大帧率和按失效绘制
之间切换。如果每个应用自行实现浮层、命令解析和 redraw loop，会形成不同的图层、焦点
和调度语义。

## 决策

- `eui_components::ConsoleDrawer` 只负责可复用表现、子控件和展开动画；它作为
  `CustomWindow` portal 接入 EUI 全局 Overlay Manager。
- `cell_console::ConsoleSession` 继续负责脱敏历史和结构化输出，应用组合根完成
  `ConsoleLine -> LogEntry` 投影并提交命令。
- `render::FramePolicy` 定义 `Dirty`、`Fixed` 和 `Max`；`FrameScheduler` 是 deadline、
  前后台节流和空闲休眠的唯一执行者。
- `eui_control::UiFrameControl` 注册单一命名空间命令
  `ui.frame <status|fixed FPS|max|dirty>`，通过无锁原子状态把策略交给宿主。
- `eui_winit::EuiApplication::frame_policy` 是应用向平台宿主提供当前策略的边界。

## 后果

- Console 不会绕过 Core 权限、历史和未来远程入口，也不会提供 OS Shell。
- 下拉菜单低于 Console，Modal 和 Message 高于 Console；组件之间不再依赖插入顺序决定
  覆盖关系。
- Dirty 模式仍在 EUI 动画或应用显式连续工作期间推进帧，工作结束后自动返回等待。
- 应用只需装配组件、会话和 `UiFrameControl`，不复制帧循环。

## 替代方案

- 把命令直接放进 `eui`：会污染基础 Widget 层并反向依赖 Control。
- 由每个应用直接操作 winit `ControlFlow`：会重复前后台和 Web 调度规则。
- 使用三个独立命令：发现、补全和后续扩展不如统一的 `ui.frame` 命名空间稳定。
