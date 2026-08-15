# ADR-0009：Console 作为 Control 前端

- 状态：Accepted
- 日期：2026-08-15

## 背景

`cell_core::control` 已提供设置、观测量、命令、请求、响应、事件和终端验证程序。
产品还需要 EUI Console 和远程连接。如果每个前端维护自己的命令注册表、历史和权限
逻辑，行为与安全策略会发生分叉。

## 决策

- 新建平台无关前端模型 crate `cell_console`，目录为 `console/`；
- Console 只处理会话、输入历史、补全、输出和展示状态；
- 设置、命令、权限、解析和领域执行仍由结构化 Control API 拥有；
- 终端和 EUI 是 Console 的展示/输入适配器；
- 远程协议由独立 `cell_control_remote` 适配器实现，所有请求进入 `ControlHandle`；
- 不提供任意操作系统 Shell、文件路径执行、管道、重定向或环境变量展开；
- Blueprint Debug Console 保持实例级调试职责，通过目标选择与应用级 Console 协作。

详细设计见[Cell Console 系统](../architecture/console-system.md)。

## 后果

- 终端、EUI、远程和自动化测试可以共享会话行为；
- EUI 保持通用 Widget 所有权，不吸收 Control 业务；
- 网络认证、TLS、限流和协议版本不会进入 `cell_core`；
- `arena/console` 在迁移前继续作为当前行为基线。

## 替代方案

- 将 Console 全部放入 `cell_core`：会引入 UI、终端和网络职责；
- 每个应用实现自己的 Console：局部简单，但命令、补全和安全行为会分叉；
- 让远程客户端直接调用领域模块：会绕过 Control 的安全点、权限和审计。
