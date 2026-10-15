# M5 UI Save 发布回执只读交接证据

日期：2026-10-15。专项门已通过。Root 已复核五份源文件、34 项原件与规范化副本摘要，见 [整合复核](root-review.json)。原草稿 receipt、来源和初始整理检查保持各自记录时的含义；提交后的源码核验记录位于 Q 的 `ui-save-head-proof.json`。

真实 Session 故障注入先得到 **0 passed / 1 failed** 的红测试；修补后新增 handoff 组 **7/7**，相关既有回归 **11/11**，共 18 个不同用例通过。这些结果支持 UI Save 发布成功后遇到 metadata Busy 的只读交接修复，**不证明历史 full-suite UiSave 失败来自该分支，也不代表完整 App、Web 或 GUI 验收通过**。

## 身份与原始位置

[草稿 receipt](receipt.json)、[选定源码清单](source-manifest.json)、[源码范围报告](source-report.md) 和 [执行命令](commands.json) 共同描述证据边界。执行时记录的 HEAD 为 `054a5c511a0a64316e246d6e7a363bc82100b33a`，工作区有未提交修改；它只是上下文，不能当作修复已提交或 HEAD 已验证的声明。四个 owned 文件当前 SHA256 与执行 receipt 一致；第五个文件只涉及 Root 的最小 no-change hook，见源码报告。没有保留完整工作树或冻结 test-bin 的摘要。

原生成物完整路径为 [/Volumes/App/codex/cell/blueprint-function-library/m5/ui-save](/Volumes/App/codex/cell/blueprint-function-library/m5/ui-save)，原报告为 [/Volumes/App/codex/cell/blueprint-function-library/m5/ui-save-closeout.md](/Volumes/App/codex/cell/blueprint-function-library/m5/ui-save-closeout.md)。本目录保留 [原执行 receipt](original-records/receipt.json)、[原报告文本](original-records/ui-save-closeout.md.txt) 和原命令记录；原报告文本作为历史材料保留，其内部链接仍以原 Q 目录为基准，请使用本 README 导航。

复制文本仅去掉整个文件末尾的空白并保留一个换行，正文、堆栈、警告和失败断言不改。[复制清单](copy-manifest.json) 同时记录原文件绝对路径、原字节 SHA256 与规范化副本 SHA256；原 receipt 中的日志摘要对应原字节。

## 真实红证据

透明 Probe 在 UI author 绑定、编辑和保存之前固定同一真实 Session handle，读写均转发到同一权威。线程局部且作用域退出恢复的标记，仅包围 UI publication metadata 调用点。只有实际保存 receipt 的 asset 与 saved ProjectRevision 匹配时才注入一次 Busy，不制造 Applied。

[红 stdout](logs/red.stdout.txt) 记录 **0 passed / 1 failed，2.80s**。[红 stderr](logs/red.stderr.txt) 记录真实 `Applied` command `projectcmd:01a13d0e-83c6-73e0-a625-e69b16f382a4`、asset `asset:01a13d0e-83af-7ff1-bc6d-4b8cfa997c3d`、PR2 与 saved-through seq2。exact-callpoint-reads=1、injected=1；同一 Core 实际 author 已 clean，UI 仍 dirty，且没有安排 reader。断言失败为：`Applied metadata Busy must schedule a correlated readonly handoff, not leave a settled stale dirty projection`。

这是一条实际运行的受控分支证据。旧 full-suite 没有相同 asset / saved PR / callpoint 关联 trace，因此不反推其根因。

## 最终测试与原始输出

默认 memory-first features，没有额外 feature 开关。执行使用 `cargo test --locked --offline -p cell_editor --lib`，`RUST_BACKTRACE=1`、单线程，任务 TMPDIR 显式为 `/Volumes/App/codex/cell/blueprint-function-library/m5/ui-save/tmp`。全部 argv、环境与记录来源见 [commands.json](commands.json) 或 [可读命令清单](commands.txt)。

| 执行组 | 通过 / 失败 | 用时 | 原始 stdout / stderr 副本 |
| --- | --- | --- | --- |
| 最终新增 handoff 组 | 7 / 0 | 3.27s | [stdout](logs/green-handoff-final.stdout.txt) / [stderr](logs/green-handoff-final.stderr.txt) |
| Logic Save，保留 UI owner 与历史 | 1 / 0 | 10.81s | [stdout](logs/logic.stdout.txt) / [stderr](logs/logic.stderr.txt) |
| 同帧切页保存与真实重开 | 1 / 0 | 11.35s | [stdout](logs/switch-reopen.stdout.txt) / [stderr](logs/switch-reopen.stderr.txt) |
| 已派发字段写切面保留 | 1 / 0 | 10.59s | [stdout](logs/accepted-field.stdout.txt) / [stderr](logs/accepted-field.stderr.txt) |
| 当前完整 save_all_tests 模块 | 6 / 0 | 2.05s | [stdout](logs/save-all.stdout.txt) / [stderr](logs/save-all.stderr.txt) |
| scoped UI save 保留其它 dirty | 1 / 0 | 0.52s | [stdout](logs/scoped-ui.stdout.txt) / [stderr](logs/scoped-ui.stderr.txt) |
| embedded UI Blueprint scoped save | 1 / 0 | 0.67s | [stdout](logs/scoped-embedded.stdout.txt) / [stderr](logs/scoped-embedded.stderr.txt) |

新增 7 项分别覆盖：真实 Applied 后 Busy 转绿；9 次 Busy 后读取预算耗尽且不重放 Save；Permission 非 Busy 失败；新 author 编辑保持 dirty；外国 owner 不接旧 receipt；Validated/no-change 只校正 UI 投影；真实失败 Command 不被当成成功 handoff。最终组没有 ignored，另有 1190 filtered；11 个相关回归来自三个独立 titlebar 用例、当前 save-all 模块六项、两个 scoped save 用例，不能解释为完整 App 套件。

## 必须保留的 fixture 失败记录

1. 首次编译的 fixture 缺少 `AssetId` 类型注解，报 E0282；只补了测试类型注解。[原 stderr](logs/red-compile-first.stderr.txt) 与 [原命令记录](original-records/red-command.json) 保留。该命令记录的时间与 exit101 属于这次编译失败，**不属于后来的运行时红测试**；这次未单独保留 stdout，不补造空文件。
2. [首轮 6/1 stdout](logs/green-handoff-first.stdout.txt) / [stderr](logs/green-handoff-first.stderr.txt) 与 [第二轮 6/1 stdout](logs/green-handoff.stdout.txt) / [stderr](logs/green-handoff.stderr.txt) 保留了负例 `result.is_err()` 断言失败，分别用时 10.10s 与 9.65s。负例先使用 INITIAL，再改为不匹配的未来 revision，仍误假设失败必须为 `Result::Err`。正式 API 可返回 `Ok(receipt)`，其中 Command 状态已失败；**Ok 不等于 Applied，也不能据此宣称 INITIAL 被正常接受**。最终仅修 fixture 依据真实 Command 状态判断，不为该误判修改生产。
3. [准备期红源码记录](original-records/red-source.json) 和三份 [ui_author](source/red-ui_author.rs.txt)、[metadata helper](source/red-production_authoring.rs.txt)、[测试](source/red-ui_publication_handoff_tests.rs.txt) 快照早于首次类型注解修正。它们证明准备阶段的生产行为未修补，不能冒充运行时红 fixture 的精确完整字节快照。

红运行与 handoff 三轮的 argv / 显式环境从实际执行命令转录；当时未为这些重试单独写带时间戳的 JSON，不补造时间。相关 11 项有 [原始 argv / 时间 / exit 记录](original-records/related-commands.json)。

## 解释与限制

修补保留原 Applied，只在同来源证明下更新 UI metadata；Busy / source proof 改变交给已有有界 immutable reader。成功读到新 author 时保留新 dirty；权限拒绝、读取耗尽、来源退役和外国 owner 不猜 clean、不重放 Save、不逐帧重启读取。Root 的 no-change hook 不推进 saved prefix 或历史。Logic Save 测试额外证明正式 publication lane 已接纳，原 owner、dirty、Logic surface、Undo/Redo 断言保留，toolbar handled bool 没有被当成保存成功证明。

[草稿静态校验记录](draft-validation.json) 记录本次整理检查。先前 owned Rust fmt 与 diff 检查通过；此草稿另做目录内链接、JSON、复制摘要、日志末尾规范和 diff 空白检查，不运行会调用 Cargo 的完整 check_docs。完整 App、Web/wasm、实际 Native 窗口、专门的焦点/Draft 故障视觉验收仍未由本证据完成。编译日志中的 unused helper 与 Apple linker `__eh_frame` 警告保留，未借本任务扩大修补范围。
