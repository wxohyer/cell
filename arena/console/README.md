# Console 设计说明

## 一、目标与定位
- 提供一个无需图形依赖即可运行的命令行原型，验证 `Console` API、命令系统、日志/历史能力与交互体验。
- 保持模块边界清晰，为后续切换 `winit + wgpu` 渲染管线、集成 `eui` 文本组件做好命名与结构铺垫。
- MVP 运行环境默认无网络依赖，可在任何支持 ANSI 转义的终端中快速体验。

## 二、快速开始
- 构建运行：在仓库根目录执行 `cargo run -p console`。
- 内置命令：
  - `help` 列出命令清单；
  - `clear` 使用 ANSI 转义清屏；
  - `echo <text>` 回显输入；
  - `loglevel <trace|debug|info|warn|error>` 查询或设置日志等级；
  - `history [n]` 查看最近 n 条命令（默认 10 条）；
  - `fps [on|off]` 切换提示符中的 FPS 显示；
  - `exit`/`quit` 退出程序。

## 三、运行时架构概览
1. `main.rs` 创建 `Console` 实例并进入主循环：
   - 每帧调用 `update_fps` 计算帧率。
   - 根据 `show_fps` 状态刷新提示符。
   - 阻塞读取一行用户输入并交由 `execute` 处理。
2. `Console` 负责状态管理（日志级别、输出缓冲、命令历史、FPS 状态）并持有 `CommandRegistry`。
3. `CommandRegistry` 存储命令元信息与回调，实现注册、查找、临时取出回调等能力，避免生命周期/借用冲突。
4. `Console` 将日志写入内存队列，同时打印到 stdout，GUI 版本可复用同样的日志源驱动渲染。

整体调用顺序：
```
stdin -> main loop -> Console::execute -> CommandRegistry -> Command handler -> Console::* (log/write/update)
```

## 四、核心模块说明
- `Console`（`src/console.rs`）
  - 创建时注册内置命令，维护输出缓冲 `VecDeque<LogRecord>` 和命令历史。
  - `execute` 负责解析命令、执行回调，并在命令失败时写入错误日志。
  - `update_fps` 基于最近两帧时间差估算 FPS，提示符渲染逻辑集中在 `prompt`。
  - 通过 `clear_screen` 输出 ANSI 控制字符，后续 GUI 版本可替换为渲染层清屏。
- `CommandRegistry`（`src/command.rs`）
  - 内部以 `Vec<CommandEntry>` 存储命令；`take_handler` / `put_handler` 用于在调用期间暂时取得闭包所有权，规避多重可变借用。
  - 对外暴露 `register`、`list_snapshot`、`find_index` 等接口，方便动态拓展命令。
- `ConsoleConfig`（`src/config.rs`）
  - 提供历史行数上限、命令历史长度、初始日志等级等参数；默认值贴合 CLI MVP 运行。
- `LogRecord`（`src/log.rs`）
  - 记录日志等级、时间戳与消息，后续渲染层可据此决定颜色/动画。
- `util::split_args`（`src/util.rs`）
  - 简易的 shell 风格参数切分器，支持双引号包裹文本，GUI 版本可扩展更多编辑能力。

## 五、命令生命周期
1. 用户输入以字符串形式进入 `Console::execute`。
2. 利用 `split_args` 拆分命令名与参数，并写入命令历史（受 `max_command_history` 限制）。
3. 查询命令注册表，临时取出对应闭包执行；闭包通过上下文参数访问 `Console` 状态。
4. 命令返回 `Result<(), String>`：
   - `Ok`：由命令自身决定是否输出内容；
  - `Err`：`Console` 自动写入 `Error` 日志。

## 六、状态与数据流
- 日志输出：`Console::log` 将符合当前 `log_level` 的消息写入环形缓冲，并实时打印；缓冲上限由 `max_history_lines` 控制。
- 命令历史：使用 `VecDeque` 保留最近命令，`history` 命令可分页查看。
- FPS：即使运行在 CLI 中也维护帧率，确保未来迁移到图形渲染后行为一致；CLI 模式默认每次用户输入算一帧。

## 七、对接图形渲染的演进路径
1. 在 `arena/console` 引入 `winit`/`wgpu`，按 `native/wasm` feature 区分平台初始化。
2. 将当前 CLI 主循环拆分为 `Console::update`、`Console::handle_event`、`Console::render`，分别与事件循环、输入系统、渲染管线对接。
3. 日志与命令缓冲改由渲染层消费，使用 `eui` 组件实现滚动区域、输入框、命令历史回放。
4. 继续沿用 `CommandRegistry` 扩展命令，可增加异步任务、调试面板等高级功能。

## 八、扩展与测试建议
- 命令体系：封装宏/DSL 简化注册流程，引入命名空间与权限控制。
- 配置体系：支持从文件/环境变量加载 `ConsoleConfig`，便于在不同环境下调整历史容量和默认日志等级。
- 日志系统：增加格式化模板（时间戳、颜色），并预留与全局日志汇聚系统对接的接口。
- 测试策略：为 `split_args`、命令执行与日志过滤等模块补充单元测试，锁定行为回归；通过接口抽象方便无交互场景下驱动命令执行。

## 九、当前限制
- 仅支持单行输入，不含行内编辑/补全等交互体验。
- 日志时间戳目前未格式化输出；未来 GUI 版本可统一格式。
- FPS 在 CLI 模式下依赖命令输入间隔，数值仅作演示，不应视为真实性能指标。

> 本设计文档聚焦 MVP 行为与结构，作为后续图形化实现与功能拓展的对照基础。

