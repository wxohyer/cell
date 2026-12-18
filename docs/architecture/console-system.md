# Cell Console 系统

> 状态：`cell_core::control` 已提供稳定设置/命令 ID、来源层和版本化设置快照；正式
> `cell_console` 已实现会话目标、Core 脱敏输入历史、导航、容量限制、输出、搜索、过滤
> 和本地补全适配，`arena/console` 已接入。`eui_components::ConsoleDrawer` 已提供正式、
> 服务无关的 EUI Console 表现组件，`ui_showcase` 已接入；远程适配器尚未建立。

Console 是系统设置、观测状态和注册命令的交互前端，不拥有控制语义。根目录
`console/` 中的 `cell_console` 提供平台无关的会话和展示模型；终端、EUI 和远程连接
复用同一个结构化 Control API。

对应决策见[ADR-0009：Console 作为 Control 前端](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0009-console-control-frontend.md)。

## 分层

```mermaid
flowchart LR
    Terminal["终端前端"]
    EUI["EUI Console"]
    RemoteClient["远程客户端"]
    Console["cell_console<br/>会话 + 历史 + 补全 + 展示模型"]
    Client["ControlClient"]
    Core["cell_core::control"]
    Remote["cell_control_remote"]

    Terminal --> Console
    EUI --> Console
    RemoteClient --> Console
    Console --> Client
    Client --> Core
    Client --> Remote
```

`cell_console` 负责：

- 输入历史、滚动输出、过滤、搜索和结构化结果格式化；
- 命令和设置补全、帮助和描述；
- 当前目标、会话、连接和异步任务展示状态；
- 设置列表与编辑所需的前端状态；
- 不依赖 EUI、终端或网络的可测试 View Model。

它不负责：

- 注册设置和命令；
- 权限判定和领域状态修改；
- 任意操作系统 Shell；
- 网络认证、TLS 和传输；
- EUI Widget 实现和平台事件循环。

## 本地前端

当前 `arena/console` 是消费正式 `cell_console` 的终端适配器和运行验证入口。正式 EUI
表现使用 `eui_components::ConsoleDrawer`，由应用把 `ConsoleLine` 投影为 `LogEntry`，并把
提交事件交回 `ConsoleSession`。组件通过 Overlay Manager 进入 `CustomWindow` 层，不持有
`ControlService`。变量树、详情和多目标连接仍属于完整 Console 工作区，而不是底部抽屉
的强制组成部分。

`eui_control::UiFrameControl` 注册 `ui.frame <status|fixed FPS|max|dirty>`。它是
Control 到宿主帧策略的正式适配器；命令权限、历史与分发仍由 Core 负责，真正的 deadline、
前后台节流和 dirty 休眠由 `render::FrameScheduler` 执行。

Core 内建 `list [prefix]` 作为统一系统目录命令。无前缀时，它返回当前 Principal 有权
发现的全部系统变量、领域命令，以及 `get`、`set`、`reset`、`save`、`describe`、`list`
和 `help` 内建命令；结果按名称稳定排序并保留结构化 `Entries` payload，因此终端、EUI
和远程适配器使用同一目录与补全来源。权限不足、Release 不可用或未开放远程访问的领域
条目不会出现在结果中；敏感变量也不会进入结构化目录 payload，避免通过列表旁路泄露值。

`arena/cell_eui_console` 还验证 `stat fps` 和 `stat drawcalls` 会话命令。统计值来自 Host
和 Renderer 的真实帧快照，并以 Core 只读 observed 变量暴露；`stat` 只切换当前会话
浮层，不成为修改应用领域状态的 Core 命令。没有场景资源 Provider 时，`stat scene`
明确报告 unavailable，不生成模拟资源数据。

Blueprint Debug Console 保持具体 Blueprint 实例作用域；应用级 Cell Console 可以
选择该实例为目标，但不能把调试器状态与全局设置注册表合并为另一套语义。

## 远程连接

`cell_control_remote` 位于网络适配层：

- 完成协议版本握手、应用实例发现和请求关联；
- 认证适配器创建 `PrincipalContext`；
- 传输设置查询/修改、命令执行、任务进度和事件订阅；
- 所有请求进入 `ControlHandle`，由应用在安全点执行；
- 远程默认关闭，条目仍需显式允许远程；
- 限制消息大小、频率、并发、订阅数量和会话寿命；
- TLS 和凭据托管由宿主部署层负责。

协议消息与具体传输分离，第一种网络传输目标为 WebSocket。远程接口不提供任意文件
路径、Shell、管道、重定向或环境变量展开。

## 验证要求

- 终端、EUI 和测试客户端消费同一结构化响应；
- 输入历史、补全、过滤、任务取消和目标切换单元测试；
- EUI Console 实际运行和视觉/交互检查；
- 远程回环、认证失败、权限拒绝、限流、断线重连和 Release 限制测试；
- 敏感设置和参数在历史、日志和网络响应中脱敏；
- 桌面、Web 和协议兼容性分别验证。

当前已验证终端与 `ConsoleSession` 消费同一 `ControlResponse`，输入历史只接收 Core
脱敏文本；Core 对敏感变量和敏感命令的响应 payload、展示消息及变量变更事件也不会
下发明文。任务取消、EUI 交互和远程协议相关条目仍待对应模块实现。
