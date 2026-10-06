# RT4a：有界性能分段与重复基线

日期：2026-10-07。基线 `ec5fc02b` 加本段 headless 报告改动；branch `raytrace`。
冻结二进制及 diff SHA 见 [执行计划](plan.json)，实际 GPU 为 Apple M4 / Metal。
这是 dev 构建，`CARGO_INCREMENTAL=0`、`CARGO_PROFILE_DEV_DEBUG=0`，不能外推 release 性能。

## 实现与口径

新增可选 `--performance-report NEW_JSON`，schema `cell.raytrace_headless_performance` / v1，
profile `wall-clock-stages-v1`。冻结实际配方、shader SHA、prepared digest、Adapter、几何数量、
实际 SPP 和原有执行段的 Host `Instant` 墙钟。计时插入原有流程，不改变积分器、批次、读回或种子。
报告构建／写入在 PNG 出图计时结束后，预留独立 16 MiB CPU 阶段，输出最多 384 KiB；
argv 最多 128 项／64 KiB、路径最多 8192 bytes。复用 staging／sync／新文件发布，拒绝覆盖，
写入失败与容量超限不发布半份成功报告。请求报告会冻结严格快照，额外成本单列。

`source_load_and_prepare` 包括 IO、导入、转换、组合、BVH／纹理／灯光准备及严格核对，
不能解释为纯 BVH 构建。`render_job_new_host_call` 是 Host 分配／管线／排队上传调用，
不能解释为 GPU 上传完成。`sampling_to_target_and_final_readback` 包含 CPU encode／poll／准入、
GPU 工作、渐进／最终读回、日志与 pending sleep；`final_readback_separate=null`。
其它具体范围与未分离项见实际 [Cornell 报告](cornell-performance.json)。
run 总时从 async run 入口到 PNG 发布，排除进程启动与报告生成；不是 GPU timestamp。

## 实际重复结果

[runner](rt4a.py) 串行执行 33 次：旧版／新报告关闭／新报告开启的 Cornell 三方严格一致检查，
以及三个场景各 5 次来源解析与 5 次严格配方回放。全部完成，invalid samples=0，256²、
16 SPP、seed 81、counter-hash、6 bounces、Raw、透明背景，无 OIDN。
三方 PNG、四类 NPY 和严格配方逐字节相同；每个场景 10 次的同类输出也逐字节相同。
完整 payload SHA、mean／p50／range 与执行身份见 [分析](analysis.json)。

下表为 **p50 [min, max]，秒，每组 n=5**：

| 场景 | 模式 | 加载与准备 | 采样至目标＋最终读回 | run 至 PNG 发布 |
| --- | --- | --- | --- | --- |
| cornell | 来源解析（首转换＋缓存命中） | 0.0604 [0.0444, 0.0617] | 1.7725 [1.7069, 2.1345] | 1.9668 [1.8977, 2.3221] |
| rover | 来源解析（首转换＋缓存命中） | 1.5610 [1.4680, 4.5508] | 1.0374 [0.8356, 1.2722] | 2.9474 [2.6579, 5.8030] |
| instances | 来源解析（首转换＋缓存命中） | 0.1277 [0.0885, 0.4529] | 0.3427 [0.3303, 0.4175] | 0.6068 [0.5665, 0.9914] |
| cornell | 严格配方回放（新进程） | 0.0469 [0.0408, 0.0639] | 1.6291 [1.6050, 1.7976] | 1.8222 [1.8003, 1.9676] |
| rover | 严格配方回放（新进程） | 1.6910 [1.6623, 1.7406] | 0.9553 [0.9096, 1.1842] | 2.9229 [2.8854, 3.1314] |
| instances | 严格配方回放（新进程） | 0.1444 [0.1172, 0.1584] | 0.3415 [0.3035, 0.3831] | 0.6143 [0.5429, 0.6585] |

Rover 首次新来源别名转换约 3.04 秒，后四次实际报告 derived-cache hit；100 实例 fixture
首次约 0.31 秒，后四次 hit。严格回放也均命中派生转换缓存。来源组混合这两种状态，
不是 5 次冷加载：未清空 OS／驱动／GPU 缓存，未建立 GPU 冷启动合同。
复用同 bytes 的私有输入别名隔离 path-qualified 派生 key，源资产未改。
第一次批次因新增未接线审计草稿进入仓库而触发 repo 冻结门禁，已保留失败记录，
本表仅来自随后完整 `baseline-m33-clean`；未将失败或未知作业覆盖重试。

场景尺寸：Cornell 2220 triangles / 8 instances / 7 referenced BLAS；Rover 199245 / 249 / 249；
fixture 1280 unique triangles / 100 instances / 1 BLAS（128000 triangle references）。
保留 CPU 布局分别 1043090、153522372、9164676 bytes，包含 capacity 和 typed／packed 副本，
不包括输入、导入器、allocator、递归栈、驱动、GPU 或整个进程 RSS。

## 验证与生成物

- [CPU](cpu.log)：4 项通过，包含有效发布、防覆盖、无效路径、argv／UTF-8／输出容量和失败无部分发布。
- [Native 构建](native-build.log)与 [Wasm 检查](wasm.log)：通过。
- 真实 Metal 33 jobs、三方等价及 30 重复稳定：通过，见上述分析。
- 实际 Raw 图已目视检查： [Cornell](cornell-16spp.png)、[Rover](rover-16spp.png)、[共享实例](instances-16spp.png)。
  16SPP 噪声是基准设置，不代表出图质量验收或优于 DropMesh。
- 可控运行数据：`/Volumes/App/codex/Cell-raytrace-qa/rt4a/`，完整 NPY／日志／转换缓存保持在生成目录；
  本目录为版本控制的配方、报告、分析与可复现执行脚本。

## 后续与限制

此段建立性能对照口径，没有 SAH、纯遍历计数、独立 BVH 时钟、8 槽布局或 refit 改动。
目前 Rover 加载占比不能归因为 BVH。重复测量范围有限，
没有大室内来源、峰值 RSS、GUI p95、浏览器实际运行、Windows／Linux 或 device loss 验收。
RT4 后续先以同 Prepared 布局的 GPU traversal／bruteforce 核对，加深度／取消／容量边界，
再评价有界 SAH 的收益；RT3 与 RT5–RT9 尚未完成。
