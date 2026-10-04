# 输入模块使用手册

## 1. 选择 Cargo features

`input` 默认启用 `ecs`。普通 Cell 应用可直接依赖：

```toml
[dependencies]
input = { path = "../input" }
```

只需要 Action 映射，不需要 EUI 和 ECS 集成时：

```toml
[dependencies]
input = { path = "../input", default-features = false }
```

也可以在关闭默认项后单独启用一个 feature：

```toml
input = { path = "../input", default-features = false, features = ["ecs"] }
```

`ecs` 提供 `UiInputPlugin`。核心类型 `InputManager`、`InputEvent`、`InputFrame`
和 `UiInputFrame` 不依赖该 feature，也不依赖 EUI。

## 2. 加载配置

最常见的方式是加载 RON 文件：

```rust
use input::InputManager;

let mut input = InputManager::new();
input
    .load_config_file("assets/input.ron")
    .expect("加载输入配置");
```

已有字符串或其它 `Read` 数据源时，可以先解析再应用：

```rust
use input::{InputConfig, InputManager};

let source = include_str!("../assets/input.ron");
let config = InputConfig::from_ron_str(source).expect("解析输入配置");

let mut input = InputManager::new();
input.apply_config(config).expect("应用输入配置");
```

`apply_config` 是原子的：校验或编译失败时，Manager 继续使用上一份 Context。完整 RON
字段、8 类 Binding、3 类 Trigger、类型矩阵和错误列表见[配置参考](configuration.md)。

一个可直接加载的 Tap + Hold/Chord 配置如下：

```ron
(
    format_generation: "cell-baseline-1",
    schema_id: "cell.input_config",
    schema_version: 1,
    contexts: [(
        name: "gameplay",
        priority: 100,
        actions: [
            (
                name: "player.aim",
                kind: digital,
                bindings: [(type: "mouse_button", button: "Right")],
            ),
            (
                name: "player.dodge",
                kind: digital,
                triggers: [(type: "tap", max_duration: 0.2)],
                bindings: [(type: "keyboard", key: "Space")],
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
        ],
    )],
)
```

也可以用 Rust API 构建同样的配置：

```rust
use input::{
    ActionConfig, ActionKind, BindingConfig, ContextConfig, InputConfig, InputManager,
    TriggerConfig,
};

let config = InputConfig {
    contexts: vec![
        ContextConfig::new("gameplay")
            .with_priority(100)
            .with_action(
                ActionConfig::new("player.jump", ActionKind::Digital)
                    .with_binding(BindingConfig::Keyboard {
                        key: "Space".to_owned(),
                        scale: 1.0,
                    })
                    .with_trigger(TriggerConfig::Tap { max_duration: 0.2 })
                    .consuming(),
            ),
    ],
};

let mut input = InputManager::new();
input.apply_config(config).expect("配置应当有效");
```

如果只想增量增加一个 Context，可先调用 `InputContext::from_config`，再用
`InputManager::add_context` 加入。这两个调用都返回 `Result`：前者完整校验单个
Context，后者再检查它与现有 Context 的同名 Action 类型。`add_context` 成功时返回
`Option<InputContext>`；同名 Context 会被原子替换并通过 `Some` 返回旧值。需要整组
切换时使用 `apply_config`，它会在完整编译成功后一次替换所有 Context。替换时仍激活
的旧 Action 会在下一份快照得到 `Completed`；本帧已经发生但尚未取样的边缘也会保留。
如果同一 Action 仍处于活动状态或有待交付边缘，则不能在这次重载中改变它的 `kind`；
先交付旧生命周期快照后再重载即可。

Chord 需要按完整 Action 集合校验依赖。跨 Context 引用应使用 `apply_config`；单独调用
`InputContext::from_config` 时，被引用 Action 必须也在该 Context 中。

## 3. 接入 Winit 事件循环

初始化时传入窗口 DPI 倍率，然后把每个 `WindowEvent` 交给 Manager：

```rust
use input::InputManager;
use winit::event::WindowEvent;
use winit::window::Window;

fn initialize_pointer_scale(input: &mut InputManager, window: &Window) {
    input.set_pointer_scale_factor(window.scale_factor() as f32);
}

fn on_window_event(input: &mut InputManager, event: &WindowEvent) -> bool {
    if let WindowEvent::ScaleFactorChanged { scale_factor, .. } = event {
        input.set_pointer_scale_factor(*scale_factor as f32);
    }

    // 返回 true 表示某个 Context 消费了由该窗口事件产生的语义输入。
    input.handle_window_event(event)
}
```

Manager 处理的语义事件包括物理键盘键、鼠标键、鼠标滚轮、指针位移、触控板捏合、
旋转与滑动。它还会为 EUI 收集 IME 文本、逻辑键、主鼠标键、指针状态和二维滚动。
只有
`PhysicalKey::Code` 会进入可配置 Action；逻辑键和文本用于 UI。

### DPI 与坐标

`CursorMoved` 的物理像素位置会除以 `pointer_scale_factor`，所以
`InputFrame::pointer_position()`、UI 指针位置和 `pointer_delta` 都使用逻辑像素。倍率
变化会清除上一光标基线；之后第一个 `CursorMoved` 只建立新基线，不产生错误的大幅
delta。`ScaleFactorChanged` 不会由 Manager 自动修改倍率，宿主必须像上例一样调用
setter。

传给 `set_pointer_scale_factor` 的值必须有限且大于零，否则会按 `1.0` 处理。
`PixelDelta` 滚动会除以该倍率成为逻辑像素，`LineDelta` 和触控板手势保持原单位。

收到 `WindowEvent::Focused(false)` 时，Manager 会清除光标基线、鼠标按键和各
Context 的持续状态。此前激活的 Action 会在下一份快照得到一帧 `Completed`，按住的
EUI 主指针也会得到 release。禁用、移除、替换 Context 或成功整组重载配置时，受影响
且不再由其它 Context 接管的 Action 也遵循这一完成语义。

## 4. 每个应用帧生成一次快照

同一应用帧的全部窗口事件投递完后生成一次快照。使用 Hold/Tap 时，把该应用帧的秒数
传给 `next_frame_with_delta`：

```rust
use input::{InputFrame, InputManager};

fn begin_update(input: &mut InputManager, delta_seconds: f32) -> InputFrame {
    input.next_frame_with_delta(delta_seconds)
}
```

`next_frame()` 保留给旧调用方，等价于 `next_frame_with_delta(0.0)`：它仍会取样和清空
瞬时 Binding，但不会推进 Hold/Tap 计时。无效或负 delta 也按零处理。

把返回的同一个 `InputFrame` 传给游戏逻辑、相机、UI 和 ECS。不要让不同子系统各自
调用 `next_frame`，因为该调用会清空滚轮、pointer delta 和触控板手势等瞬时值。

持续型与瞬时型 Binding 的区别是：

| 类型 | Binding | 帧行为 |
| --- | --- | --- |
| 持续型 | `keyboard`、`mouse_button` | 按下状态一直保留到 release、Context 重置或失焦 |
| 瞬时型 | `mouse_wheel`、`pointer_scroll`、`pointer_delta`、`touchpad_pinch`、`touchpad_rotate`、`touchpad_swipe` | 帧内累加，当前快照取样后清零 |

## 5. 查询 Action

### 宽松查询

```rust
let jump_down = frame.bool("player.jump");
let move_x = frame.axis1d("player.move_x");
let look_delta = frame.axis2d("camera.look");
```

`bool`、`axis1d`、`axis2d` 是兼容旧代码的宽松 getter。Action 存在时按下表转换；
Action 不存在时返回对应零值：`false`、`0.0`、`Vec2::ZERO`。

| 原始值 | `bool` | `axis1d` | `axis2d` |
| --- | --- | --- | --- |
| `Bool(v)` | `v` | `true -> 1.0`，`false -> 0.0` | `true -> (1, 0)`，`false -> (0, 0)` |
| `Axis1D(v)` | `v > 0.5` | `v` | `(v, 0)` |
| `Axis2D(v)` | `v.length_squared() > 1e-6` | `v.x` | `v` |

宽松转换适合旧调用方和明确需要转换的逻辑，但可能掩盖拼写或类型错误。新代码若期望
固定 Action 类型，应优先使用严格 getter。

### 严格查询

需要区分“真实零值”和“查询失败”时使用 `try_*`：

```rust
let move_x = frame
    .try_axis1d("player.move_x")
    .expect("player.move_x 必须存在且为 axis1d");

assert_eq!(frame.try_bool("player.move_x"), None); // 类型不匹配
assert_eq!(frame.try_bool("missing.action"), None); // Action 不存在
```

严格 getter 包括 `try_bool`、`try_axis1d`、`try_axis2d`。还可以使用：

| 方法 | 结果 |
| --- | --- |
| `action(id)` | `Option<&InputActionSnapshot>`，可读取完整公开快照 |
| `triggered(id)` / `active(id)` | Trigger 条件当前是否满足；缺失时为 `false` |
| `action(id).trigger_state()` | `None` / `Ongoing` / `Triggered` |
| `just_triggered(id)` | 本帧是否出现开始边缘 |
| `just_released(id)` | 本帧是否出现完成边缘 |
| `phase(id)` | `Option<ActionPhase>` |
| `actions()` | 遍历当前快照中的全部 Action |
| `len()` / `is_empty()` | Action 快照数量 |
| `pointer_position()` | 最后已知的逻辑像素光标位置 |

未配置 Trigger 时，`triggered` 保持原来的值驱动语义：Digital 为 `true`、Axis1D
非零或 Axis2D 非零向量即触发。配置 Trigger 后，它代表组合条件已满足；原始值仍由
`bool` / `axis1d` / `axis2d` 读取。Tap 在 release 快照中常见
`triggered("player.dodge") == true` 而 `bool("player.dodge") == false`。

## 6. ActionPhase 和同帧快速点击

普通按住流程如下：

```rust
use input::ActionPhase;

match frame.phase("player.jump") {
    Some(ActionPhase::Started) => { /* 刚按下 */ }
    Some(ActionPhase::Ongoing) => { /* 仍按住 */ }
    Some(ActionPhase::Completed) => { /* 刚释放 */ }
    Some(ActionPhase::Idle) | None => {}
}
```

阶段优先顺序为 `Completed`、`Started`、`Ongoing`、`Idle`。如果在一次
`next_frame` 前先收到 press 再收到 release，两个边缘都会保留：

```rust
assert!(!frame.bool("player.jump"));
assert!(frame.just_triggered("player.jump"));
assert!(frame.just_released("player.jump"));
assert_eq!(frame.phase("player.jump"), Some(ActionPhase::Completed));
```

上例只适用于未配置 Trigger 的兼容行为。配置 Tap 后，状态机会使用
`max_duration` 判断 release 是否满足条件；成功时 release 快照为 `Triggered`，下一帧
产生 `Completed`。Hold 在阈值前的 `phase` 为 `Ongoing`，达到阈值时为 `Started`；
Chord 在自身原始值激活但依赖 Action 未触发时也是 `Ongoing`。

## 7. Context 优先级与消费

Context 的 `priority` 越大越先处理；同优先级保持加入顺序。运行时可以切换：

```rust
assert!(input.set_context_enabled("menu", true));
assert!(input.set_context_enabled("gameplay", false));
```

返回 `false` 表示没有这个名称。Context 状态改变时会重置内部值，避免粘键。
如果禁用或移除 Context 使一个此前激活的 Action 消失，下一份快照会为它保留一帧
`Completed`，业务可以正常执行释放清理。

Action 设置 `consume: true` 后，只要事件命中其 Binding，就不会继续送给更低优先级
Context。即使重复 key-down 没有改变值，也仍会消费。同一个 Context 内的其它 Action
仍然能看到该事件。keyboard/mouse-button release 即使被消费也会继续广播到低优先级
Context，以清理它们此前可能保存的按下状态；处理函数仍返回 `true`。

同名 Action 可以出现在不同 Context，但必须使用相同 `kind`。高优先级的同名 Action
处于激活状态时优先；它未激活时，低优先级 Context 的激活值仍可进入快照。

典型的菜单抢占配置：

```ron
(
    format_generation: "cell-baseline-1",
    schema_id: "cell.input_config",
    schema_version: 1,
    contexts: [
        (
            name: "menu",
            priority: 1000,
            enabled: true,
            actions: [
                (
                    name: "menu.confirm",
                    kind: digital,
                    consume: true,
                    bindings: [(type: "keyboard", key: "Enter")],
                ),
            ],
        ),
        (
            name: "gameplay",
            priority: 100,
            actions: [
                (
                    name: "player.interact",
                    kind: digital,
                    bindings: [(type: "keyboard", key: "Enter")],
                ),
            ],
        ),
    ],
)
```

## 8. 直接注入 InputEvent

测试、输入回放和非 Winit 后端可直接构造底层事件：

```rust
use input::{InputEvent, InputManager, ScrollUnit};
use math::Vec2;
use winit::event::ElementState;
use winit::keyboard::KeyCode;

let mut input = InputManager::new();

let consumed = input.handle_input_event(InputEvent::keyboard(
    KeyCode::Space,
    ElementState::Pressed,
));
let _ = input.handle_input_event(InputEvent::PointerDelta(Vec2::new(3.0, -2.0)));
let _ = input.handle_input_event(InputEvent::pointer_scroll(
    Vec2::new(12.0, -8.0),
    ScrollUnit::Pixel,
));
let frame = input.next_frame();
```

`InputEvent` 提供 `Keyboard`、`MouseButton`、`PointerDelta`、`PointerScroll`、
兼容用 `MouseWheel`、`TouchpadPinch`、`TouchpadRotate`、`TouchpadSwipe`。
`pointer_scroll` 保留二维增量及 Line/Pixel 单位；`keyboard`、`mouse_button` 和
`pointer_scroll` 有便捷构造函数。

直注入鼠标键时 Manager 仍会维护“当前按下的鼠标键”，因此带 `button` 门控的
`pointer_delta` 可以正常工作。直注入不会更新 Winit 光标位置，也不会收集 EUI 文本或
逻辑键；这些属于 `handle_window_event` 适配层。包含 NaN 或正负无穷的轴/向量事件会
被忽略并返回 `false`，不会污染 Action 状态。

## 9. EUI 集成

宿主把 `frame.ui().events()` 的有序事件交给 EUI 输入适配层；
输入模块不直接调用 UiRuntime。正式窗口装配见 `eui_winit`。

UI 收集器支持：

- 指针移动/离开、左键按下/释放及跨帧 `pointer_down`；
- 横向/纵向滚动；行滚动按 UI 行高换算，像素滚动保持逻辑像素；
- Space/Enter 激活，Enter 提交文本；
- Backspace、Delete、左右方向键、Home、End；
- Winit 键盘文本和 IME Commit，并过滤控制字符。

始终可用 `frame.ui()` 及 `pointer_pressed`、`pointer_released`、
`pointer_down`、`pointer_left`、`scroll_delta`、`activate_requested`、`text_submitted`、
`inserted_text`，以及 `backspace_count` / `delete_count` / 光标移动请求等 getter，自行
接入其它 UI。

## 10. ECS 集成

启用 `ecs` feature 后注册插件：

```rust
use cell_core::App;
use input::UiInputPlugin;

let mut app = App::new();
app.add_plugin(UiInputPlugin);
app.update(); // 执行启动系统
```

插件只确保 `InputFrame` 和 `UiInputFrame` 资源存在，不会创建 `InputManager` 或自动推进
输入。宿主生成快照后应写入资源：

```rust
use input::{InputFrame, UiInputFrame};

let frame = input.next_frame();
if let Some(resource) = app.world_mut().resource_mut::<UiInputFrame>() {
    *resource = frame.ui().clone();
}
if let Some(resource) = app.world_mut().resource_mut::<InputFrame>() {
    *resource = frame.clone();
}
```

## 11. 处理配置错误

所有加载入口返回 `InputConfigError`。推荐向用户显示错误并保留上一份配置：

```rust
if let Err(error) = input.load_config_file("assets/input.ron") {
    log::error!("输入配置未更新：{error}");
}
```

错误会区分文件 I/O、RON 语法、未知键盘/鼠标标识、空或重复 Context/Action 名称、
跨 Context 的同名 Action 类型/Trigger 冲突、生命周期中动态更换 Trigger、Binding 与 Action 类型不兼容、非法
Trigger 时间、Chord 缺失或循环，以及非有限的 `scale` / `sensitivity`。具体约束和
默认值见[配置参考](configuration.md#错误与校验)。

## 12. UE 概念说明

本模块借鉴 UE Enhanced Input 的 Input Action、Input Mapping Context 和 Input
Trigger 概念，并实现了范围明确的 Hold、Tap、Chord 状态机；多个 Trigger 使用 AND
语义。它不是 UE API 兼容层，也尚无通用 Modifier 管线或 UE 的完整 Trigger 分类与
事件模型。参见
[UE Enhanced Input 官方文档](https://dev.epicgames.com/documentation/unreal-engine/enhanced-input-in-unreal-engine)。
