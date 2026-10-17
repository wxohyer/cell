# 后台完成唤醒v1专项通过，P1公平性仍阻塞M6A

> 历史分批记录：其中draft/pending/拒绝是该时点状态。当前M6A通过结论见 [最终v3验收](final-v3-acceptance.md)；原失败与误判原件不倒写。

当前是**实现v1候选、追加审计v2发现P1**，不是实现v2已验证。M6A未通过、未完成、`phase_commit:null`；后继源码、Host接线复审、受影响整包与实际产品原件待Root提供。只在本新证据目录收录原件和SHA，没有修改源码、其它docs、运行Cargo/JS/UI或提交。

本页保留v1时点，不作为最新候选终态。后继实现v2/v5已关闭具体P1，但完整App出现六项新退化；preparation-v3定向12项通过仍待全门与产品，见 [后继版本](background-v2-actual-runs-and-startup-regression.md)。旧整体结论及其被追加审计覆盖的历史不倒写。

**当前有效审计结论是 [fairness-blocker-v2](bridge-background-review/fairness-blocker-v2.md.txt)。它覆盖 [旧review](bridge-background-review/review.md.txt) 的整体“当前无新增阻塞”结论。** 旧报告及source-before/after不覆盖、不删除；waiting/Paused不自重arm等窄结论仍保留其范围，不能扩大为Running或Host整轮公平性。

## v1原始验证与源快照

[source-manifest](bridge-background-v1/source-manifest.json)记录**13生产源+7测试源**、命令/日志身份及所选Native test binary摘要；其 `source_frozen:true` 仅是owner该组v1选定快照，不是整个当前工作树冻结，更不是候选获准发布。[独立核验](bridge-background-v1/verification.json)确认owner生产13条与审计before/after及P1追加捕获中的相同13条一致。

| v1门 | 实际结果 | 原件与方法 |
| --- | --- | --- |
| App真实Host-only | 5 passed / 0 failed / 0 ignored，17.17s | [最终log](bridge-background-v1/app-background-final-fixed-import.log.txt)：真实已导入WASM，只有Host通知与service，无UI frame；覆盖完成、Pause、FIFO1、Stop迟到、结果已缓存后撤grant |
| Native实际退役 | buffer6 + typed4，全部0fail/ignored | [全部10项log](bridge-background-v1/native-retirement-full.log.txt)：早/晚注册、可重入清callback、可take、执行lease退役而输出credit保留及原故障/取消门 |
| 正式JS bridge受控Node门 | 22 passed / 0 failed | [log](bridge-background-v1/js-wake-final.log.txt)，不是实际Chrome替代物 |
| 实际Chrome | 6 passed / 0 failed / 0 ignored，8.42s | [原log](bridge-background-v1/chrome/actual-final.log.txt)：WBT实际headless Chrome，原三profile真实guest/credit加新增通知驱动路径 |
| App wasm测试构建 | owner记录exit0 | [原log](bridge-background-v1/wasm-first.log.txt)；构建不计运行通过 |

[精确命令](bridge-background-v1/commands.txt)与[诊断方法](bridge-background-v1/diagnosis-and-validation.txt)原样保留。实际Chrome使用原WBT diagnostic方式选择同Realm native Worker constructor，production runner/worker及guest模块/包均为已有原件同字节复制；[fixture拷贝清单](bridge-background-v1/chrome/fixture-copies.json)七项source/copy/SHA已逐项独立核实。没有重封guest或升级ABI/profile/燃料/期限；当前原包仍由本目录inputs统一标识。

[测试WASM strip receipt](bridge-background-v1/chrome/app-background-tests-stripped.strip-receipt.json)标识1.46GB原App测试WASM和170961198字节副本，只去.debug_* custom sections；测试instrumentation与巨型二进制不混成产品或guest构建。此目录只收小型log/metadata/vectors，不复制巨型WASM、Native binary及重复guest。owner说明Chrome后仅增Native-only撤权测试和修Native-only import，13生产源及实际Chrome路径未变；不据此冒称全部7测试文件都在Chrome构建前后有完整全树冻结证明。

## 保留的红例和中间候选

- [app-red-host](bridge-background-v1/app-red-host.log.txt)是真正原缺口：原RunSession tasks1/wait1，只等真实Host提示并服务service_host_work，5秒未得终态提示，0/1。它不单独证明worker已物理退出。
- [app-red](bridge-background-v1/app-red.log.txt)缺Arc import编译错误；[app-red-actual](bridge-background-v1/app-red-actual.log.txt)授权窗口尚开导致正式Start正确拒绝，均为fixture/setup历史，不当作生产红。
- [app-green-first](bridge-background-v1/app-green-first.log.txt)和[group-first](bridge-background-v1/app-background-group-first.log.txt)分别是中间1项/4项green；[app-background-final](bridge-background-v1/app-background-final.log.txt)是测试导入清理漏IdGeneratorExt编译错误，最终以fixed-import五项为准。
- Native通知新增两项子集及JS早轮保留，不重复加到最终10/22。fmt/diff原空日志也保持原件。

owner诊断原文仍留旧“Root记录间隔134.78秒”措辞；本目录已另有 [Root时间更正与原字段](native-final-followup/verification.json)：134.778s是距run-start reply落盘至工具取样的观察值，不是两次observe或协议时钟。不能用此旧原文回填时钟或覆盖更正。

## P1：有限安全点没有提供整轮Host公平性

[追加审计源指纹](bridge-background-review/fairness-blocker-source-v2.json)包含当前v1生产13、eui_winit、Runtime及本地冻结winit0.30.13的macOS源码。审计是只读可达链证明，没有执行恶意循环、Cargo或产品UI，不能伪称已有实际无限循环红例。

macOS冻结实现的UserEvent drain通过 `receiver.try_iter()` 同步逐条调用handler，handler新增的事件也能进入同轮drain。当前ApplicationWork handler直接service App；Running程序可每次有限零delta slice后合法保留一个queued event，重新arm并同步send另一个ApplicationWork。每事件/每tick预算和队列长度都可有界，整条Host drain仍可能永不结束，使redraw、AboutToWait与AppKit输入/Stop/Pause拿不到控制。原App5和Chrome6都是有限完成/等待/取消程序，未覆盖这条长期自唤醒链。

已确认的饥饿链是该macOS实现；不能未经审计宣称Web内部事件循环与macOS相同。审计提出共享Host边界按每窗口pending标记、UserEvent只置位、AboutToWait按本轮窗口快照每窗最多一次service，保留true/false对原frame的语义；新增wake留后轮，不删App必要重arm，不以sleep、持续redraw或正delta规避问题。这是待验证的窄修建议，**不是已实现/已通过的证据**。

后继至少需要真实生产三路接线复审（Native单窗/多窗/Web）、自唤醒与普通Stop sentinel的Host轮次回归、跨窗口及关窗边界，并重跑受影响App/Native/JS/Chrome及产品自然完成。v1专项绿色不关闭P1，不替代整包或M6A验收。
