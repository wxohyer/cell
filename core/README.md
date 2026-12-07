# cell_core

`cell_core` 是 Cell 工作区的平台无关基础层。当前提供轻量 ECS 风格的 `App`、
`World`、`Entity`、`Component`、`Resource`、`Plugin`、`Schedule` 和 `System`
基础类型；运行时变量与命令由 `control` 模块提供。

## 模块

| 模块 | 职责 |
| --- | --- |
| `ecs` | `App`、`World`、组件、资源、Plugin、Schedule 与 System |
| `control` | 类型化系统变量、注册命令、来源层、请求/响应、事件与历史；权限判定委托给 `cell_permission` |

## Runtime Control

`ControlService` 是每个应用运行实例拥有的服务，不是全局单例。注册表和请求执行位于
应用更新线程；其它线程或远程适配器通过 `ControlHandle` 提交请求，宿主在安全点调用
`process_pending`。队列默认最多 256 条/1 MiB，单请求最多 16 KiB；满载时 `submit`
立即返回 `QueueFull`。`submit_cancellable` 支持执行前取消，每次安全点默认处理最多
64 条/2 ms，也可使用 `process_pending_with_budget`。同步命令一旦开始不会被抢占，
处理器仍须及时返回。

```rust
use cell_core::control::{
    CommandOutput, CommandSpec, ControlService, Permission, Persistence, Principal, SettingSpec,
};

let mut control = ControlService::default();
control
    .registry_mut()
    .register_setting(
        SettingSpec::new("render.vsync", true)
            .with_description("Enable vertical synchronization")
            .with_persistence(Persistence::User),
    )?;
control.registry_mut().register_command(
    CommandSpec::new("render.reload_shaders"),
    |_invocation| Ok(CommandOutput::completed("reload queued")),
)?;

let response = control.execute_line(
    Principal::local("developer", Permission::Admin),
    "local",
    "render.vsync false",
);
assert_eq!(response.message, "render.vsync = false (Session)");
let saved = control.execute_line(
    Principal::local("developer", Permission::Admin),
    "local",
    "save render.vsync",
);
assert_eq!(saved.message, "render.vsync committed to User layer");
# Ok::<(), cell_core::control::ControlError>(())
```

变量来源按 `Default < Project < Platform < User < CommandLine < Session < CodeOverride`
排序。移除较高层后会自动恢复下一层的有效值。只读观测量由宿主通过
`publish_observed` 更新；普通请求不能写入。

每个设置和命令具有稳定的类型化 ID。普通交互请求只修改 Session 层；`save` 将值提交
到设置声明的 User/Project 层，宿主再通过 `export_settings` / `import_settings` 与存储
适配器交换版本化快照。`cell_core` 本身不执行文件 I/O。

远程请求默认关闭。即使宿主启用远程请求，每个变量或命令仍需显式设置
`EntryFlags::allow_remote()`，并继续接受调用者权限检查。

对外 `ControlPayload` 使用 `ControlVariableView` / `ControlEntryView`，敏感变量的当前值、
默认值、来源层和约束值均不可从响应 DTO 取出；相关错误、历史与变量变更事件也脱敏。
`registry()` 和设置导入/导出仍是可信宿主接口，不应直接序列化到 Console 或网络。

## 权限演进

当前 `Permission` 和 `Principal` 仍属于 `cell_core::control`，以上示例是兼容 API。
`Principal` 已具有统一 `PrincipalId`，三级权限通过 `cell_permission` 的角色、能力、
作用域和策略判定器执行。后续阶段会让 Control 条目直接声明领域能力。迁移边界见
[统一权限系统](../docs/architecture/permission-system.md)。

## 边界

- 不依赖 UI、渲染、平台窗口或具体应用。
- 业务模块通过 Plugin、System 和 Control 注册接口扩展应用，不把领域行为写入
  `cell_core`。
- `input` 可以通过可选 feature 提供 ECS 集成，`cell_core` 不反向依赖 input。
- 用户界面、网络传输、文件持久化与具体领域命令由上层适配器实现。
- 系统命令只执行已注册处理器；本模块不提供任意操作系统 Shell。

## 验证

```bash
cargo test --locked -p cell_core
```
