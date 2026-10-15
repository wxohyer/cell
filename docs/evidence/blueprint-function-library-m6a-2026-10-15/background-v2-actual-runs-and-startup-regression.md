# 后台v2实际运行通过，完整门六项启动退化阻塞交付

> 历史分批记录：其中draft/pending/拒绝是该时点状态。当前M6A通过结论见 [最终v3验收](final-v3-acceptance.md)；原失败与误判原件不倒写。

本页收录冻结**实现v2**及当次原始结果；不读取或替换当前preparation-v3源码来证明v2。M6A仍未通过、未完成、`phase_commit:null`。v3及更新候选的最新状态以 [receipt](receipt.json) 为准，不能用后继通过改写本页原六项失败。

## 公平性红绿和冻结复审

[实现v2清单](bridge-background-v2/source-manifest.json)SHA `ae3ce9e1a2f4803f236ce25163e97ea5845bbe5333ea94bf2f5fdebde916835c`，14生产+8测试。原v1的13生产+7测试摘要逐项保留，只追加Host轮次实现与测试。[旧平台drain红](bridge-background-v2/native-red.log.txt)为0 passed / 1 failed，触发64事件guard；这是模型回归，不是运行真实无限循环产品。

[最终公平性两项](bridge-background-v2/native-final.log.txt)2/2，[原frame回归](bridge-background-v2/normal-frame-regression.log.txt)1/1，[实际App Host五项](bridge-background-v2/app-host-final.log.txt)5/5、17.44s。wasm lib+tests check通过，但最终测试-only等价match清理在其后，原清单和复审保留该编译时点限制。

[prefetch方案审计v3](bridge-background-review/web-prefetch-algorithm-v3.md.txt)指出冻结Web winit会在AboutToWait后prefetch新UserEvent，late pending/taken需要WaitUntil(now)确保下一平台轮；当时是方案核验，不是接线已关闭。[最终v5复审](bridge-background-review/final-freeze-review-v5.md.txt)与[22源receipt](bridge-background-review/final-freeze-receipt-v5.json)随后确认生产三路接线及最终SHA匹配，关闭的是具体同轮自唤醒P1链，不承诺全局硬实时公平性或整个M6 GUI完成。

v1实际Chrome6、Node22、Native10只适用于未变桥接源码；不能改称v2完整浏览器Host循环已由这六项测试验证。新v2实际产品验证另列如下。

## 产品构建与Native自然完成

[Native产品构建](root-final/native-bundle-background-v2.json)exit0、32.58s，[Web产品构建](root-final/web-bundle-background-v2.json)exit0、153.60s，均watched source_equal=true。冻结22项与构建记录分别校对，不用当前v3源追认。

[新Native attach](native-background-v2/native-background-startup-attach.json)的精确实例为 `6b5a505d-0951-4c81-8cc6-e647328a16c8`、PID24513。正式project-open后，首次wait因session/grant rotation返回[authentication_required原stdout](native-background-v2/native-background-project-open-wait.stdout.txt)。恢复请求只有[wait同一operation](native-background-v2/native-background-recover-open-receipt.request.json)，ID `fe5c5e0f-f159-4a4f-a81c-75c2e553332b`；[原回执](native-background-v2/native-background-recover-open-receipt.json)确认opened。没有重发project-open写命令、writer repair或未知结果盲重试。

[Runtime/作者原receipt](native-background-v2/native-background-runtime-and-author-receipt.json)与[本整理独立核验](bridge-background-v2/verification.json)确认：Run `bprun:01a13f0b-0b84-7802-b11f-2df39b0efeda`在显式Stop之前**自然completed**，tasks0/waiting0/fault0、diagnostics空。cold、Noop实际apply后、自然完成后及Stop后的整个作者 `receipt.result` 都等于旧基线，保持PR15/doc9；不是只比snapshot。Noop仍accepted_in_session、seq0→0、changes/history空。

Root最初外层Python断言“整个active_seconds应为0”是错误harness假设；实际自然终态为 **0.896952166**，普通Frame允许推进。Host-only测试才单独证明通知安全点加零delta，不能要求整个产品Run的普通帧时间也为0。原receipt原样保留harness correction，未为此改产品源码。该外层traceback只存在Root当turn工具输出，Q中没有额外原始traceback文件，本目录不补造。RPC原stdout/json/单次UTC与monotonic clock均收录，不回填旧时间或把命令耗时当VM active time。

## Web同源冷重开与可见输出

Root在同origin切到新dist冷reload并正式Open同项目。[冷重开](web-background-v2/web-background-cold-reopen.png)、[Escape Draft](web-background-v2/web-background-escape-draft.png)/[恢复](web-background-v2/web-background-escape-cancelled.png)、[有线关闭guard](web-background-v2/web-background-wired-mode-guard.png)/[取消](web-background-v2/web-background-mode-guard-cancelled.png)、[新会话未授权UI](web-background-v2/web-background-new-session-ungranted.png)/[授权UI](web-background-v2/web-background-new-session-granted.png)及[输出](web-background-v2/web-background-cold-reopen-run-output.png)八图已独立目视。

图中保留3节点/3连线、capture模式及消息；同节点propagate Draft取消后恢复capture；guard可见InvalidRequest/NeedsRebind但正文右侧截断。包Dialog从“允许本次执行”变“撤销执行授权”；这是UI状态序列，不冒充新的结构化权限拒绝。最终可见Run `1396215494b5`、`Web M6A: 声明业务错误已捕获`及停止行。完整Web作者Query、精确事务数、Runtime terminal JSON、模块字节身份或OS断网/空HTTP缓存都不能由截图推导。

## 完整门：1165通过、6失败、52 ignored

[原完整log](root-final/app-and-host-full-background-v2.log.txt)与[命令/源记录](root-final/app-and-host-full-background-v2.json)为exit101，**source_equal=true**，App终态1165/6/52、340.40s。它不是已过完整门；Cargo在App失败后停止，原log没有eui_winit测试binary执行行，因此不能把这个双包命令写成Host完整library也已完成。Host专项2+frame1来自独立focused原件。

六项原失败完整保留：

- `application_run_preparation_tests::host_work_alone_consumes_preparation_without_ui_frame_vm_step_or_author_write`：准备服务期间startup已执行。
- `breakpoint_binding_tests::offline_node_breakpoints_bind_before_first_effect_and_rebind_without_author_or_vm_changes`：首tick前startup不再queued。
- `breakpoint_binding_tests::shared_library_breakpoints_use_frozen_code_identity_instead_of_host_endpoint_across_restarts`：同一startup queued断言失败。
- `debug_execution_p6_tests::p6_scene_prefab_ready_host_transform_closed_and_stop_leave_author_bytes_unchanged`：实际值0而预期2。
- `debug_inspection::tests::p4_fault_history_retains_actual_source_callstack_and_values_after_task_removal`：faulted invocation未按预期退役。
- `debug_inspection::tests::p4_native_regression_save_close_reopen_preserves_main_result_wire_and_prints_30`：live.run.observe().tasks不再>0。

Root定位后台准备阶段提前startup为真实生产退化，owner另在preparation-v3修补，原六项/四测试源不改。公平性闭环和双端单例成功都不能覆盖此失败；v2不是最终可提交产品。

## 文档与工具setup

[Root docs原log](root-final/docs-background-final.log.txt)为708 Markdown通过，对应当时快照；不是本目录后加页面已由那次全局命令检查的证明。整理侧仅另跑本目录链接、位置、Mermaid结构与空白检查。

[依赖检查首次](root-final/dependencies-background-final.json)误用不存在脚本名，exit2，原错误保留；[corrected](root-final/dependencies-background-final-corrected.json)使用真实 `workspace_dependencies.py --check`、exit0。这是工具setup纠正，不当作产品缺陷或依赖升级，也不抵消上面的六项生产回归。

## 后继preparation-v3：仅定向12项已通过

Root后来释放独立 [v3冻结清单](bridge-background-v3/source-manifest.json)，SHA `d220a6e30be571937254f4b0db9fc35810ba34be55a6cd755e282e6077a24327`。相对v2只改两个生产文件（application_run、ui/application_run）及背景测试文件；没有把当前v3正文读作v2源。[独立核验](bridge-background-v3/verification.json)比较冻结v2/v3及Git原测试字节，原六项的四个测试源全部相等。

[exact v2红](bridge-background-v3/original-six-red.log.txt)0/6、20.04s；[red binary receipt](bridge-background-v3/red-binary-receipt.json)的历史SHA与v2 manifest相同，不拿当前已重编的共享binary替代。最终 [原六+Host六](bridge-background-v3/final-six-plus-host-six.log.txt)12/0/0、26.13s；两轮11项候选及新debug测试import编译错误、过严service返回值断言失败均保留。

owner [handoff](bridge-background-v3/final-handoff.txt)说明v3撤掉安装时合成的runtime提示，并以原normal_tick_started只读marker限制Running后台pump/tick/rearm；保留权限/来源检查与completion drain，含普通首tick前真实DebugStep发出的Paused Task回执。新增debug测试直接核Runtime/FIFO、无VM续体/输出/时间/作者变化，不把合法debugger投影刷新误判为后台仿真。原六项及原Host五项断言没有放宽。

这里只收v3已冻结定向12项，尚未收v3完整App/Host和新产品终态。v2的六失败、自然完成产品与审计各留原范围，M6A仍未通过、未完成或可提交。
