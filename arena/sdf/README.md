# SDF Shader Playground

`sdf` 目录包含若干基于 `wgpu` 的 2D 签名距离场（SDF）实验程序，聚焦于 shader 效果、时间驱动动画与窗口交互。

## 主程序 `cargo run -p sdf`

- 通过 [`src/shader.wgsl`](src/shader.wgsl) 绘制一个动态组合图形：旋转线段、圆形与矩形相互叠加，并叠加柔和的渐变与光晕效果。 
- [`Uniforms`](src/main.rs) 携带分辨率与时间参数，逐帧写入 GPU buffer，`time` 用于驱动旋转与光效动画。 
- 支持窗口大小调整，分辨率变化会即时更新 uniforms，避免抗锯齿错误。 
- `Esc` 或关闭窗口即可退出，渲染错误时会通过日志输出原因。 

## 其它二进制入口

该 crate 同时提供两个附加示例，可通过 `--bin` 运行：

```bash
cargo run -p sdf --bin grid
cargo run -p sdf --bin rounded_rect
```

二者共用一套窗口/管线初始化流程，分别演示基于 [`grid.wgsl`](src/grid.wgsl) 的网格可视化，以及 [`rounded_rect.wgsl`](src/rounded_rect.wgsl) 的圆角矩形 SDF 渲染。

## 代码结构

- [`src/main.rs`](src/main.rs)：事件循环、uniform 更新与渲染管线配置。 
- [`src/bin/*.rs`](src/bin) + 对应 `.wgsl`：额外的 SDF 变体，便于对比不同 shader 写法。 

## 调试建议

- 启用 `RUST_LOG=info` 可观察窗口、surface 初始化与渲染重试信息。 
- 如需实验更多形状，可在现有 shader 中加入新的距离函数，或创建新的 `--bin` 入口以保持案例独立。
