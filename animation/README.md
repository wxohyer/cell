# animation

`animation` 提供曲线、缓动、目标绑定、动画序列和按帧调度。它是建立在 EUI、输入
和渲染能力之上的高层功能模块，不是基础 crate。

## 职责

- `core`：插值、缓动曲线、关键帧和时间工具；
- `runtime`：`AnimTarget`、`Animation`、`AnimationSequence` 和 `Animator`；
- `database`：共享曲线与内置预设；
- `io`：动画资产的 JSON 读写；
- `graph`：动画图原型节点。

## 边界

- 宿主每帧调用 `Animator::update(dt)`，animation 不拥有应用主循环。
- 视觉目标通过 `AnimTarget` 绑定，不把具体应用类型写入动画核心。
- 当前直接依赖 `math`、`eui`、`input` 和 `render`；新增依赖前应先检查是否属于
  应用组合责任。

## 验证

```bash
cargo test -p animation
```

状态机、混合树和完整序列编辑器尚不是稳定能力。
