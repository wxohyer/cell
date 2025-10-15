# 输入系统设计概述

## 背景与目标

为了让引擎能够像 UE5 增强输入系统那样以“语义层”描述输入，我们对原有以硬件状态为主的 `InputState` 进行重构，构建一个可配置、可扩展的输入模块：

- **输入语义抽象**：将具体设备事件（键盘、鼠标、指针）映射到业务可读的 Action，业务层只与 `move.forward`、`camera.look_delta` 等语义交互。
- **可配置化**：提供 RON 配置文件描述上下文、Action 及绑定关系，便于策划或技术美术在不改代码的情况下调整输入映射。
- **上下文优先级**：支持与 UE5 增强输入类似的输入上下文（Context）概念，可按优先级排序并随时启用/禁用，实现 UI 抢占、模式切换等需求。
- **UI 统一收口**：把 `eui` 模块里的 `UiInput` 相关事件整合到输入模块，既能驱动 UI，又能保证业务查询语义化 Action 的入口一致。

## 模块拆分

```
input
├── action.rs      // ActionId/Kind/Value 以及帧快照定义
├── binding.rs     // 底层绑定类型与状态机
├── config.rs      // RON 配置解析及错误处理
├── context.rs     // 输入上下文运行时，管理 ActionRuntime
├── manager.rs     // InputManager 与 InputFrame，对外主入口
└── ui.rs          // UiInputCollector & UiInputFrame，封装 EUI 所需输入
```

### Action 与语义层
- `ActionId`：以 `Arc<str>` 包装的标识符，确保字符串比较成本可控。
- `ActionKind`：支持 `Digital`、`Axis1D`、`Axis2D` 三种类型，可覆盖按钮、标量轴以及二维轴（鼠标 delta）。
- `ActionValue`：统一的值表示，可在 `InputFrame` 中读取布尔、标量或向量。
- `InputActionSnapshot`：每帧对某个 Action 的快照，包含当前值、是否触发、是否刚触发/刚释放等状态，方便业务在一帧内做边缘检测。

### 绑定（Binding）系统
- 目前实现了四类绑定：键盘键、鼠标键、鼠标滚轮、指针位移。
- `BindingRuntime` 维护每个绑定的内部状态，并负责解析事件、累计数值（例如 axis1D 的按键 scale 累加、axis2D 的指针增量）。
- `aggregate_value` 按 Action 类型汇总绑定贡献，得到该 Action 在当前帧的值。

### 输入上下文（InputContext）
- Context 由配置或代码创建，包含多个 Action。
- 每个 Action 有 `consume` 标志，若为 `true`，在该 Action 状态变化时会阻止更低优先级 Context 继续处理该事件，实现输入拦截。
- Context 可按优先级排序（数值越大优先级越高），并可随时 `set_enabled`。

### InputManager
- 管理所有 Context、指针位置、鼠标按钮状态以及 UI 事件收集。
- 对外暴露 `handle_window_event`、`next_frame`、`set_context_enabled` 等接口。
- `next_frame` 返回 `InputFrame`：
  - 包含当帧所有 Action 的快照映射。
  - 暴露指针位置 `pointer_position()`，方便相机控制器等读取最后已知光标。
  - 内嵌 `UiInputFrame`，可直接 `frame.ui().apply(&mut runtime)` 将输入注入到 EUI 运行时。

### UI 整合
- `UiInputCollector` 捕获指针移动、主键按压、文本输入与光标移动指令，合并为 `UiInputFrame`。
- `UiInputFrame::apply` 直接调用 `UiRuntime` 的 `pointer_moved`、`activate` 等接口，业务方不再需要手动分发 EUI 事件。

## 数据流

1. Winit 的 `WindowEvent` 喂入 `InputManager::handle_window_event`。
2. Manager 将事件同步到 `UiInputCollector`、记录指针状态，并交给各 Context 处理。
3. 渲染帧开始（例如 `RedrawRequested`）时，调用 `InputManager::next_frame()`：
   - 生成新的 `InputFrame`，重置一次性状态（鼠标 delta、点击事件）。
   - 返回的 `InputFrame` 提供 Action 查询与 UI 输入。
4. 业务层：
   - 相机控制器读取 `frame.bool("move.forward")`、`frame.axis2d("camera.look_delta")`。
   - UI 运行时执行 `frame.ui().apply(&mut runtime)`。

## 扩展性考虑

- **配置扩展**：`config.rs` 使用 serde + RON，可轻松新增绑定类型或上下文字段。
- **设备扩展**：`BindingDefinition` 可增添游戏手柄、触摸等枚举变体；只需在 `handle_*` 系列函数实现解析逻辑。
- **多上下文协作**：`InputManager::set_context_enabled` 可用于 UI/游戏模式切换；后续可加入栈式启用或按标签批量控制。
- **跨平台**：所有对 winit 的依赖均集中在 Manager，方便未来替换为其它窗口系统事件。

## 与旧系统的差异

| 旧版 `render::input::InputState` | 新版 `input::InputManager` |
| --- | --- |
| 记录 WASDQE 等硬件状态 | 通过语义化 Action 访问，底层绑定可配置 |
| 无优先级、不可配置 | 支持 Context 排序、启用、文件配置 |
| UI 需手动映射事件 | `UiInputFrame` 一次性应用到 `UiRuntime` |
| 每帧手动清零 click/delta | `next_frame` 自动清理一次性状态 |

通过以上设计，输入模块成为独立、可复用的基础设施，渲染场景、编辑器 UI、未来的游戏逻辑都能共享同一套语义化输入接口。
