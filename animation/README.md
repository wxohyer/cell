# animation

`animation` 提供曲线、缓动、轻量补间、目标绑定、动画序列和按帧调度。它只依赖
`math` 等基础能力，可以由 EUI、渲染和应用层共同复用。

详细的模块分层、依赖方向和 feature 规则见
[Animation 架构](docs/architecture.md)。

## 职责

- `core`：插值、缓动曲线、关键帧和时间工具；
- `runtime`：无分配的 `Transition<T>`，以及 `AnimTarget`、`Animation`、
  `AnimationSequence` 和 `Animator`；
- `database`：共享曲线与内置预设；
- `io`：动画资产的 JSON 读写；
- `graph`：动画图原型节点。

## 边界

- 宿主每帧调用 `Animator::update(dt)`，animation 不拥有应用主循环。
- 高频 UI 状态过渡优先使用值类型 `Transition<T>`，避免为每个控件建立闭包和
  trait object。
- 视觉目标通过 `AnimTarget` 绑定，不把具体应用类型写入动画核心。
- `animation` 不依赖 `eui`、`input`、`render` 或窗口/GPU；EUI 集成示例位于
  `examples/animation`，由独立应用组合这些能力。
- 旧骨骼与 glTF 导入实验已退役；新的三维动画由 cell_3d 设计负责，
  见[三维实施记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/three-d-implementation-progress.md)。

## 验证

```bash
cargo test --locked -p animation
```

状态机、混合树和完整序列编辑器尚不是稳定能力。

贝塞尔预设库的当前文件身份、严格 codec 与验证入口见[贝塞尔预设格式](docs/bezier-preset-format.md)。
