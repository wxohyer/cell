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

## Rust 分配观测

非默认 feature `allocation-observation` 提供 `allocation::ObservedAllocator<A>` 与
`AllocationWindow`。应用在组合根显式安装 `ObservedAllocator<System>`；未启用 feature
时没有 wrapper。Native 保持 System，wasm 保持锁定 Rust 标准库的原 dlmalloc 后端；
本模块不改 allocator、存储或作品格式。

启用的二进制从启动起持续跟踪成功请求的 Layout 存活字节，`AllocationWindow::start()`
只打开全线程采样窗口，`finish()` 关闭窗口并返回原始数值。已有窗口时 start 返回 Busy；
显式 `start_replacing()` 使旧 handle 失效，旧 handle 的 finish/Drop 不会停止新窗口。
输出／排序／JSON 序列化必须在 finish 后进行。

计数分别保留 alloc、alloc_zeroed、realloc 的请求次数、请求字节、成功与失败，以及
dealloc 次数和字节。realloc 单列旧／新大小；失败不改变 live，成功仅按新旧大小之差更新。
窗口前创建的对象在窗口内释放会正确减少真实启动基线，而非在窗口开始时把 live 归零。
`requested_live_start_bytes`、`requested_live_end_bytes`、`requested_live_peak_bytes` 与
`requested_live_peak_above_start_bytes` 均为 Rust GlobalAlloc 边界的逻辑请求字节。
它们不等于 allocator usable size、metadata、物理 heap、RSS、JS heap、Wasm memory.buffer
容量或 GPU 分配，也不包含底层 realloc 内部可能存在的新旧 block 重叠。编译器消除／合并的
分配不产生 allocator 调用。绕过 Rust 全局 allocator 的 FFI 分配不在此范围。

口径固定 `process_all_threads`：Native worker 与正常 AutoSave/Recovery 等背景活动均包含，
不能把整个窗口归因为单条 Command，也不声称 scope ownership live。采样结构为静态数值，
极短 spin lock 只串行化 bookkeeping／窗口边界，不在锁内调用 backing allocator，不分配、
日志或序列化。既有 CoreCapture 与 GUI diagnostics 的分配仍包含在窗口中，observer 字段明确
记录该事实；A/B 及规模对照必须使用同一 profile、feature、仪器与容量，禁止假称已剔除
既有 observer 开销。出现计数溢出或 lifetime 下溢时 `accounting_complete=false`，不能用作有效结果。

分配器契约回归入口：`cargo test --locked -p cell_perf --features allocation-observation
--test allocation_observation`。该测试只证明 forwarding、分配统计与生命周期边界，不代替
Cell Editor Native/Web 的 Command／UI 实际验收。
