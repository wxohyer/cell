# App 验收夹具的时序修补

本页解释 B2a 全量门遇到的既有夹具问题。生产 Query 撤权修补另见[本版证据](README.md)，
这些测试改动不提供生产重试语义，也不开放重复写入。

## 读取观察器的唯一来源

`project_controller/tests/mod.rs` 与 `blueprint_read_lease_tests.rs` 原夹具在 Accepted 编辑链
中途安装委托观察器，形成同一 authority 的两个 recovery provider。现在只在原 Session 的
seq0、fully-published 且无 recovery projects 时安装，使用原退休证明清理空来源后激活唯一
观察器。保留完整来源、read cost、Undo、权限负例和错误断言，没有合并不同 provider 身份。

read-lease 原红明确是 `author_cursor().unwrap()` 收到 Busy，日志没有指出锁的具体持有者。
夹具始终从捕获的同一 Session 读取，只有 typed Busy 且未超10秒才重读；任何终端错误、None
和超时仍失败。不重放作者命令或未知写入。完整 read-lease 模块10/0通过。

## Socket 原准备与写入回执

保存时需要等待只读元数据及 Prepare 的临时 Busy。新 helper 只能构造调用点捕获的原 ProjectCommand
的 `Request::Prepare`（本模块只用于首次Create与最后CommitWorkingCopy），保留原 expected_revision、cursor、history、generation 与 source pointer。
Pending 只轮询原 operation；仅已知 terminal failed Busy 才 ACK 该失败 Prepare 后重新准备。

最多16次 attempt；外层10秒预算在有界子调用之间和成功返回前检查，子调用仍有独立截止时间，
不能称为严格总 wall-clock 10秒。其他错误、未知状态、超时均失败。通用 `finish_operation`
保持严格，Apply、History及最终保存 Apply不重试；新日志区分实际操作阶段。

原 full-v3 只证明某 terminal operation Busy，不能凭seq4认定一定是Prepare，因为保存Apply
也不增加作者seq。修补后的真实Socket隔离子进程明确打印Prepare、Apply、Undo、Redo、
保存Prepare attempt0、保存Apply once与重开回执；完整socket模块9/0通过。

## 关闭后的原恢复任务

同模块旧 retired-generation 用例在 close 退休binding后立即重开同一项目，原recovery worker
尚持资源门，发生 `register entrypoint policy failed (Busy)`。测试现在先消费原背景任务回执，
错误仍严格失败，10秒有界，再打开同一项目。迟到 Accepted 结果继续保持未消费，随后仍验证
旧generation不能刷新新绑定；没有重放编辑、清空作者状态或放宽原断言。

此改动建立测试关注的“旧generation迟到结果”前置条件，**没有修复或声称生产项目打开会自动
重试上述 Busy**。实际产品冷重开的结果按独立 Native/Web 窗口收据报告。

## Resize 与独立作者发布

旧resize用例先取未保存作者基线，再启动运行/resize；独立autosave会在真实时间到期后发布，
原红两侧document revision和长度相同，而PR/saved_revision/dirty不同。这不证明正文已字节相等，
也不能称为resize修改了正文。该单项exact仍复现，故没有把它归入其余四项未复现的UI问题。

夹具现在通过正式save_project和原settle排空publication，再捕获clean/savedSome的完整作者基线。
全部窗口/mask/同批输入几何断言、完整作者全等和History断言保留，另补每次resize和Stop后的
Option<Cursor>全等；只在memory-authoring-test模式断言Some，不强制durable模式具有作者游标。
默认exact及整个contract模块13/0通过。feature-off实际test因harness32个cfg编译错误未执行，
随后production lib check也在两处cfg引用失败；已对照HEAD确认该两处引用已存在，未运行HEAD
重现，也未据此宣称32项全是旧问题。上述原日志保留，不将feature-off写成通过。

## 产品边界

read-lease 文件由 `blueprint_author.rs` 的 cfg(test)模块包含；Socket文件由
`ui.rs` 的 `cfg(all(test, unix, not(target_arch = "wasm32")))` 包含。UI行为contract文件也受父模块的test且非wasm条件保护。Native v2构建后的这三处
改动不进入产品；门禁manifest比较将列出精确差异。首次观察器修补已在Native v2构建前。
源码、原红日志、每次门禁及对应哈希均保留在本机m6/b2；最终聚合只取实际最后完整门。

最终full-v5明确最初Prepare失败Busy；相同helper泛化后修后整个模块9/0。其他1233项在同生产源码的完整轮通过，最终仅cfgtest修补，不再重复整个lib；全量原红不会改写为一次全绿。
