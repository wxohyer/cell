# Cell Editor CLI C6 原运行控制与无窗口作者试跑记录

## 隔离与当前状态

2026-10-20，本阶段最初在 `/Volumes/App/codex/Cell-editor-cli/c6-prep/source` 隔离实施。该副本git HEAD为私有
`c2283b2893940e9b89bb150082d94d0d22845b78`；父 C5c implementation snapshot
`e807a60dd36f6e1aa4086ad3ddfdb50b54cc73da` 的20条路径已由 Root 按
`c6-prep/c5c-parent-corrections.json` 带入，含913cab registry/依赖理由；父 C5b corrections
也按其清单/owner merge 保留。这些都是隔离来源，**不是阶段验收提交**。最终只整合
本阶段 delta，不能倒退后续父阶段修复或把私有 snapshot 链发布成完成阶段。

**C6本轮macOS限定运行控制、作者试跑与有界机器观察范围已验收完成。** CLI default121/
runtime132、定向Editor/工厂、七项helper与共享wasm均有原窗口；channel候选四profile/
Trial/UI pause/Debug、source-conflict候选sameRun stale和旧GUI、父Busy新候选Logic smoke
分别保留。最终7d3诊断候选的真实VM exact1/0/0、新GUI同Run物理click/Pause/Resume/Stop、
formal author query/status与20项目文件纯度、原Popen退出0已核，见末节。旧候选结果不回填为
新binary重跑，Native CancelStart未观察sequence/未发送、实际取消kill未证等限制保留。
代码与本轮验收记录按同一C6独立阶段提交交付，实际身份见Git。不借C5b197、C5c图片或
C7纯编排冒充C6执行；C7发行/安装阶段仍单列。
Root已在正式worktree提交C4c `f75fe4baf4734e23ed059bc7c8683f1b26e5ac1b` 与C5a
`e3556a20f8b435a62961a9ff79493e2da8188ff2`，C5b实际提交为
`f45a2ad9a709f039796dfc470c0fb77eda9075ac`，C5c实际提交为
`858c093d2ea9c25ac9e6691657e805bd7b60f04a`。本次仅在该父基线上整合C6 delta，
不把前序作者/发布/图像验收或旧App的built状态当作C6 GUI/runtime通过。
本轮生成物、请求/回执、fixture、日志与候选位于 `/Volumes/App/codex/Cell-editor-cli/c6-prep/`。

已读 [计划§8](cell-editor-cli-plan.md#8-c6无窗口运行和调试)与三个 source handoff：
`author-run-factory-handoff.json`、`native-helper-drain-handoff.json`、
`headless-runtime-initial-freeze.json`。它们只证明接口/所有权与源码初冻，不证明行为已验证。
[输入、Command与作品权威契约](../architecture/editor-interaction-command-contract.md)继续适用。

## 共享作者到 Player 准备工厂

实际新 `author_run_service` 统一 GUI 与无Widget Host 的产品装配：

| 入口 | 实际职责与限制 |
| --- | --- |
| `AuthorRunEntry` | Main、Asset、UiTest、GraphTrial(原中立 TrialSelection)，不是 GUI Widget context |
| `AuthorRunRequest` | 原 project/revision/author_cursor/policy/entry/limits；过期来源拒绝，不替换 cursor 或 Saved 根 |
| `prepare_source` | 原 run_input/freezer/compiler/builtin；原显式 FunctionExecutionGrant、函数包准备、Scene cache；只完成来源/CPU阶段 |
| `runtime_registry` | 同一真实 EUI declarative factories，保留原 builtin/slots 合同；不初始化 UiScene/GPU/audio |
| `prepare_player` | 唯一 `player_input::prepare` 完整 UI/Scene/behavior/constructor 来源校验；不以 metadata-only 代替 |

GUI 的原准备 closure 薄委托此工厂，camera/view context仍在GUI。RuntimeUiHost 构造时
调用同 `prepare_player`，原安全点的Session/generation/当前授权与安装检查保留。
PreparedRunInput 的 trial_graph 使用已有中立 TrialSelection，GUI原 context只转换自己的
真实 project/asset/graph/PR/document_revision，不能为CLI合成Widget选择或从selected倒造GUI状态。
工厂不创建Command、作者正文/history/save、执行批准、VM、driver、loader或第二registry。

## feature、默认惰性与时钟

Editor 可选 `headless-runtime` 明确包含 memory-first-authoring，默认作者feature保持；
CLI可选 `runtime=[cell_editor/headless-runtime]`，default仍空。不新增crate依赖，C5c已有
optional Storage边仍只为Recipe CancellationToken，本阶段不借它建立存储或运行权威。
关闭feature的合法命名runtime调用Unsupported5，在读body/Provider前拒绝；raw/batch也受
同一closed facade gate，不以raw字段绕过。`--project`独立只读调用不能启动Run。

HeadlessHost 原固定Session在实际runtime控制时惰性创建 HeadlessRuntime；普通作者查询/
编辑不初始化RunUi、GPU或audio。原 ApplicationRun/Player drive_frame唯一推进：
service/observe/poll为Duration::ZERO且非normal/presentation turn；CLIserve使用独立
16,666,667ns固定schedule，每到期最多一个normal turn，不按RPC数推进，不做墙钟catch-up
burst。观察的零时间service可消费原完成/ready VM续接与输出，不铸normal模拟时间；
暂停/停止/调试仍沿原driver与许可顺序，不能把“时间不前进”扩写成完全没有VM续接。

## CLI 与原 lease 合同

命名入口要求显式已有 `--instance` 或 `--session`，不从默认发现猜目标，不本地新建Run。

| 命令 | 正式输入与来源 |
| --- | --- |
| `run start` / `run test-ui` | body为原RuntimeIntent字段但省intent/method；保expected_revision，test-ui保asset |
| `run observe` | 显式run字段，允许null；不会靠省略猜另一个Run |
| `run pause/resume/stop` | 原 exact run lease；作者cursor变化不能仅因此禁止Stop |
| `run cancel-start` | 原preparation sequence，取消原token后继续消费原完成，不drop/restart |
| `runtime ui` | `{intent:<原UI/interface/revoke RuntimeIntent>}`，保owner/object/input/region/grant世代与当前动作许可 |
| `runtime debug` | `{control:<原DebugIntent>}`，保run/task/pause/core/host/source/readback lease与原预算/脱敏 |
| `function-package execution grant/revoke` | 原验证字段，省action/method；沿正式包来源/digest/当前权限 proof，不因import或静态catalog自动approve |
| `run graph-trial` | 仅显式`--session`；`{expected_context,selection}`，唯一单层Checked特殊入口 |

**普通 Runtime/Debug/UI/FunctionPackageExecution 使用原 plain Request，不接受
expected_context/Checked。** 它们的run/owner/object/grant/debug lease不能被作者revision
替换。start保explicit PR，现Run仍按当前冻结闭包权限检查；作者改变可将source标stale，
不把旧作者context当Stop资格。运行从未Save/discard或写作者history；变化只作用原运行模型。

唯一 graph-trial 的selection为 exact7 typed字段：project、asset、project_revision、
document_revision、definition、graph、selected；selected必须出现且可null。Native手写
map-only Visitor拒重复/未知/缺失/sequence，不经Value去重。原Request Checked绑定完整
AuthorContext，GUI/非feature/非HeadlessSession早拒且GUI/MCP不advertise。内部
RuntimeIntent::HeadlessGraphTrial 仅用于已验证转换并 skip_deserializing，raw Runtime不能
解码这个内部路径。没有复制选择/编译/图求值协议或开放任意ViewIntent/MCP。

named producer `decode_runtime_input` 只json!封装后调原decode_request_value/严格typed
roundtrip；raw/materialized batch用同feature-gated闭集，保原operation get/wait/ack、
Pending/Unknown和不重放规则。`--timeout-ms`是客户端响应等待，不是取消Run或时间步。

## 实际装配 profile、结果与不支持项

HeadlessRuntime当前capability明确logic、ui_model、scene_model、graph_trial、显式批准的
external functions；gpu_presentation=false、physical_audio=false。原Player可持UI/Scene
模型及中立runtime tree，不代表物理输入、offscreen renderer、声音、所有平台/私有debug
功能已装配。未在shared允许门中的privateDebug投影明确Unsupported，不复制debugger。

UI观察/动作走原RuntimeUiHost，敏感value为null、privateWidgetIDs不可得，隐藏/禁用/
Paused/Stopped/过期观察或错误owner/object拒绝。调试使用原Runtime debugger、DebugLease、
readback授权和debug_output脱敏，不从human stdout解析私有状态。公开function interfaces/
显式revoke也沿原run/grant许可，不回写作者权限。

机器fault保原driver stage、tick_attempted和完整partial_tick的steps/dispatched_events/
completed/yielded/faults；不是generic error就吞掉已发生的一部分tick。输出诊断队列最多
256项/256KiB、单项64KiB，舍弃明确累加output_dropped；该展示缓冲不是作者/执行回执
历史。每项保原message/asset和原channel固定值screen/console，原两种效果及顺序都保留，
不按相同文本去重；接纳新start后才清原累计队列/dropped，拒绝start不清。重复observe
返回累计snapshot不代表新delivery，后续service不重新追加已drain输出。原reply16MiB等
预算保持，实际有界encoder决定能否交付，不伪造成功或新report。

## 原 Native helper 的真实排空观察

Wasm Native process的 `Supervisor::drain_state` 返回非wire
SupervisorDrainState(active_jobs,owned_credits,quarantined)，ProcessBackend薄转发；Player
公开 `ApplicationRuntimeHost::native_helper_drain_state` 返回
NativeHelperDrainObservation：Unsupported、NotInitialized、State。读取原模块OnceLock.get，
不初始化backend、不查helper、不授grant、不清quarantine。Unsupported的is_settled=None；
NotInitialized为Some(true)；State仅jobs==0且credits==0为settled，sticky quarantine独立。

owned_credits只包原execution/output opaque guard；先drop原guard返回，再递减观察数，
cancel本身不退款。不是新budget/receipt ledger。TaskHost.pending空、localtask已drop或
Stop已调用均不能证明child已reap/原output credit退休。Headless保原stopped/faulted/
failed-start Host及preparation/scene任务，close、再次start与替换来源须等原jobs+credits；
quarantine即使settled仍禁止新launch，不能换Run/backend清除隔离。原guard/SDK观察、
真实OS peer和原runner取消/reap/late-output的七项分层测试现已通过；最终C6候选/GUI
窗口另列，不能把这些测试扩大为任意已部署Run、Stop当刻kill或全平台通过。

## 格式、依赖与验证门禁

本阶段无新durable family/header，沿原automation Request/Reply与CLI envelope。
HeadlessTrialSelection手工decoder、internal skip_deserializing、CLI json!producer和
Headless runtime/UI/debug的scalar结果按实际源补codec-entrypoint；Core drain/factory是
非serde进程内API，不虚构格式。实际type/cfg修复后再次核生产inventory，没有新增free
serde调用，手工strict7/internal skip_deserializing与headless JSON producer登记仍精确，
先前冻结cfc6与 `final-registry-freeze.json` 仍保历史，后来candidate-final/原Native Logic
使用该窗口。现在原JSON producer补回channel，审计据实际字段与队列合同更新，当前
registry SHA见新的 `final-channel-registry-freeze.json`；原记录不覆盖，也不改schemaVersion。
Root后来构建candidate-channel-fixed，结果另列；旧candidate-final永久保留，不套新SHA回填旧结果。
已有C5b Settings/资源审计、C5c recipe producer与Storage理由保持，无scanner新豁免。

| 门禁 | 当前状态 | 所需实际证据 |
| --- | --- | --- |
| CLI default/runtime/raw/batch gates | default121/runtime132已通过，各profile重叠不合独立总数 | featureoff不读body/Provider；plain runtime无authorctx；trial唯一Checked/explicitSession；完整原结果 |
| 共享D5来源/GUI薄委托 | factory7项、旧GUI与最终7d3 App同Run TestUi均已核，不扩全部GUI profile | 原factory完整冻结/compiler/UI/Scene proof一致，过期/权限/grant拒绝，GUI实际来源对照 |
| service0/normal60Hz与运行纯度 | headless4与CLI schedule定向已覆盖；channel候选四profile formal纯度已核 | 观察不增加normal模拟时间，零时间完成/ready续接保原顺序，normal turn独立；start/UI/Scene/trial/Debug输出和原author cursor/history不变 |
| 函数批准/helper隔离与drain | 七项分层、旧Native显式函数/helper非零→排空已核；有限guest不证明Stop当刻kill | 原verify/grant/revoke，实际helper/OSchild/late output，原jobs+credits后close，新Run不清stickyq |
| fault/debug/UI身份 | runtime_engine8/trial2、Native闭集、最终诊断exact1及新GUI同Run输入/pause/stop已核 | typed stage/partialtick、原lease退休/敏感值/Unsupported；不借inject测试称真实device故障 |
| Native/shared wasm/自动测试 | 原check/自动、四条shared wasm check通过；旧四profile、父Busy smoke与最终7d3候选分窗核身份 | 原命令/源码窗口分别记录，135复合feature仅先前预期，未列为已执行 |
| docs/format/deps/fmt/diff | 最终诊断7d3冻结；本次Main docs/diff单列，Root独立核2514编译输入与其余静态门；旧freeze保留 | exactmanualcodec/freecall inventory、原依赖理由/图、最终候选编译registry；无新存储边 |
| Native实际/GUI/视觉/阶段交付 | 本轮限定范围完成；新GUI即时AX/同Run pause/resume/stop/作者纯度/原wait0已核，代码与记录同一独立阶段提交 | 同来源/受控输入的GUI/CLI输出故障/暂停停止/身份退休；不开新GPU/听觉能力，私有snapshot非验收commit |

## 已执行编译与定向测试窗口

`logs/runtime-check-3.json` / `.log` 的 `cargo check --locked -p cell_editor_cli --features
runtime` 实际exit0（约10.53秒，captured changed=[]）。此前E0603原drain_state私有与
E0282 debug lease类型推导错误是明确的编译缺口，分别只修原模块可见性和显式
DebugTaskLease类型；原失败在first-runtime-check/runtime-check-2日志，不写成环境错误。

| 范围 | 已核通过结果与计数方式 | 原日志/索引 |
| --- | --- | --- |
| CLI default | 121 passed、0 failed | logs/cli-default-tests.log |
| CLI runtime | 132 passed、0 failed；与default大幅重叠，不合为253个独立测试 | logs/cli-runtime-tests.log、logs/cli-tests-results.json |
| author_run_service factory | 7个测试各有通过：retry批6个成功+最后Saved-policy exact1，不宣称重跑整组7 | logs/editor-focused-retry-1.log、logs/editor-focused-round4-1.log |
| headless runtime | 4个各有通过：原批3个成功+最后logic/UI/Scene exact1 | logs/editor-focused-round4-2.log、logs/editor-focused-round5-1.log |
| runtime_engine | 8 passed、0 failed | logs/editor-focused-round5-2.log |
| strict trial codec | 2 passed、0 failed | logs/editor-focused-round5-3.log |
| 默认作者查询runtime不初始化 | 1 passed、0 failed | logs/editor-focused-round5-4.log |
| Player只读drain/known unexecuted policy | 1+1 passed | logs/remaining-native_helper_drain_distinguishes.log、remaining-known_unexecuted_policy_failure.log |
| SDK原guard析构/stickyq观察 | 2 passed | logs/remaining-sdk-drain.log |
| 实际OS peer drop后reap | 1 passed | logs/remaining-os-peer.log |
| 真实原runner cancel/late wake | 1+1 passed | logs/remaining-runner-cancel.log、remaining-runner-late.log |

最后七项执行命令/实际exit0统一在 `remaining-results.json`；其中clean是准备步骤，不是
第八个测试。重试和focused重复不新增unique，Editor/CLI/helper各来源窗口也不捏成一份
全产品计数。真实OS/runner的退出/credit证据只支持这几个测试，不代替最终C6 App/CLI。

## 夹具修正、父阶段回移与未执行项

factory原批曾5pass/2fail，随后retry6pass/1fail：夹具把无变化Validated误断言Applied，
外部函数图的必需a输入未连接；最后Saved-policy夹具又因入口未真正保存而被正式读取
拒绝。均在logs/editor-focused-1.log、retry-1、round3-1保留原错误，再用真实可运行图/
正确no-op预期与正式保存夹具复验。不能将这些夹具错误算作被修改的产品执行规则。
headless原批3pass/1fail是在原Run已经Stopped时继续Pause，正式拒绝正确；夹具改成
可控进行中情形后，仅失败项exact复验通过。没有删断言、放宽原Runtime或回填旧批全绿。

Root按hash guard回移C5b多版本实际发现的source relation读取预算修正，清单为
`source-relation-budget-parent-correction.json`：原2MiB max_bytes沿正式完整关系读取，
同package_history回归保留。当前两路径SHA分别为：

- project/src/resource_package_source.rs：`9f860b71944c36cd34d24694c6c8eeb0038234f4d877c228cf5556b8dc5b17be`。
- project/tests/package_history.rs：`9e186a3e2bddae1d732cbde400e4007ef2f0db9da2b807647249960073f5a92e`。

这是父阶段修正，不是C6新feature；不改变codec，也不把父阶段回归借为本轮runtime通过。

QA example `app/cell_editor/examples/c6_runtime_fixture.rs` 首次编译E0308来自node变量
shadow，原失败 `logs/runtime-fixture-01.log` 保留。owner仅例子改node_kind并rustfmt，
当前SHA `ff2653b75bb052c725d2428e8d9dbd8e859ec6ef2d3bbe75c2b531a67b2c0815`。旧冻结时仍
未执行；后续 `final-fixture-results.json` / logs/final-fixture-1.log为正式example exit0，
不能用descriptor源码或先前integration旧SHA代替这次运行，也不抹去首次E0308。它属于既有
examples scanner排除范围，QA descriptor writer不新增产品family/生产serde audit行。
Root随后构建旧candidate-final并做部分Native；新channel修正需按新registry重建独立候选。

C5a旧App实际launch101及LFS指针问题由该阶段保留，后来正确资源GUI门已独立收口并
提交e3556a20；仍不能借该App的built、前序发布或C5c图像推断C6 GUI成功。该旧Logic
时点尚待新channel候选、完整Native profiles、同源GUI与wasm；后续结果按各自窗口记录，
不以这次部分Logic替代。

## channel修正前的静态冻结（历史）

`logs/check-format-final-freeze.log` 为 **86格式族/89实际headers**，生产free serde inventory
与当时strict7/internal Runtime反序列化/Headless scalar producer审计一致。当时registry为
cfc6原bytes，未为换final标签修改codec；当前channel修正审计改动另列新冻结，不覆盖旧记录。
该轮docs826、依赖图与diff分别通过
`logs/check-docs-final-freeze.log`、`logs/check-dependencies-final-freeze.log`、
`logs/check-diff-final-freeze.log`。依赖脚本仅locked/no-deps metadata，不执行构建或测试。

`logs/rustfmt-final-static.log` 是standalone rustfmt --check --edition2024、skip_children=true
对42个改动/新Rust文件通过；没有运行Cargo fmt或声称全workspace格式重验。检查未改源。
`final-registry-freeze.json` 捕获2513项Git声明的Rust/Cargo/toolchain/registry输入（不含MD），
另保完整实际schema/字段信息、源码SHA与未完成门。资源payload没有因Rust静态冻结得到
编译证明；最终Native候选仍须按正确实体资源重新构建/核身份，不能用旧嵌LFS指针App。

## 原Logic Native观察与channel信息修正

旧candidate-final的一次真实Logic Run在首个normal turn后观察到两条同text/asset输出。
`logic-duplicate-review.json`先按原源解释：PrintString默认print_to_screen与print_to_log
都true，原VM/Player生成Screen与Console两种效果，各消费一次；旧headless投影只有
message/asset，导致两者不可区分，不能诊断为VM重复执行、重放start或重复take_outputs。
后续正式完整query17nodes/next_cursor=null直接确认仅一个Print、原两个bool均true，见
`native-qa/logic-formal-print-proof.json`及before-stop原stdout；旧两字段payload保持原样。

Root授权仅在HeadlessRuntime::service原json! producer补回原RuntimeMessage.channel，
固定screen/console；原message/asset、两条输出与顺序保持，不修改Player/VM/defaults、
执行次数、权限或ledger，不以去重掩盖原语义。接纳start后清累计观察队列，拒绝start
保留；多次observe是snapshot，不代表多次执行。新增真实正式单Print exact回归
`one_reviewed_print_preserves_screen_console_order_and_never_reappends_on_observe`
在 `channel-regression-result.json` / logs/channel-regression.log为 **1 passed、drift=[]**，
证明screen→console顺序与三个后续service/observe不追加；没有无理由重跑原132全组。

原Host PID62289已按原formal Stop/Close正常wait0，`native-qa/logic-author-purity.json`
记录完整formal document与session status相等、author files unchanged。全物理文件镜像
却为false：原临时 `.cell/session.lock` 与lease-heartbeat在正常close后移除，不能称全FS
相等。原first supervisor exit unknown也保留，不能把后来的Popen wait0回填给它。
该旧候选的部分成功与信息损失都保留；当时channel新候选/fullprofiles/GUI尚未验收，后续Native结果见下节。

channel修正当轮审计registry为
`149d62e87e806492e9d3b81c9146a5882e8a5e65b10948d9c2c892f413ad4e74`。
`final-channel-registry-freeze.json`引用同2513输入的新源SHA，原final-registry-freeze.json
历史保留。当轮format86/89、deps/docs826/diff通过channel-freeze日志，未改Rust/Cargo、
没有新schemaVersion/family/freeSerdeCall；Root重建独立candidate-channel-fixed后验新wire；本节保留其当时冻结身份，不覆盖为后续窄修通过。


## channel候选的实际Native窗口与有限helper证明

`native-qa/channel-candidate-native-summary.json` 单列 candidate-channel-fixed 的实际结果，
编译registry为149d62e8窗口。构建时的 `candidate-channel-fixed/candidate-manifest.json`
保留原source2513/82实体零漂移、签名与binary摘要，其initial native_runtime_executed=false
不回写；后来的实际执行由本Native索引证明，不套用到尚未构建的来源冲突新候选。

Logic、UI模型、Scene模型、显式批准函数四profile均观察原screen/console输出；另完成
GraphTrial、UI暂停后原动作拒绝与恢复、原Debug闭集。各case正式author query/status和
author files前后相等，记录中的受控Popen正常Close/真实wait0；无GUI执行，不能称Canvas、
GPU呈现、物理音频或OIDN通过。该窗口不与CPU/filter重复次数相加为独立测试总数。

函数case正式观察原helper active_jobs=1、owned_credits=2、settled=false，随后同Run
Stop后jobs/credits=0、settled=true；revoke后新Start拒绝。有限guest可能在Stop调用当刻
已经自然完成，**不能由此前非零观测推断Stop当刻child仍运行，更不能声称已证明取消kill**。
`native-qa/channel-fixed/guest-helper-observations.json` 保留逐次状态；ownership窗口同样
只支持原非零→排空和身份保持。原OS/runner取消/reap测试分层保留，不冒充此Native场景。

CancelStart尝试的原operation未暴露可观察preparation sequence，因此cancel_sent=false，
没有发送取消，不列为Native取消通过。该channel窗口尚待sameRun作者改变→source_stale→
原lease Stop；后来的source-conflict候选实测见末节。在该channel窗口GUI尚未验收，
后续同Run GUI独立列出，未借C5b结论。

## 原Start来源冲突的终态修正与新冻结

Root/Core条件链复核保存在 `runtime-pending-source-conflict-review.json`：原准备完成后、
安全点安装前，一次合法作者Command推进cursor。安装拒绝将原revision_conflict保存为
永久outcome；原Headless RuntimePoll每次返回该错误，而Engine合法的观察瞬态策略继续
等待，导致原Start一直Pending、close等待不结束。这是产品缺陷，不归类为环境或夹具错误。
该review中的“未执行”是审查当时状态，后来执行结果另存，不改其历史。

仅Headless RuntimePoll把**已latched准备失败**中的revision_conflict外包为终态
run_start_failed，message保留原cause code/message，内部outcome仍是原错误。成功观察时
真实发生的Busy/RevisionConflict仍由未修改Engine按原策略稍后读；不重发Start、不替换
来源、不更新原sequence或伪造Unknown。无新字段、schemaVersion/family/freeSerdeCall。

正式Provider/Host/Engine/InProcessTransport exact回归
`headless::runtime::tests::original_frozen_start_conflict_is_terminal_in_real_engine_and_suffix_saves_reopens`
在 `conflict-regression-result.json` 与 `logs/conflict-regression.log` 为 **1 passed、0 failed、
0 ignored，exit0、drift=[]**。它消费原工厂结果并停在原准备槽，接受一次真实Command后
按原安全点安装/轮询；验证原op终态与cause、反复pump不重放、原ACK、后缀历史/cursor、
显式Save、close排空与ReadOnly冷开。没有为此重跑或累加原132全组。

实际source SHA：headless_runtime.rs 为
`bb520dc6af5eac3a7e492c398dbc64720ef1311d7e7d2684217b254b55d0a3f4`；tests.rs为
`3ea1cdee677e2fe3da63728b571a200d6465413f5d76167e79c0f35f0d2302ad`。
Engine/runtime_engine SHA与review before一致。新registry和2513编译输入/82实体清单、
format/deps/docs/diff结果见 `final-source-conflict-registry-freeze.json`。旧149d62冻结和
candidate-channel-fixed字节保持；该冻结时新候选构建/GUI尚待；后来的sameRun stale、wasm与GUI窗口在末节单列，原等待状态保留历史。


## 同Run GUI RuntimeUI与父Busy新冻结

`gui-qa/gui-runtime-api-summary.json`记录candidate-source-conflict-fixed的实际GUI窗口，
App main SHA为 `c63c6d5163545d8deabcfd702e9cfc694ee1ddc0fe3f06d3a86ec437c5845ca6`，
原PID69153、原Run `bprun:01a15640-73d1-7a23-8785-b866a7fc24bf`。connected CLI TestUi
后，真实物理输入作用于同Run；首次点击只证明surface focus，Button/Label在局部0,0
重叠，不能称激活成功。第二次点击未遮挡右侧后，原工具即时AX结果出现C6_UI_ACTIVATED。
不声称总共只点一次，也不拿之后已无短暂toast的截图冒充当时文字证据。

即时来源是 `gui-qa/screenshots/ui-run-immediate-activation-evidence.json` 及旁边
ui-run-immediate-activation-tool-excerpt.txt，明确为原mcp__cua_repl.js可见结果的忠实摘录，
不是事后新AX采集；原call ID/timestamp unknown保持，不伪造。后来的AX/截图没有该marker
也保持。GUI原RuntimeObserve没有Headless output字段，不能造GUIchannel/payload路径。

同Run pause两次active_seconds均精确为136.210187003，随后Resume/Stop；formal author
query/status相等、author files保持。CUA正常CmdQ后原Popen真实wait0、endpoint退休，
该窗口完整physical mirror为0diff，不泛化为旧Native Logic临时lock/heartbeat窗口也全FS相等。
UI任务已idle时没有伪造新GUI Debug target，完整Debug仍按Native窗口；首次错误asset query
的拒绝保留，后用正式descriptor typed AssetId成功。该实际窗口没有音频/GPU profile扩展。

父C5b不可变读Busy四文件已按c5b-busy-parent-correction/manifest.json带入；原helper只对
同读Busy最多九次，保fixed输入/取消，非Busy立即返回，不whole-export/refreeze或写重试。
父阶段memory-first-authoring exact1已通过，初次test E0308仅Ok包装修正，不能当C6新回归。
本轮仅合精确三处manual审计，保strict7/RuntimePoll latched终态/channel与原family/freecall
数，新 `final-busy-registry-freeze.json` 绑定2513+82。上述GUI/Native候选不含此后父修，
未据此声称新候选已构建或实际通过。Native CancelStart仍未观察sequence/未发送，不填PASS；
上述冻结时的sameRun source_stale、shared wasm、父修候选等待状态保留；后续实证见末节。


## 原Run诊断的有界机器投影与exact回归

旧C7 installed missing-helper记录在原a47包窗口为running/tasks1→completed/tasks0，
fault=null、faulted_instances=0；当时wire没有diagnostics，不能从空输出/无driver fault
直接证明helper拒绝原因。只读条件链见c7/missing-helper-observation-review.json：原VM任务
失败保存在原Run诊断中，单任务系统错误可以在阈值以下不令整个instance/Run faulted。
这不是改变原VM失败策略的理由，也不把旧raw回填为已看到typed code。

新HeadlessRuntime::observation在原All-frozen-assets授权后，投影原diagnostics_total与
原bounded4096窗口，顺序/单调计数不改。RuntimeError.kind用明确snake_case映射，保原
完整typed DebugScope/DebugSource IDs（含Run/Owner/Instance/Invocation/Task generation及
project/asset/definition/graph/node/pin/port），不是private debug readback或新grant。
nullable library_error仅给原kind、bounded code<=256和typed source；message_redacted与
field_redacted标明原message/field/path/reference/private values不输出。原Runtime状态、
instance fault阈值、driver fault、诊断队列、helper初始化/执行与作者状态均不改。

该map内部明确新增两个json!（原error行与可空library行），外层observation json!增加
counter/window；不是新增free Serde调用、schema/header/family或operation。
`diagnostic-regression-retry-result.json`的正式policy→Player/VM exact回归实际 **1 passed、
0 failed、0 ignored、2514输入零漂移**：真实缺失固定布局helper导致原Host/Unavailable/
cell.library.helper_manifest诊断；断言完整typed身份、脱敏、repeat observe/service不新增、
作者history/catalog/cursor/body保持及原Stop/close排空，不使用fake LibraryCallError。
此前四处test GraphData E0609只修测试字段访问，原raw保留，不称生产缺陷或删断言。

生产SHA为f99d4f66296d02984f3ae7df137f90227c59af67e03ab4966457dc346af7004f，
最终test SHA为d47dd56a1180dd7dc0d86e4f27438094aa7b1546e59487f35621db94a4f85321。
原handoff的e4ef测试SHA/“未执行”保审查当时状态，不覆盖新执行记录。新冻结
`final-diagnostic-registry-freeze.json`绑定2514+82；旧0e1c候选/GUI/Native成功与旧诊断缺口
各保原身份。当时新candidate/package与实际诊断负例/成功对照尚待，后续候选/GUI及共享
代码的安装运行证据另列，不借旧矩阵声称新binary重跑。

## 最终候选、来源变化与共享wasm窗口

`source-diagnostic-fixed-candidate/candidate-manifest.json`及同目录
`root-binary-review.json`绑定最终registry
`7d3bef514a2732046c0af0dc367511547b6da72df87e1bff342e6f936a48e2f0`、**2514编译输入与82实体
零漂移、六个binary/helper SHA一致、七项codesign验证exit0**。本次正式树整合仍以此
候选编译输入为准；Markdown收口属于构建后的文案变动，不追写旧freeze或二进制身份。

| 最终C6 binary | SHA-256 |
| --- | --- |
| runtime CLI | c98d45da4e87b8b814de9ef8bef393d289bc8897828b750ae64b990c8ba907c9 |
| runtime+oidn CLI | 6839bdf4827585cc55719c95b5d3b5aeb26bb227d3fdf6e955e8bfb33ff5820b |
| Bridge | 4809f9b9cc51dcdccec198def2f4508c70c00b9cb353ff77ab85b3840929b8c5 |
| App main | 0af8aa76fcc56e9acd5740d8e453a78ff421a7dd696d609dc486efa99513c8de |
| CLI/App原helper | 648a9fe57ff801f3f137455a0c21d8f3d4e0713d6f861baf6de17c7f4bc8c58a |

最新候选只补原诊断机器投影及相应exact测试/registry；同目录
`parent-source-reuse-proof.json`明确原SDK/Player/Project生产字节不变，不把新构建当作
旧矩阵重跑。父Busy候选`source-busy-parent-fixed-candidate/logic-parent-smoke-proof.json`
已实际核screen/console各一次、observe不追加/不推进clock、fault=null、sameRun Stop，
formal作者查询/状态/完整physical相等及原Popen退出0；该smoke也保自己的0e1c窗口。

`native-qa/source-conflict-fixed/source-stale-proof.json`核原Run
`bprun:01a1563e-1c15-7580-9dcf-739bb3143459`在正式作者改变后source_stale=true，仍可按
原lease Stop；已接受修改显式保存并完整snapshot/作者文件冷开相等，原Host与coldHost
各真实wait0。此证据不回填为最终7d3候选重跑，不刷新Run/context或盲目再次Start。

`final-wasm-results.json`记录四条原共享检查实际exit0：Project memory-first-authoring、
Player hosts、Editor headless-runtime lib、Blueprint/Scene editor memory-first-authoring。
原logs/final-wasm-{0,1,2,3}.log保持；父Busy候选的wasm-source-reuse-proof.json与最终候选
parent-source-reuse-proof.json分列未变生产身份，不把字节复用说成每个后续binary又执行
四条wasm检查，更不代表Web运行/GUI/音频验收。

## 最终7d3 App与连接CLI同Run GUI窗口

最终实际输入窗口在
`/Volumes/App/codex/Cell-editor-cli/c7/qa/installed-final-gui-01/final-gui-api-summary.json`，
Root独立复核为同目录`root-final-gui-review.json`。这是C6最终App与实际连接CLI的运行
证据；C7发行脚本、安装矩阵与平台验收仍留到其阶段，不由本节提前宣布。

受控App main为上述0af8…，连接端是C7原已安装CLI，SHA为
`97eac6f5c742f081e14085dd949ddf688555c49436c098ebabc321f74c462606`；其编译registry为
2244…，与C6 App的7d3…各保实际身份，不称同一binary。原instance为
`20306fb1-6042-4a58-ae1b-dd94941566e9`、PID81464；CLI TestUi与物理输入作用同一原Run
`bprun:01a1569e-80bb-7282-9bac-93fe3b9fa274`。

本最终窗口fresh一次物理click未遮挡按钮右侧，原即时AX中出现`C6_UI_ACTIVATED`，来源为
screenshots/run-immediate-click.ax.txt；Root亲看两张截图。夹具Button/Label重叠仍是布局
限制，截图本身不冒充短暂marker捕获，也不抹去旧GUI首click只获focus的历史。
同Run Pause后两次active_seconds严格等于48.497179644，Resume后49.162050081，随后Stop。
GUI原RunObserve没有Headless output/channel数组，不为GUI捏造该字段；即时AX证明原GUI
Print效果。没有作者操作、Save、grant、额外renderer或音频扩展。

formal作者完整query/status前后相等、运行时作者文件保持；正常CUA CmdQ后原Popen
**真实wait0**、endpoint退休，完整closed项目20文件字节镜像相等，App/CLI运行前后SHA
保持。新窗口补最终诊断App的GUI验证，旧candidate-source-conflict-fixed GUI PID69153/
clock136.210187003与旧Native四profile记录仍保原窗口，不计作这次重复执行。

最终投影的共享代码还由C7后续安装窗口进行真实helper成功与三种typed拒绝对照：
`c7/qa/installed-final-runtime-01/root-final-runtime-review.json`核missing、tampered、
wrong-signed-pin均得到原`cell.library.helper_manifest`，repeat稳定、typed身份/脱敏保持、
作者纯度及六原Popen退出0。该CLI为2244包窗口，不能把旧a47包fault=null/无diagnostics
的缺口追写成当时已观察code，也不当作C6所有profile的新重跑。

本轮验收完成的范围仍有明确限制：Native CancelStart未取得可观察sequence，未发送，
只保原focused取消回归；有限guest非零→Stop排空不证明Stop当刻仍有child或kill；
Headless不提供GPU presentation/physical audio，private debug未装配部分明确拒绝。
OIDN仍仅feature构建，不称实际SDK执行；不扩全平台、全部GUI profile或完整RSS证明。
代码与本轮证据按同一C6独立阶段提交交付，实际提交身份见Git，C7单列。
