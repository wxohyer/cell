# M6A 来源闭包修复与后继最终候选

> 历史分批记录：其中draft/pending/拒绝是该时点状态。当前M6A通过结论见 [最终v3验收](final-v3-acceptance.md)；原失败与误判原件不倒写。

状态仍为draft、`phase_commit:null`，M6A没有关闭。本页Native锁定/未启动状态保留该批时点；后继实际冷重开/Noop通过与Run唤醒缺口另见 [Native后继](native-final-noop-and-scheduler-stall.md)。此前失败、旧产品推断及其反证、专项通过均保持各自采样时点；本页登记正式来源闭包红绿、后继产品构建和完整门，不倒写旧原件。

## 真实导入包Noop来源闭包

[实现owner报告](product-noop-audit/audit.md.txt)、[receipt](product-noop-audit/receipt.json)及[完整manifest](product-noop-audit/manifest.json)冻结唯一生产逻辑修复 `project/src/domain_relations.rs`，SHA `a452fff83c963ae5c54f43a94b24a8163e21078e3cdb6fdfa55856d7dab17058`。

实际Inline action hint已Complete时没有携带LibraryImport的精确package_source完整当前关系，严格no-op门因此合法回退；普通candidate后续加载包并得到空领域Diff，却提议revision+1/dirty。修复只对显式opt-in的Noop action，在同一个有界Resolver、授权和CAS evidence中先补完整当前来源闭包，再执行原action发现。依然要求真正Complete及严格Working proof，不靠空Diff认Noop，不新增owner.view要求，也不为未opt-in旧动作额外读盘。

[真实App红](product-noop-audit/app-real-import-red-second.log.txt)0/1精确复现错误预览；[最终同名App用例](product-noop-audit/app-real-import-final-first.log.txt)1/1，覆盖正式导入原包、dirty作者状态、Save后关闭冷重开、真正模式变化非空Diff及取消候选、受控QA项目同模式实际apply保持cursor/body/revision/dirty。Live产品错误prepare从未apply。[新Source守卫](product-noop-audit/source-fault-tests-first.log.txt)8/8、[旧关系相关](product-noop-audit/old-relations-related.log.txt)13/13；fixture编译错误及最初green保留，不与最终数量叠加。

[独立只读审计](product-noop-source-review/review.txt)与[归档receipt](product-noop-source-review/receipt.json)是先前审计的归档转写，没有声称在转写时新增测试或重读源码。当前闭包和action发现**各最多32轮**，共享requirements/descriptors/加载字节预算，最终CAS evidence保留原独立有界重读；不能误写两阶段合计32轮。warm body每次全CAS、重新解压全archive、apply时再次全CAS都不属于本修复承诺。

## 后继产品与完整App

| 候选门 | 实际结果 | 原件 |
| --- | --- | --- |
| Native修复后产品bundle | exit0，45.49s，watched source_equal=true | [log](root-final/native-bundle-gui-final.log.txt)、[命令/源](root-final/native-bundle-gui-final.json) |
| Web修复后产品bundle | exit0，236.02s，watched source_equal=true | [log](root-final/web-bundle-gui-final.log.txt)、[命令/源](root-final/web-bundle-gui-final.json) |
| App完整library | **1166 passed / 0 failed / 52 ignored**，test body364.07s | [log](root-final/app-full-closure-final.log.txt)、[命令/源](root-final/app-full-closure-final.json)；整个进程413.43s，source_equal=false |
| App wasm all-targets check | exit0，watched source_equal=true | [log](root-final/app-wasm-all-targets-final.log.txt)、[命令/源](root-final/app-wasm-all-targets-final.json)；这是check，不是浏览器执行 |

完整App的before/after唯一漂移是 `project/src/lease.rs`，从原 `7b483d…` 到中间测试候选 `e5880d…`。App将Project作为非测试依赖，但不能因此把原始整体source_equal改成true。后继最终lease `3801eedc…` 与原源码的精确cfg(test)剥除/去空白生产投影相等已独立复算，见 [候选核验](root-final/final-candidate-verification.json)。后续owner从最终文件最窄逆变换，精确重构[中间e588副本](project-lease-diagnosis/lease.intermediate-v1.exact.rs.txt)，按原App after-watch SHA核实；它不是当时保存的快照。本整理再独立复算7b/e588/3801三者非测试投影相等，仍不以最终文件替代原整体SHA。

## Project heartbeat候选与最终12项

闭包后Project首次default完整门为 [203/1/0](root-final/project-closure-final-default-lib.log.txt)，heartbeat未推进；[同轮memory](root-final/project-closure-final-memory-lib.log.txt)293/0/0。原红、命令和source_equal=true保持；不能把高负载直接认作已证明根因。

[lease报告](project-lease-diagnosis/report.md.txt)记录原worker观察缺少真实完成握手、首次focused未改源1/1及纯cfg(test)同步。中间相关11项与[default204](root-final/project-closure-lease-final-default-lib.log.txt)/[memory293](root-final/project-closure-lease-final-memory-lib.log.txt)完整通过仅对应中间候选。Root指出中间ready/write各2s不是共享总界且缺自动timer门，owner已窄修为**共享总deadline2s**，另有真实10ms interval、无manual notify的自动timer回归。

[最终lease12](project-lease-diagnosis/lease-final-v2.log.txt)12/0/0，0.31s，[manifest](project-lease-diagnosis/manifest.json)及[非测试比较](project-lease-diagnosis/nontest-comparison.json)冻结最终 `3801eedc…`；原before/final源码快照和比较脚本均保留。非测试worker正文没有改变；后继最终Project两门已新增：[default205/0/0](root-final/project-final-v2-default-lib.log.txt)、[memory294/0/0](root-final/project-final-v2-memory-lib.log.txt)，各JSON exit0/source_equal=true、lease before/after均3801最终SHA；旧204/293继续标中间候选，不能冒充当前最终计数或全部源码冻结。

## Web最终候选与Native待解锁

[静态切换记录](gui-final-candidate/web-final-server-cutover.json)明确在同origin `http://127.0.0.1:18127/` 切到web-dist-final，旧dist保留。Root执行冷reload后正式Open同项目；[冷重开图](gui-final-candidate/web-final-cold-reopened.png)已独立目视，保留WebM6CaptureQA、3节点/3连线、capture模式与Web M6A消息。[Escape Draft](gui-final-candidate/web-final-escape-draft.png)/[取消后](gui-final-candidate/web-final-escape-cancelled.png)可见同节点仍选中、propagate Draft恢复为capture。截图只证明可见状态，精确WidgetId和零命令仍由独立Frontend8回归证明。

[新session grant诊断](gui-final-candidate/web-final-new-session-grant-diagnostics.json)同时保留早07:33与新08:10:07警告，不混时点；新session先拒绝，Root重新授权后，[最终输出图](gui-final-candidate/web-final-cold-reopen-run-output.png)已独立目视Run `2634eb45ac3d`、`Web M6A: 声明业务错误已捕获`及停止记录。没有凭截图编造完整Web作者Query、Runtime settled或OS断网/空HTTP缓存验收。

Native新产品已构建，Root报告Mac锁定、解锁选项待用户；[最终instances原件](gui-final-candidate/native-final-instances.json)为空。**没有Native最终启动、Run、Bridge Noop或冷重开通过记录**。最终Native产品、Bridge正式复验、阶段源码/提交确认仍pending，不将Web单端成功扩为M6A整体完成。
