# RT4m：实例变换 CPU TLAS refit 基础

日期2026-10-07，基线`b9411cb1`。本段实现正式Core的独占CPU快照refit，
不表示Editor TRS、Host lease或GPU原地patch已经接通。
[核心合同](../../../../render/docs/path-tracing.md#实例变换的-cpu-refit)与
[源文件／验证摘要](verification.json)记录本轮边界。

## 实现

- 完整矩阵数组按原source ordinal输入；保留prepared实例顺序、原raw triangle身份、几何、
  BLAS、TLAS拓扑／leaf范围和材质。首次准备与refit共用变换打包、inverse及normal逻辑。
- origin和默认相机固定；更新TRS的determinant sign、世界边界、TLAS、emitter位置／面积、
  全部光源CDF与HDR联合proposal。超固定origin精度预算明确要求rebuild。
- 候选节点、实例、光源和权重先完成准入、验证和取消检查；最后无失败写入原typed与packed
  分配。失败／取消不改变旧digest或CPU元数据，无变化返回零工作。
- 独立未扩张node bounds自底向上合并，每层只加一次epsilon；既不重排也不累计旧padding。
  重算法向量前，先从material恢复单／双面marker；不把旧CDF非零值当作双面发光。

## 预算

追加准备驻留为每实例24B未扩张local bounds及inline HDR积分；forecast／retained均计账。
refit scratch：每TLAS node72B，每实例184B，每light88B；checked乘加，精确容量分配。
总准入是原驻留＋scratch，调用方额度和原512MiB上限均检查；借用矩阵、allocator、stack及
GPU资源不在此口径。typed／packed／texels原分配不变，没有GPU ABI、shader或profile变更。

[Rover真实布局差值](metadata-budget-proof.json)：249实例新增6,008B，等于249×24＋本机header32。
这不是RSS、driver内存或性能测量。原BVH build statistics保持历史构建含义；另返回refit节点数
及重算emitter数，后者不等于发生字节变化的条目数。

## 验证

| 层次 | 本轮结果 |
| --- | --- |
| Core lib | [189通过／19忽略](core-cpu-final.log)，包含已有实际GPU light测试；新增8项CPU回归均通过 |
| 调用方与shader | [准备9、Job17、shader1通过](core-integration.log)；Job与shader包含实际GPU路径 |
| 新实际Metal | [1通过](refit-gpu-01.log)，Apple M4／Compact4，refit后3,110射线对照生产与全primitive扫描 |
| Arena | [133通过／12默认忽略](arena-cpu.log)，旧准备预算、取消、严格快照等调用方通过 |
| 编译 | [Core Native初检](core-check.log)、[最终Core wasm](core-wasm-02.log)、[feature关闭](core-feature-off.log)、[新headless构建](headless-build-02.log)通过 |
| 环境 | [环境及LFS](environment.log)通过；工具链和锁依赖未升级 |

新CPU覆盖source order／共享及未引用BLAS、负／非均匀／shear矩阵与独立inverse/normal oracle、
全AABB角点、typed/packed一致、单／双面／Blend emitter面积与物理power及source-keyed重建PMF、
八轮padding不增长、no-op、exactpeak／peak-1、非法输入、固定大origin和逐个实际检查点取消。
复核分别见[预算与原子性](refit-atomic-review.md)、[GPU测试与接入范围](refit-review.md)。

GPU测试在变换前后真实上传快照；负非均匀旋转TRS与同source determinant翻转后，closest／
shadow／direct BLAS与全扫描结果一致，Mask／Blend命中与拒绝、source／材质／root、几何、
links、容量和texels均验证。它没有更新旧GPU buffer，也没有Window／UI／历史引用验证。

[首轮CPU失败](refit-cpu-01.log)为4通过／3失败：前两项的草稿oracle用变换后的实际顶点紧界，
与合同的变换后local AABB角点不等价；最终按独立local AABB角点校验。另一个非法夹具把平面
零厚度X轴的大缩放误认为场景extent超限，改为有extent的Y轴，并保留大X缩放合法的正回归。
没有放宽生产阈值或断言容差。该轮日志也记录253个取消检查点全部保持旧图；最终同测试通过。
[初构建命令错误](headless-build.log)是bin名字误用`raytrace-headless`，改用正式`headless`后成功。

## 静态渲染回归

新headless严格重放M44实际导航后的Rover512²16SPP／8槽配方：
[日志](replay.log)、[原配方身份回放](replay-recipe.json)、[性能口径](replay-performance.json)及
[逐字节证明](replay-proof.json)确认PNG和配方均与M44完全相同。此计时包含CPU／GPU／读回，
不是refit性能或GPU timestamp；没有本轮新GUI／refit图像验收。

![新headless静态回放](replay.png)

## 复现与后续

生成物全部在`/Volumes/App/codex/Cell-raytrace-qa/rt4m/`；构建缓存沿用
`/Volumes/App/codex/Cell-RT3e-QA/cargo-target`，文件SHA见[清单](artifact-sha256.json)。

```bash
export CARGO_TARGET_DIR=/Volumes/App/codex/Cell-RT3e-QA/cargo-target
export CARGO_INCREMENTAL=0
export CARGO_PROFILE_DEV_DEBUG=0
export CARGO_PROFILE_TEST_DEBUG=0
export TMPDIR=/Volumes/App/codex/Cell-raytrace-qa/rt4m/tmp
cargo test --locked -p render --features pathtrace --lib
cargo test --locked -p render --features pathtrace --test pathtrace_preparation --test pathtrace_job --test shader_validation
cargo test --locked -p render --features pathtrace --lib pathtrace::prepare::bvh_gpu_tests::actual_refitted_tlas_matches_brute_force_preserving_blas_and_source_identity -- --ignored --exact --test-threads=1 --nocapture
cargo test --locked --manifest-path arena/raytrace/Cargo.toml --lib
```

Core API要求独占快照，共享Arc及CpuBudget keeper不能直接get_mut；复制候选须单独准入旧＋新
峰值。正式Host／Project Command、GPU增量上传／在途保活、refit质量退化后rebuild触发及冷／热
性能门禁仍待实施。仅Core wasm编译通过；没有新增浏览器运行、时域复用或ReSTIR验收。
