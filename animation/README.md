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
- 默认构建只包含通用动画能力；glTF 骨骼动画导入是显式启用的 `gltf` feature，
  其失败通过 `GltfError` 这一稳定领域错误返回，不把 `anyhow` 暴露为库契约。

`Skeleton::try_new` 校验父索引、无环性、关节映射唯一性与 Pose 数量，并保存独立的
拓扑求值顺序；关节/蒙皮索引保持导入顺序，允许父关节排列在子关节之后。
glTF 导入按全部节点迭代校验层级，非法骨骼以 `GltfError` 返回。

## 验证

```bash
cargo test -p animation
cargo test -p animation --features gltf
```

状态机、混合树和完整序列编辑器尚不是稳定能力。
