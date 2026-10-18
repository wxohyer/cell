# 最终独立验收记录

执行角色：GPT-6.1 Sol，轻度。源码目录 `/Volumes/App/worktrees/da29/Cell`，分支 `codex/pathtrace-audit-fixes`。严格有限线段阶段提交 `7e7d795c`；最终应用构建时工作树 clean，主代理提供完整内嵌 WGSL 身份收据 `/Volumes/App/codex/Cell-pathtrace-shadow-endpoint-2026-10-18/e4-native-production-identity.json`。

本报告保留修复前失败；各次运行均使用新 label 和新输出目录，不覆盖原件。任务生成物根目录（下称 Q）为 `/Volumes/App/codex/Cell-pathtrace-shadow-endpoint-2026-10-18`。日志对应同名 JSON 收据包含实际命令、退出码、时长和日志 SHA-256。

## 2026-10-18：536a59eb 首次完整队列基线

详见 [E3 原始报告](../e3/qa-regression-report.md)。该版本的原 `pathtrace_radiometry` 实际结果为 **2 passed / 1 failed**，mesh emitter 的 shadow catcher 无遮挡断言在 seed88、pixel119 观察 `0.0028084957`，不可改写为从未失败。

artifact 诊断确认双 ABI sample134：selected instance1/triangle2，相邻 triangle3 成为 blocker；真实 endpoint 的 f64 开线段其它候选为零，而 normalizedDirection×maximum 重构端点越过真实光源平面约 `2.875e-8`。全部实际 Job/plain/logging Pixel96 位等。原件在 Q `gpu/catcher-events-seed-corpus-01`，失败日志 `qa-e3-radiometry.log`。

另一次 point/spot 原 quad 修前回放表明，538650fa 的少量共享边漏光被新输入显著放大；后续正式 quad 黑门已恢复，历史证据仍保留于 Q `point-quad-replay.json`、`point-quad-pixel-comparison.json` 与对应 raw。

## 严格有限 q 线段修复门

| 收据 label | 范围 | 实际结果 |
| --- | --- | --- |
| qa-e4-oneulp-before-valid | 冻结536a59eb，双ABI同一新1ULP夹具，显式只读source override | exit101：Point/Spot/Mesh端点前1ULP真实挡板均错误miss |
| qa-e4-shadow-final-cpu | 完整shadow target普通CPU/Naga | 4 passed / 3 ignored；ignored未计GPU通过 |
| qa-e4-shadow-final-gpu | 完整target：4个CPU＋3个实际GPU门 | 7 passed / 0 failed / 0 ignored |
| qa-e4-radiometry-fixed | 原fixture/阈值不变的radiometry实际GPU | 3 passed / 0 failed |
| qa-e4-corrected-catcher-cpu | corrected catcher原物理契约与literal witness | 2 passed / 2 ignored |
| qa-e4-corrected-catcher-gpu | 双ABI×原8seed实际Job，完整Pixel96桥与原积分SEM门 | 1 passed / 0 failed；16实际Job全部逐像素blocked=0 |

定向 probe 使用完整生产 `solid_precision.wgsl` 和 `solid_integrate.wgsl` 的有限段前缀，含实际 q 逻辑与 lane scratch，没有 stub 求交。全部有限 metadata 由 `shadow_connection` factory 初始化，未手工只赋 tag。Point/Spot/Mesh 的前一个 f32 plane ULP 必须命中、精确共享边端点和后一个 ULP 必须 clear；独立 f64 几何资格仅用真实 origin/endpoint/世界三角形，严格 `0<t<1`。保留近边内外、exclusive maximum、t0、负t及同instance近端面门。

Q `qa-e4-source.json` 保存本轮生产 WGSL 与测试 SHA。首次 E4 Metal 匿名数组/命名 alias 包装器不兼容的失败保留于 `qa-e4-radiometry.log`；统一类型后才取得上述通过收据。

## 最终 Native 包

- 应用：Q `native-final/Cell Wide Emitter Final.app`，bundle `dev.cell.pathtrace.shadow.endpoint.final`。
- 同一正式 GUI 作者项目：Q `WideEmitterAudit.cell`，配方 `New Render Recipe.cellrenderrecipe`。
- 当前已经通过 CUA 打开最终包和同一项目/配方，AX 确认 Clean、Imported Model、环境无、64×64／64SPP、EV0。没有修改作者值。
- **最终包两次 Trace 与退出重开后 Trace：待执行**。主代理当前占用 GPU 运行最终 SSS32Job；本代理停留在光栅，不启动 Trace。
- 工具限制：旧包第一次退出被自动审批因缺当前保存状态拒绝；随后读取确认旧包空项目窗口后正常退出。新包路径 getApp 长挂起被主代理中断，reset 后按已启动 bundle 重连成功，期间尚未 Trace。上述工具中断不算运行验收通过。

最终短队列（scaled/mirror、Job、Thin/Coat、Solid、SSS helper、历史原门及事件）等待主代理释放 GPU 后执行；不得以 E3 结果替代最终提交复验。最终 SSS32Job 由主代理独立执行，另附其收据。


## 普通旋转／非均匀变换新资格门（7e7d795c修复前）

主代理最终SSS32Job运行后释放GPU，本代理按要求优先运行实际普通变换共享端点门。qa-e5-rotated-before-cpu exit0；qa-e5-rotated-before-gpu exit101。双ABI独立world open segment clear=true，但actual GPU clear=false；选中instance0 triangle0，实际blocked为sibling triangle1，fault0。tau=[1.0,-4.2598676e-9]，packed inverse q变换后的endpoint local z=-4.259867e-9。

完整实际PreparedScene、f64 world几何、packed world/inverse/light/triangle、两份uniform/ABI scene buffers、追加实际生产的单线程probe与storage96均保存在Q/gpu/e5-rotated-before；receipt.txt给出完整Hit身份与数值。已followup启动生产负责人制定精确修复并同步主代理，未改期望或阈值。

该门尚未通过，先前轴对齐核心通过与SSS32Job通过不替代此门。最终Native包仍只核对保存参数；两次Trace和最终短队列继续暂停，等待生产修复与新freeze。


## E5 world-forward 修复后的优先实际门

在生产负责人freeze world-forward实现后独立串行验证，全部通过：

| Label | 实际结果 |
| --- | --- |
| qa-e5-world-rotated-cpu | 1 CPU passed |
| qa-e5-world-shadow-cpu | 4 CPU passed / 3 GPU ignored |
| qa-e5-world-rotated-gpu | 1实际GPU passed，双ABI正确clear |
| qa-e5-world-shadow-gpu | 7 passed = 4CPU＋3实际GPU，0ignored；包含全部1ULP与严格边界 |
| qa-e5-world-radiometry | 原门3passed；fixture/threshold未改 |
| qa-e5-world-corrected-catcher | 1实际GPU passed，双ABI×原8seed=16Job，原zero/integral/canonical门 |

旋转反例的world正确开线段仍clear；新实际query clear=true，sibling_t=-1、fault0，tau=[1,+4.736952e-15]。前一版本7e7实际误挡证据继续保留，不覆盖历史失败。Point/Spot/Mesh的front1ULP真实挡板仍命中，exactshared与back1ULP clear，没有用缩短primitive最大距离逃避近遮挡。

本轮日志在Q对应label.log/json；raw为gpu/e5-rotated-world-final、gpu/e5-world-shadow、gpu/e5-world-corrected-catcher。GPU已释放；Native 7e7包继续暂停Trace，等待主代理固定新source并构建新包。其余最终短队列与最终SSS需按新source再验证，尚未冒称完成。
