# animation 模块设计

## 模块职责
- 提供统一的插值与缓动曲线定义，支持对任意可线性插值的数据进行时间驱动的过渡。
- 暴露运行时动画调度器，使上层（例如 UI、蓝图或渲染层）能够按帧更新并接收动画事件。
- 管理可复用的曲线/缓动资产，支持从配置文件或代码注册共享资源。
- 为后续的动画图（blend/state graph）以及序列编辑器奠定基础结构。

## 代码结构
```
animation
├── core        // 插值、缓动曲线以及时间工具
├── database    // 缓存曲线资产的轻量数据库
├── graph       // 动画图原型节点（后续将扩展为状态机/混合树）
├── io          // 动画资产的序列化与反序列化
└── runtime     // 动画运行时：目标绑定、动画实例、序列与调度器
```

### core 子模块
- `curve`：定义 `AnimationCurve` trait 及 `LinearCurve`、`CubicBezierCurve`、`FnCurve` 等实现。内部带有数值求解（牛顿+二分）保证 Bezier 曲线的精度。
- `easing`：封装常见缓动预设（Linear、Ease、Elastic、Bounce 等），并提供 `sample` 与 `curve` 方法，分别用于运行时取值与生成可共享的 `Arc<dyn AnimationCurve>`。
- `key`：描述关键帧数据结构，支持普通关键帧与贝塞尔关键帧。
- `traits`：收拢 `Lerp` trait 以及 `NowDuration` 时间工具，统一线性插值实现。

### runtime 子模块
- `target`：`AnimTarget` 以 getter/setter 闭包与具体业务数据解耦，便于绑定 UI 属性或引擎对象。
- `animation`：`Animation<T>` 表示单个属性的补间动画，内部记录起止值、曲线、时长与事件回调。
- `sequence`：`SequenceNode` 支持串行/并行组合动画，`AnimationSequence` 则以树状结构驱动这些节点。
- `animator`：`Animator` 管理运行时所有动画与序列，每帧调用 `update(dt)` 推进时间，同时产生日志事件。
- `events`：定义动画事件与标记（如关键帧 Marker），用于通知上层逻辑。

### database 与 io
- `AnimationDatabase` 维护曲线名称到 `Arc<dyn AnimationCurve>` 的映射，并内置一套 CSS/常用缓动预设，支持运行时注册扩展。
- `io` 模块提供贝塞尔预设的 JSON 读写能力，可配合设计工具导入自定义曲线。

### graph 原型
当前 `graph` 仅包含示例节点（如 `LerpNode`、`AddNode`），用于验证接口。后续会扩展为：
1. **状态节点**：处理状态机切换、条件判断。
2. **混合节点**：支持多输入动画的权重混合、遮罩。
3. **参数系统**：将 `ParamValue` 扩展为更多类型，支持脚本/事件驱动。

## 运行时流程
1. **资产准备**：通过 `AnimationDatabase::with_builtin_curves()` 或手动注册缓动曲线。
2. **实例创建**：构建 `AnimTarget` 绑定实际属性，随后创建 `Animation<T>` 并设定曲线、起止值与事件。
3. **组合调度**：将动画直接交给 `Animator::add_anim`，或使用 `SequenceNode` 组装为树，再交给 `Animator::add_sequence`。
4. **帧更新**：游戏循环/渲染主线程调用 `Animator::update(dt)` 推进时间。Animator 内部会：
   - 调用每个动画/节点的 `update`，驱动目标属性。
   - 将触发的 `AnimationEvent` 推入 `events` 队列供上层消费。
   - 移除已完成的动画，保持集合紧凑。

## 数据与时间模型
- 时间粒度统一为秒（`f32`），使用 `NowDuration` 记录 `elapsed/duration` 并提供 `ratio()`。
- 所有曲线采样值被 clamp 到 `[0,1]`，避免数值漂移导致的 overshoot。
- `Lerp` trait 为 `f32` 与 `math` 向量提供默认实现，便于拓展更多类型（例如颜色、矩阵）。

## 事件机制
- `Animation` 支持在开始/结束时派发 `AnimationEvent`，序列节点可以级联这些事件。
- `Animator` 暴露 `events: Vec<AnimationEvent>`，使用者在每帧更新后读取并清空。
- `Marker` 暂作为关键帧标记的占位结构，未来将结合图编辑器生成更丰富的事件。

## 扩展计划
1. **序列编辑器集成**：为 `SequenceNode` 增加延迟、条件与循环控制，并提供可序列化描述。
2. **目标抽象升级**：支持弱引用/句柄，避免闭包生命周期限制。
3. **图驱动动画**：实现状态机、混合树，与蓝图系统互操作。
4. **事件系统增强**：增加事件总线或 `async` 通知，支持跨线程消费。
5. **序列化格式**：基于 `serde` 为动画曲线、关键帧、序列提供统一的导入导出能力。

## 与其他模块的协作
- `render`/`eui`：使用 `AnimTarget` 驱动视觉属性，如透明度、位移、颜色等。
- `blueprint`：可将动画图与脚本逻辑绑定，通过事件与参数系统实现条件驱动。
- `doc`：负责持久化动画资产，`io` 模块的 JSON 读写可直接复用。
- `input`：结合动画事件实现交互反馈（例如按钮按下时触发的缩放动画）。

该设计文档将随功能迭代持续更新，确保团队成员能够快速理解动画模块的职责与扩展点。
