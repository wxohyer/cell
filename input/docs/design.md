# 输入系统设计说明

## 定位与边界

`input` 负责把设备相关事件转换成稳定的业务语义，并在应用帧边界生成不可变快照。
它解决的是“哪个底层输入驱动哪个 Action、当前 Action 的值和边缘是什么”，不负责
角色控制、按键设置界面或复杂手势识别。

统一 Input 是职责边界，不是让 input crate 包含全部编辑器交互。EUI 路由与窄编辑器输入适配
承接通用命中/捕获和复杂手势解释，再向上层提供设备无关意图；归一化键鼠事件不是该意图接口。
输入适配不执行作品事务。完整合同见[Editor 输入、命令与作品权威](../../docs/architecture/editor-interaction-command-contract.md)。

设计只借鉴 UE Enhanced Input 的四类概念：

| UE 概念 | 本项目中的落点 |
| --- | --- |
| Input Action | `ActionId`、`ActionKind`、`ActionValue` 和逐帧快照 |
| Input Mapping Context | `InputContext`，支持优先级和运行时启停 |
| Input Modifier | 当前没有通用 Modifier 管线；只有 Binding 自带的 `scale` / `sensitivity` |
| Input Trigger | Hold、Tap、Chord 条件与 `None / Ongoing / Triggered` 状态 |

因此，本项目不是 UE Enhanced Input 的兼容实现；它只实现范围明确的 Hold、Tap、
Chord，并以 AND 组合同一 Action 的多个条件。通用 Modifier 管线和 UE 的完整 Trigger
分类/事件模型不在当前范围。概念来源见
[UE 官方文档](https://dev.epicgames.com/documentation/unreal-engine/enhanced-input-in-unreal-engine)。

## 模块结构

```text
input/src
├── action.rs   # ActionId/Kind/Value、ActionPhase 和 Action 快照
├── binding.rs  # 9 类 Binding 的内部定义、状态与值聚合
├── config.rs   # RON 数据结构、解析、校验和错误类型
├── context.rs  # InputContext 与 Context 内的 Action 运行时
├── event.rs    # 可直接构造的底层 InputEvent
├── manager.rs  # Winit 适配、Context 调度和 InputFrame
├── trigger.rs  # Hold/Tap/Chord 运行时与依赖求值
├── ui.rs       # EUI 所需的输入收集与 UiInputFrame
├── plugin.rs   # ecs feature 下的 UiInputPlugin
└── lib.rs      # 稳定的公开接口
```

Binding 运行时被保持为 crate 内部实现。公开层以 `BindingConfig` 构建映射，避免业务
代码依赖内部状态机。

## 核心数据模型

### Action

`ActionId` 用 `Arc<str>` 持有语义名称，并实现 `Borrow<str>`，因此
`InputFrame::action("camera.look")` 可以直接以 `&str` 查询，无需临时分配
`ActionId`。

三种 Action 的聚合规则如下：

| `ActionKind` | `ActionValue` | Binding 聚合 | 激活条件 |
| --- | --- | --- | --- |
| `Digital` | `Bool(bool)` | 任一 Binding 为按下即为 `true` | 值为 `true` |
| `Axis1D` | `Axis1D(f32)` | 所有一维贡献求和，不自动限幅 | `abs(value) > f32::EPSILON` |
| `Axis2D` | `Axis2D(Vec2)` | 所有二维贡献向量求和，不自动归一化 | `length_squared() > 1e-6` |

### Context

Context 是一组 Action 映射，具有 `name`、`priority` 和 `enabled`。Manager 始终按
`priority` 从大到小保存 Context；相同优先级保持加入顺序。禁用或重新启用 Context
时会先清空它的 Binding 状态，避免禁用期间漏掉 release 而产生粘键。

`InputContext::from_config` 会先执行单 Context 的完整校验。通过 `add_context` 加入时，
Manager 还会校验它与现有 Context 的同名 Action 类型；校验成功后，同名 Context 原位
替换，否则追加，再重新排序。该接口返回
`Result<Option<InputContext>, InputConfigError>`，其中 `Some` 是被替换的旧值。
`apply_config` 则在完整配置编译成功后原子替换全部 Context；被替换配置中仍激活的
Action 会在下一份快照完成，而不是静默消失。

### Binding

当前支持 9 类 Binding：`modifier`、`keyboard`、`mouse_button`、`mouse_wheel`、
`pointer_scroll`、`pointer_delta`、`touchpad_pinch`、`touchpad_rotate`、
`touchpad_swipe`。完整类型矩阵见
[配置参考](configuration.md#binding-与-action-类型矩阵)。

## 事件和快照数据流

```text
WindowEvent ── handle_window_event ─┬─> UiInputCollector
                                    └─> InputEvent ─┐
外部后端/测试 ─ handle_input_event ────────────────┤
                                                   v
                                    高 priority Context
                                           │ 未消费
                                           v
                                    低 priority Context
                                           │
                              全局同名 Action 解析与边缘记录
                                           │
                         next_frame（每个应用帧一次）
                                           v
                           InputFrame + UiInputFrame
```

`handle_window_event` 是 Winit 适配层：物理键盘键、鼠标、指针和触控板手势会被转换
成 `InputEvent`；IME、逻辑键、指针状态和归一化滚动同时送入 UI 收集器。
`handle_input_event` 则
绕过 Winit，适合测试、回放或其它窗口后端。直注入只进入 Action/Context 路径，不会
自行生成 EUI 文本、光标位置或逻辑键事件。

`next_frame` 是唯一帧边界。宿主应在同一应用帧内先投递全部事件，再调用一次该方法，
并把返回的同一份 `InputFrame` 交给所有消费者。

`UiInputFrame` 是平台无关的 UI 子快照，统一包含逻辑像素指针/滚动、帧时间、焦点导航、
修饰键、窗口焦点、文本提交、IME preedit、光标编辑和 Copy/Cut/Paste 请求。剪贴板内容
由更高层宿主在看到 Paste 请求后通过 `supply_paste_text` 注入，因此 `input` 不依赖 EUI
或桌面剪贴板实现。IME preedit 与 commit 分开保存，消费者不得把 preedit 提前写入值。

## Priority、consume 与同名 Action

每个底层事件的调度规则是：

1. 只处理启用的 Context，并按 `priority` 降序访问；
2. 一个 Context 内的所有 Action 都能读取同一事件；
3. 如果其中任何 `consume: true` 的 Action 命中了 Binding，完成当前 Context 后停止
   向更低优先级 Context 传递 press 和瞬时事件；
4. “命中”和“值变化”分开判断，因此重复的 key-down 或值为零的直注入事件也可以被
   高优先级 Context 消费；
5. keyboard/mouse-button release 是清理事件：即使高优先级已消费，仍继续广播给低
   Context，清除它们过去可能接收过的按下状态；返回值仍然是 `true`；
6. `handle_window_event` / `handle_input_event` 的返回值就是这次语义事件是否被消费。

`consume` 只阻止更低优先级 Context，不阻止同一 Context 中的其它 Action。

配置允许同一个 Action 名称出现在多个 Context 中，但类型必须一致。生成快照时先看
高优先级样本；若它处于激活状态，它不会被低优先级覆盖；若它未激活，则低优先级的
同名 Action 可以提供激活值。也就是说，Context 优先级和事件消费是两套相关但不同的
机制：前者决定事件访问和同名值选择，后者决定事件是否继续下传。Manager 还会记住
当前真正提供同名 Action 的 Context；禁用或移除一个空闲的同名 Context，不会错误地
打断另一个 Context 的连续输入。

## Trigger 求值

Manager 先按既有 Context 优先级解析原始 `ActionValue`，再在帧边界统一求值 Trigger。
这让 Chord 引用的是全局解析后的语义 Action，而不是某个物理 Binding。依赖图在配置
阶段检查缺失节点和循环；运行时按依赖递归求值并在同一帧缓存结果。

- 无 Trigger：原始值激活即 `Triggered`，保持旧行为；
- Hold：原始值激活后累计显式 frame delta，阈值前 `Ongoing`，阈值后 `Triggered`；
- Tap：press 后 `Ongoing`，时限内 release 产生一帧 `Triggered`；
- Chord：自身原始值激活但依赖未触发时 `Ongoing`，依赖触发后 `Triggered`；
- 多条件：全部为 `Triggered` 才得到组合 `Triggered`。

`next_frame_with_delta(seconds)` 是计时入口；`next_frame()` 使用零 delta 兼容旧调用方。
快照保留原始 `value`，而 `triggered` 和生命周期边缘描述组合 Trigger 结果。因此 Tap
触发帧可以同时具有 `Bool(false)` 原始值和 `triggered == true`。

## 持续输入、瞬时输入与边缘

Binding 分为两种生命周期：

- 持续型：`modifier`、`keyboard`、`mouse_button`。按下状态跨 `next_frame` 保留，直到 release、
  Context 重置或窗口失焦；`keyboard + axis1d` 在按住期间持续输出其 `scale`。
- 瞬时型：`mouse_wheel`、`pointer_scroll`、`pointer_delta`、`touchpad_pinch`、
  `touchpad_rotate`、`touchpad_swipe`。同一应用帧内的多个事件先累加，快照取样后清零。

Manager 在每个底层事件之后先完成 Context 优先级与同名 Action 解析，再统一记录
“本帧曾从未激活变为激活”和“本帧曾从激活变为未激活”。边缘不是由各 Context
局部计算后拼接，也不是只比较帧末两个值。因此在一次 `next_frame` 前先收到 press
再收到 release 时：

- 当前值已经是零值，`triggered == false`；
- `just_triggered == true`；
- `just_released == true`；
- `phase == ActionPhase::Completed`，因为阶段判定中 `Completed` 优先于 `Started`。

这保证未配置 Trigger 的快速点击不会完全丢失；配置 Tap 时则由 Tap 状态机和时间窗口
决定是否触发。瞬时 Binding 在快照后内部清零，
清零本身不作为新的用户输入边缘：没有新增量时，下一个快照因上一帧激活而变为
`Completed`，随后回到 `Idle`；如果每帧持续有增量，则第一帧为 `Started`，中间帧为
`Ongoing`，不会反复产生开始/完成边缘。同一帧内增量先使值激活又抵消为零时，仍可能
像快速点击一样同时保留两个边缘。

### ActionPhase

阶段由当前激活值和边缘按以下优先顺序推导：

| 阶段 | 条件 |
| --- | --- |
| `Completed` | 本快照包含释放/完成边缘 |
| `Started` | 无完成边缘，且包含开始边缘 |
| `Ongoing` | 无上述边缘，当前值仍激活 |
| `Idle` | 当前未激活且无边缘 |

`ActionPhase` 是面向调用方的生命周期投影：Trigger 条件满足的边缘为 `Started`，条件
保持满足为 `Ongoing`，离开 `Triggered` 为 `Completed`；Trigger 自身的完整当前状态由
`InputActionSnapshot::trigger_state()` 返回。

## Winit、DPI 与焦点

Winit 的 `CursorMoved` 坐标是物理像素。Manager 用
`logical = physical / pointer_scale_factor` 转成逻辑像素，并以逻辑坐标计算
`PointerDelta`。第一次收到光标坐标只建立基线，不产生 delta。

宿主必须在初始化以及 DPI 变化时调用 `set_pointer_scale_factor`。无效、非正或非有限
倍率会回退到 `1.0`；有效倍率变化会清除旧光标基线，防止跨坐标系产生虚假 delta。
该缩放用于光标坐标、PointerDelta、PixelDelta 二维滚动和触控板空间位移；LineDelta、
捏合与旋转是无量纲增量，保持后端提供的数值。

窗口失焦会清空光标基线、按下的鼠标键并取消全部 Context 的当前状态；此前激活的
Action 会在下一份快照得到一帧 `Completed`。UI 若有按住的主指针，也会在下一帧得到
release。禁用或移除 Context 时，此前因此消失的激活 Action 同样会得到一帧
`Completed`。整组 `apply_config` 成功替换时也遵守相同规则，并保留替换前本帧已经
产生的边缘。

## UI 帧与 ECS feature 边界

- UI 输入的收集、快照及只读 getter 始终存在，不依赖 EUI；EUI 消费有序 UiInputEvent。
- `ecs` feature 导出 `UiInputPlugin`。插件启动时仅在资源不存在时插入默认
  `InputFrame` 与 `UiInputFrame`；它不拥有 `InputManager`，也不调度窗口事件。宿主仍
  需生成当前快照并写入 ECS 资源。
- `ecs` 默认开启并启用可选 cell_core 依赖；`default-features = false` 可独立使用核心映射层。

## 配置编译与失败原子性

`InputConfig::from_ron_str` / `from_reader` / `load_from_file` 都会在返回配置前执行
校验；`InputManager::apply_config` 会再次校验，并先把全部 Context 编译到临时列表。
只有所有步骤成功后才替换运行中的 Context，因此未知键位、类型冲突等错误不会破坏
上一份可用配置。活动或已有待交付边缘的 Action 在该快照交付前不能通过动态 Context
操作或整组重载切换 `ActionKind`；这类切换会返回 `ConflictingActionKind`。先让旧
Action 完成一份快照后即可应用新类型。

校验覆盖空名称、重复名称、跨 Context 的 Action 类型/Trigger 冲突、Binding/Action
类型不兼容、未知键盘/鼠标标识、非法 Trigger 时间、Chord 缺失/循环，以及非有限的
`scale` / `sensitivity`。详见
[配置参考](configuration.md#错误与校验)。

## 后续扩展原则

可以在保持 `InputFrame` 查询面稳定的前提下继续增加设备、Binding 或 Trigger。新的
Trigger 应保持显式 frame-time、配置期依赖校验和确定性状态转换；Modifier 则应作为
独立的值变换阶段加入，不与现有 Trigger 生命周期混合。
