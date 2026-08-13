# eui_demo

`eui_demo` 是 EUI 与 `core` App/Plugin/System 模型的集成示例。

## 运行

```bash
cargo run -p eui_demo
```

## 边界

本 crate 只负责示例装配。可复用 Widget、输入适配或渲染能力应分别进入 `eui`、
`input` 或 `render`，不应沉淀在 demo 中。

## 验证

```bash
cargo check -p eui_demo
```
