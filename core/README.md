# core

`core` 提供轻量 ECS 风格的 `App`、`World`、`Entity`、`Component`、`Resource`、
`Plugin`、`Schedule` 和 `System` 基础类型。

## 边界

- 不依赖 UI、渲染、平台窗口或具体应用。
- 业务模块通过 Plugin 和 System 扩展 App，不把领域行为写入 core。
- `input` 可以通过可选 feature 提供 ECS 集成，core 不反向依赖 input。

## 验证

```bash
cargo test -p core
```
