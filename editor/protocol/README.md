# Cell Editor Protocol (`cell_editor_protocol`)

`cell_editor_protocol` 是 `cell_editor`、`cell_editor_host` 与 `cell_editor_cli` 共享的超轻量协议与标准 MCP 传输层。

## 职责边界

- **负责**：
  - 标准 **MCP (2025-11-25)** JSON-RPC 2.0 stdio 服务端骨架（`McpBackend` trait、`serve_stdio`、`handle_message`、`tool_spec`、4 MiB 请求 / 16 MiB 响应有界预算）。
  - 跨 Host 共享线格式与值类型（`PublicationProfile`、`ResourcePackageSource`、`NativeOutputSpec`、`SceneAnimatorAccess`、`PublicNumberAccess`）。
  - 格式注册表清单（`format_registry::current_inventory`）。
- **不负责**：
  - 不依赖 `cell_project`、领域编辑器、GUI、渲染、音频、窗口或本地/Web 项目会话执行；同时兼容 Desktop 与 `wasm32-unknown-unknown`。

## 模块导航

- 共享无界面宿主层：[Cell Editor Host](../host/README.md)
- 命令行与 MCP 入口：[Cell Editor CLI](../../app/cell_editor_cli/README.md)
- 桌面与 Web 工作台：[Cell Editor](../../app/cell_editor/README.md)
- 架构边界：[模块边界](../../docs/architecture/module-boundaries.md)
