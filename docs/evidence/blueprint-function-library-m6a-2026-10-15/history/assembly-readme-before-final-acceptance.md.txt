# M6A 显式业务错误捕获：分层证据草稿

日期：2026-10-15。状态 **draft，M6A 尚未完成**；`phase_commit: null`、`whole_current_source_frozen: false`。基线上下文为 `784f2da83e0f7ed6e845f8b82021f088ea1ff118`，共享工作树仍有其它owner的M6A改动。这里只新建证据目录，没有改源码、旧M5证据或其它docs，没有运行Cargo、guest或GUI。

**M6A仍未通过、未完成、不可据本草稿提交结案。** v1具体P1公平性链已由冻结v2及v5范围复审关闭，但v2完整App门1165/6/52暴露准备期提前startup的真实退化。后继preparation-v3仅定向原六+Host六12项通过，完整门/新产品未收终态。详见 [v2实际运行与退化、v3定向后继](background-v2-actual-runs-and-startup-regression.md)；旧 [v1及P1](background-wake-v1-and-fairness-blocker.md) 与审计原件均保留历史。

当前已收Definition、Compiler、Frontend、App及Core/Runtime专项原件。原始Runtime预算红0/1保留；后继Runtime8 Native/8实际Chrome与Core+Runtime all-targets437项通过已另收。Project最终Noop基础门及saved-only漏门修复、最终完整library门和Native/Web产品构建已补；作者最终27项已补；实际GUI和整合full gates仍待补证，不将不同源快照的通过数量相加成当前完整M6A门。

后继原件已新增 [Frontend最终8/8、App完整失败诊断与GUI候选说明](late-regressions-and-candidate-gui.md)：Frontend Escape/Activated两真实红例后8 Native/8实际Chrome通过；完整App barrier1163/2/52保留为失败历史。再后继的 [来源闭包修复与最终候选](closure-final-candidates.md) 已收真实App红0/1→最终绿1/1、Source守卫8+旧关系13、App完整1166/0/52、Native/Web新构建及Web同origin冷重开Run。App原始source_equal仍false（唯一lease测试漂移）；该批Native待启动是历史状态；最后Project lease两门已205/294通过，后继Native实际进展见下一段，阶段仍未关闭。

最新 [Native实际冷重开与调度缺口](native-final-noop-and-scheduler-stall.md) 已证明新实例正式open原项目、完整作者Query相等、实际Noop apply seq0→0/changes空/history0；但授权后Run停在running/tasks1/wait1，两观察Runtime result全等。之后显式Stop另列，未计业务自然完成。Root已纠正134.78s时间口径，原件不回填时钟；完成唤醒/安全点窄修和新产品自然完成仍pending。

## 当前分层结果

| 层/方法 | 已记录结果 | 原件与边界 |
| --- | --- | --- |
| Definition Native全包 | **117 passed / 0 failed / 0 ignored** | [all-native](definition/all-native.log.txt)、[owner manifest](definition/manifest.json)；unit68+integration49，doc tests0另计 |
| Definition实际Chrome | **9 integration + 1 collision = 10 passed** | [integration](definition/capture-chrome.log.txt)、[collision](definition/collision-chrome.log.txt)；无产品GUI或guest执行声明 |
| Compiler Native/实际Chrome | **10/10**、各0失败/0忽略 | Native最终是[native-third](compiler/native-third.log.txt)，Chrome是[chrome-final](compiler/chrome-final.log.txt)；[manifest](compiler/manifest.json) |
| Frontend retained Inspector Native | **6 passed / 0 failed / 0 ignored，8.10s** | [final-second stdout](frontend/focused-final-second.stdout.txt)、[stderr](frontend/focused-final-second.stderr.txt)、[receipt](frontend/frontend-receipt.json)；无实际窗口 |
| App Native无窗口正式链 | **8 passed / 0 failed / 0 ignored，17.55s** | [冻结test binary实际执行](app/native-frozen-binary.log.txt)、[artifact manifest](app/artifact-manifest.json) |
| App实际Chrome | **1 passed / 0 failed / 0 ignored，3.80s** | [include-ignored实际日志](app/chrome/actual-include-ignored.log.txt)；一个async用例串行验证scalar/buffer/typed、11次真实调用与背压，不是11项测试或GUI |
| Runtime原始六项 | **6 Native + 6实际Chrome通过** | [原Native](runtime/runtime-capture-fourth.log.txt)、[原Chrome](runtime/runtime-capture-chrome-first.log.txt)；早快照，不冒充后继预算门 |
| Runtime预算新增红 | **0 passed / 1 failed** | [真实budget-red](runtime/runtime-capture-budget-red.log.txt)，结构化库预算错误断言失败；不删除，不写成fixture通过 |
| Runtime晚修最终 | **8 Native + 8实际Chrome通过** | [Native](runtime/runtime-capture-final-native.log.txt)、[Chrome](runtime/runtime-capture-final-chrome.log.txt)、[独立记录核验](runtime/final-root-run-verification.json) |
| Core+Runtime Native all-targets | **437 passed / 0 failed / 0 ignored** | [原log](runtime/core-runtime-alltargets.log.txt)、[命令/源前后记录](runtime/core-runtime-alltargets.json)；Core212+7+1+5=225，Runtime212；样例0不加通过数，已含Core10/Runtime8，不能再叠加 |
| Core晚修focused | **10 Native + 10实际Chrome通过** | [最终receipt](core/receipt-final.json)、[六源摘要](core/owned-source-sha256-final.json)、[实现review](core/implementation-review-final.md.txt)；此前9项候选保留 |
| Project Noop最终targeted | **34 passed / 0 failed / 0 ignored** | [manifest](project-noop/manifest.json)、[独立review](project-noop/review-final.md.txt)；12 history/noop + 9 review + 13 prepared，包含saved-only冷状态回归 |
| Project最终完整library | **default196 + memory-first285，failed/ignored均0** | [default](root-final/project-final-default-lib.log.txt)、[memory](root-final/project-final-memory-lib.log.txt)、[独立记录核验](root-final/record-verification.json)；旧all-targets候选SIGINT不计完整门 |
| 作者最终Project依赖重跑 | **默认Native9 + memory-first Native9 + memory-first实际Chrome9通过** | [最终receipt](author-final/final-project-receipt.json)、[最终manifest](author-final/final-project-manifest.json)、[后继说明](author-final/final-project-validation.md.txt)；每组Blueprint6/ScenePrefab2/UI1，33源前后及三组全等 |
| 格式登记check/self-test | **74 families / 78 headers通过** | [原log](runtime/format-current.log.txt)；不是GUI或全部源冻结证明 |

## 实现/验证方法与已有ABI边界

显式 `LibraryErrorMode::{Propagate,CaptureBusiness}` 是作者调用配置，缺省Propagate且普通JSON省略字段。捕获仅适用于真实合同声明错误的Compute Task，新增failed与code/message/field是宿主分支输出，不进入SDK成功outputs、CallableSpec或LibrarySpec摘要；scalar/buffer/typed仍使用原ABI/profile。更完整的方法、原始错误分类与源时点见 [methods-and-history.md](methods-and-history.md)。

三份实际正向 `.cellfn` 输入为 [scalar](inputs/scalar.cellfn)、[buffer](inputs/buffer.cellfn)、[typed](inputs/typed.cellfn)。[输入身份清单](inputs/package-identities.json)逐份记原绝对路径、物理ZIP SHA、canonical package digest与模块SHA；均为原包字节复制，**没有重封、重新打包或重建guest**。App负向模块vector单独明确等长改运行返回字节、保留合法声明A来检验未声明B/非法UTF8拒绝，不将这些内存负向vector混成三个正向发行包的变更。

Definition/Compiler实际Chrome运行的是对应Rust测试WASM；Runtime也沿真实RunSession/受控Host完成队列测试，不能据此说执行了外部算法。真正App-linked validator、真实guest、原ticket/credits/staging背压由App专项原件另证。

## 必须按实际结果读文件名

Compiler的 `native-final.log` 是8通过/2失败的历史尝试，**最终10通过是 `native-third.log`**。Frontend的 `focused-final` 是最后一处E0502编译失败，**最终6通过是 `focused-final-second`**。App `native-final` 也是历史负向断言轮，**最终统一8通过是 `native-frozen-binary`**。Chrome `actual-first` 因runner的 `--ignored` 行为只有0passed/1ignored，不计通过，正确 `--include-ignored` 后才实际运行。所有原件都在本目录保留，不能只挑名字像final的文件。

## 源码时点与待补门

[owner source snapshots](source-snapshots.json)保留各owner提供的记录范围与本次live对照；live摘要仅是整理时观察，不反向伪造旧运行源码。Compiler八个选定路径在其Native→Chrome期间相等，仍不是整个shared build输入。App manifest明确源摘要在测试后采样，Native使用记录的精确冻结binary，Chrome使用只去.debug_*的App test WASM；巨型二进制未复制到仓库。

后继Runtime Native/Chrome和all-targets各自的watched before/after字典均相等；四个Core生产文件在本次核对时匹配。Runtime Native之后 `blueprint/src/invocation_library_capture_tests.rs` 增加测试而产生一项live漂移；Chrome与all-targets记录目前没有该漂移。具体差异逐项在 [final-root-run-verification](runtime/final-root-run-verification.json) 中，不能将“run前后稳定”写成“所有当前源都等于所有旧运行”。早Runtime6没有独立源manifest，不把后补源追认成其冻结输入。

Native实际产品bundle经 `package_macos_app.py` 构建exit0、107.35s，[命令与源记录](root-final/native-bundle-build.json)；最初名为native-package的日志实际argv是cargo check，保留[标签纠正](root-final/native-package-label-note.json)，不当打包。Web第三次 `trunk build --offline --locked` exit0、26.82s，使用本地准确CLI PATH，[原记录](root-final/web-bundle-build-third.json)保留前后相等的watched源。前两次NO_COLOR参数错误与离线找不到准确wasm-bindgen的失败原件仍在。构建通过不计实际GUI验收。

当前pending：preparation-v3完整受影响App/Host门、新Native/Web产品及fresh实际验收，以及最终源码/阶段提交确认。v2 Native自然完成、整作者结果不变与Web可见输出已核实，但不能覆盖v2全门六失败或代替v3产品；旧v1 Chrome6也不是v2/v3浏览器Host整轮公平性验收。Root仍拥有总门与阶段确认，本草稿不提前宣称M6其它能力完成。

[receipt](receipt.json)、[manifest](manifest.json)与[源快照](source-snapshots.json)提供机器入口。原件位于 [/Volumes/App/codex/cell/blueprint-function-library/m6](/Volumes/App/codex/cell/blueprint-function-library/m6)，本次整理生成物位于 [/Volumes/App/codex/cell/blueprint-function-library/m6/a1/evidence-assembly](/Volumes/App/codex/cell/blueprint-function-library/m6/a1/evidence-assembly)。文本副本仅裁去末尾空白，空stream保持空；manifest同时记原字节和副本SHA，不把规范化副本误称为原字节。owner原始JSON中的相对文件名保留其原Q目录语境；本目录副本的导航以README和manifest的 `copied_path` 为准。

整理侧[静态复核](draft-verification.json)核对原件版本与三个原包物理ZIP/canonical index/成员身份；确切项数以该JSON为准。[本目录SHA清单](evidence-sha256.json)排除清单自身。此门只验证证据整理，不代替pending中的工程或GUI验收。

## 早候选实际GUI与已证伪推断

以下保留来源闭包修复前的候选时点；后继实际产品Noop已在 [Native后继](native-final-noop-and-scheduler-stall.md) 通过。Root当时Bridge同模式prepare的[原review](gui-candidate/native-bridge-same-mode-wait.json)在semantic diff为空时仍提议doc9→10/dirty；尚未apply，不能作为no-op验收。先前“Native包可能早于Project最终marker”的推断经独立九源SHA比较被证伪：Native构建06:44晚于Project final manifest06:42，且九文件全部相等。[来源与更正](gui-candidate/observation-and-correction.json)保留推断、反证与当前open状态，不把问题归为旧产品。

同一candidate产品已实际运行原WASM声明业务失败→Print，[settled](gui-candidate/native-capture-settled-wait.json)为Run3001cb74ec23 completed/0faults/0tasks/0waiting，[目视截图](gui-candidate/native-bridge-capture-output.png)可见匹配Run及“Native M6A: 声明业务错误已捕获”。关闭仍连failed/error口的[正式guard](gui-candidate/native-wired-mode-guard-wait.json)拒绝NeedsRebind，[完整before](gui-candidate/native-before-wired-mode-guard-wait.json)/[after](gui-candidate/native-after-wired-mode-guard-wait.json) result独立全等。以上保留真实正向观察，但在Bridge和可见状态修复后新产品复跑前，不提升为M6A最终GUI验收。

旧Frontend六项明确仅Native，未运行Chrome wrapper；新Escape/Activated实际Chrome门由owner独立补充，不能把Runtime的旧Chrome6混成Frontend6。

后继窄修期间的[最新live漂移观察](live-drift-observations.json)与旧源快照分开；整理检查通过表示原件与来源记录自洽，不表示后来变化的源码已经由旧测试覆盖。
