# 输入配置参考

`InputConfig` 使用 RON。下面的完整示例覆盖当前全部 9 类 Binding 和 3 类 Trigger：

```ron
(
    schema_id: "cell.input_config",
    schema_version: 1,
    contexts: [
        (
            name: "gameplay",
            priority: 100,
            enabled: true,
            actions: [
                (
                    name: "player.jump",
                    kind: digital,
                    consume: false,
                    triggers: [(type: "tap", max_duration: 0.2)],
                    bindings: [
                        (type: "keyboard", key: "Space"),
                        (type: "mouse_button", button: "Left"),
                    ],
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
                    name: "player.move_x",
                    kind: axis1d,
                    bindings: [
                        (type: "keyboard", key: "KeyA", scale: -1.0),
                        (type: "keyboard", key: "KeyD", scale: 1.0),
                    ],
                ),
                (
                    name: "camera.precise",
                    kind: digital,
                    bindings: [(type: "modifier", modifier: "shift")],
                ),
                (
                    name: "camera.zoom",
                    kind: axis1d,
                    bindings: [(type: "mouse_wheel", scale: 0.25)],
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
                (
                    name: "camera.pan",
                    kind: axis2d,
                    bindings: [
                        (type: "pointer_scroll", unit: "pixel", sensitivity: 1.0),
                    ],
                ),
                (
                    name: "gesture.pinch",
                    kind: axis1d,
                    bindings: [
                        (type: "touchpad_pinch", sensitivity: 1.0),
                    ],
                ),
                (
                    name: "gesture.rotate",
                    kind: axis1d,
                    bindings: [
                        (type: "touchpad_rotate", sensitivity: 1.0),
                    ],
                ),
                (
                    name: "gesture.swipe",
                    kind: axis2d,
                    bindings: [
                        (type: "touchpad_swipe", sensitivity: 1.0),
                    ],
                ),
            ],
        ),
    ],
)
```

注意两类不同的 RON 写法：

- `kind` 是枚举，使用不带引号的 `digital`、`axis1d`、`axis2d`；
- Binding 采用内部标签，`type` 必须是字符串，例如 `type: "keyboard"`。

当前配置只使用上述枚举名称，不接受旧 Action 类型别名。不要把 `kind` 写成字符串，例如 `kind: "axis2d"` 不能解析。

## 顶层与 Context 字段

| 路径 | 类型 | 默认值 | 说明 |
| --- | --- | --- | --- |
| `schema_id` | `String` | 无，必填 | `cell.input_config` |
| `schema_version` | `u32` | 无，必填 | `1` |
| `contexts` | `Vec<ContextConfig>` | `[]` | Context 列表 |
| `contexts[].name` | `String` | 无，必填 | 非空白且全局唯一 |
| `contexts[].priority` | `u32` | `0` | 越大越先处理 |
| `contexts[].enabled` | `bool` | `true` | 初始是否启用 |
| `contexts[].actions` | `Vec<ActionConfig>` | `[]` | 当前 Context 的 Action |

相同 `priority` 的 Context 保持配置/加入顺序。运行时调用
`set_context_enabled(name, enabled)` 会重置该 Context 的状态。

## Action 字段

| 路径 | 类型 | 默认值 | 说明 |
| --- | --- | --- | --- |
| `actions[].name` | `String` | 无，必填 | 同一 Context 内唯一；跨 Context 可同名 |
| `actions[].kind` | `ActionKind` | `digital` | `digital` / `axis1d` / `axis2d` |
| `actions[].consume` | `bool` | `false` | 命中后阻止 press/瞬时事件下传给低优先级 Context |
| `actions[].triggers` | `Vec<TriggerConfig>` | `[]` | Hold/Tap/Chord 条件；多项按 AND 组合 |
| `actions[].bindings` | `Vec<BindingConfig>` | `[]` | 该 Action 的底层 Binding |

跨 Context 的同名 Action 必须使用相同 `kind`。一个 Action 有多个 Binding 时：

- `digital` 对所有按下值做逻辑 OR；
- `axis1d` 对贡献求和；
- `axis2d` 对向量贡献求和。

轴值不会自动限幅、归一化或应用死区。

## 3 类 Trigger

Trigger 采用与 Binding 相同的字符串内部标签写法。没有 `triggers` 的 Action 保持原有
值驱动行为：原始值激活时状态就是 `Triggered`。

### `hold`

```ron
triggers: [(type: "hold", duration: 0.5)]
```

按住期间先为 `Ongoing`；累计时间达到非负、有限的 `duration`（秒）后变为
`Triggered`，并保持到原始输入释放。时间由 `next_frame_with_delta` 推进。

### `tap`

```ron
triggers: [(type: "tap", max_duration: 0.2)]
```

按下后为 `Ongoing`。若在 `max_duration` 秒内释放，则 release 所在快照为
`Triggered`，下一快照转为 `None`；超时释放不会触发。触发快照的原始数字值已经是
`false`，应使用 `triggered` / `just_triggered` 查询 Tap，而不是 `bool`。

### `chord`

```ron
triggers: [(type: "chord", action: "player.aim")]
```

当前 Action 的原始值激活且引用的语义 Action 处于 `Triggered` 时才触发。引用按 Action
名称解析，不是物理键；因此被引用 Action 自己也可以有 Hold 或其它 Chord。不存在的
引用、自引用和间接循环会在配置校验时失败。

多个 Trigger 是 AND 关系。例如以下 Action 必须按住左键 0.5 秒，并且
`player.aim` 同时已触发：

```ron
(
    name: "player.charged_shot",
    kind: digital,
    triggers: [
        (type: "hold", duration: 0.5),
        (type: "chord", action: "player.aim"),
    ],
    bindings: [(type: "mouse_button", button: "Left")],
)
```

## 9 类 Binding

### `modifier`

```ron
(type: "modifier", modifier: "alt")
```

只支持 `digital`。`modifier` 必填，允许 `alt`、`control`、`shift`、`command`，不区分左右键。
Winit 的 `ModifiersChanged` 或直注入的 `InputEvent::Modifier` 更新组状态；物理 `KeyCode`
不会代替组事件。与 `pointer_scroll`／`touchpad_swipe` 的瞬时 `modifier` 过滤字段不同，
此 Binding 本身构成一个持续数字 Action。

### `keyboard`

```ron
(type: "keyboard", key: "KeyW", scale: 1.0)
```

| 字段 | 默认值 | 说明 |
| --- | --- | --- |
| `key` | 必填 | Winit `KeyCode` 的 RON 名称，如 `KeyW`、`Space`、`F12`、`Numpad7` |
| `scale` | `1.0` | `axis1d` 按住时的贡献；对 `digital` 不参与值计算 |

支持 `digital` 和 `axis1d`。`axis1d` 在 key-down 后保持 `scale`，key-up 后回到零。

### `mouse_button`

```ron
(type: "mouse_button", button: "Right")
```

`button` 必填，常用值为 `Left`、`Right`、`Middle`、`Back`、`Forward`。只支持
`digital`，状态保持到对应 mouse-up。

### `mouse_wheel`

```ron
(type: "mouse_wheel", scale: -0.25)
```

`scale` 默认为 `1.0`。只支持 `axis1d`；同帧滚轮的纵向增量乘以 `scale` 后累加，
并在 `next_frame` 取样后清零。该兼容 Binding 同时接受 Line 与 Pixel 两种单位；
需要区分来源或保留横向分量时应使用 `pointer_scroll`。

### `pointer_scroll`

```ron
(type: "pointer_scroll", unit: "pixel", sensitivity: 1.0)
```

`unit` 必须是字符串 `"line"` 或 `"pixel"`。该 Binding 支持 `axis1d` 和 `axis2d`：一维 Action
读取纵向分量，二维 Action 保留横纵两个分量。PixelDelta 在 Winit 适配层转换成逻辑
像素，LineDelta 保留设备报告的行数。两者都在帧内累加并在取样后清零。

`pointer_scroll` 和 `touchpad_swipe` 可通过 `modifier: Some((key: "command", pressed: true))`
要求 Command 按下，或用 `pressed: false` 匹配松开状态。每个事件按当时的修饰键状态匹配，
在帧内释放修饰键不会改变已经收集的增量。

### `pointer_delta`

```ron
(type: "pointer_delta", button: "Right", sensitivity: 0.5)
```

| 字段 | 默认值 | 说明 |
| --- | --- | --- |
| `button` | `None` | 可选鼠标键；设置后仅在该键按住时接收位移 |
| `sensitivity` | `1.0` | 对逻辑像素位移的乘数 |

只支持 `axis2d`。省略 `button` 即不要求鼠标键：

```ron
(type: "pointer_delta", sensitivity: 1.0)
```

同帧位移累加，并在 `next_frame` 取样后清零。

### `touchpad_pinch`

```ron
(type: "touchpad_pinch", sensitivity: 1.0)
```

只支持 `axis1d`。输入增量乘以默认值为 `1.0` 的 `sensitivity`，帧内累加，取样后
清零。

### `touchpad_rotate`

```ron
(type: "touchpad_rotate", sensitivity: 1.0)
```

只支持 `axis1d`。输入增量乘以默认值为 `1.0` 的 `sensitivity`，帧内累加，取样后
清零。

### `touchpad_swipe`

```ron
(type: "touchpad_swipe", sensitivity: 1.0)
```

只支持 `axis2d`。二维输入增量乘以默认值为 `1.0` 的 `sensitivity`，帧内累加，取样
后清零。

## Binding 与 Action 类型矩阵

| Binding `type` | `digital` | `axis1d` | `axis2d` | 生命周期 |
| --- | :---: | :---: | :---: | --- |
| `modifier` | ✓ | — | — | 持续 |
| `keyboard` | ✓ | ✓ | — | 持续 |
| `mouse_button` | ✓ | — | — | 持续 |
| `mouse_wheel` | — | ✓ | — | 瞬时 |
| `pointer_scroll` | — | ✓ | ✓ | 瞬时 |
| `pointer_delta` | — | — | ✓ | 瞬时 |
| `touchpad_pinch` | — | ✓ | — | 瞬时 |
| `touchpad_rotate` | — | ✓ | — | 瞬时 |
| `touchpad_swipe` | — | — | ✓ | 瞬时 |

不兼容的组合会在 `validate` 或 `apply_config` 时返回
`InputConfigError::IncompatibleBinding`，不会等到事件处理时才失败。

## Priority 与 consume 示例

```ron
(
    schema_id: "cell.input_config",
    schema_version: 1,
    contexts: [
        (
            name: "modal",
            priority: 1000,
            actions: [
                (
                    name: "modal.confirm",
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

当 `modal` 启用时，Enter 先命中 `modal.confirm`。因为它设置了 `consume: true`，同一
事件不会再到达 `gameplay`。消费以“Binding 命中”为准，不要求 Action 值真的发生
变化，所以重复 key-down 也会被拦截。同一 Context 内的所有 Action 仍能读取事件。
keyboard/mouse-button release 是例外：即使被消费也继续广播到低优先级 Context，以
清理它们此前可能保存的持续状态。

## 错误与校验

`InputConfig::from_ron_str`、`from_reader`、`load_from_file` 都会解析并校验；
`InputContext::from_config` 会校验单个 Context，`InputManager::add_context` 会校验与
已有 Context 的同名 Action 类型，`InputManager::apply_config` 则会再次校验整组
配置。错误类型如下：

| `InputConfigError` | 触发条件 |
| --- | --- |
| `Io` | 文件打开或读取失败 |
| `Parse` | RON 语法、字段类型或枚举值错误 |
| `UnknownKey` | `keyboard.key` 不能解析为 Winit `KeyCode` |
| `UnknownMouseButton` | 鼠标键字段不能解析为 Winit `MouseButton` |
| `EmptyContextName` | Context 名称去除首尾空白后为空 |
| `EmptyActionName` | Action 名称去除首尾空白后为空 |
| `DuplicateContext` | 两个 Context 名称完全相同 |
| `DuplicateAction` | 同一 Context 中两个 Action 名称完全相同 |
| `ConflictingActionKind` | 跨 Context 的同名 Action 使用不同 `kind`，或在旧生命周期交付前动态换型 |
| `IncompatibleBinding` | Binding 不支持 Action 的 `kind` |
| `NonFiniteParameter` | `scale` 或 `sensitivity` 是 NaN / 正负无穷 |
| `InvalidTriggerDuration` | Hold/Tap 时间为负数、NaN 或无穷 |
| `UnknownChordAction` | Chord 引用的 Action 不存在或名称为空 |
| `ChordCycle` | Chord 引用形成自循环或间接循环 |
| `ConflictingActionTriggers` | 跨 Context 的同名 Action 使用不同 Trigger 列表，或在旧生命周期交付前动态更换 Trigger |

名称的空白检查只用于判空；名称不会自动 trim 或做大小写归一化。`scale` 和
`sensitivity` 可以为零或负数，但必须是有限值。

应用配置采用“先完整编译、后替换”的方式。任何错误都会保留 Manager 中原先的
Context；因此可以安全地实现运行时重载，并在失败时只记录或展示错误。成功替换会让
旧配置中不再生效的活动 Action 在下一份快照得到 `Completed`，也不会丢弃本帧待交付
的边缘。若重载试图在活动或待交付生命周期中改变同一 Action 的 `kind`，会先返回
`ConflictingActionKind`；交付旧快照后再重载即可。

## 当前不支持的配置概念

配置尚无通用 Modifier、死区、曲线、平滑或 UE 的完整 Trigger 分类/事件模型。
`scale` / `sensitivity` 仍只是特定 Binding 的参数。相关概念仅借鉴自
[UE Enhanced Input 官方文档](https://dev.epicgames.com/documentation/unreal-engine/enhanced-input-in-unreal-engine)，
不是对 UE 行为的完整实现。
