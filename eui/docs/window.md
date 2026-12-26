# Window：浮动窗口

需显式启用 `eui/floating-window` 或 `eui/all-widgets`；它控制 EUI 内部窗口，不控制操作系统 Host 窗口。
默认不编译，见[控件按需编译](widget-features.md)。

## 核心职责与入口

| 项目 | 说明 |
| --- | --- |
| 核心类型 | `Window` |
| 实现 | [控件源码](../src/widgets/window/mod.rs) |
| 职责与边界 | 同一 UI 场景内的移动、缩放和内容容器；不创建操作系统窗口。 |


`Window` 拥有通用的窗口位置、大小、内容 Panel 和标题栏交互，不依赖编辑器或运行模型。
默认保留原有可移动、可缩放、可折叠／关闭行为；最大化需要显式开启。

## 最大化与还原

`set_maximizable(true)` 显示标题栏最大化按钮，`maximize_button_bounds()` 返回按钮区域。
`set_maximized(bool)` 和 `is_maximized()` 提供程序入口；最大化范围使用最近一次
`layout`／`arrange` 分配的父区域，不调用系统全屏。首次布局前设置也会在布局时解析。

普通位置、尺寸在进入最大化时保留；最大化时窗口跟随父区域大小，禁止窗口拖动和边缘缩放。
还原后恢复保留的几何，并在当前父区域内夹取，不因宿主变小而把关闭按钮留在窗口外。
最大化时 `set_position`／`set_size` 更新待还原的普通几何，最大化显示本身保持填满父区域。
最大化／还原不替换内容 Panel 或子 Widget。

指针释放在对应按钮内才执行动作，移出释放与取消不切换状态。辅助功能树提供独立的
“最大化”／“还原”、“关闭”按钮，通过 Activate 走相同入口。状态切换请求同帧布局，
并沿既有 `Moved`／`Resized`／`Closed` 动作合同输出；`WindowEvent::maximized`
记录本次窗口状态变化，不新增作者命令或作品历史。

## 标题栏与样式

- `set_subtitle` 和 `set_title_icon` 增加弱化副标题及可选正式图标；声明式
  `subtitle`／`maximizable` 属性与之对应（`maximizable` 默认 false）。
- 主副标题以「·」分隔、按实际字形垂直居中，并在按钮之前的文字区域内裁剪，
  不换行挤压按钮。
- 默认样式为单表面工具窗：本体与标题栏同用 `surface`，标题栏 38px，
  下方以发丝线分层，圆角 12，阴影为黑 18%／blur 32。最大化时去圆角、
  阴影与边框。
- `WindowStyle::content_padding` 为 `Some` 时独立指定内容外留边；`None` 沿用旧 `padding`。
  默认值为 `Some((16, 14))`，`padding.x` 只管标题栏左右留边（默认 8）。
- `transparent_idle_chrome=true` 在空闲时隐藏按钮底板，只在悬停／按下时绘制状态，
  且为默认值：装饰按钮 26×26 幽灵态，图标 idle 为 `muted`、悬停转 `text`，
  关闭悬停／按下转 danger 系（`close_hover_background`／`close_hover_icon_color`）。
  折叠 chevron 与关闭 X 手绘，不依赖图标注册表；最大化／还原图标沿正式
  IconRequestCollector 和图集绘制。
- `subtitle_font_size`／`subtitle_text_color` 控制副标题；其余标题栏、按钮、边框和阴影
  继续使用既有 `WindowStyle` 字段。

Cell Editor 的样式与生命周期组合见
[UI 测试浮窗](../../app/cell_editor/docs/ui-test-window.md)。

回归入口为 `cargo test --locked -p eui --test window_maximize`。
