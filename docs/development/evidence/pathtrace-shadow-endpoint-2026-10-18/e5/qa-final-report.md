# 第1项阶段最终独立验收

本报告仅收尾用户总计划第1项，不启动第2–6项。执行角色：GPT-6.1 Sol，轻度。最终源码提交 `5e417e81`，分支 `codex/pathtrace-audit-fixes`。任务生成物根目录 Q 为 `/Volumes/App/codex/Cell-pathtrace-shadow-endpoint-2026-10-18`；每个 label 对应 `.log` 原始输出和 `.json` 命令、退出码、时长、SHA 收据。

## 历史事实

- [E3 536a59eb 首次队列](../e3/qa-regression-report.md)：原 radiometry 2pass1fail，catcher误挡的原始资格与事件保留。
- [E4/E5 修复过程](../e4/qa-final-report.md)：保存 quad 放大回归、536a59eb 前1ULP漏挡、7e7普通旋转误挡、Metal类型兼容失败，以及后续实际修复通过记录。历史失败不重写为从未发生。
- 当前world-forward修复优先门已实际通过：rotation1GPU、fullshadow7=4CPU+3GPU、原radiometry3、correctedcatcher双ABI×8seed16Job。

## 最终提交短门

最终原历史门 `e5-final-historical` exit101。原8对逐位断言保持：case0–2×双ABI共6对失败、case3×双ABI共2对通过；counts/finite/lighting/guides通过，binary_same=true。对应独立事件诊断 e5-final-historical-events 已 exit0（294.28秒），双ABI每case变化5/3/2/0、共20事件；完整Pixel96插桩一致、旧visibility克隆恢复frozen、独立f64真实端点前其它几何候选0。不能用诊断通过或预期失败标签冒充原逐位产品门通过。

| Label | 最终提交实际结果 |
| --- | --- |
| e5-final-scale | 5passed／0ignored，含原mirror64SPP、3e-7与实际PDF probe |
| e5-final-job | 17passed／0ignored |
| e5-final-thin | 1实际GPU passed，正式验证／发布／退休 |
| e5-final-coat | 1实际GPU passed，正式验证／发布／退休 |
| [e5-final-solid](e5-final-solid.json) | 1实际GPU passed，双ABI最小closed slab原门，exit0 |
| [e5-final-sss-helper](e5-final-sss-helper.json) | 1实际GPU passed，双ABI有限目标与故障探针，exit0 |

最终提交短门前半程串行。按主代理随后明确授权，独立输出的最终SSS32Job与本代理Solid／后SSShelper正确性门并行，各测试仍单线程、原样本与阈值不变。收据时长仅记录，不用于吞吐、性能或独占耗时比较。

## 最终 Native 身份

应用为 Q `native-world-final/Cell Wide Emitter Final.app`，bundle `dev.cell.pathtrace.shadow.endpoint.final`。主代理已30.34秒构建exit0，并核对最终commit和五份完整WGSL literal全true；收据 Q `e5-native-production-identity.json`，signed binary SHA以 `4bf01be8` 开头。旧 `native` 与 `native-final` 包保持原件。

同一正式作者项目为 Q `WideEmitterAudit.cell`，配方 `New Render Recipe.cellrenderrecipe`，保存参数64×64、64SPP、Imported Model、无环境、EV0。旧包参数曾确认Clean；**新5e417包两次Trace与正常退出重开已实际通过**，没有修改作者参数。

1. 通过精确包路径连接，Recent打开同项目/配方，AX确认Clean及上述参数，光栅切光追完成64/64SPP，蓝灰受光plane可见。
2. 读取Clean后Cmd+Q正常退出，通过同一新包精确路径重启，再Recent打开同项目/配方。参数与绑定持久，仍Clean；再次从光栅点击光追，完成64/64SPP、降噪Off，蓝灰受光plane可见。
3. 最终应用留在第二次Trace完成画面，未退出其它应用。证据：[首次截图](qa-native-final.png)、[首次AX](qa-native-final-ax.txt)、[正常退出重开后最终截图](qa-native-final-reopen.png)、[重开AX](qa-native-final-reopen-ax.txt)。

CUA工具限制：因旧包原件保留且bundle相同，按bundle查询明确报歧义后使用新包完整路径；首次Trace点击后的AX调用10秒超时并reset，随后仅重连读取确认已64/64完成，没有重复点击。重启新包曾短超时，重试成功。以上未发现产品作者/渲染失败；完整5e417Native画面没有用旧包截图代替。

最终SSS32Job由主代理按明确授权与本代理后半段门及Native独立并行运行。主代理补记：e5-final-sss-nee exit0，32/32 Job通过，实际1030.16秒；两ABI图像逐位一致、32份samples256/invalid0诊断与双ABI空error scopes已复核。原样本/阈值保持，时长不作性能比较；收据见[e5-final-sss-nee.json](e5-final-sss-nee.json)，复核见[e5-final-sss-review.json](e5-final-sss-review.json)。


## 最终原件清单与范围

本代理最终执行的8个收据label：e5-final-historical、e5-final-historical-events、e5-final-scale、e5-final-job、e5-final-thin、e5-final-coat、e5-final-solid、e5-final-sss-helper；每项JSON与log已直接归档本e5根，Q原件不覆盖。历史硬门唯一预期exit101，其余均exit0。

原始GPU文件位于Q/gpu/e5-final-historical-events、e5-final-scale、e5-final-solid、e5-final-sss-helper；Thin与Coat固定根分别为`/Volumes/App/codex/Cell-raytrace-qa/rt6/transmission-core/thin-jobs/shadow-endpoint-e5-final`、`/Volumes/App/codex/Cell-raytrace-qa/rt6/clearcoat-render/coated-jobs/shadow-endpoint-e5-final`。原历史8对raw位于`/Volumes/App/codex/Cell-raytrace-qa/rt6/transmission-core/ray-interval-legacy-raw/shadow-endpoint-e5-final`。完整外部清单由主代理维护，未更改。

本代理没有启动计划第2–6项、额外候选矩阵或长SSS。主代理补记：最终长SSS32Job已完成，结合上述本代理范围，第1项阶段验收完成。原历史门6/8对失败及有限精度边界继续保留，不宣称全部历史测试通过或完整RT0–RT9交付。

## 封存检查

主代理首次`e5-final`检查的fmt/deps/diff通过，docs因本页链接的SSS最终JSON尚未复制入库而失败；原日志与收据保留。复制真实退出收据后，另用`e5-closeout`复验，fmt/docs/deps/diff均通过，未覆盖首次失败。最终结果以[e5-closeout-checks.json](e5-closeout-checks.json)为准；此检查顺序问题不改变上述GPU原件或数值门。
