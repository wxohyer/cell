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

报告中的 `frame_ms` 是一帧 CPU 工作耗时，`frame_interval_ms` 是相邻两次重绘开始
之间的间隔。`over_*` 表示 CPU 工作超过帧预算的比例，`interval_over_*` 表示重绘
间隔长于标称周期的比例；后者受调度与显示系统影响，不能直接解释为漏掉一次 vsync。
报告还记录各 CPU 阶段、mesh 规模和 p50/p95/p99。`gpu.surface_render_cpu` 是 CPU
侧 surface 获取、命令编码、提交和 present 调用的合计时间，不是 GPU timestamp。

采样时应保持窗口可见且聚焦，并记录机器、GPU、分辨率和缩放比例。不同硬件或窗口
条件的结果不能直接作为优化前后对比。编辑器在失焦时仍会以较低频率渲染，但这些帧
不会进入性能报告；重新聚焦后的第一帧也不会产生跨越后台时段的间隔样本。

对比两个真实窗口报告：

```bash
cargo run -p cell_perf --bin perf_compare -- \
  target/perf/before.json target/perf/after.json
```

CI 可以追加 `--fail-above 10`；当 CPU 帧或重绘间隔 p95 回退超过 10% 时命令返回 2。
阶段数据仍会显示，但首版不会因单个细分阶段的噪声阻断构建。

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

## 场景命名

统一使用 `<application>/<action>/<scale>`，例如：

- `cell_ui_editor/idle/default`；
- `cell_ui_editor/tree_scroll/1000_nodes`；
- `document/load/20mb`；
- `render_2d/sprites/10000`；
- `render_3d/objects/1000`。

未来的回放场景必须固定输入序列、随机种子、窗口尺寸、缩放比例和资产版本。
