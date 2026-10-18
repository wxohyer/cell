# 独立串行 GPU 回归收据

执行角色：GPT-6.1 Sol，轻度。基线分支 `codex/pathtrace-audit-fixes`，生产标记 `536a59ebbb8e9d4c6dea67ea94df8518717c81b4`。本轮未修改生产代码。所有命令通过任务 `run.py` 执行，使用 `--locked --offline`、单测试线程；每项原始日志、命令、退出码、时长和日志 SHA-256 均在 `/Volumes/App/codex/Cell-pathtrace-shadow-endpoint-2026-10-18/<label>.json` 与同名 `.log`。

| Label | 范围 | 结果 |
| --- | --- | --- |
| qa-historical-events-final-cpu | 最终事件克隆双 ABI Naga、f64 oracle | 2 passed / 1 ignored；GPU 未执行 |
| qa-historical-events-gpu | 实际历史可见性克隆及全变化像素事件 | 1 passed / 0 ignored |
| qa-e3-scale | scaled_emission 全部，含原 mirror 64 SPP / 3e-7 | 5 passed / 0 ignored |
| qa-e3-radiometry | 默认三项实际辐射度 | 2 passed / 1 failed |
| qa-e3-job | 默认正式 Job 调用方 | 17 passed / 0 ignored |
| qa-e3-thin | positive Thin 正式作业、发布与退休 | 1 passed / 0 ignored |
| qa-e3-coat | positive Coat 正式作业、发布与退休 | 1 passed / 0 ignored |
| qa-e3-sss-connection | 实际 SSS 有限目标与故障 helper，双 ABI | 1 passed / 0 ignored |
| qa-e3-solid-slab | 最小 closed slab 双 ABI，验证采样和吸收 | 1 passed / 0 ignored |

## 历史变化归因

`gpu/historical-events/verdict.txt` 记录每 ABI 四组变化像素为 5 / 3 / 2 / 0，共 20 个像素，每个记录一个端点遮挡事件。旧可见性克隆恢复冻结结果；保留端点身份但使用旧方向的克隆与当前结果一致。全部插桩结果保持首 256 个完整 Pixel96（含 compensation）一致。独立 f64 逐片枚举验证旧线段命中精确选中的光源 primitive，排除该 primitive 后无其它几何候选；没有借助 alpha 假设断言可见。事件证据已交生产负责人同行只读复核。

这项结果解释所记录的历史 20 个自挡变化，不替代原始历史硬门，也不解释下述独立 catcher 失败。

## 尚未解决的辐射度失败

`rectangle_and_emissive_triangles_match_independent_lambert_integral` 中 analytic rectangle 的独立积分通过（均值 0.5542589667、目标 0.5541264240），随后 mesh emitter 的 shadow catcher 在 `pathtrace_radiometry.rs:404` 违反原始无遮挡断言：receiver[value1] 期望 0，实际 0.0028084957。这不是 normal 断言。

已保留 `qa-e3-radiometry.log`，并通过 followup 启动生产负责人诊断、同步主代理。当前没有改阈值或 fixture；numeric 负责人另行准备 artifact-only catcher 诊断。不得将此项记为通过或以其它门代替。

## 生成物位置与范围

- 当前任务原始 GPU 输出：`gpu/historical-events`、`gpu/e3-scale`、`gpu/sss-connection`、`gpu/solid-slab`。
- Thin 正式输出：`/Volumes/App/codex/Cell-raytrace-qa/rt6/transmission-core/thin-jobs/shadow-endpoint-e3`。
- Coat 正式输出：`/Volumes/App/codex/Cell-raytrace-qa/rt6/clearcoat-render/coated-jobs/shadow-endpoint-e3`。
- 主代理独立运行的 32 个 SSS 正式作业不计为本代理执行，本代理只运行本表 SSS helper。
- Native 创建、保存、退出重开及视觉证据另见 [Native 报告](qa-native-report.md)。


## Catcher 精确事件复现（修复前）

初次只捕 seed81 的诊断未复现并按资格断言失败（qa-catcher-diagnostic-gpu，exit101），原产物保留。修正为正式 SEEDS81..88、每 ABI 复用同一个 Job 后，qa-catcher-corpus-cpu 通过，qa-catcher-corpus-gpu exit0（33.54秒），表示成功取得证据，原 radiometry 仍失败。

两 ABI 都在 seed88 首次失败，像素119、样本134，catcher[1]=0.0028084957。全256真实 uniforms、actual/plain/logging 完整 Pixel96 位等。selected 为 instance1 triangle2，当前 blocker 为同 instance 的 sibling triangle3；旧 blocked0，当前 blocked1。

实际采样端点 [0.40666306018829346,1.0,0.40666306018829346]，而 f64 求值的 origin+normalizedDirection*maximum 为 [0.4066630556829942,1.0000000287502147,0.40666307896195875]，y 超过真实光源平面 2.875021465e-8。独立 f64 严格开线段枚举：真实 endpoint 段的其它几何候选0；ray parameter 段命中 sibling，t=0.9999999712497287、v=1.1639572195e-8。

原始证据在当前 Q 的 gpu/catcher-events-seed-corpus-01/receipt.txt 与两个 *-seed88-events-and-independent-f64.txt，日志 qa-catcher-corpus-gpu.log。已通过 followup_task 把证据交生产负责人制定精确修复，并同步主代理。不能通过排整个 emitter/plane 或放宽黑门处理；当前尚无修复后结论。
