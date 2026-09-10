# 运行时控制系统

`cell_core::control` 为所有 Cell 产品提供统一的运行时变量、观测状态和注册命令。
Cell Console 是其交互前端，不是控制语义的所有者。

本层运行/暂停、观测与会话设置不等于作品编辑。凡改变 Document、资源或需随作品保存的设置，
包括导出的项目设置快照，都必须委托统一 Project Command，不能由 GUI/Console 直接保存成为旁路。
Control 请求日志与 Console 输入历史不是作品 Undo/Redo；详见
[Editor 输入、Command 与作品权威契约](editor-interaction-command-contract.md)。

## 对象模型

| 对象 | 示例 | 所有权 |
| --- | --- | --- |
| 系统设置（兼容名 Variable） | `render.vsync` | Core 保存分层值；领域系统在安全点应用变更 |
| 只读观测量 | `app.fps` | 领域系统发布，控制调用者只能查询 |
| 注册命令 | `blueprint.pause` | 领域适配器发送类型化动作或启动异步任务 |

设置与命令共享小写点分命名空间，名称全局唯一。定义分别具有稳定的 `SettingId` 和
`CommandId`；默认 ID 由名称确定性派生，显式迁移时可保留旧 ID。`get`、`set`、
`reset`、`save`、`describe`、`list` 和 `help` 是保留的内置操作。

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

普通本地和远程请求只能修改 Session 层，不能伪造 Project、Platform、User、
CommandLine 或 CodeOverride 来源。宿主通过 `set_layer` / `reset_layer` 加载受信来源；
Default 只在注册时建立，CodeOverride 只由观测状态发布接口写入。

## 持久化交接

设置用 `Persistence::Transient/User/Project` 声明目标。`save <name>` 将当前有效值提交到
对应的 User 或 Project 内存层；`export_settings` 生成带 schema 版本、`SettingId`、
名称和值的 `SettingsSnapshot`，存储适配器负责将快照写入磁盘、浏览器或云端。
`import_settings` 先验证整份文档再原子应用，未知的已卸载插件设置会报告并忽略，已知
设置的 ID、类型、约束或作用域不匹配则拒绝整次导入。

敏感值和只读观测量不能使用通用 User/Project 持久化；凭据应进入专用 Secret Store。
Core 不执行文件 I/O，后续 `cell_storage/db` 只消费此快照边界。

## 权限与安全

- 变量分别声明读取和写入权限；命令声明执行权限。
- 权限分为 `Read`、`Operate`、`Admin`。
- 远程控制默认关闭；启用后，每个条目仍需显式 `allow_remote`。
- `developer_only` 条目在 Release 模式不可用。
- `sensitive` 条目的命令行参数在历史中脱敏。
- Core 只执行注册处理器，不解释管道、重定向、环境变量或任意系统 Shell。

网络认证、TLS、限流和协议序列化属于未来远程适配器，但不能绕过 Core 权限检查。

以上是当前 `cell_core::control` 兼容 API。三级权限已经通过独立 `cell_permission`
的角色、能力、作用域和策略判定器执行；后续阶段会让每个 Control 条目直接声明领域
能力。兼容方案和资源权限边界见[统一权限系统](permission-system.md)。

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
