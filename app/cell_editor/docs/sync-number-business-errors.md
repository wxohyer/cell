# 同步 Number 显式错误捕获（M6D4）

2026-10-17 当前状态：Main以E3正式 `522efcc6` 接入D4，本版必要功能验收已完成。
**Web原软2ms仍允许冷首及保存冷开首Run系统Timeout；原红全保，后继有限独立Run CODE不改称冷首成功，
无零超时或无条件冷可用保证。** 系统Timeout不会误捕获为Business，时长不归因于单一JIT/GC。
Native r06首CODE/7/9与新进程冷CODE闭合；Web r10固定三样本全保、3→7/4→9、连接Propagate拒绝、
恢复-3Save/冷开source/精确regrant与revoke拒绝闭合。Web仅可见作者核对，无full Query/history/cursor。
组件54、prelink2/business5、opt3 split exact1、r09独立2+5与r10独立3+1保留各自来源，不重标全套新跑。
正式web-dev整体2+SDK/blueprint3保断言/overflow/release，Native dev与原预算/Fresh不变。
本版产品、实际来源、历史失败与作者检查限制见[精选证据](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-sync-business-d4-2026-10-17/README.md)。

本版使用独立 `cell.sync-number-errors.v1`，不扩展原 `cell.sync-number.v1` 或原三个
Task profile。底层合同、SDK源码和预算边界见
[声明错误合同](../../../blueprint_function_wasm/docs/sync-number-errors-d4.md)与
[同步运行准备](sync-number-functions.md)。源码、组件测试与双端实际分列记录，当前Native r06与Web r10必要功能实际已闭合，限制见页首。

原唯一内部 import `cell_sync_business.fail(i32)->()` 只携带冻结错误索引，按真实
CallableSpec.errors 的 code ASCII 排序零基。失败时宿主立即内部终止，不接受 guest
字符串、field、NaN 哨兵或部分成功值。App 只对新 profile 的 typed Business signal 查询
同一证书的只读目录，恢复声明 code 与 description，field=None。未知索引、普通 trap、
权限、取消、预算、超时均不能当 Business；原 VM meter 首技术失败优先。

诊断字符串由原 VM 在进入 Host/guest 前按冻结目录预收信用，独立于成功 Number 的8B
预约。每项code+description严格不超过4096 UTF-8字节；当前CallableErrorSpec无声明必填
field字段，因此None不会省略既有声明要求。后端只返回索引，不能自报诊断内容或信用。
原Run/Owner/Instance/Invocation/Task、包Project/Asset/revision、grant generation、冻结
合同、原包digest与派生policy/cache绑定继续生效；正常Runtime前后授权门不绕过。

普通 Propagate 仍是无执行口的纯数据 Function，Business 按原调用错误向上传播。
只有显式 `blueprint.library_error_mode=CaptureBusiness` 才增加同步 exec/then/failed 和
原稳定 code/message/field 错误口。CallKind仍是Function，不创建ticket、不等待Task。
成功数据只在then分支可读，failed分支只读错误；每次实际尝试先退休前次成功/错误值。
Pure函数图不能容纳该显式控制尝试，编译与Core均拒绝；普通Pure数据调用保持原合同。

作者切换沿原Project Command与Inspector Draft。取消不改作品，同值不增加作者历史，
确认一次事务，Undo/Redo与保存冷重开保持稳定Pin身份。仍有新增控制口或错误口连线时，
关闭捕获模式原子拒绝，不能静默删线。Business首版一律淘汰实例；普通fresh与可选池使用
同一执行权威，不凭guest reset或声明错误可恢复的假设把该实例归池。

## 实际项目与窗口配方

App回归 `project_controller::blueprint_author::edit_tests::sync_number_business_tests::actual_sync_capture_success_business_success_never_waits_and_reopens_frozen_source`
从真实SDK guard `value*2+1 / reject_negative` 生成WASM、正式封包导入，使用原Command创建
LibraryCall并显式开启捕获。BeginPlay→调用exec，then→Print成功数值，failed→Print声明code；
两条数据线分别取结果与code。输入3、-3、4应分别只有Console `7`、声明code、`9`，无
外部pending Task；运行前后作者正文、History和Cursor一致，保存冷重开保留原发布来源。
Core/Compiler/Inspector另有分支交叉读取、首次系统失败、旧值退休、Pure拒绝、Draft取消、
同值noop、Undo/Redo、带线关闭拒绝和捕获启用态Save/cold-open门。

可选导出在正式Save、recovery drain、关闭原Session/lease之后复制实际项目字节：

```bash
CELL_SYNC_CAPTURE_QA_EXPORT=/Volumes/App/codex/cell/blueprint-function-library/m6/d4/NativeSyncCaptureQA.cell cargo test --locked --offline -p cell_editor --features memory-first-authoring --lib project_controller::blueprint_author::edit_tests::sync_number_business_tests::export_saved_sync_capture_qa_project_from_formal_commands -- --exact --nocapture --test-threads=1
```

必须使用新路径，旁写`.receipt.json`。打开/导入该目录后重新批准本项目会话的原包执行，
Run默认输入-3，预期Console为`org.cell.qa.sync_number.negative`；Inspector把输入改成3
再Run应只输出`7`。Native/Web各自核验错误分支、停止、授权撤销、保持作者状态和冷重开。
原VM slice/advance截止与预算门保持；单个引擎实例化不能被2ms软门抢占，迟到返回应拒绝，
不能预先声明所有机器2ms硬墙钟。未知索引/恶意循环先在独立受外部监督的引擎门运行。

中心至少按锁定依赖执行SDK/Def、sync_number_errors_guest、sync_number_errors_policy、
Core m6d、Compiler/Command library_error_mode_authoring、Inspector m6d、Native/Web signal与
淘汰回归，再执行上述App实际项目测试和双端窗口。这些原阶段门按精选证据保留各自执行来源，不重复重标为新r08；已完成的本版必要实际按页首范围记录，不扩大旧组件scope。

Native本轮验收QA取原r3发布的37文件精确副本，来源为 `d4-deadline-fix-r03/qa/NativeSyncCaptureQA.cell`；
不以opt控制临时导出的36文件替代，不再次导出。作品来源与新Native二进制身份分别保留。

## Web r09 无权威 Host bindings 准备

`PreparedSyncCode`最多持一份Host导入namespace/closure储备，无Frame、Owner、Run或调用授权；
当前调用通过原门后一次性移取，活跃时Prepared储备已空。正常缺货走原工厂，借用冲突/污染则拒绝，
不把污染当缺货降级。真正GuestInstance仍在invoke新建，原收费、完整身份门和2ms保持；
这不是实例预热或新增复用模式，Fresh默认不变。

新真实Chrome的私有bindings2为2/0、独立受影响Business5为5/0，不合称同一harness7；
原r08 Business5保留历史来源。Native生产cfg不变，r06实际绿保留。r09 App历史上已构建；当前GUI终态以r10最终收据为准。
