# RT4j：实际批次元数据与有界Host计量

日期2026-10-07，基线`1e733e54`。不改Shader、ABI、准备／渲染档案、采样RNG或调度量子。

## 接线与计时合同

[只读入口审计](batch-measurement-audit.md)确认Arena advance已有唯一poll／retire／准入／编码／
提交／完成回调路径。Core的Some guard不能当作sample dispatch，因此新增只读
EncodedJobBatch::sampling_tile()，仅encode_batch返回真时冻结实际TraceTile；没有把时钟搬入Core。
None元数据仍可包含上传、patch、读回、发布、降噪或无采样工作，采样批次也可同时发布画面。

Native Host仅在performance-report请求时启用collector，默认None不取Instant或collector锁。
沿现有回调先记录完成stamp、再Core ready/wake与释放permit，post-poll在CPU图像处理前观察。
observe_now在取得mutex后采样时刻，避免锁外now早于并发callback的正常竞态；最后getter排清。
单mailbox有sequence，重复／迟到／逆序／覆盖／计数溢出令诊断invalid，不改变渲染或伪造成功。
CLI在PNG／成功报告前校验valid及像素工作总量；不为取诊断额外submit/poll/sleep或重试未知结果。

| 字段 | Host墙钟范围 |
| --- | --- |
| encode_and_finish | encoder／pins／budget设置、Core编码与encoder.finish |
| submit_call | submit_tracked调用 |
| submit_to_callback | 提交调用开始→既有Queue callback入口 |
| callback_to_observed | callback入口→collector Host观察（post-poll、getter或fallback） |
| submit_to_observed | 提交调用开始→Host观察 |

Queue callback可依赖软件poll／派发，watermark也可能含其它producer的工作；上述不是纯GPU执行时间。
它不代表图像decode、窗口present完成或GUI输入p95。p50／p95／p99为固定256格log2纳秒、每指数
四分区的inclusive桶上界，不是排序得到的精确分位数；最后开尾格以Duration::MAX作上界。
空分布为null。真实min／mean／max另列，计量开销会影响Host墙钟。

两类×五直方图＋一个pending标量mailbox，按实际sizeof先准入CPU预算，再创建
Arc<CpuOwned<Mutex<State>>>；本机21520B。callback只保留CPU owner及sequence，不持job／scene／
设备域；最后clone释放后退还，数据不随SPP／batch数增长。报告继续受393216B输出和16MiB报告
phase上限控制，不把这些计数当作RSS。请求tile、Background quantum131072、有效上限、实际
max_tile分别报告，尾tile还受剩余像素限制。修正new阶段scope文字：初始化不排队来源copy，
真正上传在advance；这只是纠正描述，没有移动上传。

## 验证

- [Arena CPU](arena-cpu.log)121通过／7忽略，其中新collector7项合成时刻测试覆盖hist上下界、
  空／极端值、分类、fallback／post-poll竞态、异常不可fake valid、溢出／poison及callback owner退款。
- [实际Metal GPU3](batch-diagnostics-gpu-02.log)：Core17²／64两轮尾tile33，SPP由真实completion
  推进；零预算无采样元数据，未提交真实sample guard仍abandoned。实际生产Arena advance、
  512²／请求1M／Background，sampling4批、524288pixels、max131072，non-sampling3批；
  submit／complete／observe匹配、无pending／异常；诊断开关前后beauty／coverage／guides／samples逐bit一致。
- [Core Job17／shader1](core-job.log)、[headless5](headless-tests.log)通过；
  [Core wasm](core-wasm.log)、[Arena wasm](arena-wasm.log)编译通过。未运行浏览器GPU。
- 首次GPU命令因旧缓存debug链接到已失效private/tmp目录而未进入编译／测试，
  [原始错误](batch-diagnostics-gpu-01.log)保留；未改该历史链接，切有效canonical target继续成功。
- 默认优先级、quantum、target／tile clamp、队列准入、1ms pending sleep和读回schedule不变。
- [整合只读复核](batch-review.md)未发现确定阻断；建议的明确五项scope／分类／桶口径已加入最终JSON。
  矩阵冻结bin随后仅修改报告scope文案；[最终构建](scope-build.log)与
  [严格回放证明](replay-proof.json)／[最终报告](replay-performance.json)确认M42实际GUI Rover
  768²64SPP八槽PNG与[配方](replay-recipe.json)仍逐字节相同，采样工作37748736pixels、诊断valid。

## 固定输入48次矩阵

[冻结计划](plan.json)、[完整分析](analysis.json)、[runner](compare.py)：同冻结程序SHA，Cornell／
Rover，两ABI，512²16SPP、seed81、Raw，4个请求tile各3重复，新进程／独立Device，每次串行。
请求分别16384／65536／131072／262144；最后一项实际仍131072，作为cap控制。
每个场景所有PNG／四NPY逐字节一致，canonical输入摘要和其余配方参数相同；ABI资格与请求batch
参数按预期不同。以下采样＋最终读回是Host窗口，回调p95是每run桶上界再取三次中位数。

| 场景／ABI | 请求tile | 有效上限 | 采样＋最终读回p50(s) | 提交→回调p95桶上界(ms)的三次中位数 |
| --- | ---: | ---: | ---: | ---: |
| cornell / compact4 | 16384 | 16384 | 6.2025 | 33.554 |
| cornell / compact4 | 65536 | 65536 | 6.2092 | 117.441 |
| cornell / compact4 | 131072 | 131072 | 6.3322 | 234.881 |
| cornell / compact4 | 262144 | 131072 | 6.0632 | 234.881 |
| cornell / extended8 | 16384 | 16384 | 3.4904 | 16.777 |
| cornell / extended8 | 65536 | 65536 | 3.1156 | 58.720 |
| cornell / extended8 | 131072 | 131072 | 3.0876 | 117.441 |
| cornell / extended8 | 262144 | 131072 | 3.0440 | 134.218 |
| rover / compact4 | 16384 | 16384 | 1.5613 | 14.680 |
| rover / compact4 | 65536 | 65536 | 1.2565 | 41.943 |
| rover / compact4 | 131072 | 131072 | 1.1594 | 41.943 |
| rover / compact4 | 262144 | 131072 | 1.1934 | 41.943 |
| rover / extended8 | 16384 | 16384 | 1.2657 | 10.486 |
| rover / extended8 | 65536 | 65536 | 0.8285 | 25.166 |
| rover / extended8 | 131072 | 131072 | 0.7758 | 25.166 |
| rover / extended8 | 262144 | 131072 | 0.7824 | 29.360 |

小tile降低单批回调等待，但增加CPU编码／提交／pending轮数；Rover总墙钟有明显代价。
请求131072与262144的真实批次相同，计时差属于本次噪声／顺序／热状态，不能解释为更大tile收益。
默认策略保持。该矩阵不能推导Native/交互优先级的p95，也不是GPUtimestamp或纯遍历基准；
温度／后台任务与driver缓存未控制，n=3有限，实际GUI仍可能有其它producer。

完整生成物、冻结程序与48组NPY在`/Volumes/App/codex/Cell-raytrace-qa/rt4j/`。
本段不实现TLAS refit或时域复用；其余RT3／RT4与RT5–RT9继续。
