# Console 模块设计说明

## 1. 目标与角色
- 提供无需图形依赖即可运行的命令行原型，验证命令系统、日志/历史能力与交互体验。
- 保持接口与命名与未来 `winit + wgpu` 图形渲染版本兼容，为集成 UI 框架（如 `eui`）做好结构铺垫。
- 默认支持离线构建运行（不访问网络），适用于快速调试与嵌入其他工程。

## 2. 快速体验
- 运行命令：在仓库根目录执行 `cargo run -p console`。
- 内置命令：
  - `help` 列出命令清单；
  - `clear` 使用 ANSI 转义清屏；
  - `echo <text>` 回显输入；
  - `loglevel <trace|debug|info|warn|error>` 查询或设置日志等级；
  - `history [n]` 查看最近 n 条命令（默认 10 条）；
  - `fps [on|off]` 切换提示符中的 FPS 显示；
  - `exit` / `quit` 退出程序。

## 3. 架构概览
```
stdin -> main loop -> Console::execute -> CommandRegistry
                                     -> Command handler -> Console::* (log/write/update)
```
- `main.rs`：创建 `Console`，在循环中刷新 FPS、渲染提示符、读取用户输入并执行。
- `Console`：维护运行状态（日志级别、输出缓冲、命令历史、FPS 统计），封装日志写入、命令执行、提示符渲染。
- `CommandRegistry`：以 `Vec<CommandEntry>` 保存命令元信息，提供注册、查询、临时取出回调等能力，避免借用冲突。
- `ConsoleConfig`：配置历史容量、默认日志等级等参数，提供灵活度。
- `LogRecord`：记录日志等级、时间戳与消息，构成后续 GUI 渲染的基础数据。
- `util::split_args`：简易的 shell 风格参数拆分器，支持双引号包裹文本。

## 4. 关键流程
1. 用户输入一行命令，`Console::execute` 负责解析。
2. 利用 `split_args` 拆分命令名与参数，写入命令历史（遵循 `max_command_history` 限制）。
3. 查询 `CommandRegistry`，临时取回闭包并执行，闭包通过上下文访问 `Console` 状态。
4. 命令返回 `Result<(), String>`：若失败，`Console` 自动记录 `Error` 日志。
5. `Console::log` 将符合当前 `log_level` 的消息写入环形缓冲，并同步打印到 stdout。

## 5. 状态与数据管理
- 输出缓冲：`VecDeque<LogRecord>` 作为环形队列，长度上限由 `max_history_lines` 控制，供未来 UI 渲染消费。
- 命令历史：同样使用 `VecDeque` 保留最近命令，支持 `history` 命令分页查看。
- FPS：`update_fps` 基于帧时间差估算 FPS，CLI 版本展示于提示符，保证与 GUI 版本行为一致。

## 6. 向图形渲染演进
1. 引入 `winit` / `wgpu`，通过 feature 区分 `native` / `wasm` 平台。
2. 拆分 CLI 主循环逻辑为 `Console::update`、`Console::handle_event`、`Console::render`，对应事件循环、输入处理、渲染绘制。
3. 使用 `eui` 等组件呈现日志滚动区域、命令输入框与历史导航。
4. 保持 `CommandRegistry` API 不变，可扩展更多调试命令、异步任务或系统诊断功能。

## 7. 扩展与测试建议
- 命令体系：设计宏/DSL 简化注册流程，引入命名空间与权限控制。
- 配置加载：支持从文件或环境变量构建 `ConsoleConfig`，方便针对不同部署自定义容量与默认日志。
- 日志增强：增加格式化模板（时间戳、颜色），并预留与全局日志管线互通的接口。
- 测试策略：
  - 针对 `split_args` 编写单元测试覆盖空格、引号等典型用例。
  - 通过 `Console` API 驱动命令执行，验证日志过滤与错误分支。
  - 后续引入模拟事件循环测试 `update_fps`、`prompt` 等行为。

## 8. 当前限制与注意事项
- CLI 版本仅支持单行输入，不含命令补全和行内编辑，可考虑集成 `rustyline` 等库增强体验。
- 日志时间戳尚未格式化输出，GUI 版本需统一格式和颜色方案。
- FPS 数值在 CLI 下受用户输入频率影响，仅作为迁移到渲染版本的占位特性。

> 本文档用于梳理 `arena/console` 模块的核心架构与演进方向，为后续图形化实现和功能拓展提供依据。
