# animation

`animation` 提供曲线、缓动、轻量补间、目标绑定、动画序列和按帧调度。它只依赖
`math` 等基础能力，可以由 EUI、渲染和应用层共同复用。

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
- glTF 导入由默认启用的 `gltf` feature 提供；只需要曲线和补间的下游可以关闭
  default features。

## 验证

```bash
cargo test -p animation
cargo test -p animation --no-default-features
```

状态机、混合树和完整序列编辑器尚不是稳定能力。
