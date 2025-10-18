# SDF 实验说明

`sdf` 原型用于在 `wgpu` 上探索 Signed Distance Field（SDF）相关的渲染技巧，包括动态 Uniform、WGSL 着色器热替换以及多种形状的绘制逻辑。

## 主要特性

- **可调 Uniform**：运行时维护分辨率、时间等 Uniform 数据，为基于时间的动画或过渡效果提供基础。
- **多着色器入口**：`shader.wgsl` 提供默认演示，`grid.wgsl`、`rounded_rect.wgsl` 等文件可在代码中切换以观察不同形状渲染结果。
- **标准 wgpu 初始化流程**：涵盖适配器选择、Surface 配置、Render Pipeline 构建等步骤，可作为后续图形实验的模板。
- **键盘输入监听**：通过 `winit` 捕获按键事件，为添加交互式参数调节预留接口。

## 运行方式

```bash
cargo run -p sdf
```

默认窗口会渲染 `shader.wgsl` 中定义的效果。如需实验其他形状，可在 `main.rs` 中修改 `include_str!("shader.wgsl")` 的路径，或引入运行时热加载逻辑。

## 后续方向

- 为不同 WGSL 文件建立热加载机制，避免每次修改都要重新编译；
- 增加 UI 面板或快捷键，用于调整 SDF 轮廓、颜色或动画速度；
- 将生成的 SDF 数据导出供 `altas` 或主渲染管线复用。
