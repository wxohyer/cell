# M6A 后继Frontend回归、App失败与GUI候选

> 历史分批记录：其中draft/pending/拒绝是该时点状态。当前M6A通过结论见 [最终v3验收](final-v3-acceptance.md)；原失败与误判原件不倒写。

状态仍为draft、`phase_commit:null`。这是新增原件整理，不修改源码、不执行Cargo/UI；新产品重建、正式Bridge Noop和冷重开仍未验收。完整状态见 [receipt](receipt.json)。本页保留该批诊断时点；后继来源闭包正式修复、App1166/0/52、Project205/294与Web新产品观察另见 [最终候选后继](closure-final-candidates.md)，不将这里的旧pending作为最新终态。

## Frontend：实际红绿与最终8 Native / 8 Chrome

[冻结receipt](escape-cancel/receipt.json)记录三文件最终SHA，[诊断](escape-cancel/diagnosis.txt)记录精确命令与调用路径。原六项只在Native运行；本次为原六项加WBT注册并新增两项，才有实际完整Chrome8，不能倒写旧Chrome六项。

- [Escape红](escape-cancel/native-red.log.txt)：0/1，逻辑Draft已清但同WidgetId的Select仍是capture，保留行未同步。[修后中间Native7](escape-cancel/native-green.log.txt)与[单项Chrome1](escape-cancel/chrome-green.log.txt)不叠加进最终计数。
- [Activated红](escape-cancel/activation-native-red.log.txt)：0/1，真实SemanticsAction产生Activated而旧handler只收Pressed，Draft仍在。修复统一Confirm/Cancel只收Activated；鼠标down不提交，up、键盘和AX沿同一入口。
- [中间编译错误](escape-cancel/activation-native-green.log.txt)是fixture helper更名漏一处，保留原件，未执行测试。
- [最终Native8](escape-cancel/activation-native-final.log.txt)：8/0/0，7.10s。[最终实际Chrome8](escape-cancel/activation-chrome-final.log.txt)：8/0/0，1.74s。覆盖原保留Widget显示恢复、按钮禁用、其它字段只读解除、取消零命令，以及真实Semantics/Enter/鼠标down-up路径确认一次、pending重复激活不重提。

修复仅同步既有保留行与按钮激活语义，不改作者/Core/Runtime/SDK/ABI/预算。测试通过不代替修复后产品GUI；旧Native模式候选的取消步骤混有AX尝试和Escape，不能据其作者Query不变证明行内按钮或同选中显示正确。

## App：两轮完整失败及三个独立诊断

| 原始完整门 | 实际结果 | 身份与边界 |
| --- | --- | --- |
| 第一轮 | 1164 passed / 1 failed / 52 ignored，387.07s | [原log](app-full-diagnosis/app-full-original.log.txt)，titlebar pending时序断言失败 |
| barrier轮 | 1163 passed / 2 failed / 52 ignored，359.30s | [原log](root-final/app-full-barrier-final.log.txt)、[命令/源记录](root-final/app-full-barrier-final.json)，exit101，source_equal=false；不写成当前冻结源全门 |

第一轮的[titlebar诊断](app-full-diagnosis/diagnosis.txt)只给原测试增加既有真实writer barrier，保留并加强pending、revision、late Applied断言；没有生产修改。未改源的精确单例1/1，短filter配exact的0 tests原件也保留；修后相关3/3。原full没有具体worker receipt时间戳，不能反推那次已观测的完成时刻，也不将此修复归为作者写丢失。

barrier轮第一项effect绑定失败为ProjectRevision3对2，[报告](app-full-diagnosis-v2-effect/report.md.txt)说明fixture的旧导入/drop setup可能在真实frame触发到期发布；原full没有autosave receipt，不能声称已捕获当次调度。窄测试修复在打开Modal前沿正式save/settle发布setup，并核完全published，然后保留原事务、PR、绑定和保存冷重开断言。最终[相关组](app-full-diagnosis-v2-effect/effect-group-final.log.txt)7/0/1，ignored仍为GPU图像门；中间6/1/1与测试编译快照不明限制保留，不归新生产缺陷。

barrier轮第二项UI跨作者页Print计数10对9。[独立调查](app-full-diagnosis-v2-ui/investigation.md.txt)没有复现或定位额外事件；未改源exact1/1与增强prefix诊断后exact1/1均不能当作修复根因。诊断只加强完整前缀和每次Button精确追加一条，原最终9条、作者全文/PR/history/cursor、Run/Owner/main与停止断言均保留。没有过滤输出、放宽计数或修改生产事件分发；最终full仍待Root。

## Native模式与Web运行候选

[Native原comparison](gui-candidate/native-mode-candidate-comparison.json)及[独立复核](gui-candidate/mode-and-web-observation.json)证明：Draft与混合取消步骤后完整Query result等于saved baseline；鼠标确认doc+1；Undo完整snapshot等于旧snapshot，Redo等于确认后snapshot。Undo/Redo只比较snapshot，不伪称包括PR的整个result相等。AX取消尝试和Escape混用，旧候选不证明inline Activated或同选中可见刷新。

三张Web截图已独立目视：[业务捕获输出](gui-candidate/web-capture-run-output.png)可见failed流和error-message连Print、Run `e8edc3c0255`、`Web M6A: 声明业务错误已捕获`及停止记录；[关闭捕获guard](gui-candidate/web-wired-mode-guard.png)显示propagate Draft与InvalidRequest/NeedsRebind，原线仍可见；[取消后](gui-candidate/web-mode-guard-cancelled.png)回到capture。guard右侧正文被窗口边界裁切，仅以截图可见部分为证；没有将截图升级为完整Web作者Query相等、Runtime settled或冷重开证明。所有截图属于修复前candidate产品。

## Bridge真实来源闭包缺口仍开放

后继[fresh原request](product-noop-audit/fresh-same-mode-start-request.json)明确请求capture_business与doc9/PR15；[fresh复现summary](product-noop-audit/fresh-reproduction-summary.json)及完整before/after Query保留同样review异常，实际没有apply，snapshot和作者revision未改变。此请求补充了首次start/wait缺参数的证据边界，没有伪造第一次CLI输入。

Root报告真实导入包的package source closure未加载，owner正在修 `project/src/domain_relations.rs` 并写实际App imported prepare红绿；本页只记已报告的诊断方向，不在正式红绿、最终源与产品复跑前写为关闭。先前“旧产品”的推断仍由 [独立九源比较](gui-candidate/observation-and-correction.json)证伪。Project旧34/196/285、作者27及原产品构建的通过均保留实际时点，不能覆盖此后新路径修复。
