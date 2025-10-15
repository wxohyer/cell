# 输入模块使用手册

## 快速上手

```rust
use input::{InputFrame, InputManager};
use winit::event::WindowEvent;

let mut input = InputManager::new();
input.load_config_file("path/to/input.ron").expect("load input config");

fn on_window_event(input: &mut InputManager, event: &WindowEvent) {
    let _ = input.handle_window_event(event);
}

fn on_redraw(input: &mut InputManager) {
    let frame: InputFrame = input.next_frame();
    // 1. 推进 UI
    frame.ui().apply(&mut ui_runtime);
    // 2. 查询 Action
    let moving_forward = frame.bool("move.forward");
    let look_delta = frame.axis2d("camera.look_delta");
    // ...
}
```

## 配置输入

配置文件使用 RON 格式，结构如下：

```ron
(
    contexts: [
        (
            name: "playground_camera",
            priority: 100,
            enabled: true,
            actions: [
                (
                    name: "move.forward",
                    kind: "digital",
                    consume: false,
                    bindings: [ (type: "keyboard", key: "KeyW"), ],
                ),
                (
                    name: "camera.look_delta",
                    kind: "axis2d",
                    bindings: [ (type: "pointer_delta", button: "Right", sensitivity: 1.0) ],
                ),
            ],
        ),
    ],
)
```

- **contexts**：输入上下文列表，按照 `priority` 降序处理。
- **actions**：语义化动作，`kind` 支持 `digital` / `axis1d` / `axis2d`，可选 `consume` 控制事件是否向下传递。
- **bindings**：当前版本支持 `keyboard`、`mouse_button`、`mouse_wheel`、`pointer_delta` 四种绑定类型。

## UI 集成

`InputFrame` 内嵌 `UiInputFrame`，可直接驱动 `UiRuntime`：

```rust
let frame = input.next_frame();
frame.ui().apply(&mut ui_runtime);
let ui_frame = ui_runtime.update(viewport_size);
```

`UiInputFrame` 会处理：
- 指针移动 / 离开、主键按下与抬起；
- Space/Enter 激活、文本提交；
- Backspace/Delete/方向键/Home/End；
- 文本输入（过滤控制字符）。

因此业务侧无需手动分发 `WindowEvent` 给 UI。

## Action 查询辅助

`InputFrame` 提供以下方法：

| 方法 | 描述 |
| --- | --- |
| `action(id)` | 获取 `InputActionSnapshot`，用于访问 `just_triggered` 等信息 |
| `bool(id)` | 将 Action 视为布尔，未定义返回 `false` |
| `axis1d(id)` | 读取一维轴，未定义返回 `0.0` |
| `axis2d(id)` | 读取二维轴，未定义返回 `Vec2::ZERO` |
| `pointer_position()` | 返回最后一次记录的光标位置 |

若需要遍历所有 Action，可使用 `frame.actions()` 迭代器。

## 上下文控制

通过 `InputManager::set_context_enabled` 在不同模式之间切换输入：

```rust
input.set_context_enabled("ui", true);     // 激活 UI
input.set_context_enabled("gameplay", false); // 临时屏蔽游戏操作
```

后续可按需求扩展成栈式启用/禁用或标签管理。

## 典型接入流程

1. **初始化**：创建 `InputManager`，加载项目级配置（例如 `arena/render_playground/input.ron`）。
2. **事件分发**：在 Winit 的 `window_event` 中调用 `handle_window_event`。
3. **帧循环**：在 `RedrawRequested` 或主循环开头调用 `next_frame`。
4. **驱动 UI**：`frame.ui().apply(...)`。
5. **查询语义**：根据 `frame.bool/axis1d/axis2d` 控制相机、角色等。

通过以上步骤，即可在任何子项目中享受统一的语义化输入体验。
