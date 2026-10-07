# RT4o：有效输入摘要与静态配方资格

日期2026-10-07，基线`1411c161`。本段补齐refit输入资格，保持当前snapshot schema／renderer／
prepared profile不变；尚未实现pose配方、GUI TRS或作者Command。
[核心合同](../../../../render/docs/path-tracing.md#refit-输入摘要与导出资格)、
[源文件与结果摘要](verification.json)及[独立源码审查](snapshot-review.md)记录边界。

## 实现

- 静态与refit共享canonical streamer：原profile、triangle长度与字节、单次records总长度前缀、
  texels及offset／环境量／origin词序保持。refit只替TLAS suffix、instances、lights三段及
  bounds／power；BLAS／materials由原records切片保留。等价于同base的exclusive refit摘要，
  不通过base hash＋dynamic hash拼接冒充完整canonical digest。
- `render_input_digest_with_refit`检查exact base owner；candidate自身getter持强base输入。
  名称、统计、capacity、地址不入hash；camera／settings／SPP及MR patch仍由Host另外资格。
- `applied_prepared_input_digest`在base upload或refit未退役时拒绝，完成后给当前接受的输入。
  只显式调用，不接入采样、导航或candidate准备热路径。它扫描全静态数据，应在导出worker
  使用；slice分块及固定stack不复制全records或几何。没有分配器计数实验，摘要不是GPU出图证明。
- 当前静态格式没有实例pose字段。cheap guard拒绝wrong owner、pending及applied changed pose，
  完成base恢复后接受。Native当前作业capture执行guard；无Job的纯静态request capture旧语义
  保持。`new_for_tracer`同样guard并冻结actual ABI，默认freeze使用它，explicit wrong ABI拒绝。
  在pose变化前已冻结的capture仍代表先前请求，不被后来状态重写。

## 验证

| 层次 | 实际结果 |
| --- | --- |
| 新CPU | [7通过](digest-cpu-02.log)，含独立M48之前的canonical oracle |
| Core与准备 | [Core202／19忽略、准备9通过](core-final.log)，lib包含既有实际GPU light |
| Host | [Arena136／14默认忽略通过](arena-cpu.log) |
| Core Metal | [1项通过](digest-gpu-01.log)，EXACT4／EXACT8、32/64²4SPP、MR及empty lights |
| Host Metal | [最终1项通过](snapshot-gpu-03.log)，pending/applied拒绝、base恢复、captured ABI8／错ABI拒绝 |
| 原controller Metal | [1项通过](controller-gpu.log)，静态capture／重开配方原回归保留，无Window |
| 编译 | [Core wasm](core-wasm.log)、[Arena wasm](arena-wasm.log)、[feature-off](feature-off.log)、[headless](headless-build.log)通过 |
| 环境 | [环境／LFS](environment.log)通过；锁依赖／工具链未升级 |

CPU覆盖三组candidate／exclusive／旧独立oracle，14个静态字段和8个动态字段敏感性，
no-op／restore、相同内容不同Arc拒绝、统计/capacity/地址排除，读取前后base／candidate字节、
容量、指针和owner计数不变。旧oracle不调用新streamer，避免共享算法同错而假通过。
GPU覆盖initial upload、queued／真实128B partial的摘要拒绝、applied三getter同值、restore
回base；MR不改变此“material patch之前”的canonical摘要。它不是所有最终材质／镜头参数hash。

[GPU范围审查](digest-gpu-review.md)与[源码审查](snapshot-review.md)不代替实际运行。
无Window／surface、浏览器、屏幕时延、GUI TRS操作或本轮新视觉验收；offscreen数值检查不能
声称整体Cell画质、refit速度或交互p95通过。

## 修复记录

- [初CPU编译](digest-cpu-01.log)误假设TextureTransform／Sampler有Default；测试改用当前正式
  字段显式构造后7项通过，没有修改生产资源API或放宽断言。
- [初Host实际运行](snapshot-gpu-01.log)资格流程通过；随后加实际ABI冻结回归。
  [追加编译失败](snapshot-gpu-02.log)误将Core constructor当成Arena wrapper方法，改用正式
  Core `new_with_abi`构造另一个Job后[最终通过](snapshot-gpu-03.log)。

## 静态回放与后续

新headless严格重放M44真实GUI导航后的Rover512²16SPP／8槽：
[日志](replay.log)、[配方](replay-recipe.json)、[报告](replay-performance.json)和
[SHA／逐字节证明](replay-proof.json)确认PNG／配方完全相同，旧静态解释未变。该计时不是
摘要benchmark或refit性能；没有把旧base配方标成新pose图像。

所有可控生成物在`/Volumes/App/codex/Cell-raytrace-qa/rt4o/`，构建缓存沿用
`/Volumes/App/codex/Cell-RT3e-QA/cargo-target`，文件SHA见[清单](artifact-sha256.json)。

```bash
export CARGO_TARGET_DIR=/Volumes/App/codex/Cell-RT3e-QA/cargo-target
export CARGO_INCREMENTAL=0
export CARGO_PROFILE_DEV_DEBUG=0
export CARGO_PROFILE_TEST_DEBUG=0
export TMPDIR=/Volumes/App/codex/Cell-raytrace-qa/rt4o/tmp
cargo test --locked -p render --features pathtrace --lib pathtrace::prepare::input_digest::tests -- --nocapture --test-threads=1
cargo test --locked -p render --features pathtrace --test pathtrace_refit actual_refit_four_and_eight_match_exclusive_refit_and_restore_base -- --ignored --exact --test-threads=1 --nocapture
cargo test --locked --manifest-path arena/raytrace/Cargo.toml --lib snapshot::tests::static_recipe_capture_rejects_pending_and_applied_refit_then_accepts_base_restore -- --ignored --exact --nocapture
```

下一接入需明确原始f64 source-order pose参数及其有界编解码／来源资格，再接GUI／CLI回放。
本段没有格式迁移、兼容转换、时域复用或ReSTIR；整体RT4／RT5–RT9仍未完成。
