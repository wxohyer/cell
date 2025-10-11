**Console MVP（离线可运行）**

- 目标：提供一个无需外部依赖即可运行的最小可交互版本，体验命令系统与日志/历史等基础能力；后续再替换为 `winit + wgpu` 图形渲染。

**运行方式**
- 在仓库根目录执行：
  - `cargo run -p console`
- 交互：
  - `help` 列出内置命令；
  - `clear` 清屏；
  - `echo <text>` 回显文本；
  - `loglevel <trace|debug|info|warn|error>` 设置日志等级；
  - `history [n]` 查看最近 n 条命令；
  - `fps [on|off]` 开关在提示符中显示 FPS；
  - `exit`/`quit` 退出。

**说明**
- 当前版本不依赖 `winit/wgpu`，保证在无网络的环境下可以编译体验交互；
- API 与数据结构已按设计文档命名（`Console`、`ConsoleConfig`、`CommandRegistry`、`LogLevel` 等），为后续图形化版本打基础；
- 清屏使用 ANSI 转义（Windows 10+ PowerShell 支持）。若你的终端未开启，可临时忽略或手动滚动。

**后续切换到图形渲染**
- 在 `arena/console` 中引入 `winit`/`wgpu` 并按 feature `native/wasm` 分支；
- 将 `Console::render/handle_event/update` 与 `winit` 事件循环打通；
- 增加文本渲染与滚动区域（复用 `eui`）。

