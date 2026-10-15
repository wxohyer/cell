# Blueprint函数库M6A证据：本版通过，Whole M6仍开放

2026-10-15。Root已在最终Web v3证据到齐后确认 **M6A通过、验收完成、commit_ready=true**。`phase_commit:null`，等待实际Git记录；没有预填SHA。**Whole M6未完成，M6B–E未实施**；Bridge Inspector新增能力仅Q只读方案，不在本版实施列表。

当前结论以 [最终v3验收报告](final-v3-acceptance.md) 与 [receipt](receipt.json) 为准。基线HEAD为 `784f2da83e0f7ed6e845f8b82021f088ea1ff118`，Root [最终90源清单](source-final-m6a.json) 已 [逐项实算全符](source-final-m6a-verification.json)，`whole_current_source_frozen:true`；范围是基线树加清单覆盖的代码/测试/模板/JS/fixture/format及Cargo/toolchain，Markdown/evidence排除在代码冻结外。本整理只写新证据目录，未改源码、旧M5证据、其它docs，未运行Cargo/JS/GUI或提交。

## 当前最终结果

| 门 | 结果 | 审核入口 |
| --- | --- | --- |
| App完整library | **1172 passed / 0 failed / 52 ignored，353.27s** | [原log](root-final/app-and-host-full-background-v3.log.txt) |
| Host完整library | **50 passed / 0 failed / 5 ignored，6.72s** | 同一原log；原子子进程1pass不额外累计 |
| 完整过程 | exit0，376.327s，source_equal=true | [命令/源前后](root-final/app-and-host-full-background-v3.json) |
| Native/Web最终v3构建 | exit0/source_equal=true，16.99s / 74.50s | [Native](root-final/native-bundle-background-v3.json)、[Web](root-final/web-bundle-background-v3.json) |
| App wasm all-targets / fmt | 均exit0/source_equal=true | [wasm](root-final/app-wasm-all-targets-background-v3.json)、[fmt](root-final/fmt-background-v3.json) |
| Native最终实际Run与作者 | 自然completed/0tasks/0wait/0fault，active0.79719951；cold/completion/Stop全文作者相等PR15/doc9 | [实际receipt](native-background-final-v3/native-background-v3-runtime-and-author-receipt.json) |
| Native实际UI/AX | 原行Escape/AX取消恢复；有线关闭NeedsRebind；Draft/拒绝/取消后全文作者不变；正确caption/Run可见 | [UI receipt](native-background-final-v3/native-bg3-final-ui-receipt.json)、[输出PNG](native-background-final-v3/native-bg3-final-output.png) |
| Web最终v3 | 同origin冷Open、新会话grant、Run d792d4254d26/Owner a52d0ea36d32/1及caption/显式Stop可见 | [目视说明](web-background-final-v3/visual-observation.json)、[输出PNG](web-background-final-v3/web-bg3-final-cold-reopen-run-output.png) |

最终Native确认是guard拒绝，不伪称新合法提交；长错误视觉截断但AX全文保留；Audio Xrun与library diagnostics=[]分列。Web截图不推断自然terminal或全文Query。ignored未执行、没有OS断网/空HTTP缓存等扩大声明。详见最终报告。

## 原专项证据导航

以下是各自源快照/时点的专项，不与完整App/Host子集重复累计，也不反推全部旧源码等于最终源。

| 专项 | 实际结果 | 原件 |
| --- | --- | --- |
| Definition | 117 Native + 10实际Chrome | [manifest](definition/manifest.json)、[方法](definition/README.md.txt) |
| Compiler | 10 Native + 10实际Chrome | [manifest](compiler/manifest.json)；名为native-final的8/2是历史失败，真正Native最终为native-third |
| Core/Runtime晚修 | Core10/10、Runtime8/8；同轮Native all-targets437/0/0 | [Core](core/receipt-final.json)、[Runtime](runtime/final-root-run-verification.json)、[437原log](runtime/core-runtime-alltargets.log.txt) |
| 作者/Project Noop | 最终依赖重跑9默认+9memory+9Chrome；后继Project205/294全库 | [作者最终](author-final/final-project-receipt.json)、[Project default](root-final/project-final-v2-default-lib.json)、[memory](root-final/project-final-v2-memory-lib.json) |
| Frontend最终 | 8 Native + 8实际Chrome | [receipt](escape-cancel/receipt.json)；更早6项明确仅Native |
| App三原profile | Native8 + 实际Chrome1（单用例11实际调用） | [manifest](app/artifact-manifest.json)、[输入身份](inputs/package-identities.json) |
| 后台桥接v1 | Host5、Native10、Node22、实际Chrome6 | [source-manifest](bridge-background-v1/source-manifest.json)；这6Chrome不是v2/v3完整浏览器Host循环测试 |
| 公平性v2 / 准备语义v3 | 模型2+frame1+Host5；原六0/6→最终原六+Host六12/0/0 | [v2](bridge-background-v2/source-manifest.json)、[v3](bridge-background-v3/source-manifest.json) |

## 历史失败与更正，原件不覆盖

| 时点 | 历史结果与边界 | 后继 |
| --- | --- | --- |
| M5旧全量1159 | 属旧阶段，不能当M6A当前门；旧M5原件未改 | 本阶段最终使用上方1172/50 |
| M6A早App | 1164/1/52 titlebar时序，barrier轮1163/2/52；诊断及严格断言保留 | [三个诊断说明](late-regressions-and-candidate-gui.md) |
| 来源闭包轮 | App1166/0/52，整体source_equal=false仅lease测试漂移 | [该批说明](closure-final-candidates.md)；7b/e588/3801非测试投影复算相等，e588后建重构按原SHA核实 |
| 后台v2完整门 | **1165/6/52，source_equal=true**，真实提前startup退化，Cargo未继续Host整lib | [原完整log](root-final/app-and-host-full-background-v2.log.txt)；v3原六测试源不改，最终12项及全量已闭环 |
| P1公平性 | v1实际发现同轮自唤醒链，追加审计覆盖旧整体“无blocker”结论 | [历史P1](bridge-background-review/fairness-blocker-v2.md.txt) → [冻结v2/v5范围复审](bridge-background-review/final-freeze-review-v5.md.txt) |
| 旧Native Run | 两Runtime result冻结、后来显式Stop，未当自然完成；旧产品推断经SHA反证 | [旧观察/时间更正](native-final-noop-and-scheduler-stall.md)；新v2/v3自然完成另版本原件 |
| Harness/工具错误 | activeclock=0外层误断言、短filter0tests、缺import、错脚本名等均保留真实类别 | [v2与更正说明](background-v2-actual-runs-and-startup-regression.md)；不伪造额外traceback文件，不改产品凑断言 |

旧生成摘要中的draft/pending是其采样历史，当前结论只以上方最终验收为准。[验收前README存档](history/assembly-readme-before-final-acceptance.md.txt)保留整合过程状态；原owner `.log/.json/.txt` 副本均不倒写。时间134.778s是Root工具距start-reply落盘的观察，不是两observe间隔；后继新RPC时钟独立记录，未回填旧数据。

## 机器入口与来源

- [receipt](receipt.json)：本版通过/范围/限制/提交记录状态；[最终90源复核](source-final-m6a-verification.json)。
- [manifest](manifest.json)：每份选定原件的完整Q路径、原/副本双SHA；[目录SHA清单](evidence-sha256.json)排除自身。
- [整理静态复核](draft-verification.json)：原件身份、计数、source记录一致性、链接与空白；名字保留历史，不是工程全门数量。
- [历史源快照](source-snapshots.json)与[旧快照相对最终源的差异](live-drift-observations.json)：差异不反向改写旧运行，也不否定最终90源复核。
- [详细方法历史](methods-and-history.md)、[v1/P1历史](background-wake-v1-and-fairness-blocker.md)、[v2产品/退化/v3定向后继](background-v2-actual-runs-and-startup-regression.md)。

Q原件根路径 [/Volumes/App/codex/cell/blueprint-function-library/m6](/Volumes/App/codex/cell/blueprint-function-library/m6)，整理生成物 [/Volumes/App/codex/cell/blueprint-function-library/m6/a1/evidence-assembly](/Volumes/App/codex/cell/blueprint-function-library/m6/a1/evidence-assembly)。文本副本只裁文件尾空白，空stream保持空；owner原JSON相对名字保留原Q语境，本目录导航用copied_path及相对链接。巨大WASM/binary/build不复制；三个原包字节及canonical/member身份已核实，未重封。
