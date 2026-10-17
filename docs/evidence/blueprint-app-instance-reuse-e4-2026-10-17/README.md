# M6E4 App 同步实例复用

2026-10-17：在D5正式提交e562ff4c后接入13个App Rust/Python文件，以及批准的平台策略1file、共享UI3file。
默认Fresh，显式qualified-one-slot按完整身份保留一个有主实例。当前Native2ms/Web4ms跨builtin和同步Function
共享advance，8192/poll256/epoch/首次实际工作一次锚定保持，不按call续期。平台政策调整不是性能优化，无ABI/作品迁移。
[App用法](../../../app/cell_editor/docs/sync-instance-reuse.md)、[阶段进展](../../development/blueprint-function-library-progress.md)与
[M6本轮范围](../../development/blueprint-function-library-m6-plan.md)分列当前结果和历史。最终v2双端UI小收据已齐，详见文末。

## 来源与自动门

| 来源 | 范围 | 原件 |
| --- | --- | --- |
| Native274 / source8b7c2f32 | 原同binary7/0：options1、factory2、formal4；不改挂新产品 | [产品](native-r03/product-receipt.json)、[options](native-r03/E4-options1.log.gz)、[factory](native-r03/E4-factory2.log.gz)、[formal](native-r03/E4-formal4.log.gz) |
| Native r06 10c20c9d / sourced2b50953 | 新正式组件1/0，完整12rows IEEE/累计账本；Freshcreated6、qualifiedcreated1/reused5只引此组件 | [产品](native-r06/product-handoff.json)、[组件1](native-r06/component1-app-native.json) |
| Native r11 v2 2bad0033 | UI与平台政策产品80.10s/签名0，EXEd58f3e23…01c6e1，原helper8f65保持原行为范围 | [产品](native-r11/product-handoff.json)、[App重编136.85s](ui/App-no-run-selected.json) |
| Web r11 v1 3a9c47e9 | Web4ms两模式/保存冷开必要实际来源，moduleff2b22abe5e1774c | [产品](web-r11-v1/product-receipt.json)、[交付](web-r11-v1/http-delivery.json) |
| Web r11 v2 c46aba50 | 后继UI初始化/稳定性产品，Trunk84.97s/0，module4f65ded1d99c205，SHA22018654…b982e、101514102B | [产品](web-r11-v2/product-receipt.json)、[HTTP14](web-r11-v2/http14.json)、[真实重编](web-r11-v2/actual-recompile.json) |

本次Main接入未重跑Cargo、后端全套或成本。旧7与新组件1分源，不伪合新Main同binary8门；
GUI七0不提供内部created/reused计数或release性能收益。
[17路径小scope](source-correspondence.json)：Main对Native2bad/Webc46各16全文件同字节，唯一差异分别为
cfgwasm失败诊断和cfgtest最终causal fixture。生产Workbenchbffe/chrome23227/policy2ac相同；
不称全workspace/新Main二进制等价，不因test-only补充重开产品。

## 共享UI与平台策略回归

旧Activity为Project、无作者页时，任意Bubble会把独立Output切回Project。修复缓存activity(key,target,visible)，
只同步选择变化；记忆前先传播未处理key/target，保初始化、visibility夹入、真实Project重选/toggle和独立Tab。
这是共享view-state，无作者/格式/依赖变化，不是Bridge扩展。

[最终immutable共享门](ui/shared-actual-final-receipt.json)记录原UI8/0（27be9044）及最终直接Bubble因果补充；
[引用更正](ui/reference-finalization.json)使原pending-policy动态ownerfile旧hash仅保原时点历史。
原3387/3389红是fixture初始Project断言，不是Move/重选因果红。修正fixture显式选Project后，
[旧生产3411真实背景Move/Bubble](ui/cause-red-r02.log.gz)为0/1，
[同测试v2真重编后](ui/cause-green.log.gz)1/0，明确Compiling eui_components9.23s/source_equal；
[红小字段](ui/cause-red-r02-selected.json)、[绿小字段](ui/cause-green-selected.json)保原argv/来源。
原0.66s恢复源码复测命中过旧artifact，mtime错误原metadata留外部，不列修后通过；后继1与UI8不叠为9个独立用例。
Documents是交互sentinel，不冒充ProjectBrowser领域目录。

[双策略门](policy/App-policy1.log.gz)在2bad0033实际1/0/source_equal，确定性驱动2/4ms、同epoch不续期、
8192/poll256耗尽；[原小字段](policy/App-policy1-selected.json)。它是共享App私有策略回归，不是额外Web UI测试。
原VM meter与post-finish check_gate仍权威，Web追加失败detail不能绕门；Native原门保持。

## 正式作者与当前QA

Button、ui.activate、新const0 Function、Print和两连线通过Project Command保存，P8/D17、dirty=false、savedseq7；
[原Save](authoring/formal-save-complete.json)。Print曾以非法print_string枚举确定失败，
[原Failed](authoring/original-print-prepare-failed.json)保留；公开schema和正式registry确认blueprint.output.print_string后，
[新operation续接](authoring/print-enum-continuation.json)沿前四步缓存，不重建成功节点。

37仅[最初无Button正式导出](qa/original-no-button-37-manifest.json)。当前保存Web源61文件，NativeR6对比快照63只多
session.lock/heartbeat，排两个非作者lease后61/61全hash等；SavedHeadg8/commit01a148e4-6b5f-7441-99e0-b51bf49f1336、
P8/D17clean、UI769f4861…77ad03。[当前源更正](qa/current-button-source-61.json)没有删除history、改QA或重导出。
旧mount override3保留，但get_variable(default0)连接优先；新activate有独立entry/call0/Print，
[图与预期更正](corrections/mount-precedence-correction.json)列原四节点/三连线及新路径。当前预期七0。

## Native 实际与原失败

[Native r06最终](native-r06/native-receipt.json)：Fresh与显式qualified分别同Run六独立真实Button，首mount0+六Button0，
正常Stop/Quit；qualified同Instance/0fault/fullquery等保存P8/D17。
[Fresh图](native-r06/fresh-corrected-six-events.png)、[Qualified图](native-r06/qualified-six-events.png)及
[七0上部](native-r06/qualified-seven-zero-top.png)保原可见范围。
cold PID65507发现延迟后不重启，正式Open/精确grant后mount0+Button一次0/Stop，前后fullquery等保存基线；
[冷开图](native-r06/cold-mount-button-zero.png)。约43s发现延迟和live-process sample不当crash/永久死锁；Audio Xrun另列警告。

原Native误用36,51逻辑假设六miss，仅mount0；[原partial](native-r06/fresh-partial-receipt.json)及
[原图](native-r06/fresh-six-clicks-actual-console.png)保持，按运行截图像素72,103后六事件才被接受。
[遗漏grant的terminalFailed](native-r06/omitted-grant-start-failed.json)未重放，正式grant后用新Run；
[原interaction_blocked观察](native-r03/initial-input-observation.json)不是缺失Activate的证明，后继真实输入已闭合。
Native r11v2最终UI-only见下文，不替代或重复r06后端矩阵。

## Web 原2ms与新4ms实际

[原r10 partial](web-r10/partial-receipt.json)：两Fresh Run908b9da8d0ae/90f295c05d1b各六真实Button、六条0和一系统Deadline，
失败分别在第六/第一Button，instance2755/2500us超过旧2ms。保[图](web-r10/fresh-original-and-control.png)及
[原文](web-r10/fresh-original-and-control-raw.txt)；原Qualified669e6ca62874七0/Stop，
[图](web-r10/qualified-seven-zero.png)、[原文](web-r10/qualified-raw.txt)保持。旧Output需打开原NewUI作者页才稳定复制；
stale D5 clipboard只保外部，不能当E4证据。

[Webr11v1最终原收据](web-r11-v1/final-receipt.json)：新Web4ms首Freshf5702541d496/Owner9ba199f94be8和
首qualified0c061711bbf9/Owner0c2b7dec03f7各七0/Stop、六真实Button，无active作者页且旧Project上下文中Output
真实选择/Copy稳定。[Fresh图](web-r11-v1/fresh-output-stable-selected.png)、[Qualified图](web-r11-v1/qualified-output-stable-selected.png)。
Save/正常reload/Open/精确regrant后首cold374740759d78两0/Stop，Button层级保留；
[冷开图](web-r11-v1/cold-mount-button-zero.png)、[原文](web-r11-v1/cold-mount-button-raw.txt)。精确04b6包撤权后准备拒绝，
[图](web-r11-v1/revoke-denied.png)、[原文](web-r11-v1/cold-revoke-raw.txt)保留。

Webv2唯一mount4a4db8603f6c输出0/Stop，正常Open61文件保存作品/精确grant、无active作者页，
真实Move/press1/release0/SelectAllCopy仍Output；[图](web-r11-v2/noauthor-output-stable-copy0.png)和
[原文](web-r11-v2/mount0-stable-copy-raw.txt)仅补UI初始化/稳定性，不重标或重复v1两模式。
Web没有完整机器query/history/cursor/BehaviorInstance ID，只报告同可见Run/Owner与实际事件，不借Native补填。

D4/D5已提交的2ms结果、原冷首系统Timeout不改写；新的Web4ms是明确平台政策，不是call续期或性能优化。
仍不保证零超时、任意机器冷可用、硬实时或完整sandbox。只复制必要原件，大query/journal/sample/QA/binary和完整source-map
留外部；旧失败不因后继成功覆盖，静态收口及最终白名单另由本阶段manifest/交接清单记录。

## 最终v2双端UI收口

[双端原收据](ui/final-dual-platform-actual.json)记录唯一必要UI流程。Native d58f产品正常无项目启动PID85776，
正式Open独立61文件保存Button副本、精确grant；唯一Run01a149f7-3fdf-7623-baff-4356e406af99、Ownerbe1c96032e6d/1，
mount0/Stop；无active作者页、Activity原Project，View→Output后真实LogViewclick/SelectAll/Copy仍Output。
[顶部可见0图](native-r11/noauthor-output-stable-selected0.png)和[实际OS clipboard原文](native-r11/mount0-output-raw.txt)
一致。9条为start+mount0+6AudioXrun INFO+Stop，不写无诊断；该INFO不是Function fault。
实际用完整保存61副本，不冒充产品handoff的37文件初始无Button QA；没有重做六事件/后端矩阵。

Webv2 c46/module4f65唯一4a4db8603f6c、Owner1173c0a150cf/1，Open同保存61项目/精确grant，mount0/Stop，
无作者页Output真实MouseMove/press/release/SelectAllCopy持续稳定，前述图与原文匹配。v1两模式后端/保存冷开仍留3a9来源。

旧65507 Quit的CUA调用超时保持unknown，未重发/kill/删lock，先前保存/停止/cold成功范围仍独立；
新进程正常启动不构成旧退出因果或crash结论。原browser clipboard不能评估Native OS clipboard，
本次正式Copy后只采匹配本Run的OS原文。Root2s启动sample仅外部只读诊断，不列必要证据或新增门。

含尾空格/末尾空行的原始日志以无损gzip收录，解压与原字节相同；未修剪失败原文。新增文本初检因此报红的原诊断保static压缩原件，修复仅涉及证据表示与链接，源码格式已通过且未修改。
