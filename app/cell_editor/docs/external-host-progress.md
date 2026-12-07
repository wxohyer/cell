# 显式外部 Host Task 进度（M6C3b）

`cell.host.task.v1` 只提供 `cell.host.progress`；它是独立显式外部 Task profile。旧三种
Compute profile 继续无 Host。真实 Rust guest 来自 SDK `host_task_guest` example，进度为
原 finite-fold 的成功 work counters；协议和 raw record 见
[SDK 合同](../../../blueprint_function/docs-host-task.md)，Native helper/Worker 见
[受控 Host 平台合同](../../../blueprint_function_wasm/docs/controlled-host-task.md)。

App 在原外部包精确引用/实际冻结 module/entry/package source/当前执行 grant 上启动，
再核验本 Run 的诊断开关及真实 Owner/scope。来自 child/Worker 的进度只唤醒主线程；
任何 callback 都不重入 RunSession。主线程 safe point 从 Runtime 获取不可构造的原
LibraryObservationPermit，再次验证真实挂起的 LibraryCall、source、call ordinal、Owner、
实例及当前授权。原 Runtime 观测计费和原 Console/进度 UI 投影成功后，才对同 token/seq
的那一请求 ACK。新 profile 的 capability 映射只发生在确切 profile/abi/spec 匹配时，
Builtin 与旧三 profile 不能借新 capability 发出观测。

一调用只保留一个未 ACK 请求；GuestRequest24 + parent token32 与 Reply16 + token32，
最多32对3328字节，4096字节驻留/传输预算落在原1MiB scalar staging slot内；不新增第二份
队列或结果权威。原 module/request/credit 由同一个 C1 supervisor 持有至真实 reap，输出
credit 再持有至原 Runtime completion FIFO 接纳或取消。进度达到 total 的 UI 行仍显示
等待结果接纳；只有完整结果经 FIFO 接纳后才标记 Accepted。SDK/进程失败不被完成进度覆盖。

Paused 保留一次有界请求至 Resume，原 deadline/fuel 不续；revoke/Stop/Owner 退役取消，
不 ACK，也不把迟到 callback 恢复为新调用。现有“撤销诊断权限”同一 Run 控制复用，执行包
授权仍为独立原执行 grant，二者都必须有效。所有运行及授权状态都不进入作品正文或历史。

## 实际 Native 与作者状态

原冻结C3b Native/Bridge产品10个文件的SHA/size和4处strict签名已实际复核；Main正常Native
生产源码、根lock/manifest/资源与原产品相等。Rust差异仅wasm-only接缝及cfg(test)模块排序，
所以复用原产品实际来源，不称新Native构建或改写旧manifest。可信helper实际为
`fa534807bce3d52767c1c1a1722d07b080a2686885608583cf171d1859c97d25`；平台和App测试
按各自原部署回执核对实际文件SHA/签名，不重签，也不退回C3a helper。

Native实际首轮PID89433/instance c6b69d52-099b-451a-bcad-9ecdef01732e；Root正常Quit后
原实例不在清单，新PID91414/instance972f5e21-b11a-423a-8bd8-8c7345646ac2冷开。
两个新Run的Root实际Console均8390656，进度4096/4096且Accepted；完整Run/Owner/Instance/
source保留。每轮6次完整作者Query等于本轮基线，next_cursor=null，Stop及validated空Save
保持原revision和各会话history/cursor。不同session的cursor UUID分别记录，不宣称跨会话相同。

QA复制首轮24文件正确但漏17空目录，首次打开为已知lifecycle_failed；原红保留，目录修复后
用新明确operation打开副本。原冻结QA24文件保持不变。副本原无main，通过唯一一次正式
SetMain及Save建立运行基线，和Run零作者修改分列；冷开不重复SetMain。

旧Web正式导入/授权后真实报`cell.wasm.unavailable: trusted progress context required`。
Host session factory最窄修补及组合回归保留原红/前后来源；原HTTP与最新组合HTTP身份分别留存。
Web可见拓扑/Save证据不等于完整Domain Query/history/cursor，机器精确比较结论仅在实际覆盖端声明。

## 中心验收门

本轮 Main 在已正式提交的 C3a 上接入本节实现，包含后续开发中已定位的 Host 请求方向、
原 opaque permit 夹具、writer reborrow、readiness 以及 Host 回合等待合同修补。
本轮 Main 在9315项冻结源上实际完成129项测试：SDK Host4、原Task7、macro1、static Host2、
Runtime2、protocol5；平台fault6、real profiles10、Host3；同一App binary的helper12、
formal source2、Host2；四个JS suite73。全部0 failed/ignored，原每门source前后精确一致。
原protocol外部配方误计7，当前本版确切注册为5，计数断言旧红与纠正proof分列；不引未来
Number/Animator测试补数，不把候选旧绿色改挂本轮。实际命令、完整ENV、压缩原log与compact meta
见[本版证据](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-external-host-progress-c3b-2026-10-17/README.md)。

Main shared validator/bindgen及真正C3b Web r2构建已完成。原Trunk中断无可确认exitcode，
只记interrupted/partial；同源同BASE/build仅续Trunk的新label实际exit0，不重跑旧129项门。
新Web产品只含本版Host通路，没有C3c/d/C4/D/E。真正Main r2现已实际完成正式Web首轮/冷开：同origin18126正常reload/OpenWeb同项目，
每轮先未授权拒绝，再显式授予确切99a35…包；新Run可见suffix068a6d71f070/80a81d2a9fe7，
均只Print一次8390656、4096/4096 Accepted、项目已完成，Stop与Save均已做，冷footer无更改。
HTTP12资源与本版冻结inventory精确匹配；六原图路径中StopSave和拒绝图各有同bytes别名，
按四张唯一图收录并公开lineage，不当作六张独立截图。Web完整Run UUID、Domain Query/
history/cursor未取得，不由Native补写。此前C4组合两轮成功仅为该组合反馈，原红继续保留。

正式 Web App 只注入同一已初始化的 `WebValidatedModule` factory。Host session 由
`wrapper.host_session(function_id, token)` 创建，再核 Host profile、函数身份和非零32字节
上下文，不要求 App 额外注入 probe 的全局构造器。App桥与生产runner的组合回归位于
`web/function-task-host-integration.test.mjs`；Node transport 不替代正式导入、授权与窗口运行。

Native须核对本轮闭包与已封存C3b helper一致并实际验证SHA/签名后才能复用；否则构建、部署、
签名并重新冻结helper身份。旧C3a helper不具有本版Host通路，不能替代或回退到进程内引擎。
Web发布除runner/worker外必须复制host-task.js。

先执行 SDK `--test host_task`、Definition/macros/Runtime 观测专题门、平台 profile/process
及 Worker 真执行。App 的两个 opt-in 实际测试需要中心把真实 SDK 原 WASM 经过正式 pack
封成 cellfn，再提供 `CELL_HOST_TASK_QA_PACKAGE`；默认 ignore 不代表运行通过：

```sh
CELL_HOST_TASK_QA_PACKAGE=/Volumes/App/codex/cell/blueprint-function-library/m6/c3b/host-task.cellfn \
CELL_HOST_TASK_QA_EXPORT=/Volumes/App/codex/cell/blueprint-function-library/m6/c3b/NativeHostProgressQA.cell \
cargo test --locked --offline -p cell_editor --features memory-first-authoring --lib \
  ui::library_host_progress_tests::external_host_progress_real_app_and_optional_qa_export \
  -- --ignored --exact --nocapture --test-threads=1
```

该测试通过正式项目创建/包导入/LibraryCall及Override/连线/Save，然后核对原精确来源执行
proof 才授予本次执行。真实 App 的原 Host 通知驱动全部进度与最终求和8390656，并检查
author bytes、revision、cursor、dirty、history不变。可选QA导出在正式Save、Stop、Close及
Writer退役后直接复制原项目目录，不制造作者 JSON，也不覆写既有QA。新运行必须再次在
实际 Native/Web 应用通过正式包执行授权；授权不随QA项目持久化。

另一个 opt-in 实际门 `external_host_progress_pause_revoke_and_late_stop_do_not_resume`
在首帧挂起后立即 Pause，消费真实唤醒时仍不接受/ACK任何进度，随后撤销同Run诊断权限、
Stop并消费迟到通知，检查没有成功打印或作者变化。本轮实际窗口证据覆盖正向完成、
保存冷重开、确切包授权及进度显示；真实Worker及暂停/撤权/迟到通知的自动门按原测试名
分别记录。暂停/恢复完成与撤权失败表现的专项窗口未提供新结果，不列入本轮窗口通过范围，
也不由自动门或正向运行代替。
