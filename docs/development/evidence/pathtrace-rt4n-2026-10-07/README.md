# RT4n：共享候选与 GPU 三段增量 refit

日期2026-10-07，基线`def69b99`。正式Core Job接受轻量CPU候选，更新自己的GPU scene buffers；
Arena提供同账本CPU准入helper。本轮没有新增工作台TRS、异步GUI worker或作品Command入口。
[核心合同](../../../../render/docs/path-tracing.md#共享候选与-gpu-增量-refit)与
[源文件／结果摘要](verification.json)区分实现和验收范围。

## 候选与预算

M46 exclusive和新候选共用一个transform／TLAS／emitter／proposal worker；直接分配160B
instances与24B临时bounds，避免tuple转换时隐藏额外复制。候选持强base Arc，只保留TLAS
suffix、instances、lights、bounds／power和动态digest；不复制三角、BLAS、材质、texels或records。
接入先比较base Arc身份；内容相同的不同base也拒绝。dynamic digest不是完整持久场景身份。

| 口径 | 候选直接增量 |
| --- | --- |
| retained | `size_of<Candidate> + 48T + 160N + 80L` |
| scratch | `24T + 24N + 8L` |
| peak | retained＋scratch；Core另验证base retained＋peak≤512MiB |
| Host reservation | 增量peak＋Arc header；base必须已在同账本独立登记 |

T是TLAS节点、N实例、L全部光源。本机candidate header192B；测试fixture payload6080B、
scratch800B、header192B，增量peak7072B，base286022B。不是Rover测量、RSS或driver费用。
Host以独立reserve(0)／bind_arc确认base已登记，不能从候选余额补登记未收费base；保留最终
candidate费用，释放scratch，最后owner释放后与base按固定点退款。旧候选／新候选重叠由账本
各自收费。固定Job/tracer counter、callback及driver自身元数据不属于候选数组预算。

## GPU与生命周期

Compact4 copy packed中的TLAS／instances／lights各子段，Extended8 copy对应typed buffers；
不覆盖MR preview，不上传三角、BLAS、textures／HDR或BSDF。每批≤4MiB，受Frame upload／
CPU prepare／device lease／pins限制，每已编码span立即挂serial receipt。确认才推进cursor；
encoder丢弃不推进。替换候选从三段开头重传，等待旧receipt；旧serial不能推进新cursor。

**部分成功没有自动回滚。** 原地GPU scene可暂时混合，因此pending期间禁止新采样、发布和
读回，继续resolve旧完整front。全部三段确认后才安装有效bounds／power并reset；安装批次不
采样，新完整sweep才发布。停止期间保持pending，恢复后续传／完整重传或重建Job。

所有原始accumulation/scene用途登记固定scene-use counter：sample、初始upload、MR copy、
publication、readback、denoise copy。未提交encoder也阻止patch，实际完成或Drop才退役；
不是FramePins保活就视作数据hazard已消除。候选callback强持CPU owner，跨GPU编码状态保活。
旧Job guard／readback仍先退役，再执行deferred reset，不能清ready让旧callback推进新SPP。

Job同步set可带Host view tag；异步调用方可先冻结Weak exact-Job／generation票据，拒绝旧请求、
另Job及重复apply；reset／cancel／较新begin／成功set都使旧票据失效。暂停或cancel暂不推进copy；
snapshot延后到恢复后的第一张新完整sweep，不把预期等待升级为readback门槛错误。

## 本轮验证

| 层次 | 实际结果 |
| --- | --- |
| Core lib | [195通过／19忽略](core-lib-final.log)，含既有GPU light；候选与exclusive共14项CPU回归 |
| 新候选CPU | [14通过](candidate-cpu-01.log)，包含M46原8＋新增6；changed/no-op每检查点取消258／24，base不变 |
| Host CPU | [Arena136通过／13忽略](arena-cpu-final.log)，新增3项确认同账本、peak-1／exactpeak、每检查点退款及alias/base保活 |
| 增量GPU | [4项显式通过](refit-gpu-01.log)，Apple M4／Metal实际EXACT4／EXACT8 |
| MR／空光源 | [首项补组合通过](refit-gpu-combinations.log)，这是上述首项扩充后重跑，不多算一个独立测试 |
| CPU/GPU owner | [另1项实际GPU通过](keeper-gpu-01.log)，Job／Host释放后encoded callback仍保活candidate/base，丢弃commands后费用归零 |
| 调用方／shader | [准备9、Job17、shader1通过](core-integration-01.log)，Job与shader包含真实GPU路径 |
| 编译 | [Core wasm](core-wasm.log)、[Arena wasm](arena-wasm.log)、[feature关闭](feature-off.log)、[headless构建](headless-build.log)通过 |
| 环境 | [环境与LFS](environment.log)通过；锁依赖、工具链未升级 |

GPU数值范围：两ABI、32／64²4SPP、同seed，对照同base M46 exclusive refit。Raw、albedo、normal、
receiver及实际samples逐bit相同；回到base也相同。MR在refit前后更新仍保留，空light的Extended8
逻辑payload0／分配80B保持。128B限额分块、首／中段encoder Drop、部分成功A→B→A、精确三段
上传量、旧front真实offscreen resolve像素、首新partialtile不发布、裸未提交sample/pub/readback、
旧Job sample/readback回执、票据失效及pause/cancel snapshot均执行。
没有Window／surface、合成器／屏幕时间或本轮新GUI视觉验收；这些offscreen像素和数值回归
不能代替真实窗口交互p95。callback tracking增加Host开销，未作通用性能收益声明。

## 审查与修复记录

[候选预算方案](candidate-review.md)、[原生命周期](lifecycle-review.md)及
[落地审查](implementation-review.md)分别保留。两项源码审查缺口已修复并加入GPU回归：

1. 初始upload后span准入失败会丢掉早先copy的receipt；改为每已编码span立即登记。测试保留
   失败encoder时refit不能超越，Drop后正确重试。
2. pending refit取消／暂停快照误进readback门槛；Job优先prepare，并延迟snapshot到新sweep。

[初检失败](arena-check-01.log)是nested模块queue方法可见性过窄，另有Rust锁定工具链提示
Atomic.fetch_update已更名；修正为pathtrace内可见和try_update。
[修正检查](arena-check-02.log)通过，但提示只用于测试的初始digest helper未使用；随后限定
cfg(test)，最终编译／测试无该warning。没有为这些问题放宽预算或GPU断言。

## 静态回放与后续

新headless严格重放M44实际GUI导航后的Rover512²16SPP／8槽配方：
[日志](replay.log)、[配方](replay-recipe.json)、[报告](replay-performance.json)与
[逐字节证明](replay-proof.json)确认PNG／配方仍完全相同。这是静态场景回归，不是refit性能，
也不是候选的新配方资格。shader、原250ms导航策略、采样质量及默认Compact4保持。

生成物均在`/Volumes/App/codex/Cell-raytrace-qa/rt4n/`，缓存沿用
`/Volumes/App/codex/Cell-RT3e-QA/cargo-target`。文件SHA见[清单](artifact-sha256.json)。复现：

```bash
export CARGO_TARGET_DIR=/Volumes/App/codex/Cell-RT3e-QA/cargo-target
export CARGO_INCREMENTAL=0
export CARGO_PROFILE_DEV_DEBUG=0
export CARGO_PROFILE_TEST_DEBUG=0
export TMPDIR=/Volumes/App/codex/Cell-raytrace-qa/rt4n/tmp
cargo test --locked -p render --features pathtrace --lib
cargo test --locked -p render --features pathtrace --test pathtrace_refit -- --ignored --test-threads=1 --nocapture
cargo test --locked --manifest-path arena/raytrace/Cargo.toml --lib
cargo test --locked --manifest-path arena/raytrace/Cargo.toml --lib cpu_prepare::tests::refit_encoder_keeps_cpu_candidate_and_base_after_host_and_job_drop -- --ignored --exact --nocapture
```

GUI／异步worker／Project TRS、候选渲染完整配方、refit质量退化后的rebuild触发、冷热性能和
实际浏览器仍未完成。本段未引入时域复用／ReSTIR，也未新增或回收对象编号；不能以此宣布
整套RT4或RT5–RT9完成。
