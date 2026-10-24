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

## 可选执行阶段与栈来源诊断

非默认 feature `allocation-diagnostics` 依赖 `allocation-observation`。应用通过
`AllocationWindow::start_with_diagnostics(DiagnosticsConfig)` 显式打开诊断窗口；普通
`start()` 继续不输出 diagnostics 字段。阶段编号、名称与产品分类由应用选择，perf 只提供
16 个固定编号（0 是 unclassified）与 32 层固定 TLS 执行栈，没有 Inspector 等业务依赖。
`StageGuard::enter(phase)` 不分配，且是 `!Send`／`!Sync`；只用于同步词法区间，不能跨 await。

每个原始 `AllocationCounters` 字段均按当前执行叶阶段计入一个 exclusive bucket；16 个
exclusive bucket 的和应逐字段等于同窗口 process 总账。inclusive 对活跃祖先编号去重，
同编号递归不会重复计数；inclusive 不可相加闭合。配置指定的 observer 阶段及其内部工作
独立计入 observer，避免再灌入应用祖先。未标注的 worker 为 unclassified，不推断其 CID。
释放／realloc 属于当时执行阶段，不代表该阶段拥有原 allocation；没有阶段 live／peak。
已有 Core／GUI 诊断中尚未显式标记 observer 的工作仍属于实际执行阶段，不能宣称全部
observer 已经剔除。对增长归因使用原始和或同样本均值差，不能把各阶段 median 相加闭合。

窗口与 TLS 栈的生命周期独立。窗口在已进入的 Frame／UI guard 内启动仍能归账，
`clipped_entries` 标明在首次 TLS 观测前已进入的作用域；`entries` 是窗口内实际 enter。
阶段越界、深度溢出、guard 乱序退出及 TLS 不可用均有数值标记，并令 diagnostics.complete
为 false；深度溢出的执行归 unclassified，仍保持 exclusive 总账闭合。旧 guard 退出只更新
原线程栈，不能停止替代窗口。allocation/realloc 在 backing 返回后的 bookkeeping 点归账，
dealloc 在 backing 调用前归账；跨窗口中的 in-flight backing 调用按这些观测点归属，
不是物理 heap 时间线。统计锁内不分配、不调用平台 collector。

栈来源是独立诊断，不能用采栈后的 P95 充当产品性能。`StackSamplingConfig` 对小请求使用
seeded hash-Bernoulli `1/probability_denominator`；请求大小达到 `large_threshold_bytes` 的
成功 alloc／zeroed／realloc 使用 p=1，防止少数大 Vec 扩容被小对象频率掩盖。失败请求
保留在 exact 账本，但不进入采栈 eligible 分母；dealloc 不采栈。
每个 stratum 保留 eligible／selected／cap_dropped；每票据保留 epoch、编号、执行 phase、
唯一祖先 mask、事件类型、新旧请求字节、成功状态、stratum 和实际概率分母。correlation
只是窗口／样本关联，不是 worker command 所有权。

`max_selected` 的 cap 是**每窗口**，新窗口重新从 0 计数。平台通过同步函数指针 collector
消费 primitive ticket，自己负责 Native 固定 raw PC buffer 或 Web JS bounded slot，以及
窗外符号化。collector 不得 await 或持有票据；perf 不依赖 libc、JS 或平台采栈 API。回调外
有正常路径零分配的 abort-on-unwind 屏障；若安全回调意外 panic，进程／Wasm 实例中止，
绝不让 unwind 穿过 GlobalAlloc。测试用独立子进程验证，不在主测试进程触发 allocator unwind。
collector 在锁外执行，其重入 Rust 分配仍计 process／observer，但不递归采栈；reentrant
事件另计。cap loss、collector drop、truncated 或窗口结束尚有 inflight 均使
stack.detail_complete=false，必须保留原始结果，不能称栈明细完整。采样概率不补偿有界槽
丢失，也不支持把样本栈直接解释为精确分配占比。

`stack_callbacks_inflight()` 提供窗外排空判断。finish 时尚在执行的旧票据使旧结果明确不完整；
它完成时只匹配原 capture id，不能更改新窗口的 selected／retained／inflight。App collector
也必须按票据 epoch 隔离自己的固定槽。诊断配置要求 phases=true、有效非零 observer 编号，
以及非零概率分母／大请求阈值；非法配置保留 incomplete 证据。

回归入口：`cargo test --locked -p cell_perf --features allocation-diagnostics --test
allocation_diagnostics`。它检查阶段账本闭合、重复祖先、窗口前 guard、observer、溢出／
乱序、线程退出、两 stratum、重入、可复现选择与旧 in-flight ticket 隔离；仍不替代实际
Native／Web 来源诊断。
