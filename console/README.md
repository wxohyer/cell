# cell_console

`cell_console` 是 `cell_core::control` 的平台无关前端模型。终端、EUI 面板和未来远程
客户端共享这里的输入历史、输出行、过滤和补全行为，不建立第二套命令或设置注册表。

## 职责

- 维护经过 Core 脱敏后的输入历史和导航游标；
- 将结构化 `ControlResponse` 转换为稳定的展示行；
- 提供输出容量限制、清空、文本搜索和级别过滤；
- 通过本地适配方法驱动 `ControlService`，并保留未来远程端点的结构化边界。
- 记录前端自身的展示命令，例如终端清屏或会话级统计浮层切换；这类命令不得修改领域状态。

输入 `list` 可按名称稳定排序列出当前调用者有权查看的全部系统变量、注册命令和 Core
内建命令；`list <prefix>` 可按前缀筛选。`help <name>` 可继续查看变量或命令详情。

## 非职责

- 不注册领域命令或设置；
- 不执行 Shell、路径展开、管道或环境变量替换；
- 不拥有 EUI Widget、终端 I/O、网络认证或 WebSocket；
- 不绕过 Core 的权限、远程白名单和安全点。

## 验证

```bash
cargo test --locked -p cell_console
```
