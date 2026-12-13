# Cell Editor Host (`cell_editor_host`)

`cell_editor_host` 是零 GUI、零 GPU 的无界面项目会话装配、自动化引擎与无窗口宿主层，由 [`cell_editor`](../../app/cell_editor/README.md)（桌面/Web 工作台）与 [`cell_editor_cli`](../../app/cell_editor_cli/README.md)（命令行与标准 MCP 服务）共同复用。

## 职责边界

- **负责**：
  - 正式产品 `ProjectSession` / `ProjectDocumentSession` 装配（[session_api.rs](src/session_api.rs)、[document_port.rs](src/document_port.rs)）。
  - 自动化协议、权限判定、回执与执行引擎（`automation`）。
  - 无窗口长会话宿主 `HeadlessHost` 与可插拔运行驱动接口 `HeadlessRuntimeFactory` / `HeadlessRuntimeDriver`（[headless.rs](src/headless.rs)）。
  - 会话恢复调度（[session_recovery_host.rs](src/session_recovery_host.rs)）、项目生命周期、发布与 `.cellpack` 交换、glTF 源读取、函数库目录与运行输出窗口观察。
- **不负责**：
  - 不依赖 `wgpu`、`render`、`pathtrace`、`eui_winit`、`rfd`、`cell_audio`、`cell_icons/builtin`、`frontend/*` 或 `wasmtime`/`cranelift`。
  - 不另建第二套作品权威、历史或持久化通道；一切作品修改仍经 `ProjectSession` / `ProjectDocumentSession` 的正式 Command 路径。

[文档端口](src/document_port.rs) 投影资源目录时沿用作者清单的创建和更新时间，重复查询同一状态不会改变时间戳。编辑器 UI 自动化按接受编辑后的作者版本读取文档资源并校验权限。操作回执交付时重新授权，原观察仍同时受保存版本和作者游标约束。

## 模块导航

- 超轻量协议与 MCP 传输层：[Cell Editor Protocol](../protocol/README.md)
- 命令行与标准 MCP 入口：[Cell Editor CLI](../../app/cell_editor_cli/README.md)
- 桌面与 Web 工作台：[Cell Editor](../../app/cell_editor/README.md)
- 架构边界：[模块边界](../../docs/architecture/module-boundaries.md)

## 跨包测试

Cargo 只为正在测试的包启用 `cfg(test)`。工作台在[开发依赖](../../app/cell_editor/Cargo.toml)中启用
`cell_editor_host/test-support`，以便在测试中控制恢复调度和发布回执交付、构造自包含的 glTF 来源，
并在桌面验证 Web 的生命周期拒绝回执。该功能默认关闭。
