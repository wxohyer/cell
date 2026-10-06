# RT4a headless performance-report independent review

2026-10-07。基线 `ec5fc02b`，仅 `arena/raytrace/src/bin/headless.rs` 的报告改动。
审阅时源码 SHA-256：`ad94f4d903195da138a4a5dd37793ff0b89b12403479e26c37ceaf53b40e794d`。
本审计只读取源码、现有构建/CPU日志及主代理已生成的前三组 parity 产物；没有构建、测试、GPU 或 CUA 操作，没有修改仓库或 runner。

## 结论

未发现阻止当前串行基线继续执行的源码问题。计时阶段的实际范围与报告说明相符；输出采用有界序列化与既有不覆盖发布入口；报告不修改 tracer 算法、采样键、参数或 readback 调度。

这是一版可解释的 Host wall-clock 基线，不是纯 BVH、纯 traversal、GPU timestamp 或完整峰值内存测量。Cornell report-off/on 等价已由本次审计重新哈希确认；三场景完整重复结果仍由主代理运行和最终分析验收。

## 计时口径

- `headless.rs:36` 在 async run 入口启动总计时，`headless.rs:665` 在 PNG 完整发布后取值。因此总时间包含参数处理、来源、快照、GPU准备/工作、读回、可选NPY/OIDN、显示及PNG发布；不包含进程启动与报告自身构造/序列化/发布。
- `headless.rs:186–226` 的 source_load_and_prepare 覆盖 loader::load 或 recipe.load；包括来源IO、转换、场景组合、CPU准备与 strict replay 输入验证，不单列 BVH。
- `headless.rs:382–495` 将为报告而新增的快照冻结归入独立阶段。已有 --write-recipe/--capture-npy 请求会复用同一个 frozen snapshot；不创建第二份来源权威。
- `headless.rs:501–549` 分开记录 adapter/device、RenderJob::new 的 Host 调用及 validation await。JobNew 涉及资源/管线与排队上传；它不代表这些上传已经在GPU完成。
- `headless.rs:565–593` 保留原 advance/is_complete 循环，记录采样到目标及最终读回的合并 wall time，包括轮询、日志、准入和1ms sleep。final_readback_separate 明确为 null；没有把合并值伪装成纯 trace。
- `headless.rs:595–665` 将raw NPY、OIDN整体调用、filtered NPY、显示RGBA与PNG发布分别计时。未开启阶段为 null，不能在分析中变成测量过的零。
- other_setup_and_bookkeeping 是总时间减已记录阶段的非负余项；它不是独立测量的CPU函数成本。当前阶段墙钟边界按源码顺序不嵌套，但GPU排队/执行可能跨越Host阶段，不能据此作GPU成本归因。

## JSON、预算与发布

- `headless.rs:9–18`：argv最多128项、总UTF-8最多64KiB，路径8192B，输出384KiB，报告临时阶段16MiB。新增限制仅在请求报告时启用，且在来源加载/GPU创建前检查。
- `headless.rs:682–701`：在构建report-only统计和JSON树之前准入16MiB；PreparedScene只是Arc别名，tracer本来已持有同一scene。blas_count的BTreeSet临时分配处于报告准入范围内；其输入受准备阶段65536实例上限约束。
- `snapshot.rs:371–379` 的冻结快照encode有独立2MiB临时额度及256KiB编码上限。报告与encoded Vec重叠期间各自保有额度。报告几何字段 retained_cpu_layout_bytes 只描述PreparedScene的声明容量，不能当RSS/SDK/驱动峰值。
- argv最初的Vec<String>沿用既有CLI在检查前收集；因此64KiB应表述为“报告argv准入限制”，不是进程启动/argv分配的硬内存上限。16MiB同样是Host managed阶段预留，不是进程RSS保证。
- `headless.rs:807–829` 提前通过symlink_metadata拒绝现存文件/目录/符号链接，包括悬空链接；发布前再次检查。
- `headless.rs:840–881` 流式BoundedReportWriter拒绝超出384KiB，复用snapshot::write_artifact_new。后者create_new staging、fsync、hard_link不覆盖发布并清理临时文件，避免TOCTOU覆盖及半份JSON被当成完成报告。
- 报告在PNG之后发布。报告准入、路径或IO失败时，之前的PNG/NPY/配方可能已经成功；这是多产物命令的部分完成状态，runner正确标failed_or_unknown且禁止盲目重试，不能因缺报告而覆盖重跑同一路径。
- schema_id为新派生QA标识 cell.raytrace_headless_performance、schema_version=1；不是Cell作者格式变化。frozen_recipe_sha256明确针对重新编码后的标准pretty JSON字节，而不是任意输入文件格式。identity含编译shader/profile及路径，明确不是可执行文件密码学证明；runner另外冻结实际binary SHA。

## report-off/on等价与当前证据

代码差异中，报告关闭时仅增加计时取样/局部标量，不增加快照冻结或report-only Arc/统计/JSON。报告开启时会在原来不需要快照的调用中新增冻结工作与失败条件；这些是明确的可选报告成本，不能承诺report-on在所有内存余量下与off同样成功。

已读取以下日志：

- report-cpu.log：4项测试通过，覆盖JSON/拒绝覆盖、非法路径、argv/路径上限、有界写出及失败staging清理。
- report-native-build.log：Native构建通过。
- report-wasm.log：Arena wasm检查通过；所有新报告实现受Native cfg保护。

主代理运行 `runs/baseline-m33` 的前三项已complete、exit=0。本审计从磁盘重新读取并SHA-256比较，不仅信任result.json：

- parity-old-off
- parity-new-off
- parity-new-on

三组PNG、recipe、beauty-rgba.npy、albedo-rgb.npy、normal-rgb.npy、samples.npy均逐字节一致。
PNG SHA：`bf8447376926b8877aecb61461d423925c63d2d0c4bab089215936521d73c20e`。
Recipe SHA：`fdb95428bb6fca0102bd608ecb136c44226dfad9bb0848e06c538dec2343b0ca`。
report-on报告实际6310字节，schema/version为预期，identity.frozen_recipe_sha256与输出recipe SHA一致。
冻结current binary：`/Volumes/App/codex/Cell-raytrace-qa/rt4a/bin/headless-report-m33`，SHA `43daf78431a21a09d6f8e6d696f7af89912afd21375c5adacb622eff9e9bd93f`。

## 未验证范围

本审计不提前宣称余下30次运行全部通过，也不替代Rover/共享实例的几何计数、重复checksum与缓存诊断核对。第一批来源解析与后续derived-cache命中不能叫OS/GPU/driver冷/热缓存。没有验证OIDN开启下报告计时、GUI p95、真实Web运行、Windows/Linux、预算极限RSS或独立GPU阶段时间。
