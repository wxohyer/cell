# M6C3a App 子进程接入：本机验收证据与明确边界

2026-10-17。来源为主树 `35d85b7a04c48decd7eb3c614034068edf0e07f0` 加当前 C3a
工作树变更，代码尚 staged；不是仅该 clean HEAD 的结果。**本机macOS/Chrome验收范围已闭环，
下述Linux/UX与完整OS边界不扩写为通过，也不代表C3b或整个M6C完成**。
[收据](receipt.json)区分各门、原失败与产品身份；当前已接受三类 Web 实际运行/冷重开及三类 Native 首轮/新进程冷开；helper三类故障、故障后正式作者恢复及清洁PATH/指定源码根read-deny新进程三profile也均
具备实际证据。Typed面板UX与Linux实机等边界仍单列，构建或源码审查不替代实跑。

## 已完成自动门

各行按独立测试组记录，不把后继重复运行或组内子集累计成新的覆盖总数。

| 门 | 实际结果 | 原收据与无损日志 |
| --- | --- | --- |
| SDK Task 合同 | 7/0/0 ignored | [meta](main-r03/contracts--sdk-public_number_task.meta.json)、[log](main-r03/contracts--sdk-public_number_task.log.gz) |
| Compiler 完整 package source | 1/0/0 ignored | [meta](main-r02/contracts--compiler-exact-source.meta.json)、[log](main-r02/contracts--compiler-exact-source.log.gz) |
| Core source projection | 8/0/0 ignored | [meta](center/c3a-core-projection-main-r02.meta.json)、[log](center/c3a-core-projection-main-r02.log.gz) |
| 父端 SDK 错误身份 | **1/0/0 ignored** | [meta](center/c3a-parent-sdk-errors-main-r03.meta.json)、[log](center/c3a-parent-sdk-errors-main-r03.log.gz) |
| helper fault peer | 6/0/0 ignored | [meta](main-r03/helper-smoke--real-native_process.meta.json)、[log](main-r03/helper-smoke--real-native_process.log.gz) |
| 真实三 profile helper | 10/0/0 ignored | [meta](main-r03/helper-smoke--real-real_process_profiles.meta.json)、[log](main-r03/helper-smoke--real-real_process_profiles.log.gz) |
| r05 正式 Project source | 2/0/0 ignored | [meta](center/c3a-app-formal-source-r05.meta.json)、[log](center/c3a-app-formal-source-r05.log.gz) |
| r05 全 Task 适配 | **38/0/0 ignored** | [meta](center/c3a-app-all-task-adapters-r05.meta.json)、[log](center/c3a-app-all-task-adapters-r05.log.gz) |
| 原 Native API | backend8、buffer6、typed4，均0 failed/0 ignored | [meta](center/c3a-public-native-api-regression-r05.meta.json)、[log](center/c3a-public-native-api-regression-r05.log.gz) |
| shared wasm32 all-targets | exit0 | [meta](center/c3a-shared-wasm-all-targets-r05.meta.json)、[log](center/c3a-shared-wasm-all-targets-r05.log.gz) |
| macOS packager Python | **13/0** | [meta](center/c3a-packager-tests-main-r05.meta.json)、[log](center/c3a-packager-tests-main-r05.log.gz) |

父端 SDK 单元 `parent_validation_tests::parent_sdk_errors_keep_identity_and_business_requires_declaration`
使用本地真实 SDK decoder 验证不完整 outputs、malformed UTF-8 和未声明 Business 保留
`cell.sdk.invalid_output`/`cell.sdk.undeclared_error` 的系统错误身份，不降格为 Business；
合法已声明 Business 保留原 code 和 field。父端保留本地 `NodeError`，普通 transport
Protocol 错误没有该 SDK slot；child `Failed` 协议也不携带或签发 SDK slot。
这1项是父端本地验证单元，不是新增一次 child 执行、任意错误种类或全部 profile 的覆盖。

真实 ignored 组显式提供三份原冻结 artifact，缺失或不同包失败，不自动生成替代 guest。
[冻结输入](frozen-inputs.json)保留原绝对路径、物理包 SHA、canonical digest 和 module digest；
分别使用 `CELL_M3D_BUFFER_PACKAGE`、`CELL_TYPED_TASK_PACKAGE` 与
`CELL_TYPED_PARAMETER_TASK_PACKAGE`。typed 参数组不能使用 QA 后续 compatible-rebind 发行包。

## Main cfgtest 清理后的独立重验

后继 [Main 收据](main-cow-recheck/result.meta.json)记录 `35d85b7a` 加冻结的 staged C3a
及 cfgtest 清理变更。APFS CoW 复制完成后，只对独立 `build-main` 调用官方
`cargo clean --locked --offline`，显式选择全部56个 workspace 包；原 `build` 未被本任务
写入或 clean。clean exit0，报告移除928697文件/413.3 GiB，是新克隆缓存的逻辑移除量，
不代表实际释放同量磁盘空间。[clone](main-cow-recheck/clone-receipt.json)与
[clean meta](main-cow-recheck/official-clean-workspace.meta.json)/[log](main-cow-recheck/official-clean-workspace.meta.log.gz)
保留配方与实际输出。

| 本次独立门 | 结果 | 证据 |
| --- | --- | --- |
| 全部 Task 适配，显式 include-ignored | **38/0/0 ignored** | [meta](main-cow-recheck/main-c3a-cow-task-adapters.meta.json)、[log](main-cow-recheck/main-c3a-cow-task-adapters.meta.log.gz) |
| 正式 Project package source | **2/0/0 ignored** | [meta](main-cow-recheck/main-c3a-cow-formal-source.meta.json)、[log](main-cow-recheck/main-c3a-cow-formal-source.meta.log.gz) |

两门使用 `--locked --offline --test-threads=1`。首个 `-vv` 实际记录39个 workspace 包
Compiling 与39个 Running root，全部指向 Main `/Volumes/App/worktrees/09ff/Cell`，
workspace Fresh 为空、错误 root/来源违规为空。9084项 source 在 clean 前、两门前后与
结束时一致；原 source-before/source-after JSON 文件 SHA 同为
`533c6e045c8537db1bb970a26b5b9100036c48346cb56612037934993918bc0e`。
compact meta 另保留规范化 map 摘要；两种序列化摘要不混用。本次文档补收发生在该冻结
测试窗口之后，不把9084项历史 source_equal 写成文档补收后的全树相等。

[helper 复制与签名收据](main-cow-recheck/helper-copy-receipt.json)记录来自
`m6/c3a/native-app-v1/Cell Editor.app/Contents/Helpers/cell-function-runner` 的签后原件，
复制到 `build-main/debug/Helpers/cell-function-runner`，两处 SHA 均为
`d9fefbe50fa640ac3af99d4967ad605cab9b2f8588ce6c80f8f92b0796bc4135`，
两处 strict codesign 验证均 exit0；App 测试构建注入同一摘要，未使用 shadow helper。

本次回归前的新 C3b r01 诊断明确为
`Budget / cell.wasm.staging / native scalar retention slots are full`，原11/1、exit101、
source_equal=true 的 [meta](main-cow-recheck/c3b-scalar-original-r01.meta.json)/[log](main-cow-recheck/c3b-scalar-original-r01.meta.log.gz)
与 [cfgtest 边界证明](main-cow-recheck/cfgtest-boundary-proof.json)分别保留。原满槽 case
填入8个真实 jobs 后未等实际回收；修补仅在 cfgtest 中有界等待这些 jobs 的终态通知、
reap 与槽账本回到原基线，getter 只读原 Acquire 计数，没有重置额度、重试失败调用或
降低断言。C3b 修后 scalar **12/0** 的 [meta](main-cow-recheck/c3b-app-scalar-after-retirement-r02.meta.json)/[log](main-cow-recheck/c3b-app-scalar-after-retirement-r02.meta.log.gz)
与本次 Main 38/0 分属不同树。它提供新失败的具体原因，**不反推旧 r04 的同因**；
[失败归属](main-cow-recheck/failure-provenance-separation.json)保持旧红独立。

[生产闭包证明（forward 时点）](main-cow-recheck/production-closure.md)、
[精选对比](main-cow-recheck/production-closure.meta.json)及
[Main cfgtest forward 收据](main-cow-recheck/cfgtest-forward-receipt.json)说明：移除新增
`#[cfg(test)]` getter 后，native.rs 字节 SHA 严格等于 v1 构建观察值
`7a3ea296c98b6b498e9f5f9b1f3479ad11e7949efb1f7aff5dcb45243d1fc6fe`；
tests.rs 整个模块由 `cfg(all(test, not(wasm32)))` 排除于正常产品与 wasm，其他变化只有
文档/证据。该 forward 原收据的“尚无 Main 新测试”是当时事实，后继结果由上表单独补齐。
因此 v1 Native/Bridge/Web 产品无需仅为这次 cfgtest 修改重建，旧产品身份仍保留；
不把 GUI 结果重标为本次测试二进制结果。[wasm 继承收据](main-cow-recheck/wasm-inheritance.json)
按整模块 not-wasm 守卫继承 r05 all-targets exit0；**本次没有新跑 wasm**。

## 产品构建、签名与身份

以下五门全部 exit0，构建期 watched source_equal=true。完整 watch 清单未复制；compact
meta 保留原收据完整 SHA、watch map 数量/摘要和精选 source keys。source_equal 只证明记录
期间的源码稳定，不能单独证明产物来源。

| 产品门 | 证据 |
| --- | --- |
| Native 正式 App 构建 | [meta](products/c3a-native-v1-automation-build.meta.json)、[log](products/c3a-native-v1-automation-build.log.gz) |
| Native manifest/签名检查 | [meta](products/c3a-native-v1-manifest-check.meta.json)、[log](products/c3a-native-v1-manifest-check.log.gz) |
| Bridge 构建冻结 | [meta](products/c3a-bridge-v1-build-and-freeze.meta.json)、[log](products/c3a-bridge-v1-build-and-freeze.log.gz) |
| 实际 Trunk Web 构建 | [meta](products/c3a-web-v1-build.meta.json)、[log](products/c3a-web-v1-build.log.gz) |
| Web dist 检查 | [meta](products/c3a-web-v1-dist-check.meta.json)、[log](products/c3a-web-v1-dist-check.log.gz) |

产品原件位于 `/Volumes/App/codex/cell/blueprint-function-library/m6/c3a/` 下的
`native-app-v1/Cell Editor.app`、`bridge-v1/cell_editor_bridge` 和 `web-dist-v1/`。
Native bundle ID 为 `dev.cell.blueprint.process.m6c3av1`，入口项目为新的 Scalar QA 副本，
启动配置明确 writable/automation-write。[产品身份](products/product-identities.json)
记录只读重算的最终文件摘要：

| 文件 | SHA-256 |
| --- | --- |
| 签后 Native 主程序 | `71811e80fed841173b6717401673a7930a1d02c502ab1c98aed85012a6f3b32f` |
| 签后 helper | `d9fefbe50fa640ac3af99d4967ad605cab9b2f8588ce6c80f8f92b0796bc4135` |
| 冻结 Bridge | `99d70a622bf1f3a164b3c8a04f17b2b11adf8288328a10ffbafbcf2a137ba04d` |

签后主程序摘要与 Cargo 签前 `0d1e7ff85211134dafbde8a9733dde7b3d5ccabf54b9b8045c09225f61c3cb13`
分别记录，不能混用。[helper manifest](products/cell-function-helper.json)与
[构建 metadata](products/cell-dev-build.json)逐字节保存；原检查记录 helper 与 bundle
`codesign --verify --strict` 均 exit0。ad-hoc 签名不代表 Developer ID、公证或 OS sandbox。
[Web 库存](products/web-dist-inventory.json)记录真实编译的 WASM/JS 与生产执行器文件摘要。
构建及库存检查均不计为产品 Run 或冷重开验收。

## 历史失败与修后边界

- r01 Compiler **0/1**：`invalid graph presentation` 原红保留在
  [meta](main-r01/contracts--compiler-exact-source.meta.json)/[log](main-r01/contracts--compiler-exact-source.log.gz)。
  r02 来源清单只改变 `library_error_tests.rs` 后，窄 fixture 回归 **1/0**；
  [两轮来源](main-r01/source.meta.json)与[r02 来源](main-r02/source.meta.json)分别保留。
- r02 原 scalar12 是 **10/2，Stop 通过**，两红为错误分类，见
  [meta](main-r02/native-app--original-app-scalar-helper.meta.json)/[log](main-r02/native-app--original-app-scalar-helper.log.gz)。
  该轮冻结 artifact 的 buffer **9/1**、typed **12/1** 与 source **0/2**分列在
  [buffer](r02-frozen-buffer_tests/receipt.meta.json)、[typed](r02-frozen-typed_tests/receipt.meta.json)、
  [source](r02-frozen-source/receipt.meta.json)，不是新源码修复验证。
- r04 全适配 **36/2** 原红见 [meta](center/c3a-app-all-task-adapters-r04.meta.json)/[log](center/c3a-app-all-task-adapters-r04.log.gz)。
  Buffer FIFO 的 gzip 实际错误为 `Budget / cell.wasm.buffer_admission`，消息
  `Bytes copy/control allocation exceeds session budget`，calls6/一条 TEXT，最终 bytes 信用归零。
  fixture 原来用第二条完整链填 FIFO，形成双 guest 预约竞争。新 opt-in idle invocation 填
  原 ready FIFO，保持三次同 ticket/frozen/BytesStats，再先完第一条四 guest 链、后正式启动
  第二条链；两阶段仍共用原25秒期限、默认64MiB预算，两条 TEXT、八次调用和诊断断言均保留。
- **11/1 属于 r04 APFS clone 的 scalar sequence**，见
  [meta](stop-r04-frozen-sequence/receipt.meta.json)/[log](stop-r04-frozen-sequence/run.log.gz)。
  同 r04 artifact 的 isolated Stop **1/0**另见
  [meta](stop-isolated/receipt.meta.json)/[log](stop-isolated/run.log.gz)。r05 新源码全组38/0
  包含 Stop，但旧失败根因仍未证实；全局槽/异步 reap 竞争仅是待证假设。
  外部 cleanup 候选未应用，不声称已修复全局槽问题，也不以隔离绿覆盖原红。

## QA 副本与待验收项目

[原字节复制收据](qa/copy-receipt.json)记录 source 稳定、全部复制字节相等，仅略过非作者
`session.lock`。[case baselines](qa/case-baselines.json)分别保存 scalar P23/D17、buffer
P29/D53、typed P19/D3；历史 M6A/M3D/M5 的旧基线不能套用到当前副本。
副本保留用户后续编辑与全部包来源，不通过直接修改 JSON 构造新作品。

### Scalar Web 实际运行与冷重开通过

Root 在18127的 C3a v1 新 dist 正式打开原 WebM6CaptureQA，ProjectId 为
`01a13e57-d2ef-7543-8961-2ddbf2b8cde0`，按原包 `dd83971ba6a1` 可见前缀、7函数重新
授权。该项目复用旧 Web origin，不继承上面 Native QA 副本身份。首次 KnownRun 准备报
`NotFound: 项目没有 main 入口`，保留[原截图](web-scalar-runtime/initial-global-run-no-main.png)；
随后经正式 SetMain＋FileSave 建立[运行前基线](web-scalar-runtime/baseline-main-set-saved.png)。
这是有意作者修改，不能混入后续运行前后零改变比较。

正式全局 Run admitted，Console 输出 `Web M6A：声明业务错误已捕获`，显示项目运行已完成；
[首轮输出](web-scalar-runtime/actual-run-output.png)仍保留先前无 main 错误。随后
[Stop＋Save](web-scalar-runtime/stopped-save-no-changes.png)显示原3节点/3连线及 footer
`no changes to save`。

Root 实际 reload 后经正式 OpenProject 重开同一 ProjectId，授权重置后重新授予本次执行；
[冷重开包授权状态](web-scalar-runtime/cold-reopen-exact-package-needs-grant.png)与
[首轮授权完成](web-scalar-runtime/exact-package-granted.png)分列。冷重开后的全局 Run
[输出](web-scalar-runtime/cold-reopen-actual-run-output.png)仅含 OK 开始和预期 INFO 两条，
显示已完成，没有旧 NotFound；可见短标识为 Run `8a8ed62f914b`、Owner `8a9bfa4c592f/1`、
Asset `6f5f5d41704c`。[冷重开 Stop＋Save](web-scalar-runtime/cold-reopen-stopped-save-no-changes.png)
再次显示原3节点/3连线与 `no changes to save`。这些短标识不冒充完整 UUID。

[运行收据](web-scalar-runtime/receipt.json)限定本次接受范围为 **Scalar Web 实际运行与
冷重开复跑**。实际 DOM 精确引用 `cell_editor-1b8f15222385f2d5.js` 与同名 `_bg.wasm`，
页面来源和 v1 文件库存核验见[独立产品绑定收据](web-scalar-runtime/runtime-observation.compact.json)：
Root 的 AX/DOM、18127服务器及 symlink 指向 v1，6项正式库存 SHA 相等，4项 DOM 引用
文件均匹配 index integrity；未把本地文件核验称为浏览器网络响应正文摘要。节点/线数与保存 clean 是 UI 可见
证据，不扩写为完整权威正文、history/cursor 的精确相等。

### Typed Web 实际运行与冷重开通过

Root 在18125的 C3a v1 新 dist 正式打开旧 WebTypedReleaseQA，完整 ProjectId 为
`01a13d69-1dc0-7a01-87bf-5cb28e519e67`；[冷重开选择项目](web-typed-runtime/cold-reopen-project-picker.png)
仍为同一身份。原 main 已存在，本次没有 SetMain 或作品编辑；输出中的“导入后编辑成功”
来自既有图的原字符串，不表示本轮新增作者操作。[原包授权](web-typed-runtime/exact-package-granted.png)
显示包摘要前缀 `9155be816ce1`、2函数，不据前缀补写完整包摘要。

[首轮实际输出](web-typed-runtime/actual-run-output.png)为
`Web typed：发行包导入后编辑成功`，项目运行已完成，Run 可见短标识 `46714b9dc761`；
[Stop＋Save](web-typed-runtime/stopped-save-no-changes.png)显示原3节点/3连线和
`no changes to save`。正式冷重开同 ProjectId 后[授权重置](web-typed-runtime/cold-reopen-exact-package-needs-grant.png)，
重新授本次执行，实际全局 Run 再次输出同一字符串并完成，
[冷重开输出](web-typed-runtime/cold-reopen-actual-run-output.png)的短标识为 Run
`6fadc3bb2455`、Owner `7b5be8c29f3e/1`、同 Asset `d83581c88d98`；
[冷重开 Stop＋Save](web-typed-runtime/cold-reopen-stopped-save-no-changes.png)再次显示原3节点/
3连线、Console 停止记录和 `no changes to save`。

[本次范围收据](web-typed-runtime/receipt.json)与
[独立 Typed 产品绑定收据](web-typed-runtime/runtime-observation.compact.json)保留首轮/冷重开
各自的来源。Typed 页面的18125/Chrome tab DOM 记录独立于 Scalar；四项 DOM 引用匹配
本版 index integrity，六项正式 v1 文件库存 SHA 相同。没有把本地文件核验称为浏览器响应
正文摘要，也没有把短标识、可见图数或保存 clean 扩写为完整权威历史相等。

### Buffer Web 实际运行与冷重开通过

Root 在18089的 C3a v1 新 dist 正式打开当前 WebBufferQA，同一完整 ProjectId 为
`01a139a5-dac9-7852-964f-0dc9a6b661e3`，
[冷重开项目选择](web-buffer-runtime/cold-reopen-project-picker.png)保留该身份。当前作者
基线是 **8节点/9连线**，额外的 Print String 与 Format Text 保留，不能套用旧历史6节点。
[当前输入和输出同屏](web-buffer-runtime/current-author-input-and-output.png)显示 Inspector
输入前缀 `Cell Bytes wxohyer` 与本次 Console 对应的中文和数字内容；本轮没有改图文本。
Root 口述与 PNG 可见转录的标点分别保留于收据，不从截图推断 Unicode 字节精确相等。

[首次 KnownRun 无 main](web-buffer-runtime/initial-global-run-no-main.png)的准备错误保留；
随后正式 SetMain＋Save 建立[运行基线](web-buffer-runtime/baseline-main-set-saved.png)，
这是有意作者变更，不能记为全程作品零修改。
[首轮全局 Run](web-buffer-runtime/actual-run-output.png)输出当前文本并完成，可见 Run
`c0089f242b04`；[Stop＋Save](web-buffer-runtime/stopped-save-no-changes.png)显示当前
8节点/9连线与 `no changes to save`。

Root 正式冷重开同 ProjectId，[包授权重置](web-buffer-runtime/cold-reopen-exact-package-needs-grant.png)
后重新授本次执行；[冷重开实际输出](web-buffer-runtime/cold-reopen-actual-run-output.png)
显示新 Run `ccc5da1345ea`、Owner `8b46f4e264df/1`、同 Asset `b5d6b6535ed6`，
项目运行已完成，仅新开始和 INFO 两条。随后[冷重开 Stop＋Save](web-buffer-runtime/cold-reopen-stopped-save-no-changes.png)
显示停止记录、原8节点/9连线与 `no changes to save`。
包可见摘要前缀 `2ebba84761ef`、5函数。Buffer 页面的独立 DOM4项引用及 v1 库存6项
核验分别记录，不借用 Scalar/Typed 页面的 DOM 观察。
[范围收据](web-buffer-runtime/receipt.json)与
[独立 Buffer 产品绑定收据](web-buffer-runtime/runtime-observation.compact.json)分清当前
作者基线、两次实际执行和各自产品来源，不把可见图数/clean-save 写成完整 history/query 等价。

至此 **Scalar、Typed、Buffer 三类 Web 均通过本版实际运行与正式冷重开复跑**。
## Native 首轮及三类新进程冷开完成

Root 在原签后 C3a v1 正式 App 中，通过正式 Bridge 操作和实际 Console 观察完成三类首轮。
产品主程序 SHA 为 `71811e80fed841173b6717401673a7930a1d02c502ab1c98aed85012a6f3b32f`，
Bridge 为 `99d70a622bf1f3a164b3c8a04f17b2b11adf8288328a10ffbafbcf2a137ba04d`，与原 v1 库存
一致；没有重建或把 shadow 产品换入本轮。首轮三 case 为 PID16301、instance
`0386183a-167e-4e76-822e-11c57256edcd`。

| Native case | 运行比较基线 | 预期输出（Root实际Console proof） | 完整来源与结果 |
| --- | --- | --- | --- |
| Scalar首轮 | P23/D17 | `Native M6A：声明业务错误已捕获` | [receipt](native-runtime/first/scalar/receipt.json)、[截图](native-runtime/first/scalar/console.jpeg) |
| Typed首轮 | P20/D3，正式SetMain后 | `Native typed：复合参数已生效` | [receipt](native-runtime/first/typed/receipt.json)、[截图](native-runtime/first/typed/console.jpeg) |
| Buffer首轮 | P30/D53，正式SetMain后 | `Cell Bytes：你好，世界！1234567890` | [receipt](native-runtime/first/buffer/receipt.json)、[截图](native-runtime/first/buffer/console.jpeg) |
| Scalar新进程冷开 | 同Project/asset、P23/D17 | 同Scalar首轮 | [receipt](native-runtime/cold/scalar/receipt.json)、[截图](native-runtime/cold/scalar/console.jpeg) |
| Typed新进程冷开 | 同Project/asset、P20/D3 | 同Typed首轮，Stop后查看原Run日志 | [receipt](native-runtime/cold/typed/receipt.json)、[截图](native-runtime/cold/typed/console-after-stop.jpeg) |
| Buffer新进程冷开 | 同Project/asset、P30/D53 | 同Buffer首轮，Stop后查看原Run日志 | [receipt](native-runtime/cold/buffer/receipt.json)、[截图](native-runtime/cold/buffer/console-after-stop.jpeg) |

每 case 已独立核对自然 `completed`、tasks/waiting/service/fault均0、source_stale=false；
运行前、自然终态、Stop前后与最终Save后的5份完整Query均与该 case 基线相等，分页
next_cursor=null。Stop不改作者，最终 Save `validated`、空Diff、同Revision，history及
saved-through cursor与本 session 的运行前基线精确相等。compact receipt保留原14MB级
journal/RPC的路径/SHA及逐Query摘要，不复制巨大正文。

Typed与Buffer首轮原本未设main，Root正式SetMain＋Save后才建立运行比较基线；有意作者
变更分别为旧QA副本P19→20、P29→30，Document Revision仍D3/D53。不能把整个接入过程
写成零作者修改。Native Typed批准的是 `af96d558d404…` 包，与Web的9155be包来源分列。
Buffer的[机器作者输入](native-runtime/first/buffer/author-input-exact.json)来自完整Query中的
`blueprint.value`、实际 `from_utf8` input override，精确字符串含全宽中文标点；这是作者
输入的机器读取。Console输出由Root截图/proof确认，**没有机器Console Unicode字节读回**。

Root正常super+q退出旧进程并确认PID16301消失后，以同bundle重启；Scalar冷开收据记录新
PID63745、instance `1edf15b6-d54e-4095-bc0f-47cb840ba967`，新Run为
`bprun:01a146f6-4788-7110-a889-86a8b8ef9d84`。冷开完整Query与首轮基线相等，PackageSource
也相等；[跨session历史记录](native-runtime/cold/scalar/cross-session-history-transition.json)
明确旧/新saved-through.session不同，equal=false。各session内部的Run/Stop/Save历史与cursor
精确保持，不把跨进程新的session UUID写成原cursor身份完全不变。

同一新进程中，Typed和Buffer也完成正式重开、重新授权与各自新Run，完整Query及PackageSource
对照原首轮相等，各新session内部history/cursor、Stop和validated Save继续精确。新Run分别为
`bprun:01a146f7-16ba-78d1-87f0-4e6677843ca5`、
`bprun:01a146f9-d36a-7a70-b259-cd8f8591f054`。新旧session转换由每case独立收据记录，
不能把运行前后精确保持扩写成跨session cursor UUID保持。

Typed/Buffer冷开时，**Stop前的自然终态来自保存的run-observe，不是当时已看见Console**。
Root先queryexact，再让同Driver journal中的唯一run-stop明确completed，随后实际截图
查看原Run日志；finish复用该completed Stop receipt，不重发Stop。
Typed曾两次菜单show未露出runtime面板，Stop后恢复查看；这项[UX观察](native-runtime/ux-and-global-log-observations.json)
仍pending，原失败界面/Root CUA时点保留，不能归因为“丢注册”或宣称已修复。
另观察到AudioXrun INFO，Run字段为空，独立于Function Run的diagnostics/fault记录；
不据各case零fault写成全应用无任何日志，也不据本轮评价声音质量。

过去TCC/锁屏、startup pending与driver早期halt仍保留各自时点，不能继续当作当前三首轮
未运行的状态。原r04未知原因、隔离绿及后继C3b Budget证据的归属不变。
当前三类Native首轮/冷开均已具备；故障、发行环境与UX的范围如下，不合并为全产品通过。

## Native helper故障的历史与新增证据

Root针对同一Buffer作者基线执行missing故障，Run为
`bprun:01a146fb-7a3f-7d32-a473-c0401ed6f8af`。机器run-observe只有脱敏host diagnostic，
未提供原始错误代码；实际UI的[Stop后Console截图](native-faults/missing/console-after-stop.jpeg)
及[人工proof](native-faults/missing/fault-proof.json)显示本Run ERR
`cell.wasm.helper_unavailable: helper missing/unreadable`，按Root proof归类Unavailable。
不把UI原文说成Bridge机器诊断读回。

[missing完整收据](native-faults/missing/receipt.json)重算全部完整Query与运行前基线相等，
history/saved-through cursor精确，Stop后原作者保持，最终Save为validated、空Diff、同Revision。
这证明故障后正式Query/Stop/Save仍可用，没有声称本轮另提交过新的图编辑事务。

故障在Root受控的同bundle临时缺失窗口中实施：[原件状态](native-faults/missing/wrapper-before.json)、
[移走记录](native-faults/missing/wrapper-mutation-state.json)和
[finally恢复收据](native-faults/missing/wrapper-restored.json)分列。原signed bytes恢复后SHA仍为
`d9fefbe50fa640ac3af99d4967ad605cab9b2f8588ce6c80f8f92b0796bc4135`，模式与之前相同，
helper及bundle的deep/strict签名verify均exit0，**没有重新签名**。没有把临时故障状态称为
完整有效签名包，也没有复制42MiB helper备份进仓库。

先前[pending/negative快照](native-faults/pending-negative-cases.json)保留原时点，表中状态不改挂为后继结果：

| 故障门 | 此次确切状态 | 不得推出的结论 |
| --- | --- | --- |
| tamper | 机器host failure＋原Stop完成，helper原件恢复且签名verify0；Mac再次锁定，journal awaiting_root_fault_proof | 缺实际UI原文/截图，不能算完整tamper通过 |
| crash首轮 | ps watcher未捕获短child、没有发送crash信号；实际正常完成且无diagnostic。Stop/完整Query/history/noopSave后closed_not_accepted | 未观察到目标并不算crash/恢复成功，也不算已证生产拒绝；等待独立重验 |

新增的[libproc机器pending checkpoint](native-faults/machine-pending-r02/checkpoint.json)与旧pswatch
negative独立：实际child67519、PPID63745、UID及startidentity重复核对后只发一次SIGKILL，
对应Run `bprun:01a14703-52ba-7801-9bac-6056228e5bde`。机器host diagnostic1、tasks/waiting0、
source_stale=false，原Stop、postQuery、finalvalidated空Diff Save及history/cursor均精确。
[signal receipt](native-faults/machine-pending-r02/signal-receipt.json)保留PID复用剩余边界；
[机器收尾](native-faults/machine-pending-r02/post-crash-machine-receipt.json)证明旧67519已消失、
当前App63745仍在、直系helper为0、原d9字节及双签verify0。该机器checkpoint当时仍awaiting_root_fault_proof、尚缺UI和继续编辑证据，
**当时没有新增完整Native接受case**；观察方案仅由ps改为
libproc以降低观察开销，未改guest预算或产品。tamper也已补原机器终态Stop/finalSave精确，
当时实际UI原文/截图仍pending，后继原Run补证见下节。旧pswatch closed_not_accepted永久保留，不用新轮覆盖。

## Tamper与child crash的原Run UI证据补齐

Root解锁后仍在原PID63745/instance1edf…展开保留的Console，两个原journal均已complete。
共用的[扩展Console原图](native-faults/retained-console-expanded-r01.jpeg)只保存一份，原proof
和每Run的Query/history/Stop/Save摘要分别收录，不复制14MiB级journal。

| case | 原Run | 实际UI文本/分类依据 | 终态收据 |
| --- | --- | --- | --- |
| tamper | `bprun:01a146fd-0c1c-7ae3-b10f-7a9cdadce011` | `cell.wasm.helper_unavailable: helper digest differs`，Unavailable | [receipt](native-faults/tamper/receipt.json)、[proof](native-faults/tamper/fault-proof.json) |
| crash-libproc | `bprun:01a14703-52ba-7801-9bac-6056228e5bde` | `cell.wasm.process_protocol: input transport failed`；child crash分类另依据原精确child67519/SIGKILL receipt | [receipt](native-faults/crash-libproc/receipt.json)、[proof](native-faults/crash-libproc/fault-proof.json) |

crash的UI代码保留process_protocol，不改写为Unavailable，也不把脱敏Bridge诊断说成原文。
精确child身份、一个SIGKILL和原Run失败/实际UI保留日志共同支持child crash归因；原signal
receipt的PID复用剩余边界仍保留。两项皆在原Stop之后读取实际Console，finish复用同一
completed Stop，没有重发。完整Query、history/cursor与最终validated空Diff Save均再核精确。
Tamper原helper signed bytes/d9/mode恢复、双签verify0/noresign也保持独立恢复收据。

旧machine-pending checkpoint及pswatch negative原件逐字节保留；本次只闭合两个原Run的
UI故障和作者/Stop/Save证据。故障后继续编辑与cleanPATH/source-deny的后继实际验收见下节，未以本轮Query/Save可用
替代新作者事务或发行运行。

## 发行环境r01读取对照的历史时点

[原read-proof](native-release-read-controls/r01/read-proof.json)真实4项全部符合预期：给定Main
与primary源码README读取拒绝，QA项目manifest与bundle helpermanifest可读。使用的profile
SHA为 `38cef1fc8365aabdd1df12bd9aa0a47d9c48d831f3fee6ab8ab3a3f1ecc7284a`，
[纯文本存档](native-release-read-controls/r01/deny-source-roots.profile.txt)未接入产品配置。
只声明这些指定源码路径读取对照，不称机器物理没有checkout，也不称已在该环境运行App。

[脚本/proof来源](native-release-read-controls/r01/script-proof-lineage.json)分别保存旧实际执行脚本
SHA `5c47908251545e7f1e58915503f246e1674ceaa89584caa01ea137943a83153b` 与proof原SHA。
之后仅将TMPDIR改到codex本次任务目录的脚本SHA为
`5f38aed08a6d640bb86358004f6a0fd1205c12b06bd864be940b7d388bcf9773`，**r01时点尚未重跑新版**；
这是r01时点的事实；后继r02已真实执行TMPDIR修正版，另有原收据，不用新摘要回填旧门。
原proof中的旧执行环境保持。

## 故障后正式作者恢复：两次事务与逻辑reopen

Root在原PID63745/BufferQA完成7phase恢复流程：[完整收据摘要](native-recovery-author/r01/receipt.json)
逐项绑定先前missing/tamper/crash的complete原journal。经正式prepare/review/apply把唯一
Print String标题改为 `M6C3a crash recovery verified`，保存并逻辑reopen，再以第二个正式
Command恢复 `Print String`、保存并逻辑reopen；[改名UI](native-recovery-author/r01/renamed-ui.jpeg)
与[恢复UI](native-recovery-author/r01/restored-ui.jpeg)保留原字节。

恰好两次作者事务、原完整SemanticRef，cursor seq0→1→2、undo_len0→1→2；原review完整
changes与实际accepted Diff相等，正式标题、唯一aggregate序列化与graph字节计数投影精确，
其余作者语义未变。最终标题及全语义恢复，Buffer PR30→32、D53→55为两次有意作者变更，
不把恢复流程称为全程零修改。此处application session_generation3→4→5为**逻辑reopen**，
不是新进程或新磁盘Session证明；跨session历史/cursor按原转换收据分列。

首次生成检查器漏算合法aggregate标题/字节数及Project dirty投影的[首红与修补收据](native-recovery-author/r01/projection-first-red-fix-receipt.json)
保留，未证明产品作者bug。prepare/apply已completed，修补后复核并推进原receipt，没有重发
已成功作者Command。第一次reopen明确失败 `draft_active`，实际Escape改变Draft条件后使用
新的operation完成；[原正常输入帧](native-recovery-author/r01/normal-escape-frame-before-reopen.txt)
和旧/新operation均保留，不以未知写结果盲重试。

## 清洁PATH与已知源码根不可读的新进程实际三profile

Root正常Quit63745后，以同签后bundle执行受监督r02启动：
[launch](native-release-runtime/r02/launch-receipt.json)为PATH=`/usr/bin:/bin`、新empty cwd、
codex任务TMPDIR、close_fds=true，以及profile38cef…；[实际inspection](native-release-runtime/r02/inspection.json)
确认spawn PID85011就是真实App PID85011、instance `3fa76e71-73e6-4021-8d1c-1ed7db32f0ca`。
三case的instance_info全部相同，没有用普通重启替代受控启动。Root保留原exec监督session95554，
最后正常Quit并由原监督得到[exit0](native-release-runtime/r02/process-exit.json)，不是超时或强杀。

| 受控新进程case | 实际Run | 证据 |
| --- | --- | --- |
| Scalar | `bprun:01a1477e-0dd9-7323-bbb3-d80642f4975a` | [receipt](native-release-runtime/r02/scalar/receipt.json)、[实际Console](native-release-runtime/r02/scalar/console-after-stop.jpeg) |
| Typed | `bprun:01a1477f-1116-7d70-a219-deaba4fe85cc` | [receipt](native-release-runtime/r02/typed/receipt.json)、[实际Console](native-release-runtime/r02/typed/console-after-stop.jpeg) |
| Buffer | `bprun:01a14781-3eb2-7202-a3cf-f972f683e5f4` | [receipt](native-release-runtime/r02/buffer/receipt.json)、[实际Console](native-release-runtime/r02/buffer/console-after-stop.jpeg) |

三原journal均complete、自然completed及零tasks/wait/service/fault，5点完整Query、本session
history/cursor、Stop和finalvalidated空Diff Save精确。Scalar/Typed与旧基线全Query相等。
Buffer因上节两次作者事务，仅[Root明确复核的三header](native-release-runtime/r02/buffer/header-review.json)
由PR30/D53/snapshot53变PR32/D55/snapshot55，无semantic差异；从新基线开始Run保持精确。
其首次open `draft_active`、实际Escape条件改变与新的known-failed重试operation也均保留。

[r02读取对照](native-release-read-controls/r02/read-proof.json)为TMPDIR修正版脚本真实4/4，
[script/proof摘要](native-release-read-controls/r02/lineage.json)不覆盖r01。
[机器closeout](native-release-runtime/r02/runtime-closeout.json)确认三Run、无直系helper残留、
原d9字节及helper/bundle签名verify0。[首个launch r01](native-release-runtime/r02/prior-r01-negative.json)
没有观察到活的期望instance、也没有捕获exit code，永久作为未接受negative保留，不倒推原因。

该环境只对已知 `/Volumes/App/Cell` 与 `/Volumes/App/worktrees` 设置read-deny，实际两README
负对照和QA/bundle manifest正对照通过；源码物理仍在，profile其它操作allow default。
**不称机器物理无checkout、完整OS sandbox、硬RSS/完整后代回收或机器Console Unicode字节读回**。
跨session cursor UUID不同不冒称相同，各自session内部的Run/Stop/Save精确单独保存。

[最终生产闭包复核](products/source-vs-accepted-product-final.json)记录9010个原build watch中
只4个docs和2个确切cfgtest路径变化；Native除唯一cfgtest getter后逐字节等v1，tests整模块
cfg(all(test,notwasm))且二者hash正好Main38实际测试来源。不据此声称新产品重建/新测试。
Linux实机未执行，Typed两次菜单show未露出面板的观察未做生产修复或根因确认，AudioXrun INFO
仍与Function Run分列。上述边界继续公开，后继C3b与整个M6C不由本证据关闭。

## 静态门与收录方法

中心 r05 的 [fmt](center/c3a-fmt-main-r05.meta.json)、[依赖](center/c3a-dependencies-main-r05.meta.json)、
[格式登记](center/c3a-format-main-r05.meta.json)、[环境/LFS](center/c3a-environment-main-r05.meta.json)
均 exit0；格式登记为75 families/78 headers。它们是本轮文档收录前的原门，新增文档最终
check_docs/diff 另记在本目录收据，不改写原门的 source_equal。
Root 的前轮文档门亦保留为
[meta](center/c3a-docs-pending-runtime-main-r05.meta.json)/[log](center/c3a-docs-pending-runtime-main-r05.log.gz)，
其 exit0/source_equal=true 属补收本 SDK 证据前的时点；后继新增内容再次执行 check_docs。

[manifest](manifest.json)记录收录文件长度与 SHA；压缩日志解压后与原 log SHA 完全一致。
原始生成物仍位于 codex，完整 source JSON、App/Bridge/helper 二进制、Web dist 与 QA
工程均未复制进仓库。本次证据整理没有运行新的 Cargo 或 UI；实际产品运行由 Root 执行，
另按截图与产品绑定收据收录，不改写旧自动门或产品构建记录。


## 最终文档与清单核验

最终[whole-doc原日志](static/c3a-final-whole-doc.log.gz)、[定向diff](static/c3a-final-diff.log.gz)及
[精选清单/原证据保护核验](static/c3a-final-evidence-integrity.log.gz)分别保留，具体执行环境和
结果见receipt。官方whole-doc只读metadata以locked/offline运行，未重新构建产品或重跑Rust门。
Root实际UI/Bridge/原监督进程的证据与本次agent只读复核/文档收录严格分列；提交由Root执行。
