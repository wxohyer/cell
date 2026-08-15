# 运行时控制系统

`cell_core::control` 为所有 Cell 产品提供统一的运行时变量、观测状态和注册命令。
Cell Console 是其交互前端，不是控制语义的所有者。

## 对象模型

| 对象 | 示例 | 所有权 |
| --- | --- | --- |
| 可配置变量 | `render.vsync` | Core 保存分层值；领域系统在安全点应用变更 |
| 只读观测量 | `app.fps` | 领域系统发布，控制调用者只能查询 |
| 注册命令 | `blueprint.pause` | 领域适配器发送类型化动作或启动异步任务 |

变量与命令共享小写点分命名空间，名称全局唯一。`get`、`set`、`reset`、`describe`、
`list` 和 `help` 是保留的内置操作。

## 数据流

```mermaid
flowchart LR
    Frontend["EUI / CLI / 启动参数 / 远程适配器"]
    Queue["ControlHandle 请求队列"]
    Service["ControlService"]
    Policy["权限、构建模式、远程白名单"]
    Registry["变量与命令注册表"]
    Domain["Render / Blueprint / App 领域队列"]
    Events["结构化响应、变更事件、历史"]

    Frontend --> Queue
    Queue --> Service
    Service --> Policy
    Policy --> Registry
    Registry --> Domain
    Service --> Events
    Events --> Frontend
```

宿主可以在同一线程直接调用 `request` / `execute_line`。其它线程只能通过
`ControlHandle` 提交请求；应用在更新安全点调用 `process_pending`。命令处理器接收
调用者、目标和类型化参数，但不获得整个 `ControlService` 的可变引用。

## 变量来源

有效值按以下顺序覆盖：

```text
Default < Project < Platform < User < CommandLine < Session < CodeOverride
```

每层分别保留。`reset` 默认移除 Session 层，然后自动恢复下一层。普通调用不能移除
Default，也不能写入只读观测量；宿主使用 `publish_observed` 发布观测状态。

## 权限与安全

- 变量分别声明读取和写入权限；命令声明执行权限。
- 权限分为 `Read`、`Operate`、`Admin`。
- 远程控制默认关闭；启用后，每个条目仍需显式 `allow_remote`。
- `developer_only` 条目在 Release 模式不可用。
- `sensitive` 条目的命令行参数在历史中脱敏。
- Core 只执行注册处理器，不解释管道、重定向、环境变量或任意系统 Shell。

网络认证、TLS、限流和协议序列化属于未来远程适配器，但不能绕过 Core 权限检查。

以上是当前 `cell_core::control` API。已接受的目标架构会将通用身份上下文、能力、
作用域、策略和判定器迁移到独立 `cell_permission` crate；Control 改为声明控制领域能力
并调用共享判定器。兼容方案和资源权限边界见[统一权限系统](permission-system.md)。

## 前端边界

- `arena/console` 是当前可运行的终端适配器。
- EUI 继续提供通用输入、列表、弹层和树控件；控制台组合层消费结构化
  `ControlResponse`、`EntrySnapshot` 和 `ControlEvent`。
- Blueprint Debug Console 保持蓝图实例作用域，不与应用级 Cell Console 混为一体。

正式 Console 的会话、EUI 和远程边界见[Cell Console 系统](console-system.md)。

## 验证

```bash
cargo test -p cell_core -p console
cargo clippy -p cell_core -p console --all-targets -- -D warnings
cargo run -p console
```
