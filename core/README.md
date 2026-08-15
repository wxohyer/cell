# cell_core

`cell_core` 是 Cell 工作区的平台无关基础层。当前提供轻量 ECS 风格的 `App`、
`World`、`Entity`、`Component`、`Resource`、`Plugin`、`Schedule` 和 `System`
基础类型；运行时变量与命令由 `control` 模块提供。

## 边界

- 不依赖 UI、渲染、平台窗口或具体应用。
- 业务模块通过 Plugin、System 和 Control 注册接口扩展应用，不把领域行为写入
  `cell_core`。
- `input` 可以通过可选 feature 提供 ECS 集成，`cell_core` 不反向依赖 input。
- 用户界面、网络传输、文件持久化与具体领域命令由上层适配器实现。

## 验证

```bash
cargo test -p cell_core
```
