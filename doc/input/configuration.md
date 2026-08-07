# 输入配置参考

`InputConfig` 使用 RON。下面的完整示例覆盖当前全部 7 类 Binding：

```ron
(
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
                    bindings: [
                        (type: "keyboard", key: "Space"),
                        (type: "mouse_button", button: "Left"),
                    ],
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

旧配置中的裸标识符 `axis1_d`、`axis2_d` 仍作为兼容别名接受；新配置应统一使用
`axis1d`、`axis2d`。不要把 `kind` 写成字符串，例如 `kind: "axis2d"` 不能解析。

## 顶层与 Context 字段

| 路径 | 类型 | 默认值 | 说明 |
| --- | --- | --- | --- |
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
| `actions[].bindings` | `Vec<BindingConfig>` | `[]` | 该 Action 的底层 Binding |

跨 Context 的同名 Action 必须使用相同 `kind`。一个 Action 有多个 Binding 时：

- `digital` 对所有按下值做逻辑 OR；
- `axis1d` 对贡献求和；
- `axis2d` 对向量贡献求和。

轴值不会自动限幅、归一化或应用死区。

## 7 类 Binding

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

`scale` 默认为 `1.0`。只支持 `axis1d`；同帧滚轮增量乘以 `scale` 后累加，并在
`next_frame` 取样后清零。Winit 适配只读取滚轮的纵向 `y` 分量；LineDelta 与
PixelDelta 保留后端原始单位，不做相互归一化。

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
| `keyboard` | ✓ | ✓ | — | 持续 |
| `mouse_button` | ✓ | — | — | 持续 |
| `mouse_wheel` | — | ✓ | — | 瞬时 |
| `pointer_delta` | — | — | ✓ | 瞬时 |
| `touchpad_pinch` | — | ✓ | — | 瞬时 |
| `touchpad_rotate` | — | ✓ | — | 瞬时 |
| `touchpad_swipe` | — | — | ✓ | 瞬时 |

不兼容的组合会在 `validate` 或 `apply_config` 时返回
`InputConfigError::IncompatibleBinding`，不会等到事件处理时才失败。

## Priority 与 consume 示例

```ron
(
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

名称的空白检查只用于判空；名称不会自动 trim 或做大小写归一化。`scale` 和
`sensitivity` 可以为零或负数，但必须是有限值。

应用配置采用“先完整编译、后替换”的方式。任何错误都会保留 Manager 中原先的
Context；因此可以安全地实现运行时重载，并在失败时只记录或展示错误。成功替换会让
旧配置中不再生效的活动 Action 在下一份快照得到 `Completed`，也不会丢弃本帧待交付
的边缘。若重载试图在活动或待交付生命周期中改变同一 Action 的 `kind`，会先返回
`ConflictingActionKind`；交付旧快照后再重载即可。

## 当前不支持的配置概念

配置没有通用 Modifier / Trigger 列表，也没有 Hold、Tap、Chord、死区、曲线、平滑
或依赖其它 Action 的触发条件。`scale` / `sensitivity` 只是特定 Binding 的参数，
`ActionPhase` 也只是值驱动的帧状态。相关概念仅借鉴自
[UE Enhanced Input 官方文档](https://dev.epicgames.com/documentation/unreal-engine/enhanced-input-in-unreal-engine)，
不是对 UE 行为的完整实现。
