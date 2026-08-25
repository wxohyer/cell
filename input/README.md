# input

`input` 是 Cell 对底层输入事件的语义化封装。它把 Winit 事件或直接注入的
`InputEvent` 映射为 Action，按 Context 优先级处理，再在每个应用帧生成一份只读的
`InputFrame`。业务代码因此可以查询 `player.jump`、`camera.look`，而不必散落地判断
`Space`、鼠标右键或触控板事件。

当前能力包括：

- `digital`、`axis1d`、`axis2d` 三种 Action；
- 键盘、鼠标键、纵向滚轮、二维滚动、指针位移、触控板捏合/旋转/滑动共 8 类 Binding；
- 可启停且有优先级的 Context，以及同时阻止低优先级 Action 和 EUI 文本注入的
  `consume`（适合全局快捷键）；
- UE Enhanced Input-inspired `hold`、`tap`、`chord` Trigger 状态机；
- 按下、保持、释放和同帧快速按下/释放的边缘保留；
- Winit 适配、`InputEvent` 直注入、逻辑像素指针/滚动坐标，以及包含
  Tab / Shift+Tab 焦点导航、四方向键和主/次鼠标键边沿在内的 EUI 输入收集；
- RON 解析、完整校验，以及可选的 `eui` / `ecs` 集成。

## 快速开始

创建 `input.ron`。`kind` 是 RON 枚举，必须写成不带引号的标识符；Binding 的
`type`、键位和鼠标键则是字符串。

```ron
(
    contexts: [
        (
            name: "gameplay",
            priority: 100,
            actions: [
                (
                    name: "player.jump",
                    kind: digital,
                    triggers: [(type: "tap", max_duration: 0.2)],
                    bindings: [(type: "keyboard", key: "Space")],
                ),
                (
                    name: "player.aim",
                    kind: digital,
                    bindings: [(type: "mouse_button", button: "Right")],
                ),
                (
                    name: "player.charged_shot",
                    kind: digital,
                    triggers: [
                        (type: "hold", duration: 0.5),
                        (type: "chord", action: "player.aim"),
                    ],
                    bindings: [(type: "mouse_button", button: "Left")],
                ),
                (
                    name: "camera.look",
                    kind: axis2d,
                    bindings: [
                        (
                            type: "pointer_delta",
                            button: "Right",
                            sensitivity: 0.5,
                        ),
                    ],
                ),
            ],
        ),
    ],
)
```

在事件循环中持续投递事件，并且每个应用帧只调用一次 `next_frame`：

```rust
use input::{InputFrame, InputManager};
use winit::event::WindowEvent;

let mut input = InputManager::new();
input
    .load_config_file("input.ron")
    .expect("输入配置应当有效");

fn handle_event(input: &mut InputManager, event: &WindowEvent) -> bool {
    // true 表示某个高优先级 Context 消费了这个语义输入事件。
    input.handle_window_event(event)
}

fn update(input: &mut InputManager, delta_seconds: f32) {
    let frame: InputFrame = input.next_frame_with_delta(delta_seconds);

    if frame.just_triggered("player.jump") {
        // 跳跃一次
    }
    let look = frame.axis2d("camera.look");
    // 使用 look……
}
```

`triggered` / `just_triggered` 查询 Trigger 的语义结果；`bool` / `axis1d` / `axis2d`
始终读取原始 Action 值。因此 Tap 在 release 帧可以是 `triggered == true`、
`bool == false`。宽松 getter 在 Action 存在时会做跨类型
转换，缺失时返回零值。需要发现配置或调用错误时，请使用严格查询 `try_bool` /
`try_axis1d` / `try_axis2d`；Action 不存在或类型不符时它们会返回 `None`。

## Cargo features

默认启用 `eui` 和 `ecs`：

| Feature | 作用 |
| --- | --- |
| `eui` | 启用 `UiInputFrame::apply(&mut eui::UiRuntime)` |
| `ecs` | 导出 `UiInputPlugin`，在启动时确保 `InputFrame` 和 `UiInputFrame` ECS 资源存在 |

只使用 Action 映射核心时可以关闭默认 feature：

```toml
[dependencies]
input = { path = "../input", default-features = false }
```

即使关闭 `eui`，`UiInputFrame` 及其只读查询仍然可用；只是没有依赖 EUI 的
`apply` 方法。`UiInputPlugin` 只负责创建默认资源，不会替宿主采集事件或自动写入每帧
快照。

EUI 应用应把 `UiInputFrame` 作为唯一输入边界。平台适配器可以在 `input` 内部消费
Winit 事件，但 Widget 和应用业务层不应接收原始 `WindowEvent`。Tab 与 Shift+Tab 会被
归一化为 `UiFocusNavigation::Next / Previous`，并在 `apply` 时驱动 EUI 的顺序焦点。

## 重构后的接口边界

底层事件和帧边缘必须经过 `InputManager` 做全局 Context 解析：用
`handle_window_event` / `handle_input_event` 投递，再用 `next_frame` 取样。
不再依赖旧版 `InputContext::handle_*` / `collect_snapshots` 的局部状态，因为它们
无法正确表达同名 Action 在多个 Context 之间的接力。

`InputManager::add_context` 现在返回
`Result<Option<InputContext>, InputConfigError>`：请处理类型冲突错误；返回的
`Some` 是同名且已被原子替换的旧 Context。

## 与 UE Enhanced Input 的关系

本 crate 借鉴 UE Enhanced Input 的 Action、Mapping Context 和 Trigger 概念，但不是
UE API 的复刻。Action 可配置多个 Trigger，它们按 AND 组合；当前支持按住达到阈值的
Hold、在时限内释放的 Tap，以及要求另一个语义 Action 已 Triggered 的 Chord。状态为
`TriggerState::None / Ongoing / Triggered`。通用 Modifier 管线尚未实现，只有 Binding
自带的 `scale` / `sensitivity`。

计时必须由宿主显式提供：每帧调用 `next_frame_with_delta(delta_seconds)`。兼容接口
`next_frame()` 等价于传入 `0.0`，所以不会凭墙钟时间推进 Hold/Tap。

参考：[Enhanced Input in Unreal Engine](https://dev.epicgames.com/documentation/unreal-engine/enhanced-input-in-unreal-engine)。

## 边界与依赖

- 核心输入处理依赖 `math` 和 winit，不拥有应用业务状态。
- `eui` 与 `ecs` 是可选集成 feature；关闭默认 feature 后可只使用 Action 核心。
- 宿主负责事件循环，并且每个应用帧只生成一次 `InputFrame`。

## 验证

```bash
cargo test -p input
```

## 进一步阅读

- [使用手册](docs/user-guide.md)：事件循环、查询、DPI、EUI/ECS 和直注入；
- [配置参考](docs/configuration.md)：完整 RON 结构、8 类 Binding 与类型矩阵；
- [设计说明](docs/design.md)：数据流、优先级、消费规则和帧生命周期。
