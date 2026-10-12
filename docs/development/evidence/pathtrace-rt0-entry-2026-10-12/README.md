# RT0 收尾 V01：恢复锁定入口与当前总清单

2026-10-12，基线 `e798fefc`，ca75／raytrace。
本版恢复Arena正式共享核心的独立锁定入口，建立[当前总清单](../../path-tracing-current-status.md)，
不关闭整个RT0或RT0–RT9。当前最早余项仍为RT0同耗时图、分段/峰值测量与旧raw归档恢复。

## 修复

旧`cargo metadata --locked --offline --manifest-path arena/raytrace/Cargo.toml`实际exit101，
[原错误](original-locked-failure.json)保留。独立workspace没有继承主workspace同版本wgpu patch，
且render依赖表缺已使用的wasm-bindgen-futures。

只同步已有`../../vendor/wgpu`的30.0.1来源与该依赖边；全部package names/versions不变，
其它source/checksum和edges不变。[依赖证明](dependency-proof.json)记录严格解析成功。
没有升级工具链/依赖，没有修改shader、积分器、参数或参考。

## 测试和实际运行

- 原headless test：5passed／0failed／0ignored。
- Native headless `build --locked --offline`：通过。
- standalone Arena wasm32 lib `check --locked --offline`：通过，同版async API一致。
- Apple M4／Metal：原Cornell设定256²／16SPP／seed7／6bounces／transparent／Raw，实际全部16SPP、invalid0。
- 当前source出图与当前严格Recipe回放：PNG、beauty、albedo、normal、samples五类输出**全部字节相同**。
  [运行证明](runtime-proof.json)、[source阶段报告](source-performance.json)、[replay阶段报告](replay-performance.json)。

![当前Cornell16SPP实际图](cornell-16spp.png)

此图已目视检查；16SPP噪声是固定baseline，不称最终画质验收。这里对照当前source与严格回放，
不是重新生成或更新历史RT0 raw，也不是同耗时/性能完整门通过。

## 生成物与后续

完整binary/raw/日志在`/Volumes/App/codex/Cell-raytrace-qa/rt0-rt9-completion-01/v01`。
后续V02从RT0-02和RT0-A开始，复用当前snapshot/capture与Host pump，原门/旧失败保持。
整份计划持续active；提交身份以Git为准。
