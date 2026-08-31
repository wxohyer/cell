# Animation 架构

## 定位

`animation` 是 UI 与平台无关的动画计算库。它负责把时间推进转换为可采样的值、事件
和骨骼姿态，不拥有窗口、输入、GPU、线程、应用事件循环或项目资产存储。

这里的“独立”指不依赖任何具体表现层。`animation` 仍可直接依赖 `math`、序列化和错误
类型等基础能力；`math` 自身的传递依赖不等于 `animation` 对对应模块建立了直接契约。
直接依赖事实以 `animation/Cargo.toml` 为准。

## 分层

| 层 | 职责 | 不负责 |
| --- | --- | --- |
| `core` | 插值、缓动、曲线、关键帧、时间进度 | 帧循环和目标对象 |
| `runtime` | `Transition`、目标绑定、序列和调度 | 决定何时产生下一帧 |
| `skeletal` | 骨架、关节轨道、姿态采样 | 模型渲染和资源管理 |
| `io` | 通用动画 JSON；可选 glTF 骨骼导入 | 虚拟文件系统和项目资产索引 |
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

arena/render_playground (animation/gltf) ─> animation
```

约束如下：

- `animation` 的正式依赖和 dev-dependencies 都不得反向引入 EUI、渲染或窗口库；
- EUI 可以消费 `Transition` 和 `Easing`，但动画核心不知道 Widget 或 ViewModel；
- UI 集成演示属于 `examples/animation` 组合根，不属于动画核心 crate；
- 渲染沙盒需要 glTF 骨骼导入时，必须在依赖处显式启用 `gltf` feature；
- 宿主拥有时钟与重绘策略，动画对象只报告当前值和是否仍处于活动状态。

## Feature 策略

| feature | 默认 | 内容 | 适用方 |
| --- | --- | --- | --- |
| 空默认集 | 是 | 曲线、补间、序列、图和骨骼运行时 | EUI、业务逻辑、Web |
| `gltf` | 否 | glTF 文档/文件中的骨架与动画片段导入 | 资产工具、场景和渲染应用 |

glTF 导入以 `GltfError` 返回结构化领域错误。库接口不返回 `anyhow::Error`；应用可在组合
根按自身诊断策略把领域错误包装为日志、通知或更高层错误。

文件路径导入只是一种宿主便利入口。没有直接文件系统的平台应先通过自己的存储适配器
取得字节和缓冲区，再调用文档级导入函数；`animation` 不因此依赖 `cell_storage`。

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

## glTF 适配器的拆分条件

目前 glTF 导入规模较小，并与骨骼数据模型紧密相邻，保留为可选模块比新增 crate 更简单。
满足以下任一条件时，再评审拆为 `cell_animation_gltf` 等独立适配器：

- 同时支持多种动画资产格式，需要共享导入管线；
- 导入开始拥有异步 I/O、缓存、资源 ID 或项目版本语义；
- glTF 第三方依赖明显拖慢不使用导入功能的开发构建；
- 导入格式需要独立版本发布或被动画核心以外的工具复用。

即使拆分，目标方向仍应是“格式适配器依赖动画数据模型”，不能让动画核心反向依赖资产
系统或场景编辑器。

## 验证矩阵

```bash
# 纯核心能力
cargo test -p animation

# 可选资产导入
cargo test -p animation --features gltf

# EUI 组合示例
cargo test -p animation_showcase

# Web 基线与可选导入编译
cargo check -p animation --target wasm32-unknown-unknown
cargo check -p animation --target wasm32-unknown-unknown --features gltf
cargo check -p animation_showcase --target wasm32-unknown-unknown

# 依赖方向检查
cargo tree -p animation -e dev
cargo tree -p animation_showcase -e normal
```

新增依赖或 feature 时，应同时检查默认构建、显式 feature、EUI 消费端和 wasm32，避免
只在某一个组合根中发现依赖反转。
