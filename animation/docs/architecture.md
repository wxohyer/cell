# Animation 架构

## 定位

`animation` 是 UI 与平台无关的动画计算库。它负责把时间推进转换为可采样的值和事件，
不拥有窗口、输入、GPU、线程、应用事件循环或项目资产存储。

这里的“独立”指不依赖任何具体表现层。`animation` 仍可直接依赖 `math`、序列化和错误
类型等基础能力；`math` 自身的传递依赖不等于 `animation` 对对应模块建立了直接契约。
直接依赖事实以 `animation/Cargo.toml` 为准。

## 分层

| 层 | 职责 | 不负责 |
| --- | --- | --- |
| `core` | 插值、缓动、曲线、关键帧、时间进度 | 帧循环和目标对象 |
| `runtime` | `Transition`、目标绑定、序列和调度 | 决定何时产生下一帧 |
| `io` | 通用动画 JSON | 虚拟文件系统和项目资产索引 |
| `graph` | 可序列化动画图原型节点 | 编辑器画布和稳定状态机产品能力 |

`Transition<T>` 适用于高频、短生命周期的值过渡。`Animator`、`Animation` 和
`AnimationSequence` 用于需要目标绑定、事件或组合调度的场景。两条路径都由宿主传入
`delta_seconds`，因此同样可用于桌面、Web、测试和离线采样。

## 依赖方向

```text
examples/animation ──> eui_winit ──> render / input / platform
        │
        ├────────────> eui ─────────> animation ──> math
        │                                  │
        └──────────────────────────────────┘
```

约束如下：

- `animation` 的正式依赖和 dev-dependencies 都不得反向引入 EUI、渲染或窗口库；
- EUI 可以消费 `Transition` 和 `Easing`，但动画核心不知道 Widget 或 ViewModel；
- UI 集成演示属于 `examples/animation` 组合根，不属于动画核心 crate；
- 宿主拥有时钟与重绘策略，动画对象只报告当前值和是否仍处于活动状态。

## 三维边界

旧骨骼运行时与 glTF 导入 feature 已退役，新的 rig/clip 数据和来源转换分别由
cell_3d / cell_3d_tools 设计负责。当前进度见
[实施记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/three-d-implementation-progress.md)。
通用动画继续提供曲线、补间、序列、图与 JSON，不反向依赖三维资产或编辑器。

## 所有权边界

| 状态或行为 | 所有者 |
| --- | --- |
| 曲线、播放进度、当前采样值 | `animation` |
| 帧间隔、持续重绘、暂停和后台策略 | 应用宿主 |
| Widget 状态、输入反馈、视觉呈现 | EUI 或其它表现层 |
| GPU 骨骼矩阵上传、材质和网格 | `render` |
| 项目资源 ID、版本、事务和存储 | 项目/数据库/存储层 |

目标绑定使用闭包隔离业务对象。若动画值需要参与事务，应用应在语义操作的起点和终点提交
事务，而不是把逐帧采样写成大量撤销记录。

## 验证矩阵

```bash
cargo test --locked -p animation
cargo test --locked -p animation_showcase
cargo check --locked -p animation --target wasm32-unknown-unknown
cargo check --locked -p animation_showcase --target wasm32-unknown-unknown
cargo tree -p animation -e dev
cargo tree -p animation_showcase -e normal
```

新增依赖时同时检查核心构建、EUI 消费端和 wasm32，避免依赖反转。
