# cell_app

`cell_app` 是基础 3D 渲染示例，负责装配 winit、wgpu、`render`、`input` 和 `math`，
加载示例模型并验证相机与帧调度。

## 运行

```bash
cargo run -p cell_app
```

## 边界

- 本 crate 是应用组合根，不提供其他正式 crate 应依赖的公共领域能力。
- 模型、纹理和平台生命周期属于示例应用；可复用渲染能力应放入 `render`。
- Web 与桌面分支应保持在应用 runtime 或资源加载适配层。

## 验证

```bash
cargo check -p cell_app
```

渲染结果需要实际启动窗口检查。
