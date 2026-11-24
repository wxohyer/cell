# Cell Editor CLI

`cell_editor_cli` 是 Cell Editor 的独立命令行 package。已完成的 C1 范围为连接正在运行的
Editor，查询它已有的项目会话，并读取已有 operation 的回执。C2 已完成严格 context
下的连接写命令接入；源码接入和验收结论见 [C2 记录](../../docs/development/cell-editor-cli-c2-evidence.md)。
实现、测试与实际运行状态见
[阶段记录](../../docs/development/cell-editor-cli-progress.md)。

## 原生文档分区工程

本地创建、打开及下列读写命令默认使用文档分区格式。`--document-project` 可显式声明
这组命令。旧工程的对照验收使用封存版本的 CLI。

```bash
cell_editor_cli --project /absolute/Empty.cell --name Empty --json project create
cell_editor_cli --project /absolute/Empty.cell --json project open
cell_editor_cli --project /absolute/Empty.cell --source saved --json asset list
cell_editor_cli --project /absolute/Empty.cell --write --json command execute --file command.json
cell_editor_cli --project /absolute/Empty.cell --write --json import3d glb --file import.json
cell_editor_cli --project /absolute/Empty.cell --write --json project save --file save.json
```

`project create` 在指定路径创建空工程。`project open` 和 `project info` 返回所选
来源的工程和入口。`asset list` 接受可选的 `{"after":null,"limit":64}`，
从回执的 `next_after` 继续并核对各页的 `project_revision`。`document query`
接受原生 `ProjectDomainQuery`，支持 Author 和 Saved 的单页读取。语义查询续页绑定
原文档会话，需在同一会话内继续。

`command.json` 含原调用者观测的 `expected_revision`、`command_id` 和标准
`command`。支持 `create_asset`、`set_entrypoint`、`apply_semantic_action` 和
`save_all`。`save.json` 只需前两个字段。终端进程在返回前等待原修改达到可恢复边界；
回执单独报告 `recovery_synced` 与 `saved_through`。Undo/Redo 历史随最后一个文档
编辑视图释放。需要跨多次操作的历史时，使用持续打开的文档编辑会话。

终端把完整结果写入标准输出并 flush 成功后确认交付。输出失败会保留原结果，调用
`command result get --file command.json` 可读取同一请求的结果。也可把原回执的
`result_ticket` 对象作为输入。语义命令需要原请求中的文档修订。
`project save` 的查询输入应包含原两个字段和 `"command":{"command":"save_all"}`。
查询返回的 `result_confirmation` 对象可传给 `--write command result ack`。
已过期的原请求返回明确的过期状态。

`import3d glb` 接受自包含 GLB 2.0。`import.json` 传入绝对本地 `source_path`、
从 Author `project info` 取得的 `expected_revision`、调用者分配的 `command_id`，以及
可选的项目相对 `destination` 目录。CLI 与桌面选择器共用领域转换器，原生工程以一个命令发布生成的
Model、Material、Texture、Animation、Prefab 和来源记录。成功回执的 `assets` 包含每项资源的
ID、类型、路径、名称和 revision，`prefab` 是这次导入的 Prefab ID。相关资源同时加入 Author 和
Saved，其他未保存修改仍需 `project save`。查询原导入的结果可提交 `result_ticket`；若标准输出失败，
保留原 GLB 字节，用相同的 `import.json` 执行 `command result get`。

macOS 和 Linux 的 `--project PATH --write project compact` 运行原项目会话的空间整理，
报告段数、逻辑字节、读代和读者占用情况。

面向 Agent 的下一轮增强见[接入设计](../../docs/architecture/cell-editor-cli-agent.md)与
[实施计划](../../docs/development/cell-editor-cli-agent-plan.md)。A0 已接入离线 `agent contract`
与显式 `--agent` 结果 profile；A1 已接入能力摘要、按需 schema 与共享查询投影，验收见阶段记录。
A2 已接入 typed intent 与原 prepare/apply/cancel/save；本轮三域、GUI/Headless 与保存重开证据见同一阶段记录。

## 恢复原创建

```bash
cell_editor_cli --project /absolute/Original.cell --json project recover-creation --file recovery.json
cell_editor_cli --session HOST --json project recover-creation --file connected-recovery.json
```

关闭项目时，`recovery.json` 顶层只含 `context` 字段，值为原失败回执中的完整
`creation_recovery` 对象。
`--project` 必须与 context 内原 target 一致；允许原 retained staging 没有 `.cell` 后缀。
连接 Host 时，输入另含原 `expected_session_generation`，沿现有作者、运行和 Draft
护栏排队执行，不能读取最新 generation 替换调用方来源。输入不能选择 principal、
operation 或创建回退；未知字段被拒绝。

恢复通过正式 `RecoverCreation` Command 校验原 plan、作品、位置与 writer guard，
不会重发 Create 或再次运行模板。关闭项目入口返回终态回执后释放会话，不产生连接端点。
失败或 Unknown 保留原 context 及现场；`retry_safe=false` 不允许调用方把失败解释为
可以重新创建。已确认发布但未打开时继续打开原工程或恢复原阶段，不另建工程。
若连接命令在等待期间报错且带有原 operation ID，先用
`cell_editor_cli --session HOST --json operation get ORIGINAL_OPERATION` 查询同一回执。
项目安装会轮换 generation 与 attach grant；本轮实际遇到等待读的鉴权竞态，重新读取
原 operation 后得到已完成的恢复。它不能作为重新发送 Create 或 Recover 的依据。
设计见[ADR-0037](../../docs/adr/0037-original-creation-recovery.md)，当前实际验收与限制见
[P3 阶段记录](../../docs/development/large-document-p2-p3-progress.md)。

## 原命令结果与详情过期

```bash
cell_editor_cli --session HOST --json request --file result-query.json
```

`result-query.json`顶层为`method: "session_result"`和`query`，后者从原正式prepare
回执的`review.result_query`完整复制，不猜CID、principal或基线。Author使用原编辑
prepare；需要查询Save CID时沿原`command.prepare(save_all)`与apply取得原Save
review。导出预算不足会省略query，不改变原命令执行能力。

返回`cell.command_result` v1，`command_result`保留Core的完整typed状态：Unknown
不证明未执行；Settled保原CID/终态/revision/cursor/history，并区分Available与Expired。
过期详情返回正文不可用（CLI退出1），仍保留已接受/已发布效果及`retry_safe=false`；
未知事实保持Unknown与协调要求（退出7）。不能因没有完整Diff重发原CID或套用当前Saved。

Host正文到期返回`payload_expired`，用户显式ACK返回`acknowledged`，两者不混同。
小事实在同startup内保留，达到4096条时背压；跨重启仍遵原instance/startup合同，
不宣称Host UUID持久去重。Core CID事实与此独立，详情退休不会清除它。

本轮仅进行CLI/无界面核心流程、真实Native文件与真实浏览器IndexedDB验证，GUI、属性
及渲染验收另列阶段。现有Web显式诊断桥可读`operation:"session.result"`，保留实现，
本轮不以该桥运行GUI验收。合同见[ADR-0038](../../docs/adr/0038-command-result-facts-and-details.md)，
实际结果与限制见[P3阶段记录](../../docs/development/large-document-p2-p3-progress.md)。

## Agent 结果协议（A0）

```bash
cell_editor_cli agent contract
cell_editor_cli --agent --session HOST session status
cell_editor_cli --agent --session HOST operation get ORIGINAL_OPERATION
```

`agent contract` 离线返回 `cell.agent_reply` v1 的 JSON Schema、枚举和结果保留规则，不打开
项目或发现 Host。`--agent` 对单次命令输出同一 profile：completion、effect、delivery、
durability、原 operation、next_actions、exit_code；`result` 完整保留原值、Diff、诊断与错误。
未选择 profile 时保留原输出。批处理、serve 和 Recipe 仍使用各自合同，不能套此单结果 profile。

`accepted_in_session` 不证明已保存；项目全部保存需要同一来源的 `fully_published`。
传输失败可以保留原退出码 6 而 completion/effect 为 unknown；没有 operation 不能证明未发送。
ACK 回应的 `release_acknowledgement` 与随后查询得到的 `acknowledged_summary` 分开，
不会默认 ACK、重试写入或补完整回执。A0 验收见[阶段记录](../../docs/development/cell-editor-cli-agent-progress.md)。

计量工具 `scripts/agent_cli_benchmark.py record|summarize` 要求显式 Codex 输出目录，使用
不可覆盖的 invocation ID 和原始三流/hash，分别统计 CLI、ACK、poll、显式 Agent 决策。
Host RPC 与 token 未测时明确标为 unknown，不根据 stdout 推算。

## Agent 发现与精简读取（A1）

```bash
cell_editor_cli --session HOST agent capabilities
cell_editor_cli --session HOST agent query --file query.json
cell_editor_cli --session HOST agent schema --file schema.json
```

`query.json` 的最小结构为 `{"asset":"asset:实际UUID"}`，默认返回完整身份、kind、label、
state、来源/版本、覆盖范围与 cursor，零属性、不内嵌 schema/affordance 描述。
需要文本时加入 `"projection":{"properties":["ui.name","ui.text"]}`；`properties:null` 才表示
明确请求全部属性。输入的完整字段合同见离线 `agent contract` 的 `read_inputs`。
命名 `agent` 命令默认输出 Agent profile，包括参数解析失败；文件名 `agent` 不会改变旧命令输出。

`query` 省略时使用原默认查询；显式提供时必须包含原 typed DTO 的 `kinds` 和
`include_descendants`，例如 `"query":{"kinds":[],"include_descendants":false,"limit":2}`。
分页 `max_pages` 为 1–64，文中的 16 是示例预算，实际默认 1；不由 SDK 补写领域字段。

schema 输入为 `{"asset":"asset:实际UUID","operation":"ui.property_set"}`，operation 可省略以读
整个授权领域 schema。只取 schema 的共享路径不构建完整节点快照；领域参数沿正式
SemanticValueSchema，不将 getter JSON 视作可直接写入的 setter 参数。

`query` 可带原 `SemanticQuery`；分页不改变它的 scope/kinds/版本规则。
`pagination:{"max_pages":16,"max_total_bytes":4194304}` 提供有界迭代，返回原始 `pages`、
总体 coverage 与 continuation_cursor。读取/权限/版本错误保留已读页与原操作，不重开第一页，
没有自动 ACK。single-page 仍返回原操作；若要释放，须消费完整结果后显式 `operation ack`。

`projection.max_bytes` 默认 32 KiB，限制完整 Project 投影 DTO；外层 context/回执/Agent
profile 另计。`pagination.max_total_bytes` 限制 CLI 原结果/聚合数据，须至少为一页预算加
8192 bytes；所有成功/部分失败路径都检查，超限显式省略并保留原 operation 引用。两者均不
等同于网络、CPU/RSS 或模型 token 预算。schema 默认允许原 2 MiB 领域上限。

默认页保留 `source_omissions`，源 Adapter 省略字段不因白名单而失去提示。只有遍历完所选
授权范围，且谓词字段可判定，才允许认定唯一/不存在。`schema_ref` 只是完整源 schema
fingerprint；可见缓存另用包含 readonly/public facade/operation 的 `schema_cache_key`，实际
返回 schema 时另给 `schema_content_hash`。缓存命中不授予权限，所有操作仍重查授权。

`--project PATH --source author|saved` 支持同形读取但保持只读，清除可执行 schema/affordance；
GUI/Headless 连接均读原会话的确认作者态。旧 `document query/discover` 与完整 Diff 不做投影。

## Agent 单命令编辑（A2）

```bash
cell_editor_cli --session HOST agent edit plan --file edit.json
cell_editor_cli --session HOST agent edit apply PREPARED --file apply.json
cell_editor_cli --session HOST agent edit cancel PREPARED
cell_editor_cli --session HOST agent save --file save.json
```

`edit.json` 必须携带原查询的 `expected_context`、`asset`、`document_revision`，以及完整
`target` 或精确 `selector` 二选一。两种 revision 分工不变：context 的 published revision
约束项目发布，document revision 约束具体作品。不会读取最新状态替换调用方基线。
所有输入描述可离线读取 `agent contract` 的 `authoring_inputs`。

`edit` 可以是 `{"intent":"set_property","property":"ui.text","value":{"kind":"text","value":"Hello Agent"}}`。
便利 setter 支持 UI text/name/visible、Blueprint 正式 `blueprint.*` 属性、Scene name；其它
已发现能力使用 `perform`，携带原 operation 和 tagged SemanticValue arguments。实际类型、
权限、目标、业务约束仍由原 Adapter 校验；UI 业务 binding 继续关闭。

selector 只对 `kind`、`reference_kind`、`label` 做精确相等，并可指定完整身份的 `scope`。
CLI 读取整个授权 scope，最多 16 页；累计原回执超过 512 KiB 即拒绝生成候选并保留已读回执，不用隐藏 kind 过滤缩小唯一性证据。
完整、同源且唯一才准备；零个、多个、超限、过期或未决都不准备，保留已读取的原
`selection_pages` 供消费；歧义候选可从这些完整身份节点确认，不按 label 猜选。
需要绕过遍历时直接提供完整 `target`，仍由 Core 校验目标身份和版本。

plan 返回原 prepared、审阅 Diff、诊断与 context；没有新的 prepared registry、作品副本或
多命令事务。apply 复用原 checked 输入（`apply.json` 含 `expected_context`，prepared 也可
放正文而不使用位置参数），一次确认至多一条原历史事务；no-op 可保持零新增。
完整 AcceptedInSession 结果可附 `continuation_context`：它只由原 from/to 推导，供下一条
checked 请求再验证，不证明仍为最新或已保存；Pending/Unknown/省略正文不生成它。
原 receipt 不改写，旧命令与 `--agent command apply` 仍保留原返回形状。

`save.json` 必须包含完整的 `expected_context` 对象（原上下文或完整接受结果的续接提示），
并显式给出 `"scope":"project"`。保存是独立动作，GUI 原自动保存政策照常生效；如果中间发生了
GUI 编辑或自动保存，旧 hint 会冲突，调用方重新读取并审阅后再决定，不自动重发。
同一 Host 已选定、schema 已缓存时，标准任务可以用 query → plan → apply → save → readback
五次决策完成；CLI 内部能力协商和 operation 等待仍属于额外 Host RPC，不能据此宣称五次 RPC。

cancel 只接受原 prepared 句柄、无正文，不要求已经失效的作者游标，但重查 Host/grant、
Project/Session、generation、TTL、原 prepare 与完整 affected requirements 授权。只释放普通
未消费候选；Save/Import 等资源候选使用各自接口。已交接/消费的 apply 不会被撤销，
unknown 不表示未修改；原 prepare 回执仍保留。取消不调用 Undo，不 ACK，不改变历史。

命名 Agent 写操作只连接明确 Host；`--project` 在打开 Provider 前拒绝。默认不保存、
不 ACK、不重试写请求。读取原结果后可显式 `operation ack`；ACK 不取消候选，cancel
也不释放原 receipt。迟到结果与未知写结果仍按原 operation/session 恢复流程处理。

## Agent 顺序工作流与对账（A3）

`agent workflow validate` / `explain` 离线检查形状、类型、预算与前向结果引用，禁止指定
Host；它们不宣称未来领域命令已经验证。`run` 连接明确 GUI/Headless，复用原 batch v1 的
顺序执行器；`recover` 仅观察原 operation，不执行任何作者或 Run 控制。

输入包含 `expected_context`（原完整 context，必须有 author_cursor）、`reviewed_prepared`
（已独立审阅完整 Diff 的原 UUID handle 数组）、`batch`（原 `cell.automation_cli_batch` v1）
和可选 `budget`。batch 的 step/request/bind 和 RFC6901 指针沿原合同，绑定只取先前 step
原 `value`，不得覆盖 literal/null。workflow 不允许内部 prepare→自动 apply 跳过审阅；
apply 的 prepared 必须是明确列出的 literal。原 batch 命令的行为保持兼容。

标准流程在外部 plan/review 后，显式依次声明 checked apply、checked save_all、
session_status、checked runtime Start/TestUi、原 exact Run Observe/Stop。编辑/保存的完整
回执给出 `value.continuation_context` 供后续绑定；Save 的 expected_revision 来自该上下文。
中途读到不同 PR/cursor/Session 或 Checked 来源已失效就停止，不取 latest 继续。
已确认作者修改和发布始终是不同事实；Start 仍用 confirmed author，不能称为 Saved Run。

原 Host 现可选接受 Checked Start/TestUi，并贯穿原 preflight 使用相同 SourceLease；需能力
`optional_checked_runtime` 明确声明。旧裸 Runtime 和 named run 输入继续兼容。Stop 等原
Run 控制不包作者 Checked，后续作者修改不会凭空剥夺原 Run 的停止能力。

run/recover 返回既有紧凑 CLI envelope 内的 `workflow` 聚合，不套单次作者 effect。每步保留
完整原 value、operation、原 Agent completion/effect/delivery/durability，以及独立 workflow
退出码和 admission。已知生效但正文省略、摘要或无法证明后态都会停后续，但不丢已知效果。
`not_dispatched` 明确列未调用原 transport 的步骤；dispatched 不证明 Host 已接受。
不默认 Save、ACK、Undo、授权或停止 Run；只有输入中明确列出的动作才执行。

最多 64 步、256 绑定，单请求 4 MiB、完整原回执按原 16 MiB 上限预留；总结果预算
17–64 MiB（默认 64）。调度时间预算 1–300000 ms（默认 120000），只限制后续 dispatch，
不强行中止已发送请求；每个在途请求继续受原传输/等待合同约束。结果容量不足时先停，
保留已取得的完整前缀。运行的具体输出断言属于 A4；流程完成不代表像素/声音通过。

recover 输入只接受 `operations`（1–64 个原 UUID），在 64 MiB 原结果预算内逐个观察，
始终返回 7 / reconciliation_required、`continuation_allowed:false`。客户端 checkpoint、
step→operation 映射、hash 或 not_started 标记不能证明下一步在崩溃前未发送。跨进程缺少
Host 受信进度时不自动续写；需明确对账/正式 Session recovery 后重新审阅，而不是重发旧写。
在同一进程内，原执行器等待同一个 Pending operation 成功后才继续尚未 dispatch 的步骤。
完整输入提示见离线 `agent contract` 的 `workflow_inputs`。

## Agent 有界运行观察与检查（A4）

```bash
cell_editor_cli --session HOST agent observe --file observe.json
cell_editor_cli --session HOST agent run check --file check.json
```

这两个入口要求 CLI 的 `runtime` feature 与明确 Host。`observe.json` 至少为
`{"run":"bprun:原UUID"}`；不接受 latest/null 或通过项目路径隐式创建运行。
`check.json` 再指定 `assertions`，例如
`[{"kind":"output_exact","text":"Hello Blueprint","channel":"console"},{"kind":"no_diagnostics"}]`。
完整形状与预算见离线 `agent contract.run_observation_inputs`。

GUI 和 Headless 都在原消息唯一消费点记录 `cell.run_output_window` v1，保留 channel、
scope、call、source、单调 sequence。窗口最多 256 条/256 KiB，完整单条最多 64 KiB；
超限、淘汰和计数饱和显式报告。相同文本的不同记录、Screen/Console 不合并。
`run_observation` 是原累计窗口的增量投影；返回的完整 cursor 绑定 Host startup、Session
generation、project、原 frozen fingerprint、Run、window epoch 和两个排他 next counter。
下次原样传入 `cursor`，重复累计快照不会变成新增执行；来源不一致拒绝，缺口不会自动归零。

每页默认 64 条/32 KiB 投影；`has_more` 要继续同一 cursor。check 默认最多 8 次原读取、
1000 ms、64 MiB 完整原回执预算；时间限制只约束后续读取，不强行取消在途 operation。
`min_duration_ms` 默认 0（当前快照），正值要求观察至少该墙钟时长并检查原单调诊断总数，
不能据当前无错误保证未来永不报错。读取不额外推进 VM normal turn，Host 自己的运行时钟照常。
预算耗尽、缺口、未知或不支持的公开值不能报告完整任务成功。

`max_observations` 计原 Run 采样；公开值每轮最多读 4 个原 owner，随后必须再读同一 Run
健康尾样本，尾读也占 Run 采样预算。首个样本可在零时间预算下读取，其后每次派发和原
operation 等待都须在截止时间内；慢 UI/首个 RPC 不会冒充最短观察窗口已经覆盖。

检查限于状态、精确输出、现有诊断 kind/library code，以及原 `ui_observe` 已授权、明确
`sensitive:false` 的 typed value/label。公开值必须携带完整 owner/target/generation，不支持
私有变量、表达式或自动授权。全部断言满足后，仍需 diagnostics_total=0、无 Host 诊断、无
fault/faulted instance 且 source current。故障 Run 不因 expected diagnostic 命中而变成健康任务。
`expected_context` 可绑定原确认作者后态；运行 frozen source 与 saved 查询来源分别报告。

结果完整保留原 receipt、其它原读取 `observations`，并用 `operation_evidence` 单独记录原
operation 的 completion/effect/delivery/exit；`run_check` 与顶层退出码表达任务判定，检查
失败不抹去已经完成的原读取。没有自动 Start、Stop、ACK、重放或补授权。消费后由调用方显式
释放原结果；正文未知先观察原 operation。Headless Stop 保留原窗口，GUI Stop 退役 Live，
后者应消费停止前观察和原 Stop 回执，不能用 retired Run 重新观察。

首轮复用有界 poll，不新增 JSONL 常驻服务；语义交互、真实物理点击、画面与声音分别验收。

## Python 客户端与配方（A5）

[Python companion](python/README.md) 提供仅用标准库的显式 CLI 客户端与三个配方：读取
指定字段、外部审阅后确认并保存一个属性事务、编辑后运行检查并观察一次原 operation 的
中断。客户端直接调用此 CLI，验证原 `cell.agent_reply` v1 或既有 CLI 聚合；不会重算领域
命令、分页、健康或保存事实，不自动重试、ACK、授权或启动 Host。

`Result` 保留原始输入/输出/诊断字节、原 envelope、退出码和本地交付失败，完整结果与任务
成功分别检查。`as_record()` 可导出证据；`read_result()` 读入审阅文件仍为 untrusted/imported，
不证明原进程完成或授予 ACK 权限。显式 `apply_reviewed_plan(..., explicit_reviewed=True)`
只传原 handle/context，Host 再验证身份、权限、版本与 TTL。完整输入不证明 Host 已收到。

Python 包与原 C7 managed CLI 安装分开：`scripts/package_cell_editor_agent_sdk.py` 输出固定
成员归档，不改变 bin/helper/manifest 的原验证与更新规则。解包客户端显式指定已安装 CLI
绝对路径，可在无 Cargo PATH 的目录运行。SDK 和安装包实际验收、三流及限制见
[Agent 阶段记录](../../docs/development/cell-editor-cli-agent-progress.md)。无具体消费方的新 MCP
映射与 TypeScript 客户端依已批准计划保留后续范围，现有 stdio MCP adapter 不变。

两种模式的完整目标和后续前置见[阶段计划 V2](../../docs/development/cell-editor-cli-plan.md)。
C3 增加 `--project PATH` 的独立只读 Host，支持 author/saved 来源；实现与本轮验收状态见
[C3 记录](../../docs/development/cell-editor-cli-c3-evidence.md)。
C4a 已接入长期独立可写会话，本轮 macOS 实现与验收见
[C4a 记录](../../docs/development/cell-editor-cli-c4a-evidence.md)；完整关闭/恢复与 batch/三域等价
分别在 C4b/C4c 验收。C2 连接写包括 prepare/apply、保存与 Undo/Redo；原运行控制的可选 C6 接入见下节，完整 MCP 不开放。
C4b 的状态/关闭/放弃与明确恢复选择已完成本轮 macOS 验收，范围及限制见
[C4b 记录](../../docs/development/cell-editor-cli-c4b-evidence.md)；其候选与结果单独登记，不能复用 C4a 运行结论。
C4c 已完成本轮macOS batch/三域GUI与Headless作者等价、完整Diff/分页/保存重开、五视图
Inspector与新受控GUI正常退出；范围及UI Canvas/空Scene/旧exit未知限制见
[C4c记录](../../docs/development/cell-editor-cli-c4c-evidence.md)。不称RuntimeUI/mesh/声音渲染通过。
C4c实际提交为f75fe4ba，旧退出/Canvas限制保留。
C5a已完成本轮macOS validate/publish、真实GUI Native空闲交付、连接Checked与LocalSaved
同字节对照及受控退出；范围/旧panic与资源候选限制见
[C5a记录](../../docs/development/cell-editor-cli-c5a-evidence.md)。不称Canvas文字/Web浏览器/听觉通过，
代码与记录同批独立提交，隔离snapshot不作验收identity。
C5a实际提交为e3556a20。
C5b本轮macOS项目/资源交换接入已验收：九组Native、1065检查/14 canaries、GUI导入/
保存冷开与Busy修后Author/Saved完整交付均已核；原GUI正常Quit0、82项目文件镜像与
正式cold PR5/seq0/fullpub补后态。旧两个export与两个status FailedBusy保留，不能写成
live-after full status查询成功；代码与本轮验收记录纳入同一个独立提交，见[C5b记录](../../docs/development/cell-editor-cli-c5b-evidence.md)。
C5b实际提交为f45a2ad9。
C5c Native Saved Recipe facade复用原专用inspect/render API，本轮自身CLI测试、运行与
效果门已完成，见[C5c记录](../../docs/development/cell-editor-cli-c5c-evidence.md)。旧候选完成
双ABI Metal PNG/EXR矩阵，最新2507/82/f9d候选完成inspect、Compact4 PNG与不覆盖复验。
gui=false/未执行GUI，本新增范围未改GUI输入或renderer，不追加GUI renderer门；OIDN SDK
与完整RSS限制保留。代码与本轮验收记录按同一C5c独立阶段提交交付。
C5c实际提交为858c093d。
C6可选runtime复用原Run/Debug/UI、函数批准及共享作者准备工厂，本轮macOS限定范围已验收，见
[C6记录](../../docs/development/cell-editor-cli-c6-evidence.md)。最终7d3候选诊断exact回归与
新GUI同Run物理click/Pause/Resume/Stop、作者查询/20文件纯度及原Popen退出0已核；旧四profile
矩阵保原窗口，不据此称新binary重跑整组。Native CancelStart未发送、实际取消kill等限制保留。
代码与验收记录按同一C6独立阶段提交交付。
C6实际提交为7aafe089。
C7最终author/runtime-render安装、迁移、无Cargo PATH、源码受限保存冷开、helper正负例、
final payload update与installed GUI同Run交互均已验收，见[发行合同](../../docs/development/cell-editor-cli-distribution.md)
及[C7记录](../../docs/development/cell-editor-cli-c7-evidence.md)。本轮只收口macOS限定范围；
未验平台/公证/SDK/Native Pending Cancel/RSS等后续项保持，代码与记录按同一独立阶段提交交付。
连接模式复用 `cell_editor::automation` 的 Request、实例发现、传输与原 engine；独立只读模式
经正式 Provider/Session 和同一产品 Adapter 装配读取，不构造 GUI Controller。
C1 读取合同保留；C2 将 Bridge/MCP 的上述作者输入同步升级为严格 context，旧弱写明确拒绝。
当前依赖会包含 Editor 的 GUI/渲染依赖。连接查询使用已有项目；独立查询只读打开明确项目，
两者均不启动 Editor 窗口、GPU device 或音频设备。

## 构建与连接

使用仓库锁定工具链和依赖；可控构建输出放在约定目录：

```bash
cargo build --locked -p cell_editor_cli --target-dir /Volumes/App/codex/cell-runtime/native-target
/Volumes/App/codex/cell-runtime/native-target/debug/cell_editor_cli --help
/Volumes/App/codex/cell-runtime/native-target/debug/cell_editor_cli --json instances
```

以下例子中的 `cell_editor_cli` 指上述可执行文件；安装到 PATH 后可直接使用该名称。
先通过 `instances` 获取实际启动身份，再明确选择目标：

```bash
cell_editor_cli --instance INSTANCE_ID --json attach
cell_editor_cli --instance INSTANCE_ID --json project info
cell_editor_cli --instance INSTANCE_ID --json capabilities
```

只有一个可用实例时可省略 `--instance`；没有实例或存在多个实例时返回明确错误。
实例选择沿用 Bridge 的启动身份校验，不把 PID、项目路径或旧实例 ID 当作有效连接。
当前连接传输依赖 Native Unix 平台；缺少该传输的平台返回不支持。`--help` 和 `--version`
不连接 Host。

## 独立只读项目（C3）

`--project PATH` 经 `DesktopProjectStoreProvider` 以 ReadOnly 打开项目，并复用
`cell_editor::session_api::configure_product_session` 的领域 Adapter 和 main 入口政策。
每次 CLI 调用独立打开、读取完整有界结果并释放 Session；无需运行 GUI。

```bash
cell_editor_cli --project /Volumes/App/codex/Cell-editor-cli/c3/qa/Saved.cell --json project info
cell_editor_cli --project /Volumes/App/codex/Cell-editor-cli/c3/qa/Saved.cell --json capabilities
cell_editor_cli --project /Volumes/App/codex/Cell-editor-cli/c3/qa/Saved.cell --source saved --json asset list --file /Volumes/App/codex/Cell-editor-cli/c3/requests/catalog.json
cell_editor_cli --project /Volumes/App/codex/Cell-editor-cli/c3/qa/Saved.cell --source author --json document query --file /Volumes/App/codex/Cell-editor-cli/c3/requests/query.json
```

`--project` 与 `--instance` 互斥；`--source author|saved` 仅用于 `--project`，默认 `author`。
不提供 `--access`、`--author-mode` 或自报 Principal 的参数。Host 查询成功对象增加
`host_kind:"headless_read_only"`、`access:"read_only"`、`author_mode:"read_only"`、
`source:"author"|"saved"` 和同形 `context`；后者绑定本次 Host/Session 身份、项目、
Published Revision 与可空 author cursor，不能跨 CLI 调用当作仍存活的会话使用。
`project info` 返回本次项目身份/Revision、授权后规范化路径及来源，不返回 GUI 状态或完整内部 Manifest/Catalog。
UTF-8 路径的 `canonical_path` 为字符串；Native 非 UTF-8 路径返回 `canonical_path:null`、
`canonical_path_display` 和 `canonical_path_display_only:true`。后两项仅供显示，不能作为无损
路径输入；Host 始终用原生 PathBuf 选择并复核真实项目。

| 来源 | 读取语义 |
| --- | --- |
| `author` | 独立 Session 当前确认的作者视图，可包含正式 Provider 保留/恢复的 retained author root；看不到另一 GUI 尚未落盘的内存尾部或交互 Draft |
| `saved` | 资产/领域/入口查询沿原 Published 根；`project settings` 与 `project folders` 单独读取可 UndoSave 的 logical SelectedSaved，不能当作物理 Published 设置 |

R4A 设置查询区分三种来源：`project settings` 默认读取 Author，
`--project PATH --source saved project settings` 读取 SelectedSaved；物理 Published
设置需显式 `project_settings_source` typed request，携 project、expected_revision、
expected_cursor 和 source。响应的 source/token 与当前会话来源绑定，不能用 Manifest
缓存名称推测作者值。UndoSave 改逻辑保存选择，不回滚已实际发布的 Published 设置。

R4B1 的 `project folders --file REQUEST.json` 使用同一 typed
`project_folders_source` 读取，命名 body 的 query 必须明确给出原 project、
expected_revision、expected_cursor；不会补成最新版本。连接模式命名读取为 Author，
独立 `--project PATH --source saved project folders` 为 SelectedSaved；Published 只用
raw typed source request。结果保 source/token、explicit_root、旧seed的Catalog token与
`coverage:folders_only`，不能作为完整Saved Explorer或资源路径历史快照。explicit_root
只表示显式引用，不能据此认定pending目录已耐久。

R4B3响应增加`deleted_subtrees`（空时可省略），每项包含原`root`与完整`folders`。
`source_token`同时覆盖活动路径和删除记录，`folders_only`仅代表这个目录域bundle，
不提供资产墓碑或完整Saved Explorer。三种source继续独立，不能用当前活动路径猜Saved的trash。

独立 `--project` 仍不提供长寿命 `session_result` 入口；原结果事实需连接正式活动会话
查询，不能用独立只读模式的Unsupported推断原fact遗忘。

R4C1增加raw typed request `project_asset_paths_source`，query含原project、
expected_revision、expected_cursor和明确source（author/selected_saved/published）。
返回asset_paths_only范围的AssetId、path、display_name；source_token只覆盖排序后的
路径投影，catalog_token绑定该层实际原Catalog。路径逻辑SelectedSaved与物理Published
可以不同，不能用Catalog hash判断路径dirty。旧资产列表saved继续表示Published；新
路径查询不提供正文、资产墓碑或完整Saved Explorer。独立Local与连接Host共用原Port，
原context、当前read grant与资产view校验仍生效。

本片写入仅已有合法owner的Asset RenameEntry和全Asset MoveEntries，走原Checked
prepare/apply；同名/同父需按真实path leaf和display_name判断，模板显示名不一定等于
完整文件名。只改路径不改正文、AssetId或内容revision。仅SaveAll保存路径选择，
SaveSettings/CommitWorkingCopy保持隔离，UndoSave不回滚实际Published路径。
普通创建、删除/恢复、复制、混合Folder/Asset及含资产目录子树后续分片。新记录采用
必填原来源proof，缺字段旧effect拒绝加载；范围和实际结果见
[ADR-0043](../../docs/adr/0043-reference-asset-paths-and-saved-selection.md)及阶段记录。

目录写沿原CreateFolder、RenameEntry、MoveEntries Checked prepare/apply；Create parent
明确为项目或已有目录，嵌套需先父后子。R4B2 Rename/Move仅Folder目标和无资产整子树，
可含空后代；标准目录只在初始化seed，纯空时可改名/移动，旧路径不被正式投影补回。
同名/同父返回原ResultOnly空Diff、不推进作者cursor/history，仍保原结果事实和权限检查。
批次先验所有原targets，空/重复/重叠/循环/冲突/含资产与Asset目标拒绝。metadata-only
SaveAll可保存空目录，Settings/Document scope不顺带保存目录。
R4B3 DeleteEntries/RestoreEntries仅支持无资产Folder子树，复用原Checked prepare/apply与
Undo/Redo；Restore有独立`command.prepare.restore`路由和`project.resource.restore`授权。
prepare/cancel不改作者bundle。恢复保原路径，已占用或缺外部父目录明确拒绝；嵌套删除
记录先父后子恢复。纯空标准目录同样可删恢复，显式快照不补默认路径。
范围见[ADR-0040](../../docs/adr/0040-reference-project-folders-and-creation.md)和
[ADR-0041](../../docs/adr/0041-empty-folder-subtree-rename-and-move.md)及
[ADR-0042](../../docs/adr/0042-folder-trash-bundle-and-restore.md)。

长寿命可写会话中的五个非引用字段继续经原 `UpdateProjectSettings` Checked
prepare/apply；`main`、`icon` 本片须保持原值。Settings-only 保存使用正式
`project save-settings` 入口，metadata-only 变更也实际发布。`SaveAll` 仍走原审阅入口，
不提供额外的 Preserve 参数。是否可执行以当前 Core producer、项目权限及 Host 委托权限
的交集为准；离线 recognized 命令不代表当前 supported，`normal_project_ready` 仍为 false。
本片边界和实际收据见[能力矩阵](../../docs/development/large-document-p3-r4-capability-matrix.md)
及[阶段记录](../../docs/development/large-document-p2-p3-progress.md)。

资产列表、document query/discover 与 entrypoint 复用原 typed 查询格式；document query
读取所选文档时执行原 Adapter 的正文、引用、领域关系及存储对象完整性校验，范围限于该读取，
不代表整个项目或发布包已通过验证。C3 不新增 publish/validate 命令。能力以实际 Host 返回为准，ReadOnly
不会因已装配领域写能力而授权写入；本地领域结果不公开可执行作者 operations/affordances。
saved 投影经过当前 Principal/策略过滤与有界分页，
领域正文也通过正式 Session/Adapter 校验，不直接解析 Content 或外露受信任 Catalog。
每次读取前后复核同一来源、Published Revision 与 author cursor；冲突/权限变化明确失败。
后续分页须保留原查询基线，不能把跨版本页面拼成同一次快照。

独立模式的 `attach` 确认本次只读绑定，并支持状态、能力、资产/领域/入口查询；`instances`
仍用于连接实例发现，不接受 `--project`。checked prepare/apply、保存、历史、
operation、运行、视图和项目生命周期均返回 Unsupported（退出码 5）；CLI 在项目打开前
拒绝不支持的请求，raw `request` 不能绕过。C4a 的独立写入通过下节长寿命会话接入，
`--project PATH` 本身继续只读，不能隐式取得 writer。
只读 Host 不抢占现有 writer lease，不隐式保存或丢弃 retained 作者状态；实际并行读取、来源
隔离与文件不变证据见 [C3 记录](../../docs/development/cell-editor-cli-c3-evidence.md)。

## 独立可写长会话（C4a）

本节描述 C4a 的接入合同，本轮 macOS 实际验收见 [C4a 记录](../../docs/development/cell-editor-cli-c4a-evidence.md)，
不从命令示例推导已通过验收。先以前台进程明确打开 writer，再从另一 CLI 进程精确连接：

```bash
export CELL_EDITOR_AUTOMATION_DIR=/Volumes/App/codex/Cell-editor-cli/c4/c4a/endpoints
cell_editor_cli --json session serve --project /Volumes/App/codex/Cell-editor-cli/c4/c4a/qa/Author.cell --write
cell_editor_cli --json session list
cell_editor_cli --session SESSION_STARTUP_ID --json attach
cell_editor_cli --session SESSION_STARTUP_ID --json project info
cell_editor_cli --session SESSION_STARTUP_ID --json capabilities
```

任务专用 endpoint 目录的父目录须已存在；Host 创建/核验私有目录及同用户 socket，路径应保持
在平台 Unix socket 长度限制内。所有本轮客户端使用同一 `CELL_EDITOR_AUTOMATION_DIR`；
未设置时保留原 GUI 注册表位置与发现行为，已运行 GUI 不会自动迁移到新目录。

`session serve` 必须同时给出 `--project PATH --write`，不接受 `--source`；启动输出和
`session list` 的 `sessions` 列表提供实际启动身份，条目为原 `Instance`，新增
`host_kind:"headless_session"`、`project` 与 `writable:true`。`--session` 精确选择该启动身份，与 `--instance`、
`--project` 互斥；默认发现与 `--instance` 继续只选择 GUI，不能自动切到另一个 writer。
GUI 或另一 writer 已占正式租约时独立 writer 明确失败，不抢占或按路径自动接管。

启动事件的 `value.session.instance.instance` 为传给 `--session` 的启动 ID。
`value.session` 同时声明实际 `host_kind:"headless_session"`、`access:"writable"`、
`author_mode:"session"`、`automatic_save:false` 和 `recovery_flush:true`；自动恢复材料刷新
与显式保存分别执行，`recovery_flush:true` 只说明启用调度，不能当作某一 cursor 已同步的证明。

长会话复用同一个 ProjectSession 与 automation engine，保留原 opaque prepared/operation
registry。查询、严格 checked prepare/apply、save、Undo/Redo 使用后文同一输入与 context
合同；每次客户端进程退出不销毁服务端 prepared/operation，也不保存、撤销或重放已交接命令。
`--source author|saved` 仍只属于 `--project` 的独立只读调用；`--session` 的作者来源为原活动会话。

向服务进程发送 SIGINT/SIGTERM 请求停止时，Host 先停止接纳新工作并排空已交接结果，
再检查完整 Session/cursor 是否已 Published。未发布目录/设置、dirty 或未知结果会阻止释放
Session，诊断写 stderr 后继续服务；通过另一 `--session` 客户端完成显式保存，再重新请求停止。
不能以仅 dirty 文档为空或客户端断开推断 writer 可释放。完整 close/save/discard/recover 选择
属于 C4b，batch 与三域编辑等价属于 C4c。

## 关闭、状态与恢复选择（C4b）

本节登记 C4b 接入合同；测试、运行与最终候选仍以
[C4b 记录](../../docs/development/cell-editor-cli-c4b-evidence.md)为准，本轮 macOS 范围已通过，额外 profile 失败单列。
命令连接已存在的 `--session`，不把 `--project PATH` 改成临时可写入口。

| 命令 | JSON body / 结果来源 |
| --- | --- |
| `session status` | 无 body；读取原 Session 的 accepted cursor、recovery-synced/saved prefix 与完整发布状态 |
| `session close` | `expected_context, expected_revision`；排空后仅完整 Published 才关闭，不隐式 save/discard |
| `session discard` | `expected_context, expected_revision`；显式项目级放弃未发布作者修改及作者 Undo/Redo 分支 |
| `project save-settings` | `expected_context, expected_revision`；原独立 Settings save scope |
| `recovery list` | 无 body；原正式候选发现与诊断，不能推导自动选择 |
| `recovery restore` | `expected_context, candidate`；明确选择 list 返回的确切候选 |
| `recovery reconcile` | `expected_context, operation`；operation 为原未确定 save/discard/restore ID，context 为原请求的未改值 |

close/discard/save-settings 进入原单层 Checked；restore/reconcile 同样使用原完整 context，
其 ProjectRevision 已包含在 context，不另重复 `expected_revision`。CLI 不补缺失字段、
不查询“最新”替换旧基线。raw 对应 method 为 `session_status`、`session_close`、`discard_all`、
`save_settings`、`recovery_candidates`、`recovery_restore`、`recovery_reconcile`，仍受同一准入。

status 的 `saved_through` 是耐久冻结作者根的 prefix。Document save 可以返回
`saved_through == cursor`，同时其它 active/tombstone dirty 正文仍在 retained root，尚无各自
saved AssetRevision；Settings scope 也可能保留较旧 prefix。关闭只按独立 `fully_published`
及完整 active/tombstone clean、无 Pending/Unknown 判据，不能只比较两个 cursor。
若一次 Project save 后仅剩 archived/tombstone dirty 正文，且没有待保存 Catalog/Settings/
active 正文工作，再次 Project save 返回 Unsupported；可明确项目级 discard，或先还原
已删除资产再保存。不能把这种情况伪装成 Validated clean；这里的资产还原不同于 recovery restore。
项目级 discard 的完整 typed 回执上限为 8 MiB；Core 在发布前冻结新 epoch 身份、计算完整
Diff 并校验完整结果，超预算返回 BudgetExceeded 且不改 Head/作者状态，不截断 Diff 后继续发布。

`candidate` 原样保留 `session`、`base_head`、`paths`、`first_seq`、`last_seq`、
`trailing_bytes` 与 `base_matches_current_head`，不接受其它字段。paths 只能是候选所属确切
epoch 下的规范 project 虚拟 `.rec` 路径，不接受 Native 路径或“最新”选择器；完整候选身份
还由 Host/原 Session 再次发现核对。预算为最多 2048 个唯一 path、path 总长 64 KiB，
trailing bytes 不超过 64 MiB；这些语法预算不能代替领域、权限、Head 和恢复帧校验。

reconcile 不重新 save/discard/restore，而是查询原确定来源与冻结请求；它返回自己的 operation
receipt，成功结果中的 `reconciled_operation` 指向被恢复的原 operation。连接丢失时先读取
已知原 ID，保留未知状态，不重放非幂等原请求。显式 close 返回原终态回执后，前台服务
才按同一停止协议输出 `session_stopped`；被拒绝或未知时保留服务以便查询和处理。
close 在原 pump 内暂停准入，同一轮后续尚未执行的队列请求明确 Busy；已交接作者任务继续
消费原结果，socket 的终态响应交付排空后才释放。不能把 Busy 与已接受写入被取消混为一谈。

## 保存来源校验与发布（C5a）

这两个命名入口使用同一产品 D5 装配与 `cell_publish::build::publish_saved_main`，保存
main 的完整依赖闭包经正式构建及读回，不是只查项目 header。固定 profile 为
`native.raster`（默认）或 `web.raster`；不接 pathtrace、任意 target 或隐式动态集合。
本轮已核Native/GUI空闲交付与同源结果见 [C5a记录](../../docs/development/cell-editor-cli-c5a-evidence.md)；
UI Canvas文字/Web浏览器/听觉不在本轮通过范围，实际提交身份见Git。

连接已有 GUI/headless 时，flags 决定 profile/输出，JSON 只提供原读取的完整 context 和 PR：

```bash
cell_editor_cli --session SESSION_STARTUP_ID --json validate --profile native.raster --file /Volumes/App/codex/Cell-editor-cli/c5a/requests/source.json
cell_editor_cli --instance GUI_STARTUP_ID --json publish --profile web.raster --output /Volumes/App/codex/Cell-editor-cli/c5a/output/demo.cellapp --file /Volumes/App/codex/Cell-editor-cli/c5a/requests/source.json
```

body 为 `{ "expected_context": ..., "expected_revision": ... }`，不另带 method/profile/output。
这两个命名命令经同一 Checked codec；raw/batch 使用正式单层 Checked 内的
`validate_saved {profile,expected_revision}` / `publish_saved {profile,expected_revision,output}`，
output 是 `{path,overwrite}`，包括明确的 false。Native 与 CLI 均要求 profile 为字符串、
output 为对象；profile 单键 map、output array 与重复/未知/缺失输出字段拒绝，不经 Value
last-wins。未知 profile/字段、坏路径和缺 context 拒绝；
不会查询最新 baseline 修复旧输入，原 operation 等待、Pending/Unknown 与不重放规则保持。

单次本地命名调用有意使用可信 CurrentSaved adapter：

```bash
cell_editor_cli --project /Volumes/App/codex/Cell-editor-cli/c5a/qa/Saved.cell --json validate
cell_editor_cli --project /Volumes/App/codex/Cell-editor-cli/c5a/qa/Saved.cell --json publish --output /Volumes/App/codex/Cell-editor-cli/c5a/output/local.cellapp
```

它默认 `--source saved`，只惰性打开一次 ReadOnly Provider，在该调用中捕获当前已保存基线，
使用相同 D5/交付服务；不接受旧 CLI startup context、`--source author`、`--file`/JSON/非空
pipe body或异步等待参数。Terminal 不等待不存在的 body。CurrentSaved 没有 wire variant、
新 writer lease 或回执 registry；`--project request`/batch 不能把 Checked 请求降级到它。
其它 C3 `--project` 命令默认 author 的行为保持。

允许当前已确认作者状态 dirty，但包的标题、metadata、入口与正文来自原 Saved root；标题
也使用同 PR 的 Saved Catalog，而非 opening Manifest 或 dirty Settings。原 author cursor
在读取/构建/交付之间改变、Head 或当前权限失效时拒绝，不自动重建/重基线。它不调用 Save、
Undo、discard 或 Run，不创建执行批准；GUI 既有 autosave 策略仍独立，不能因此绕过旧 context。

Native 输出必须为项目外、4096 UTF-8 字节以内的绝对 `.cellapp` 路径，不用 lossy 字符串
替换原生非法字节。默认 no-clobber 在原子安装时保证；只有显式 `--overwrite` 才替换已有
外部文件；输出父目录须已存在。包字节不走 JSON，worker 只暂存并同步文件，最终核原 Session/source 后在 Host
安全点安装；Busy 保留原 candidate/Pending，不重建。GUI Native picker 只选新文件，Web
下载适配也不继承 Native filesystem 的原子/目录同步保证。

结果单独报告 `build` 与 `delivery`：validate 成功的 delivery 为 `not_requested`；构建完成
而交付失败仍保留原 report。文件已安装后 cleanup 或目录 fsync 失败，保留
`delivered:true`、必要的 `durability_unknown:true` 与 receipt 的 output/bytes/sha256，不能
冒充文件未写入。`retry_safe:false` 不是自动覆盖/重试授权。早期构建错误保持原 BridgeError，
不虚构 report。profile 只选制作目标，不代表浏览器/播放器实际运行已通过。
来源核验的已知 permission_denied/revision_conflict/recovery_required/cancelled 等 code
按原 Port→BridgeError 映射进入 delivery error/diagnostics，沿用原退出分类；普通交付 I/O
使用 publication_delivery_failed。不能用单个“发布失败”抹去已知错误类别或已安装事实。

## 项目生命周期与资源交换（C5b 本轮macOS验收完成）

本节对应新隔离源码的实际接口；已核自动/Native/三类GUI导入保存冷开与剩余新候选connected GUI export实际验证见
[C5b 记录](../../docs/development/cell-editor-cli-c5b-evidence.md)。不继承 C5a 通过或将
私有 snapshot 当验收提交。下列输入继续使用同一正式 Request codec、原 operation
get/wait/ack 与原 opaque plan；CLI 不读源包正文入 JSON，不写项目目录或自建 staging。

| 命令 | 连接 GUI/headless 的输入与含义 |
| --- | --- |
| `import3d prepare` | 原 expected_context + path/destination/label/expected_revision，正式 glTF/GLB converter 返回原 prepared/review |
| `import3d cancel [HANDLE]` | 原 expected_context + prepared，仅取消原未消费准备；不是 Undo |
| `function-package prepare` | 原 expected_context + path/destination/resource_path/display_name/expected_revision；正规 `.cellfn`，目的 `.cellfunclib`，导入不授执行权限 |
| `function-package cancel [HANDLE]` | 原 expected_context + prepared，沿原 ImportRun cleanup |
| `function-package catalog` | 只读 `{project,expected_revision}`，返回正式静态目录/来源，不批准运行 |
| `package import prepare` | 原 expected_context + path/destination/expected_revision，经 Core `.cellpack` 密封候选图 |
| `package import apply [HANDLE]` | 原 `command apply` 的同一输入/处理；明确确认一次原计划，不是一键 prepare+apply |
| `package import cancel [HANDLE]` | 原 expected_context + prepared；handle 不能跨 import 种类/会话使用 |
| `package export` | body 为 selection/source/expected_revision/expected_context，flags 给 `--output ABS.cellpack [--overwrite]`，source 明确 author/saved |
| `project settings` | 只读 `{query:{project,expected_revision}}`，原正式 SettingsView 包括 manifest_hash，结果添加原 whole context |

命名 body 不加 method。取消/Apply 的 handle 可由命令参数或 body 的 prepared 给出，不能
同时出现。raw/batch 则使用原单层 Checked 的正式方法 `import3d_prepare/cancel`、
`function_package_prepare/cancel`、`resource_package_prepare/cancel/export`；Settings 与
function catalog 是只读 Request。裸 revision-only import 写现在明确拒绝；原 MCP/tool
适配也升级完整 context，不留较弱 Native 旁路。

Native destination/selection 使用窄严格 entry decoder：仅 project/id、asset/id 或
folder/path 的 exact 两字段对象，重复/未知/缺字段和错误形状拒绝；destination 不接受
asset。export selection 1..2048 项。source 只接受字符串 author/saved，output 只接受
`{path,overwrite}` 对象；`.cellpack` 与既有 `.cellapp` 分别验证，不能互换扩展绕过。
源文件须为规范绝对路径，glTF/GLB 沿原外部依赖校验与预算；`.cellfn` 原 1..16 MiB、
无 symlink 正规 FD reader 保持；`.cellpack` 沿同私有 bounded reader 与 Core 512 MiB
上限、原 Host aggregate staging/review/receipt 预算，不扩大每类或累计容量。

prepare 不改变作者 cursor/history/Published Head。Apply 只接受同一次密封候选与原 cursor，
完整 Diff 在接受前经 Core 8 MiB（预留 64 KiB）回执预算检查；不截断成功 Diff。已接受的
迟到结果仍消费；Unknown 用原 opaque ticket 读取 Core 原完整 edit_receipts，不凭 Published
Head 猜 NotApplied/取消。Applying/Unknown、清理失败继续保留原 Session/cleanup/reservation；
显式 ACK 不等于取消、恢复或重放授权。close 先排原未消费准备清理，未解决不释放 writer。
prepare 失败且未暴露 Apply handle 时，原 run 清理确证后，父 operation 才能返回已知失败
phase `preparation_failed_cleanup_confirmed`，保完整 original_error/原 context，并允许显式
ACK；不是 Applied/Accepted，不提供 Diff。cleanup 子 attempt 失败则为已知失败 phase
`cleanup_failed`/reservation_retained:true（CLI1），该 attempt 可 ACK，父 lease 仍阻 close，
须显式重试同 run cleanup。Unknown Apply 不适用，原 exact apply operation 继续保留，
只消费 Core 同 ticket 的完整原 Accepted receipt；清理/ACK 均不得替代未知结果解决。
若 exact、已授权的本次 close 确实排了原 Prepared 清理，原 operation 是 Completed，内层
result 为 `status:failed, close_accepted:false, cleanup_queued:true`，diagnostics.code=busy，
保原 context/retry_safe:false，CLI 退出1。它未接受关闭、不是 Unknown；原清理排空后须
显式再发一次 close，不能自动重试或刷新 context。普通作者工作 active 的 Busy/Pending
仍为7。GUI/signal pause 可自动排原准备清理并 drain；未知 import 继续阻止关闭/切换。
GUI ProjectIntent 在授权后、Provider callback 前拒绝 Unknown；Known Prepared 先原清理
并 Busy，callback 尚未调用，不允许以换项目清掉原 staging/作者结果。

资源包 export 复用 GUI 的同一 Core 导出与 actual-closure evidence：author 包含已确认
未保存正文；saved 只改变正文/精确 pins 的读取，selection/path/name/tags 仍来自同次当前
Catalog，**不是 C5a Saved-main 的历史 metadata 根**。report 只含原 Project/PR/source、
asset_count/bytes/sha256/creates_execution_approval:false，结果分开 export 与 delivery，
大包字节与非 wire evidence 不传 IPC。最终安装仍核原 Session/generation/PR/cursor、当前
实际闭包权限，Busy 保原 candidate；默认 no-clobber、显式 overwrite、已安装后同步失败
保 delivered/receipt 的合同同既有 Native 文件交付，不创建运行批准。

同不可变Port读的Busy窄修复用原retry_immutable_session_read，最多九次并保原取消、
project/PR/cursor/asset/pin/role/max_bytes；非Busy立即返回，不重新whole-export/refreeze，
不重试写入。worker用同一SourceLease预检，poststage/final-install保原candidate策略不变。
对应memory-first-authoring exact1已通过；该测试时新候选实际GUI导出尚待，旧两个
FailedBusy仍保留。后续C5b已核Author/Saved各一次完整交付、正常退出与正式cold补后态并
提交f45a2ad9，不能把单元回归或旧FailedBusy改写为当时实际成功。

C5b 封存版 CLI 使用以下独立本地入口。当前创建与打开见[原生文档分区工程](#原生文档分区工程)。

```bash
cell_editor_cli --project /Volumes/App/codex/Cell-editor-cli/c5b/qa/New.cell --name New --json project create
cell_editor_cli --project /Volumes/App/codex/Cell-editor-cli/c5b/qa/New.cell --write --json project open
cell_editor_cli --project /Volumes/App/codex/Cell-editor-cli/c5b/qa/Saved.cell --json package export --file /Volumes/App/codex/Cell-editor-cli/c5b/requests/selection.json --output /Volumes/App/codex/Cell-editor-cli/c5b/outputs/export.cellpack
```

create 经同一 Provider 原 lifecycle Create，返回 closed_terminal、原 command_id 与
Created/CreatedNeedsOpen/Rejected/Unknown，不伪造 live endpoint；Unknown 不自动重试。
CreatedNeedsOpen 表示创建已成立，不能改为 Rejected/再建。open 必须 `--write`，就是原
前台 session serve；用其实际 startup ID 后续连接，headless 始终固定 binding，不 rebind。
GUI create/open 不给 `--project`，body 是原 ProjectIntent 的 locator/access/
expected_session_generation，由 GUI lifecycle sequence/generation attach；它在 batch 中
必须为最后一步，所选 headless 不支持这些 ProjectIntent。

local package export 默认 Saved，经一次惰性 ReadOnly Provider 绑定与同一产品 helper。
它允许 file/stdin **selection-only** JSON `{"selection":[...]}`，严格 1..2048 typed entries，
不接受 context/PR/source/output/method 等历史或 Native 字段，也拒绝等待控制；显式 author
为 Unsupported5。没有新增 Native CurrentSaved Request、writer lease、包解析器或文件 writer。
其它单次 `--project` 仍不能导入/Apply。`project settings` 的本地 author 视图也来自正式
Port/manifest_hash；`--source saved` 明确 Unsupported5，不能用当前设置冒充 Saved 投影。

修改设置仍使用原 `command prepare`，不新增另一写入口：从上述读取保留原
manifest_hash/context/PR，将 `update_project_settings` 的 expected_manifest 设为原 hash，
settings 给完整 name/author/description/version/icon/main 六字段对象。main 必须出现，
明确 null 才表示清空；重复/未知/缺失字段、array/map-enum 等错误形状由 Core 字段 codec
拒绝。业务值与入口资源仍经 Project 正式验证，CLI 不自动查新 hash/context。
准备/审阅后 `command apply` 接受一次作者事务，Undo/Redo 使用同一历史；随后显式
`project save-settings` 发布设置，不将 Accepted 或 prepare 当作已保存；目标 GUI 既有
autosave 策略独立，CLI 不为这条命令隐式 Save。该字段 decoder
只约束原 Command，既有 DB/Manifest 默认值及 Serialize 顺序/值保持。

## 保存配方检查与渲染（C5c）

Native `recipe inspect|render` 只从明确 `--project` 的 Saved Recipe 调原专用 API，
在 LocalTransport/Provider 创建前单独分派；没有 GUI/headless RPC、batch recipe 或作者
写入。本新增CLI范围的Native实际、独立解码与效果门已核；gui=false/未执行GUI，
不追加未改GUI renderer门，OIDN SDK未验。最新父修候选inspect/Compact4 PNG/不覆盖已核，
代码与验收记录按同一独立阶段提交交付，见
[C5c记录](../../docs/development/cell-editor-cli-c5c-evidence.md)。

```bash
cargo build --locked -p cell_editor_cli --features pathtrace --target-dir /Volumes/App/codex/cell-runtime/native-target
cell_editor_cli --json recipe inspect --project /Volumes/App/codex/Cell-editor-cli/c5c/qa/Recipe.cell --recipe-asset ASSET_ID --out /Volumes/App/codex/Cell-editor-cli/c5c/outputs/new-inspection
cell_editor_cli --json recipe render --project /Volumes/App/codex/Cell-editor-cli/c5c/qa/Recipe.cell --recipe-asset ASSET_ID --out /Volumes/App/codex/Cell-editor-cli/c5c/outputs/new-render --job-timeout-secs 900 --abi compact4 --format png
```

原 Options parser 仍唯一决定 ABI compact4/extended8、1..3600秒deadline（默认900）、
png/exr（默认png，exr仅render）及显式 `--oidn-library ABS_PATH`；`--job-timeout-secs`
不是 transport `--timeout-ms`。不提供尺寸/SPP/batch/曝光/材质/降噪参数覆盖或 Player
profile。OIDN 需 CLI `oidn` feature（转原 Editor feature）和原显式库/配方条件，缺失
明确失败，不自动 Off。完整颜色/预算/取消/报告合同见[原专用入口](../cell_editor/docs/render-recipe-cli.md)。

CLI `default=[]` 时，合法命名调用 Unsupported5，在 execute 读取 stdin/访问 Provider
之前返回；pathtrace 开启后只接受 Saved，显式 author Unsupported5。连接/session、
file/JSON body、no-wait、transport timeout、output/overwrite 明确拒绝。终端按空 reader，
pipe 检一个字节确认无 body；项目/out/OIDN 路径须无损 UTF-8。输出是项目外新目录，
保原 partial image/report、no-clobber 和 report.json 最后完成标记，不能套单文件覆盖。

机器结果用原 report_path/warnings 与既有 CLI envelope；正式 inspect/render report
schema1 由原 helper 写，不从 human stdout 或报告反解析造回执。原 RenderFailure 由
RecipeExecution 持有，main 在输出/失败/退出前保活；unsettled 仍按原 owner 退出，
库调用者可用同 token 取消并 await 原 future/retain retry_drain，不能丢 future 假装取消。
error 的 gpu_unsettled/denoise_unsettled/retained_denoise_known_peak_bytes 来自原 getter，
不是新 Pending 或重放许可。≤512MiB 已知 layout 子集不等于完整 loader/RSS/driver/
lifetime 预算，原 Missing 继续保留。CLI 的新 default 空 feature 也没有关闭既有 Editor
默认作者/GUI 传递依赖，不代表后续发布 profile 已收口。

## 独立 CLI 发行（C7 本轮macOS限定范围完成）

`scripts/package_cell_editor_cli.py` 负责固定 bin/helper 目录、helper-first 编译 pin 与 managed 更新。默认作者与可选 runtime/pathtrace/oidn 以实际 Cargo feature 声明为准；deployment manifest 不授执行。最终2244两包、受影响Native、final payload managed update与G0/G1 installed GUI闭环已核；旧a47 OS14/Recipe保原窗口。X1/X2、Developer ID公证、Native Pending Cancel/OIDN SDK/完整RSS未验，代码与记录按同一独立阶段提交交付，见[发行合同](../../docs/development/cell-editor-cli-distribution.md)、[C7 记录](../../docs/development/cell-editor-cli-c7-evidence.md)与[验收矩阵](../../docs/development/cell-editor-cli-c7-acceptance.md)。

## 原运行控制与无窗口试跑（C6）

CLI可选 `runtime=[cell_editor/headless-runtime]`；默认关闭，合法命名run/runtime/execution
在读取body/Provider前Unsupported5。enabled调用须显式已有 `--instance` 或 `--session`，
`--project`独立读取不能启动Run；原Run/operation/grant ledger不变。本轮macOS限定范围的
自动、Native、共享wasm与最终GUI验收见[C6记录](../../docs/development/cell-editor-cli-c6-evidence.md)。
旧channel四profile、source-conflict GUI、父Busy smoke及最终7d3诊断/GUI各保原身份；
有限guest非零→Stop排空不证明Stop当刻kill，未观察到准备sequence时未发送CancelStart。

```bash
cargo build --locked -p cell_editor_cli --features runtime --target-dir /Volumes/App/codex/cell-runtime/native-target
cell_editor_cli --session SESSION_STARTUP_ID --json run start --file /Volumes/App/codex/Cell-editor-cli/c6-prep/requests/start.json
cell_editor_cli --session SESSION_STARTUP_ID --json run observe --file /Volumes/App/codex/Cell-editor-cli/c6-prep/requests/observe.json
cell_editor_cli --session SESSION_STARTUP_ID --json run stop --file /Volumes/App/codex/Cell-editor-cli/c6-prep/requests/stop.json
```

| 命名入口 | body合同（不用method/intent/context覆盖原协议） |
| --- | --- |
| `run start` | 原Start字段，保explicit expected_revision与可选原debug开关 |
| `run test-ui` | 原asset/expected_revision |
| `run observe` | 明确run，允许null；不按省略值选择另一Run |
| `run pause/resume/stop` | 原exact run |
| `run cancel-start` | 原preparation sequence；取消原token、消费原完成 |
| `runtime ui` | 仅 `{intent:<原UiObserve/UiPerform/Interfaces/显式revoke RuntimeIntent>}` |
| `runtime debug` | `{control:<原DebugIntent>}`，保run/task/host/core/source/readback等原lease |
| `function-package execution grant/revoke` | 原project/session_generation/source/package_digest/expected_revision等字段；省action/method，正式verify后才grant/revoke |
| `run graph-trial` | 仅explicit `--session`；`{expected_context,selection}`，完整AuthorContext及strict7中立选择 |

**普通 Runtime/Debug/UI/FunctionPackageExecution 为plain原Request，不接
expected_context/Checked**，不要套作者命令包装。原run/owner/object/region/input/grant/
debug lease须保持，作者cursor变化可让source_stale，却不能仅凭旧作者context禁止Stop。
start保原PR，执行权限仍当前核查；import/catalog/static合同不自动批准函数执行。

唯一特殊graph-trial是原单层Checked `headless_graph_trial`，selection恰好project、asset、
project_revision、document_revision、definition、graph、selected七字段；selected必须
出现且可null，Native/CLI同map-only decoder拒重复/未知/缺字段/array。不生成GUI选择，
GUI/MCP不advertise；内部RuntimeIntent的同名变体skip_deserializing，CLItyped入口也
早拒内部变体，不能raw Runtime绕过独立Checked路径。raw/batch仅同feature-gated闭集，
不放行任意ViewIntent/MCP；原wait/no-wait/ack不自动取消、重放或刷新来源。

Headless原Session惰性装runtime；默认作者查询/编辑不建RunUi/GPU/audio。运行准备和GUI
同author_run_service、真实EUIregistry/完整player_input验证；service与normal均委托原
Player drive_frame，只有normal turn输入模拟时间。service/observe/poll时间为0，可消费原
完成/ready工作但不铸normal时间；serve按约60Hz固定step与下一deadline
睡眠（最多10ms），每到期最多一步，不按RPC计数推进或做catch-up burst。`--timeout-ms`
只管客户端响应等待，不是模拟delta或Run取消。

实际capability只声明logic/UI模型/Scene模型/neutral trial和显式批准的函数，没有GPU
presentation、offscreen renderer或physical audio。UI动作沿原语义路由、敏感value为null、
过期/paused/隐藏/禁用拒绝；原debug授权/lease/脱敏保持，未装配private投影Unsupported。
fault保stage/tick_attempted/完整partial_tick；输出保原screen/console channel及消息顺序，
相同文本不去重；接纳start才清累计队列、拒绝不清，observe snapshot不是新delivery。
队列有明确output_dropped，不能把有界
展示缓冲称完整历史。observation另给原diagnostics_total与bounded4096诊断窗，保原
RuntimeError.kind、完整typed scope/source及可空library_error.kind/code（≤256）；
message/field/path/reference/private值脱敏，不授debug/capture/grant。所有Run控制不Save/
discard/修改作者history。

helper排空读原supervisor active_jobs/owned_credits，不能以TaskHost.pending空或Stop已调用
判断安全退休。原execution/output guard实际析构后才退观察数；Host保原stopped/failure/
failed-start直到child与credits均0。sticky quarantine即使settled仍禁新launch，不得换Run
清除。这里不新增helper/VM/loader/ledger/声音算法；OS/原runner分层测试、旧Native矩阵
与最终7d3候选GUI各单列验收，代码与记录按同一独立阶段提交交付。

## 批处理（C4c）

C4c 的 `batch --file PATH` 只编排既有 typed Request/回执，不新增作品写入路径；本阶段
完整测试、GUI/Headless 三域与新 GUI 重开门禁见
[C4c 记录](../../docs/development/cell-editor-cli-c4c-evidence.md)，尚不由命令示例推导通过。

```bash
cell_editor_cli --session SESSION_STARTUP_ID --json batch --file /Volumes/App/codex/Cell-editor-cli/c4/c4c/requests/status-save.json
cell_editor_cli --instance GUI_STARTUP_ID --json batch --file -
```

`--file` 必须明确给出，`-` 表示 stdin；`--project` 在打开文件/Provider 前返回 Unsupported/5。
默认选择继续只发现 GUI，`--session` 精确选择已有 headless。整批只选择一次 Instance，
不会重发现、换 Host、启动 writer 或连接失败后回退另一模式。第一个 literal expected_context
或正式 context-bearing 结果固定 ProjectId/session_generation；合法 discard/restore 可改变
作者 epoch，后续请求仍必须使用其真实新来源。

输入格式为 `cell.automation_cli_batch` v1。下面明确读取原状态，再明确保存，没有隐式步骤：

```json
{
  "schema_id": "cell.automation_cli_batch",
  "schema_version": 1,
  "steps": [
    {"id": "observe", "request": {"method": "session_status"}},
    {
      "id": "save",
      "request": {"method": "save_all"},
      "bind": {
        "/expected_context": {"step": "observe", "pointer": "/receipt/result/context"},
        "/expected_revision": {"step": "observe", "pointer": "/receipt/result/context/published_revision"}
      }
    }
  ]
}
```

每步仅含 `id`、`request`、可选 `bind`，各层拒绝未知/重复键。id 是大小写敏感、唯一的
1..64 字符 ASCII 标识，以字母开头，其余只允许字母/数字/下划线/连字符。bind 的 key 是
destination JSON Pointer，值为 `{step,pointer}`，只引用更早完整成功步骤的原
`CliOutcome.value`，不针对外层 reply envelope，也不隐式展开 receipt。

Pointer 使用 `/`、`~0`、`~1` 规则，source 可用明确的规范数组下标，不能搜索、排序、追加
或自动选最新；空 source pointer 表示整个原 value。destination 只能填已有父对象中的
缺失属性，连 null 都不能覆盖；禁止根替换、数组插入、重叠目标、method/request 容器替换
及 expected_context 片段拼装。expected_context 必须整份复制；apply 的 prepared/context
分别引用同一次原 prepare。绑定从不修改原结果、刷新旧基线或拼出新的 Principal。

无 binding 的完整 literal Request 在发现 Host 前即走原严格 codec。含 binding 的模板仅能
预检不依赖结果的 method/引用结构；构造完整后才走同一 codec/Closed facade，不复制领域
schema 来假装预知动态参数类型。后续模板错误可以出现在成功前缀之后，该步不派发，也不
自动撤销、保存或丢弃此前已接受修改。

| 预算 | 上限 |
| --- | --- |
| 输入、单步完整构造请求 | 各 4 MiB，JSON 深度沿用 128 |
| 步骤 | 1..64 |
| bindings | 总 256，每步最多 64 |
| source/destination Pointer | 各 512 UTF-8 字节、32 tokens |
| 原单步 transport 结果 | 16 MiB |
| batch 结果/stdout | 按 compact JSON 计费，两种展示的实际 stdout 均不超过 64 MiB，`--json` 含原信封；每步前预留完整最大原结果与元数据，另留 128 KiB 摘要空间 |

引用值先计费后复制；结果空间不足时在下一步派发前停止，保留全部已收回执，不截断成功
Diff。batch 的 human 输出也使用 compact JSON 表示同一 value，普通单命令的 pretty 展示
保持原行为；机器消费者使用 `--json` 获得原信封。`--timeout-ms`/`--no-wait` 沿用原单步 operation 等待规则，Pending/Unknown/超时立即
停止且保留原 ID，不重发、不自动 ack。SessionClose 只能为最后一步。保存、discard、restore
都须在文件中明确出现，没有整批原子或自动保存承诺。
这里约束 batch 自己发出的请求；选定 Host 已明确配置的既有自动保存策略仍独立运行，
batch 不暗改该策略。接受、恢复同步和 Published 的实际状态仍以原 Session 回执为准。

stdout 仍是一个原 `cell.automation_cli_reply` v1，`value.batch` 包含
`status,target,total_steps,successful_prefix,stopped_at,not_started,exit_code,steps`；每个
step 保留 `index,id,dispatched,exit_code,value` 和必要的 error。status 为 completed/
stopped/rejected；`stopped_at` 使用从 0 开始的 index。进程退出码为首个非零步骤退出码，
全部完整完成为 0；静态拒绝时 target 为 null、steps 为空。

`dispatched` 仅表示已交给原 Transport.request，不证明 Core 接受/未接受。一个退出 1 的
步骤仍可能保留 `known_core_outcome:true,status:applied` 的原证明；它不属于完整成功前缀，
却不能被改写成 NotApplied 或自动重放。逐步摘要也不能替代原 Diff 或 accepted/saved/
recovery-synced 证据。

## 读取与回执命令

| 命令 | 请求与结果 |
| --- | --- |
| `instances` | 发现已有 Editor 实例 |
| `attach` | 确认连接与 Host 身份 |
| `project info` | 复用原 `state` 查询，观察当前项目/编辑器状态 |
| `capabilities` | 返回 Host 的原能力与 schema 声明 |
| `asset list` | JSON 输入 `{"query": ...}`，使用原 Catalog 请求 |
| `document query` | JSON 输入 `{"query": ...}`，使用原领域查询 |
| `document discover` | JSON 输入 `{"query": ...}`，使用原领域能力发现 |
| `project entrypoint` | JSON 输入 `{"query": ...}`，使用原入口查询；`entrypoint` 是同义入口 |
| `operation get OPERATION_ID` | 单次读取原 operation，不自动等待或 ack |
| `operation wait OPERATION_ID` | 在给定期限内等待原 operation，不重发原请求 |
| `operation ack OPERATION_ID` | C4c 显式确认已归档完整结果的原 receipt，转为原 tombstone 摘要，不改变作品 |
| `request` | 接收原 typed Request JSON；读取/严格checked作者与可选runtime原plain lease合同，只有trial新增Checked |

连接模式的 `capabilities` 描述选定 Host 的能力，其中可能包括写入和运行工具；独立模式只声明
本地只读 Host 实际可用的集合。
读取集合为 `Attach`、`State`、`Capabilities`、`Catalog`、`Query`、`Discover`、
`Entrypoint`、`Operation`；C4c 另接显式 `OperationAck`，C4b 接入的 `SessionStatus` / `RecoveryCandidates` 与生命周期 checked
请求见上节。写入仍只接纳本 README 列出的 checked 作者请求，Host 声明其它能力不代表 CLI 已开放它。
C5a 的 validate_saved/publish_saved 同样要求原 Checked 来源，但属于保存来源制作/外部交付，
不成为作者写入，也不放宽 raw CurrentSaved 或其它生命周期入口。
权限仍由原 Host/Session 决定，查询结果不会绕过当前项目权限。

C4c 的 `operation ack ID` 仅确认原已终结、可确认 receipt，不需要 Checked 或作者 context。
命名命令不接收 JSON、等待或 `--no-wait` 参数；raw/batch 可明确使用
`{"method":"operation_ack","operation":"ID"}`，ID 长度须为 1..128 字节。
服务端原 `acknowledge` 拒绝 Pending/Unknown/仍不确定结果，客户端不自动 ack、重放或提高
原 128 个完整 receipt 容量。成功形状为 `{operation:原ID,acknowledged:true,session_generation}`，
要求确切三个字段、原 ID、acknowledged=true 与整数 generation；不包含完整 receipt。
断连、替换 ID 或不完整 ack 回复保留原 ID 为结果未知，先查询同一 operation，不重放确认。
确定 ack 成功后，get 只能读取原 tombstone 摘要。它证明回执生命周期确认，不能
冒充原作者写入成功、完整 Diff 或 retry 授权。调用者应先归档完整结果再明确确认。
C3 `--project` 继续在 Provider open 前拒绝 ack；同一 batch 中只有明确 ack 步骤才会发出。

raw Request 的未知 method/不合法 schema 返回输入错误（退出码 2）；符合原 schema 但超出
当前读取/checked 作者集合的请求返回当前阶段不支持（退出码 5），两者均在实例选择和连接前拒绝。

输入命令从 stdin 读取 JSON，或用 `--file PATH` 读取文件；`--file -` 显式选择 stdin。
参数和值使用独立参数（例如 `--instance ID`），`--json` 和 `--instance` 可放在命令前后。
输入上限为 4 MiB；本地语法、大小、嵌套深度、重复键、未知字段和类型不匹配返回输入错误
（退出码 2）。嵌套对象的未知字段同样拒绝，字段合同复用原 Request codec；Host 执行查询时
返回的资源预算耗尽仍是该查询的确定失败（退出码 1）。`asset list`、`document query/discover` 与
`project entrypoint` 的 body 使用原 `{ "query": ... }` 结构，不附加 `method`；`request`
使用包含 `method` 的完整 Request，不是包含 grant/instance 的传输 Envelope。
领域参数和完整身份以 `capabilities` 返回的 schema 及
[自动化接口](../cell_editor/docs/automation.md)为准。

例如，通过 raw Request 读取同一个状态：

```bash
printf '%s\n' '{"method":"state"}' | cell_editor_cli --instance INSTANCE_ID --json request
cell_editor_cli --instance INSTANCE_ID --json document query --file /Volumes/App/codex/Cell-editor-cli/c1/requests/query.json
cell_editor_cli --instance INSTANCE_ID --json operation get OPERATION_ID
cell_editor_cli --instance INSTANCE_ID --json operation wait OPERATION_ID --timeout-ms 30000
```

## 严格作者命令（C2）

这些命令连接选定 GUI 或 `--session` 长会话的原 Session。写入前 CLI 要求 `capabilities` 声明
`strict_author_context:true` 和 `checked_request_method:"checked"`；旧 Host 返回不支持，
不会接收随后作者请求。缺少 `expected_context` 的分组命令返回输入错误（退出码 2），
未包装的 raw 旧写返回不支持（退出码 5）。

| 命令 | JSON body |
| --- | --- |
| `command prepare` | `command, label, expected_revision, expected_context` |
| `command apply HANDLE` | `expected_context`；HANDLE 为原 Host 返回的 opaque prepared ID |
| `command apply` | `prepared, expected_context` |
| `project save` | `expected_revision, expected_context` |
| `document save` | `asset, expected_revision, expected_context` |
| `history undo` / `history redo` | `expected_revision, expected_context`；body 不另带 `redo` |

`asset list`、`document query/discover` 与 `project entrypoint` 完成结果中的 `context` 来自
同一次读取前后的来源复核。它包含 `host_startup`、`session_generation`、`project`、
`published_revision`、`author_cursor`；最后一项也必须存在，PublishedOnly/ReadOnly 时可为 null。
客户端将整份值原样放入 `expected_context`，同时保留原 `expected_revision`、完整 SemanticRef
和领域 document revision。Prepared 完成结果也包含该计划的 `context`；apply 原样携带它，不能为绕过冲突换成新值。

```bash
cell_editor_cli --instance INSTANCE_ID --json command prepare --file /Volumes/App/codex/Cell-editor-cli/c2/requests/prepare.json
cell_editor_cli --instance INSTANCE_ID --json command apply PREPARED_ID --file /Volumes/App/codex/Cell-editor-cli/c2/requests/context.json
cell_editor_cli --instance INSTANCE_ID --json project save --file /Volumes/App/codex/Cell-editor-cli/c2/requests/save.json
```

raw `request` 支持正式 `{ "method":"checked", "expected_context": ..., "request": ... }`，
或带 `expected_context` 的扁平原作者请求；两者经同一 codec 归一到单层 Checked。
内层原有 Prepare/Apply/SaveAll/SaveDocument/History；C4b 增加上节显式 Settings save、
discard、close、restore/reconcile。checked 不得嵌套或包装读取。
Host 校验原 startup、Session generation、ProjectId、published revision、author cursor，
并在原 opaque plan 应用时再次核对来源、权限与当前 Host 准入；旧 context 返回来源或版本冲突。

查询、prepare 不改作者权威；确认后 `AcceptedInSession` 表示原会话接受修改，不表示已保存；
发布仍经正式 save 路径，可能来自显式请求或 Host 既有自动保存策略。Undo/Redo 使用同一项目历史。
GUI Draft、未决作者操作或权限变化导致明确拒绝，
CLI 不替用户确认/丢弃 Draft、不改写基线、不重放未知写结果。

项目生命周期只按C5b明确原ProjectIntent/localcreate/open入口；运行只按C6可选闭集，
任意视图或完整MCP仍在连接前拒绝，raw `request`不能绕过feature/Host gate。
`--project`不隐式取得作者writer或Run；C5a/C5b/C5c可信本地例外各用原产品helper，独立
writer须显式 `session serve --project PATH --write`（或原open别名）及精确`--session`，
不自动接管或换绑。

## 等待、输出与退出码

可异步完成的查询默认等待其原 operation，默认和最大期限均为 30,000 ms。
`--timeout-ms` 接受 0..30,000；0 表示不追加等待时间。`--no-wait` 仅用于输入型查询或
`request`，收到 Pending 即返回原 operation。`operation get` 固定单次查询；
`operation wait` 显式等待，不接受 `--no-wait`。
`--timeout-ms` 仅用于输入型命令或 `operation wait`，不能与 `--no-wait` 同时指定。

期限结束保留 Pending/Unknown 和原 operation ID，返回退出码 7；CLI 不自动 ack、重放请求
或把“已交接”当作查询完成。后续使用 `operation get/wait` 查询同一 ID。
等待中断连、Host 回执无效或返回其它 operation 时保留原 operation 身份并报告结果未确定，
不能将连接错误当作原操作确定失败。

脚本应使用 `--json`。普通调用 stdout 只输出一个既有 `cell.automation_cli_reply` v1 JSON 信封，
`value` 保留原结果或类型化错误；诊断写 stderr。其外层形状如下：

```json
{
  "schema_id": "cell.automation_cli_reply",
  "schema_version": 1,
  "value": {}
}
```

前台 `session serve --json` 在同一 stdout 流按 JSONL 输出生命周期事件，每行仍为上述
原 v1 信封。启动并 flush 后为 `value:{event:"session_started",session:...}`；拒绝停止为
`value:{event:"session_close_refused",instance:...,error:...}`，此时 Host 仍在服务；只有完整
发布并释放后才输出 `value:{event:"session_stopped",instance:...}`。启动事件不代表之后的
作者修改已保存，close-refused 也不是原写请求的确定失败。没有固定排空超时或超时丢弃写 future。
C4b Native ingress 现使用 5 秒绝对整帧期限、100 ms 有界 read slice 与 pause-generation
检查，暂停后旧未解码连接不能恢复入队；已交接任务仍消费原结果。C4a 的旧单次 read
限制保留在其历史记录，本阶段真实缓慢帧/暂停取消现场见 C4b 记录。

| 退出码 | 含义 |
| --- | --- |
| 0 | 确定成功 |
| 1 | 其他确定失败 |
| 2 | 参数、输入或 schema 错误 |
| 3 | 权限不足或只读拒绝 |
| 4 | 冲突、租约问题，或显式 close 的确定未发布状态 `unpublished_state` |
| 5 | 当前阶段/平台/Host 不支持 |
| 6 | 实例发现、选择或连接失败 |
| 7 | Pending 或结果尚未确定 |

C4b 的显式 `session close` 若确定存在未发布状态，返回退出码 4，Host 继续可用；
unknown / recovery_required 仍为 7，并保留原 operation，不能当成确定失败或自动重试依据。
SIGINT/SIGTERM 触发的 close refusal 是前台服务事件，此时服务不退出，不产生新的进程退出码。

若原 typed Core 结果已知，但完整 wire body 无法交付，Host 保留已知执行结果的证明，并标明
`known_core_outcome:true`、`result_body_omitted:true` 或 `wire_error:"result_body_unavailable"`、`complete_diff:false`、
`retry_safe:false`。CLI 为此返回退出码 1，调用方不能把它当作已取得完整 Diff 的成功，也不能
重放原写入。该交付失败不把已知 Applied/Accepted 伪装成执行未知；真正的
RecoveryRequired/Unknown 仍保留原未知状态与退出码 7。
原 operation 的 ack/tombstone 摘要继续保留这些省略/不完整标记，不能在确认后伪装成完整结果。

## 验证与后续边界

C1 需同时验证参数/输入预算/白名单、真实 binary 的 stdout/退出码、同一 GUI 的 Bridge 对照、
原 operation 等待与断连行为，以及查询前后作者状态不变。实际结果和限制写入
[阶段记录](../../docs/development/cell-editor-cli-progress.md)，不以本 README 的命令示例代替验收。

C2 的严格 context、分类准入与真实连接写验收见 [C2 记录](../../docs/development/cell-editor-cli-c2-evidence.md)。
C3 独立只读实现与验收状态见 [C3 记录](../../docs/development/cell-editor-cli-c3-evidence.md)，
不以本 README 的接口说明推导已通过测试。C4a 长会话门禁见
[C4a 记录](../../docs/development/cell-editor-cli-c4a-evidence.md)；完整关闭/恢复与 batch/三域等价
分别在 C4b/C4c 验收。
`.cellapp` 发布与作者运行复用已有 Publish/Player；已发布包仍使用
[`cell`](../cell/README.md) 的检查和运行入口。配方渲染仍遵守
[专用 CLI](../cell_editor/docs/render-recipe-cli.md)的 GPU、预算和输出合同。


## 初始项目格式

当前完整项目、领域文档与关联持久化格式统一作为初始 1.0 格式，wire 版本为整数 `1`。
CLI 不提供格式兼容、升级、迁移或回退命令；旧布局、未知版本与不符合当前结构的输入
由正式 Project Provider 明确拒绝。正常保存、关闭、创建恢复与当前格式故障恢复仍使用
原 ProjectSession 和生命周期命令，不解释旧格式材料或覆盖原项目。

长CLI会话按原128活跃正文/4096小事实额度背压。客户端完整消费并留存原结果后，可
对明确终态使用公开operation ack，把正文退休为可查Acknowledged；TTL只退休正文，
不删除startup小事实。Unknown/Pending不能ACK或据此重发。读取也可能产生异步回执，
不能无限积累；这些是原Host生命周期规则，不因目录命令提高限额。
