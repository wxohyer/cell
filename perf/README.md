# Cell Performance

`cell_perf` 定义与应用和渲染后端无关的帧样本、分布统计和 JSON 报告格式。它不依赖
EUI、wgpu 或任何 `app/*` crate；具体应用负责选择阶段名称并补充运行环境元数据。

当前报告包含 CPU 帧工作耗时、相邻重绘间隔、各 CPU 阶段耗时、规模计数器、
p50/p95/p99，以及 CPU/重绘间隔分别超过 60 Hz 和 120 Hz 标称预算的比例。重绘间隔
受系统调度影响，不等同于漏掉 vsync。GPU timestamp 尚未实现，任何
`surface_render` 数据都只是 CPU 侧调用耗时，不代表 GPU 真正执行时间。

`PerfSession` 默认关闭。应用只有在设置 `CELL_PERF_OUTPUT` 时才采样：

```bash
CELL_PERF_OUTPUT=target/perf/run.json \
CELL_PERF_WARMUP=120 \
CELL_PERF_FRAMES=600 \
cargo run --profile perf -p cell_ui_editor
```

比较同一场景的优化前后报告；可选阈值只检查 CPU 帧和重绘间隔的 p95，超过时返回
非零状态：

```bash
cargo run -p cell_perf --bin perf_compare -- \
  before.json after.json --fail-above 10
```

事务型基准使用 `CommandPerformanceReport`，每条样本保留命令、项目/文档身份、操作、批次、
完成状态和 fallback 原因。`CommandTimings` 将局部计算、兼容发布 CPU、存储等待、耐久栅栏、
回执排队和 `confirm_to_view_wall` 分开；报告只有在 `requested == completed` 且每条样本完成时
才可作为完整门禁输入。该报告模型目前只提供采集和序列化，实际命令入口由各阶段接入。
