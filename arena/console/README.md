# Console 模块速览

`arena/console` 提供一个无需图形依赖的命令行控制台原型，用于在进入渲染版控制台前验证命令系统、日志/历史与交互体验。

## 功能亮点

- **命令注册与执行**：通过 `CommandRegistry` 注册命令，支持查询、动态回调执行与错误处理。
- **日志与历史**：`Console` 维护环形日志缓冲与命令历史，支持按级别过滤与 `history` 查看最近操作。
- **FPS 提示**：在 CLI 模式下仍保留帧率估算逻辑，为未来的图形化版本保持一致的运行节奏。

## 快速开始

```bash
cargo run -p console
```

内置命令包括 `help`、`clear`、`echo <text>`、`loglevel <level>`、`history [n]`、`fps [on|off]`、`exit/quit` 等。

## 文档索引

- [设计说明](doc/design.md)：详细介绍架构、数据流及演进计划。
- 代码入口：[`src/main.rs`](src/main.rs) 创建 `Console` 并驱动主循环；核心逻辑集中在 `src/console.rs`、`src/command.rs` 等文件。

## 后续演进

未来在迁移到 `winit + wgpu` 渲染环境时，可沿用同一套命令/日志 API，将 CLI 主循环拆分为 `update` / `handle_event` / `render` 三段，与渲染框架解耦。更多建议见设计说明的“扩展与测试”章节。
