# Animation Showcase

这个应用演示 `animation` 与 EUI 的单向组合边界：

```text
animation_showcase -> eui -> animation
                   -> eui_winit
```

`animation` 计算缓动、进度和采样值；应用宿主提供帧间隔并控制持续重绘；EUI 只消费
应用写入 ViewModel 的采样结果。窗口、输入与 GPU 依赖不会进入 `animation` crate。

```bash
cargo run --locked -p animation_showcase
cargo test --locked -p animation_showcase
```
