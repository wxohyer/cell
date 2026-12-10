# input

`input` 是 Cell 对底层输入事件的语义化封装。它把 Winit 事件或直接注入的
`InputEvent` 映射为 Action，按 Context 优先级处理，再在每个应用帧生成一份只读的
`InputFrame`。业务代码因此可以查询 `player.jump`、`camera.look`，而不必散落地判断
`Space`、鼠标右键或触控板事件。

当前能力包括：

- `digital`、`axis1d`、`axis2d` 三种 Action；
- 键盘、修饰键组、鼠标键、纵向滚轮、二维滚动、指针位移、触控板捏合/旋转/滑动共 9 类 Binding；
- 可启停且有优先级的 Context，以及同时阻止低优先级 Action 和 EUI 文本注入的
  `consume`（适合全局快捷键）；
- UE Enhanced Input-inspired `hold`、`tap`、`chord` Trigger 状态机；
- 按下、保持、释放和同帧快速按下/释放的边缘保留；
  瞬时 Chord 按事件次序保留真实重叠的触发边沿；同帧先松开修饰键、再按普通键不会
  被拼成组合键。Hold/Tap 计时仍只在应用帧边界推进。
- Winit 适配、`InputEvent` 直注入、逻辑像素指针/滚动坐标，以及包含
  Tab / Shift+Tab 焦点导航、四方向键和主/次鼠标键边沿在内的 EUI 输入收集；
- RON 解析、完整校验，以及可选的 `ecs` 集成。

平台Host可用`seed_window_focus`为首次接入补入真实采样的焦点事实；一旦已收到平台事件，
后续采样不会覆盖或重排该事实。`observe_window_focus`是非winit Host接入真实激活/失焦的
相同Input边界，失焦继续清理键鼠状态与租约；这些API均不激活窗口或批准运行权限。
`UiInputFrame::diagnostic_batch`仅是可选诊断关联，默认None，不改变事件顺序、消费或作品身份。

`modifier` Binding 显式表达不分左右的 `alt`、`control`、`shift`、`command` 组，例如
`(type: "modifier", modifier: "alt")`。Window adapter 把真实 `ModifiersChanged` 原子
快照映射为 `InputEvent::Modifier`；无需同时收到物理 KeyboardInput，也不会合成左右
KeyCode。旧 `keyboard` Binding 仍只消费真实侧键，失焦和内容输入退休清理组状态。
直接回放修饰键组应投递 `InputEvent::Modifier`，不以 AltLeft 等物理事件冒充平台组事实。

`InputFrame::modifier_mask` 只返回当前唯一启用、无 Trigger、纯修饰键组数字动作的
配置 OR mask；停用、移除、歧义、混合键绑定或可能被更高优先级消费时返回 None。
窄 Input adapter 可用该配置解释当前有序指针事件的修饰键快照，避免用帧末 held 状态
重解释较早的点击。此接口只提供配置事实，不授予项目权限，也不替代确认命令校验。

Cell Editor 的受管理蓝图断开指针绑定要求可用的纯 Modifier mask；mask 不可用时
即使帧末 Action active 也拒绝解释为断开。自定义的旧 Keyboard-only 断开配置应迁移
为 `modifier` Alt/Control；其它物理键绑定不受影响。独立、未管理的视图仍可接收明确
的设备无关断开动作 bool，生产与测试不再使用不同的硬编码修饰键回退。

## 快速开始

配置只读写 `schema_id = cell.input_config`、`schema_version = 1`，两个头字段必填；
旧无头 RON、旧 Action 类型别名和未知版本明确拒绝。内存 `InputConfig` 仍只保存 Context
配置，默认值和程序化构造不需要另建持久权威。`Serialize` 先校验并输出同一当前信封。

创建 `input.ron`。`kind` 是 RON 枚举，必须写成不带引号的标识符；Binding 的
`type`、键位和鼠标键则是字符串。

```ron
(
    schema_id: "cell.input_config",
    schema_version: 1,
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

默认启用 `ecs`，导出 `UiInputPlugin` 并在启动时确保 `InputFrame` 和
`UiInputFrame` ECS 资源存在。关闭默认 feature 可只使用输入核心；`UiInputFrame`
仍然可用。该 crate 不依赖 EUI，宿主负责采集事件并更新每帧资源。

`UiInputFrame::events()` 保留事件的到达顺序。每个 `UiInputEvent` 包含当时的指针位置、
按键状态与修饰键；事件不引用 WidgetId。文本、IME、键盘、编辑命令、指针、滚动与窗口
焦点变化具有独立条目。帧取出后清空瞬时序列，保留按住状态。

`UiInputEvent::key_binding` 提供适合组合键匹配的按键身份和按下/释放配对信息，与 Widget
使用的逻辑按键或编辑命令保留在同一有序事件中。`KeyBindingOnly` 表示只有绑定边沿，
例如平台返回死键，或更高优先级的 Input Context 消费了一个已跟踪键的释放。
小键盘保留其物理键身份供视口快捷键使用，并沿用同一条文本输入路径。macOS 的精确滚动
保留 `TouchpadScroll` 来源，接收方可以识别双指手势，其余控件仍按普通滚动处理。

现有计数与布尔 getter 是供宿主查询的聚合信息，不具备顺序信息。
`supply_paste_text` 把同步宿主读取到的文字附加到原位置的 Paste 事件。

## Editor 接入约束

[统一 Editor 边界契约](../docs/architecture/editor-interaction-command-contract.md)区分平台事件、
归一化输入和设备无关意图。UiInputFrame 的按键/指针条目只供输入路由、通用 Widget 与窄输入适配
内部消费；上层不能据聚合 pointer_down / pressed / released 决定领域 Draft 的提交。
复杂手势和命中到编辑意图的转换可由窄适配器组合纯求解器完成，不将 EUI、领域或 Project 依赖引入 input。

## InputManager 接口边界

底层事件和帧边缘必须经过 `InputManager` 做全局 Context 解析：用
`handle_window_event` / `handle_input_event` 投递，再用 `next_frame` 取样。
不要按 Context 单独取样：同名 Action 可在多个 Context 之间接力。

`InputManager::add_context` 返回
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
- `ecs` 是可选集成 feature；关闭默认 feature 后可只使用 Action 核心。
- 宿主负责事件循环，并且每个应用帧只生成一次 `InputFrame`。

## 验证

```bash
cargo test --locked -p input
```

## 进一步阅读

- [使用手册](docs/user-guide.md)：事件循环、查询、DPI、EUI/ECS 和直注入；
- [配置参考](docs/configuration.md)：完整 RON 结构、9 类 Binding 与类型矩阵；
- [设计说明](docs/design.md)：数据流、优先级、消费规则和帧生命周期。
