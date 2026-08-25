# 性能基准测试

Cell 将性能验证分为三层，三者的结论不能相互替代：

1. CPU 微基准：解析、布局、文档和几何算法，使用 Criterion 统计采样；
2. 离屏场景基准：固定分辨率下覆盖 CPU 到 wgpu 提交，后续实现；
3. 真实窗口基准：记录用户可感知的帧稳定性和阶段耗时。

`cell_perf` 是统一报告模型，不拥有窗口、EUI 或 GPU。应用组合根负责埋点和环境信息；
正式模块不得依赖应用层或基准场景。

## Cell UI Editor 帧采样

使用包含优化和调试符号的 `perf` profile：

```bash
CELL_PERF_OUTPUT=target/perf/cell-ui-editor-idle.json \
CELL_PERF_WARMUP=120 \
CELL_PERF_FRAMES=600 \
cargo run --profile perf -p cell_ui_editor
```

- `CELL_PERF_OUTPUT`：启用采样并指定 JSON 输出；不设置时采集完全关闭；
- `CELL_PERF_SCENARIO`：覆盖报告场景名，交互采样时必须明确设置；
- `CELL_PERF_WARMUP`：不进入统计的预热帧数，默认 120；
- `CELL_PERF_FRAMES`：进入报告的帧数，默认 600。

可重复场景：

```bash
CELL_PERF_OUTPUT=target/perf/tree-scroll.json \
CELL_PERF_SCENARIO=cell_ui_editor/tree_scroll/1000_nodes \
CELL_PERF_WARMUP=120 CELL_PERF_FRAMES=600 \
cargo run --profile perf -p cell_ui_editor
```

当前动作包括：

- `idle`：不注入动作；
- `tree_scroll`：每帧在层级树区域注入固定滚动量，每 30 帧换向；
- `selection`：每 5 帧切换选中节点并重建编辑器 UI；
- `property_edit`：每 10 帧通过 Inspector 编辑文本并走历史与完整重建路径。

末段的 `<n>_nodes` 会在采样前构造固定节点规模，范围限制在 1 到 10,000。动作帧通过
`scenario.action=1` 标记；报告额外生成 `action_frame_ms` 与 `action_stages_ms`，避免
低频动作被普通帧的分布稀释。

报告中的 `frame_ms` 是一帧 CPU 工作耗时，`frame_interval_ms` 是相邻两次重绘开始
之间的间隔。`over_*` 表示 CPU 工作超过帧预算的比例，`interval_over_*` 表示重绘
间隔长于标称周期的比例；后者受调度与显示系统影响，不能直接解释为漏掉一次 vsync。
报告还记录各 CPU 阶段、mesh 规模和 p50/p95/p99。`gpu.surface_render_cpu` 是 CPU
侧 surface 获取、命令编码、提交和 present 调用的合计时间，不是 GPU timestamp。
EUI 更新进一步拆分为 `ui.layout`、`ui.interaction` 和 `ui.mesh`，分别表示保留树布局、
事件/控件状态更新以及 mesh 缓存读取或重建；三者用于定位瓶颈，不能与包含调用开销的
`ui.update` 简单相加后当作另一种总帧时间。

采样时应保持窗口可见且聚焦，并记录机器、GPU、分辨率和缩放比例。不同硬件或窗口
条件的结果不能直接作为优化前后对比。编辑器在失焦时仍会以较低频率渲染，但这些帧
不会进入性能报告；重新聚焦后的第一帧也不会产生跨越后台时段的间隔样本。

对比两个真实窗口报告：

```bash
cargo run -p cell_perf --bin perf_compare -- \
  target/perf/before.json target/perf/after.json
```

CI 可以追加 `--fail-above 10`；当 CPU 帧或重绘间隔 p95 回退超过 10% 时命令返回 2。
如果报告包含动作帧，动作帧 CPU p95 也参与阈值判断。阶段数据仍会显示，但不会因
单个细分阶段的噪声阻断构建。

## EUI 微基准

当前覆盖 100、1,000、10,000 控件规模下的 XML、CSS、Widget 构建和首帧
layout/mesh：

```bash
cargo bench -p eui --bench declarative_ui
```

保存优化前基线并在修改后比较：

```bash
cargo bench -p eui --bench declarative_ui -- --save-baseline before
cargo bench -p eui --bench declarative_ui -- --baseline before
```

不要从单次均值判断提升。至少检查 Criterion 的置信区间，并重点关注真实窗口报告的
p95、p99 和超预算帧比例。

## EUI Showcase 基准

`ui_showcase` 是当前 EUI 组件、布局、文字和浮层的消费方基准。基准固定使用 Showcase
默认尺寸，并覆盖两条互补路径：

- `steady_frame`：兼容历史基线，首帧后以零时间步继续推进初始 transition；
- `settled_idle_frame`：以 60 Hz 时间步等待初始 transition 完成后的真正干净帧；
- `drawer_animation_12_frames`：打开 Drawer 后以 60 Hz 时间步推进 12 帧，覆盖 Portal
  动画、静态背景缓存、文字布局和浮层 mesh 更新。

保存重构前基线并比较同一构建环境下的结果：

```bash
cargo bench -p ui_showcase --bench showcase -- --save-baseline before-eui-change
cargo bench -p ui_showcase --bench showcase -- --baseline before-eui-change
```

Criterion 时间只覆盖 EUI 应用更新与 CPU mesh 生成，不包含窗口合成或 GPU present。
因此该结果必须与 `UiRenderStats` 的 batch/upload 计数以及 Desktop/Web 实际运行分开报告。

## wgpu 离屏 UI 基准

离屏基准使用固定 1920×1080、`Rgba8UnormSrgb` 纹理，不创建窗口。当前测试
1K、10K、100K 矩形 primitive 的两条路径：

- `ui_offscreen_reuse`：mesh 只上传一次，循环编码、提交并等待 GPU 完成；
- `ui_offscreen_upload_render`：每次重新创建并上传 mesh，再提交并等待完成。

两组当前都使用一个 UI batch/draw call；它们用于衡量几何量、overdraw 和上传路径，
不代表大量独立 draw call 的 2D/3D 场景。

```bash
cargo bench -p render --bench ui_offscreen
```

该结果包含 CPU 编码、驱动提交和 GPU 完成等待，不是 timestamp query 的纯 GPU pass
时间。macOS 上执行进程必须能够访问 Metal 图形服务；普通无 GPU CI 只编译该目标，
固定硬件 Runner 才运行并保存基线。

## 场景命名

统一使用 `<application>/<action>/<scale>`，例如：

- `cell_ui_editor/idle/default`；
- `cell_ui_editor/tree_scroll/1000_nodes`；
- `document/load/20mb`；
- `render_2d/sprites/10000`；
- `render_3d/objects/1000`。

未来的回放场景必须固定输入序列、随机种子、窗口尺寸、缩放比例和资产版本。

## 当前编辑器优化记录

1000 节点 `selection` 场景的细分基线表明，完整重建中的字体 atlas 创建占据约
77ms，而 XML 解析、Widget 构建和 TreeView 构造合计约 3ms。当前实现据此做了三项
有边界的优化：

- 重建 Widget 树时复用现有字体与图片 atlas，首次启动仍创建资源；
- EUI 只在窗口尺寸或 Widget 脏状态变化时重新布局；
- `UiFrame::mesh_changed` 标记网格是否真正重建，应用仅在变化时上传 GPU buffer。

在同一 Apple M4/Metal、1000 节点选择 smoke 场景中，动作帧 p95 从约 99.6ms 降到
约 29.6ms，普通非动作帧中位数从约 15.8ms 降到约 0.2ms。不同采样批次的
surface/present 等待存在明显波动，这些数字用于确认优化方向，不作为跨机器基线。
该阶段动作帧仍超过 60Hz 预算，数据将下一瓶颈定位为新 TreeView 的完整布局与 mesh
生成，因此后续优先验证 TreeView 可视行裁剪和增量选择更新。

后续 1000 节点选择优化将选择操作改为原位更新 TreeView、状态绑定和 Inspector，
不再重建 XML 与整个 Widget 树；TreeView 只生成当前裁剪视口内行的绘制数据。预览
子树使用声明式 `Retainer` 缓存 mesh 和 preferred size，边界及内容不变时跳过递归
布局；TreeView 同时区分结构布局脏和选择高亮绘制脏。

在同一机器的 160 帧真实窗口复测中，动作帧 p95 从上一阶段约 29.62ms 降至
16.14ms，`scenario.step` p95 从 6.52ms 降至 0.16ms，`ui.update` p95 从
21.05ms 降至 13.96ms。该批次动作帧 p95 低于 60Hz 的 16.67ms CPU 预算，但余量
较小；应继续使用更长采样和固定机器基线观察稳定性，不能把一次 smoke 结果当作性能
保证。

第三轮诊断把 `ui.update` 拆分后确认，1000 节点选择动作的布局 p95 一度约为
16.44ms，而交互和 mesh 分别只有约 0.05ms 与 1.35ms。TreeView 因此增加结构
preferred size 缓存：选择和悬停不使缓存失效，只有增删节点、展开折叠等结构变化才
重新遍历标签。共享 `FrameScheduler` 同时改为基于上一截止时间推进固定节拍，避免
把每次系统唤醒延迟累积到下一帧；UI GPU vertex/index buffer 则按容量复用，仅在不足
时按二次幂扩容。

最终的 120 帧预热加 600 帧真实窗口基线包含 120 个选择动作帧：CPU 帧 p95 为
4.43ms，动作帧 p95 为 5.46ms、最大 5.78ms，CPU 超过 60Hz 预算的比例为 0%；
帧间隔平均值为 16.667ms、中位数为 16.667ms、p95 为 17.448ms。GPU mesh 上传
p95 从缓冲复用前的 3.25ms 降至 2.71ms。帧间隔尾部仍包含操作系统、窗口合成器和
present 调度抖动，不应仅凭 CPU 阶段继续微调固定节拍。
