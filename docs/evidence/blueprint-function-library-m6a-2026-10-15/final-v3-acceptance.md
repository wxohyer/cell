# M6A 最终验收：通过，待记录实际Git提交

2026-10-15，Root在最终Web v3原件到齐后明确确认**M6A本版通过、验收完成、commit_ready=true**。`phase_commit` 暂为null，以后续实际Git记录为准；本整理没有提交、补造SHA或操作产品UI。Whole M6仍未完成，M6B–E未实施；Bridge Inspector新增能力仅有Q中的只读方案，不在M6A实施清单。

## 最终自动门与构建

| 最终v3门 | 实际结果 | 原件 |
| --- | --- | --- |
| App完整library | **1172 passed / 0 failed / 52 ignored**，353.27s | [完整log](root-final/app-and-host-full-background-v3.log.txt) |
| Host完整library | **50 passed / 0 failed / 5 ignored**，6.72s | 同一完整log中的eui_winit终态 |
| 完整过程 | exit0、376.327s、watched source_equal=true | [命令/前后源](root-final/app-and-host-full-background-v3.json)；原子子进程1pass不额外累计 |
| Native最终产品 | exit0、16.99s、source_equal=true | [log](root-final/native-bundle-background-v3.log.txt)、[record](root-final/native-bundle-background-v3.json) |
| Web最终产品 | exit0、74.50s、source_equal=true | [log](root-final/web-bundle-background-v3.log.txt)、[record](root-final/web-bundle-background-v3.json) |
| App wasm all-targets check | exit0、source_equal=true | [log](root-final/app-wasm-all-targets-background-v3.log.txt)、[record](root-final/app-wasm-all-targets-background-v3.json) |
| 最终fmt | exit0、source_equal=true | [log](root-final/fmt-background-v3.log.txt)、[record](root-final/fmt-background-v3.json) |

52个App和5个Host ignored保留，不称它们已执行；编译不代替运行。本阶段其它Definition/Compiler/Core/Runtime/作者/Frontend/App三profile专项按其各自冻结时点列于README，不与上述完整门子集重复相加。

## Native实际产品、AX交互与作者权威

[实际Runtime/作者receipt](native-background-final-v3/native-background-v3-runtime-and-author-receipt.json)对应新实例 `9d3a9689-7a76-4ec3-a867-ac5c603c1258`，Run `bprun:01a13f21-4a77-7a80-975b-c87e3e29c29c`。原始[observe](native-background-final-v3/native-background-v3-capture-observe-first-wait.json)为自然completed、tasks0/waiting0/fault0、diagnostics空、active_seconds0.79719951；Stop发生在自然完成之后。普通帧允许推进时钟，未再要求整个产品Run为0时间。

冷重开、自然完成及Stop后的整个作者result与原PR15/doc9基线全等。[最终UI receipt](native-background-final-v3/native-bg3-final-ui-receipt.json)及原Query还证明：AX选择造成Draft、guard拒绝确认后、取消后，整个作者result仍等于baseline，连线未静默删除。Noop正式apply的完整实机证明另由前期v2同源逻辑的seq0→0/changes空/history0原件提供，不冒称本UIpass又做了一次合法成功切换。

六张图已独立目视：[baseline](native-background-final-v3/native-bg3-final-inspector-baseline.png)、[Draft](native-background-final-v3/native-bg3-final-mode-draft.png)、[Escape恢复](native-background-final-v3/native-bg3-final-escape-cancelled.png)、[AX确认guard](native-background-final-v3/native-bg3-final-ax-confirm-guard.png)、[AX取消恢复](native-background-final-v3/native-bg3-final-ax-cancelled.png)、[最终输出](native-background-final-v3/native-bg3-final-output.png)。同一选中节点与原行恢复capture、确认/取消按钮禁用；guard返回NeedsRebind。

长错误视觉截断，[AX原文](native-background-final-v3/native-bg3-final-ax-confirm-guard.ax.txt)保留完整 `InvalidRequest: NeedsRebind: disconnect failed/error output wires before disabling business error capture`。Escape/AX取消diff中的原控件ID96/97/98保持；baseline AX只写“无变化”，不是完整baseline tree，output AX只列4行而未枚举正文，不能由这两份文本假造完整内容。

输出PNG可见 `Native M6A: 声明业务错误已捕获` 及Run suffix `c87e3e29c29c`。同时有一条Audio Xrun设备warning；它与结构化library Runtime diagnostics=[]、fault0分列，未隐去，也未混成库执行故障。本次最终确认是**有线关闭被正式guard拒绝**；先前Native合法确认/UndoRedo、作者最终27与Frontend最终8Native/8Chrome的Activated回归是独立证据，不把guard拒绝伪写成新的合法成功提交。

## Web最终v3

Root对同origin新v3页冷重开并正式Open同项目。[冷重开](web-background-final-v3/web-bg3-final-cold-reopen.png)、[新会话未授权UI](web-background-final-v3/web-bg3-final-new-session-ungranted.png)、[授权后UI](web-background-final-v3/web-bg3-final-new-session-granted.png)、[最终输出](web-background-final-v3/web-bg3-final-cold-reopen-run-output.png)四图已独立目视。保留3节点/3线、capture和正确消息；包Dialog从允许执行变撤销授权；输出可见Run `d792d4254d26`、Owner `a52d0ea36d32/1`、正确Web caption及显式Stop。

这组图不证明Web自然terminal或完整作者Query，也不证明OS断网、空HTTP缓存或模块逐字节身份。Web Escape/guard/cancel与Native最终AX及EUI回归分别保留原件和范围；没有跨版本改名或据单端图推断其它端。

## 90项最终源冻结与提交边界

Root [最终全源清单](source-final-m6a.json)SHA `06a2b830ce0887c9fe0b38754d75cf259165122f353f80f1bee93a842880c2aa`，基线HEAD `784f2da83e0f7ed6e845f8b82021f088ea1ff118`，覆盖全部变更production/test/XML/JS/fixture及format registry、Cargo/toolchain。整理已[实算90项全相符](source-final-m6a-verification.json)，因此 `whole_current_source_frozen:true`，含义是该基线树加这90项工作树覆盖；Markdown/evidence仍可整理，不宣称当前HEAD本身已是测试提交或整个M6完成。

phase_commit保持null。Root已报告Project lease test-only与Project Noop两个支持提交实际完成，M6A主切片待本证据收尾；最终数量/顺序/SHA均以Git实际记录为准，本收据不预填主切片SHA。所有原失败、未通过候选、误判与后继更正原件保留；M5的1159不是本阶段最终门，M6A早1166与v2的1165也不得与本页1172/50混写。
