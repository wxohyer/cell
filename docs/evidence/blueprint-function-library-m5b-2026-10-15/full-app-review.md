# M5 完整 App 六轮记录与测试修正

这里保留实际执行的六份完整日志，任何失败原件都不改写成通过。最新constructor修复后第二次为1159/0/50、367.14s、exit0；其源前置HEAD为 `9dbdc9d584386bd74830e20d977b963b2058289a`，完整编译快照与Root20项M5源码清单分开保存。第四轮记录的 source-before HEAD 为 `412f7b08f1abd91cad6a8c14e251174b75a563e4`，共享工作区仍有改动；源码前置 SHA、命令、开始时间和终态 exit code 分别保留，不能把它改写为当前 HEAD 全树已验证。默认 memory-first-authoring；Rust 默认并行度，未设置 test-threads。每份原始日志还含执行前的一项 focused 结果，以下仅取末尾完整套件统计，不相加为 full 数量。

| 轮次 | 完整结果 | 用时 | 原始输出、源码、exit |
| --- | --- | --- | --- |
| 第一次 | 1155 passed / 2 failed / 50 ignored | 330.70s | [log](full-app/default-final-first.log.txt)、[source/command](full-app/default-final-first-source-before.json)；本轮未提供单独 result JSON，原 log 记录失败终态 |
| 第二次 | 1156 passed / 1 failed / 50 ignored | 386.15s | [log](full-app/default-final-second.log.txt)、[source/command](full-app/default-final-second-source-before.json)、[exit101](full-app/default-final-second-result.json) |
| 第三次 | 1156 passed / 1 failed / 50 ignored | 365.10s | [log](full-app/default-final-third.log.txt)、[source/command](full-app/default-final-third-source-before.json)、[exit101](full-app/default-final-third-result.json) |
| 第四次 | **1157 passed / 0 failed / 50 ignored** | **422.60s** | [log](full-app/default-final-fourth.log.txt)、[source/command](full-app/default-final-fourth-source-before.json)、[exit0](full-app/default-final-fourth-result.json) |

| constructor修复后第一次 | 1158 passed / 1 failed / 50 ignored | 352.88s | [log](full-app/constructor-final.log.txt)、[source/command](full-app/constructor-final-source-before.json)、[exit101](full-app/constructor-final-result.json) |
| constructor修复后第二次 | **1159 passed / 0 failed / 50 ignored** | **367.14s** | [log](full-app/constructor-final-second.log.txt)、[source/command](full-app/constructor-final-second-source-before.json)、[exit0](full-app/constructor-final-second-result.json) |

## 第一次失败的两项测试

macOS native menu 断言原预期25，实际27。正式 FILE_COMMANDS 增加 Native/Web 导出两项，macOS只过滤 ImportProject，因此保留精确27断言，并新增两项各一次、稳定ID/完整标题、顺序、禁用状态和无快捷键断言，没有动态派生期望数来掩盖变化。只改测试，focused 1/1：[调查原文](focused-fixes/menu-test/investigation.md.txt)、[receipt](focused-fixes/menu-test/receipt.json)、[原日志](focused-fixes/menu-test/focused-first.log.txt)。

Inspector Applied 测试原失败在帧后 `has_pending_operation()`，尚未进入最终结果断言。源码流程允许同帧 poll 消费已完成的真实 writer，pending=false 不能证明遗漏 Applied。只在原测试加入已有真实 writer barrier，使确认后仍 pending、清 selection 并卸载旧 row、正文/历史/cursor尚未改变的时序可验证；释放后断言真实一次编辑与 row仍退役。原断言保留并加强，不改生产。focused 1/1：[调查](focused-fixes/inspector-test/investigation.md.txt)、[receipt](focused-fixes/inspector-test/receipt.json)、[原日志](focused-fixes/inspector-test/focused-first.log.txt)。这一来源支持时序竞争解释，不冒称已从原 full trace 恢复确切调度。

## 第二次失败

`application_control_close_and_reopen_same_project_invalidates_the_old_run` 在 close_project 成功断言失败，尚未进入旧 Run 退休断言。原日志缺少 pending lane 细节。仅使 setup 在开始运行前经过正式 save_project + settle，原严格 close、generation/旧 Run失效断言全部保留，并补 outcome/pending/publication 诊断；不循环重试 close、不把 Busy 当成功、不改生产。focused 1/1：[调查](focused-fixes/close-reopen-test/read-only-investigation.md.txt)、[receipt](focused-fixes/close-reopen-test/receipt-final.json)、[原日志](focused-fixes/close-reopen-test/focused-first.log.txt)。自动保存干扰是源码支持的 fixture 时序解释，不反推成原始完整故障已确定归因。

## 第三次失败

`isolated_blueprint_property_preserves_unrelated_ui_author_view_on_tab_return` 失败在 Undo outcomes 检查，尚未进入 UI 标签返回保留断言。原日志未输出实际 outcomes，确切错误无法恢复。仅加诊断的首次 focused 已通过，原错误未复现；最终明确作者交互观测窗口，使该 Accepted-only 编辑/Undo 测试不被独立 autosave publication 干扰。PR、cursor、history、正文、UI generation、真实读取次数和后续可编辑原断言都保留，增加完整 Undo诊断，不改生产。focused最终1/1：[调查](focused-fixes/tab-return-test/investigation.md.txt)、[receipt](focused-fixes/tab-return-test/receipt.json)、[诊断首次](focused-fixes/tab-return-test/focused-diagnostic-first.log.txt)、[最终日志](focused-fixes/tab-return-test/focused-final.log.txt)。

第四次实际全量通过是这些测试修正组合后的门禁结果，前三轮仍是失败历史。它没有执行50项ignored，也不代替 GUI、Web或完整离线发行。全部复制前后摘要见 [manifest](final-full-app-copy-manifest.json)。

## constructor修复后的再次完整门

UI constructor约63KiB被16KiB摘要拦截的问题由另owner修复，其测试及D4F实际GUI不由本报告接管。
首次随后full的唯一失败是 `recipe_worker_pending_baseline32_queries_zero_then_fresh_ready_actual_input`：
真实gate释放后等待数据15秒，error=None；前面的32次PendingBusy与zero foreground queries已通过。
原日志缺少input/data/live baseline信息，无法确定当次是worker未完成还是fresh baseline失效。

[recipe-worker原调查](focused-fixes/recipe-worker-test/investigation.md.txt)、[receipt](focused-fixes/recipe-worker-test/receipt.json)
和[focused原日志](focused-fixes/recipe-worker-test/focused-first.log.txt)完整保留。源码支持独立autosave可推进
未发布setup、使固定baseline过期；这不是确定性复现的原错误结论。唯一测试修正是在req/baseline/Gate
之前调用既有真实 `publish_fixture`（正式save_project、drain、重新读取author），并补超时诊断。
不改生产、不fake Ready、不重试candidate、不扩大15秒，所有32次zero/真实transport/鲜活输入/generation19、
Draft和曝光-2、完成后authority非零断言都保留。focused1/1，1.18s。

该测试源SHA从 `e0e1b8d582132308df221fa0aab9fb573870f969157b402f3b75d50c5492692f` 变为
`a5aeba443b27f683cbef04eb81fa81f24394765988b8e9e426162482efc9da6e`，前后及未变生产源摘要在原receipt内。
随后最新完整App **1159 passed / 0 failed / 50 ignored，367.14s，exit0**。此前1157/0/50仍是原快照通过，
不再作为最新全量结果。Root后续wasm all-targets已收exit0，12.73s；M4整体结论仍由Root另行确认。

[最终M5源码20项](source-final-sha256.json)只刷新Root已有路径；[原Root清单](original-records/root-source-final-before-constructor-refresh.json)
保留。UI constructor生产修补不混入这份M5清单，其在full实际编译中的原始字节身份由constructor source-before记录。

## 后继 wasm all-targets 终态

Root session2167收集到constructor第二次full App exit0后，wasm all-targets同样exit0。
[constructor-wasm原始完整日志](app-wasm-constructor-final.txt)实际Finished dev 12.73s，警告全部保留。
本次没有单独提供wasm机器result JSON或exact argv记录，receipt如实标明exit0由Root收集的来源，
不伪造命令或时间。它是编译门，不代替GUI或guest运行。

[当前21项M5清单](source-final-current.json)明确增加recipe-worker测试；此前20项Root清单保留。
它们都只是选定源码范围，不是全部源码或全构建输入。NativeMissingSourceQA formal Commands准备的
missing/restore链仍在进行，不从开始准备推断最终缺失/恢复验收完成。
