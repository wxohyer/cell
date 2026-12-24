# Cell Editor CLI 的 Agent 接入设计

日期：2026-10-20。状态：**A0–A5 本轮核心范围已实现与专项验收；扩大回归限制及MCP/TypeScript后续范围见阶段记录**。设计源码基线：
`30d04af02f848d815be9b1083d3bc7e2f56e6d97`。

本文面向通过工具调用完成 Cell 作品任务的 Agent，定义 CLI 的下一轮增强范围。
除阶段记录明确交付的接口外，文中的 `agent` 命令、DTO 和模块名仍为提案。
当前已落地结果 profile、发现/投影、单命令编辑、严格顺序工作流、有界运行观察/检查与薄Python接入，见
[Agent 阶段记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-editor-cli-agent-progress.md)。
现有接口见 [CLI README](../../app/cell_editor_cli/README.md)，原 C1–C7 的实施与验收
继续以[既有记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-editor-cli-progress.md)为准。
阶段、指标和故障验收见[实施计划](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-editor-cli-agent-plan.md)。

## 1. 目标与取舍

让 Agent 能以少量、可预测的调用完成“了解项目 → 定位目标 → 审阅修改 → 提交 →
保存 → 运行和验证”，同时能够解释失败并从中断处安全继续。

优先级依次为正确完成任务、结果可判定、输入输出精简、减少交互轮次、易于集成。
JSON 紧凑排版本身已经存在；本轮需要减少重复信息、补齐机器契约、封装机械操作。
不以命令数量、一次调用执行所有事情或某种模型的 token 数作为成功标准。

采用以下范围：

- GUI 连接、Headless 长会话及独立只读模式使用同一能力模型，各自如实报告可用范围。
- 新增结构化任务入口；原 CLI、raw Request 和 `cell.automation_cli_reply/v1` 保持兼容。
- 所有作品修改沿同一 Project Command / ProjectSession；Agent 入口没有独立正文、
  文件 writer、Undo/Redo、Revision 或业务校验。
- 按 A0–A5 逐步交付发现、精简读取、单事务编辑、工作流、运行反馈和薄 Python 客户端；新增 MCP 映射和 TypeScript 依据具体消费方推进。
- 本轮不引入模型供应商、自然语言解析器、API Key、远程 TCP 服务、第二个常驻 writer，
  不承诺跨进程重启的 exactly-once，也不扩张 WebMCP 或自动批准外部代码执行。

## 2. 当前事实与具体缺口

| 当前基础 | 源码依据 | Agent 接入缺口 |
|---|---|---|
| GUI `--instance`、Headless `--session`、独立只读 `--project` | [backend.rs](../../app/cell_editor_cli/src/backend.rs) | 需显式组合 CLI、构建 feature、Host、授权和目标领域的有效能力 |
| capabilities 含 schema bundle、限制与部分 grant | [engine.rs](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/app/cell_editor/src/automation/engine/mod.rs)、[protocol.rs](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/app/cell_editor/src/automation/protocol.rs) | 初始发现体积大；缺按命令/领域获取、可缓存的机器描述 |
| query/discover 共用完整领域查询；节点含 properties、relations、affordances | [domain_query.rs](../../project/src/domain_query.rs)、[node.rs](../../semantics/src/node.rs) | 缺 schema-only、字段/属性投影；反复输出相同定义 |
| 查询已有 scope、kinds、limit、绑定基线的 cursor | [provider.rs](../../semantics/src/provider.rs) | 缺有总预算的分页迭代；Agent 容易把一页成功当全部完成 |
| 严格 context、opaque prepared、apply、完整 Diff 与 Session save | [engine.rs](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/app/cell_editor/src/automation/engine/mod.rs)、session_review.rs（`../../project/src/session_review.rs`） | Agent 需自行拼 DTO、复制完整引用、辨认可写属性类型 |
| operation get/wait/ack；Pending/Unknown 和 tombstone | [protocol.rs](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/app/cell_editor/src/automation/protocol.rs) | 原回执层级及保留策略复杂；缺统一机器化的后续动作 |
| batch 顺序首错停止、结果引用、完整成功前缀 | [batch.rs](../../app/cell_editor_cli/src/batch.rs) | 缺 validate/explain；跨步骤恢复需同时理解生效、交付和保存状态 |
| 可选 runtime、诊断、UI 观察及控制 | [CLI README](../../app/cell_editor_cli/README.md) | 缺面向任务的有界反馈与断线后继续观察的统一入口 |
| 已有 stdio MCP adapter | [mcp.rs](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/app/cell_editor/src/automation/mcp.rs) | 不是 CLI 全能力的自动映射；后续应复用新契约，不能另做执行器 |

已有安全边界必须保留：

- `--project` 保持只读；连接 GUI 失败不能改为离线写。Headless writer 仍由正式 Session
  lease 控制，GUI 存在 Draft 或未决操作时遵守原 admission。
- 请求 ID 用于关联，不是持久幂等键；当前 capabilities 明确 `durable_deduplication:false`。
- 当前 `--json` 已输出紧凑 JSON。退出码为 0 成功、1 失败或正文不可交付、2 输入、3 权限、4 冲突、
  5 不支持、6 连接、7 未定；具体状态仍需原回执，不能只据退出码决定重发。
- 现有 batch 不是事务：先前成功步骤会保留，失败步骤也可能已有确定生效或未知结果。
  `dispatched` 不代表 Applied，`successful_prefix` 不是唯一的恢复依据。
- 当前请求/结果上限分别为 4/16 MiB，完整 operation 最多 128 个、prepared 最多 32 个，
  prepared TTL 为 300 秒、receipt正文TTL为600秒；R3-C之后自动到期与显式ACK的小事实
  在同startup保留，4096条背压，不能在正文到期后重新接纳旧UUID。这些是资源上限，
  不是交互目标或跨重启持久去重。Core原CID事实独立保留，见
  [ADR-0038](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0038-command-result-facts-and-details.md)。

### 2.1 已有演示记录提供的成本证据

只读统计本机 `/Volumes/App/codex/Cell-editor-cli/c7/demo-connected-authoring-20261020-01/`
下的 `logs`、`call.py` 和 `edit_ops.py`，得到：

| 项目 | 实测值 | 解读限制 |
|---|---:|---|
| 现存归档 CLI 调用 | 94 次 | 包括重试、检查与修正；同名日志可能覆盖，不是完整事件流或任务最低调用数 |
| stdout 总量 | 2,785,575 bytes | 原归档字节，不是模型 token 或全部传输量 |
| 9 次 document query 输出 | 2,535,502 bytes，91.02% | 每次 21 个节点，均无下一页 |
| 单次查询输出 | 280,981–282,094 bytes | 表明少节点也可能携带大量重复定义 |
| `query-before-read-0.stdout` 的 schema / affordances / properties | 83,297 / 75,563 / 94,482 bytes | 各字段重新紧凑序列化的 UTF-8 字节；后两项属于 snapshot，不能与 snapshot 总量重复相加 |
| 显式 ACK / session status | 46 / 19 次 | 可评估 SDK 封装，不据此决定默认自动 ACK |

记录中还出现了属性类型不匹配和 observe 缺少 run 的输入失败，反映出机器输入描述与
参数衔接的价值。这些样本足以确定优化方向；吞吐、延迟、内存与 Agent 任务成功率仍需
新基准。原演示的视觉、运行验收结论不移用于本提案。

## 3. 架构与所有权

```text
Agent / 人编写的脚本 / 后续 SDK
                │
      CLI agent 子命令 / MCP 薄适配
                │
  共享 automation 契约、投影与有界任务编排
                │
  原 Request → admission / authorization / prepared / operation
                │
  ProjectSessionPort → Project Command → Domain Adapter
                │
  Document / Project / Storage Port

GUI Host 与 Headless Host 装配同一服务；GUI 自身仍走原输入和 Command 路径。
```

| 位置 | 新增或复用职责 | 禁止承担 |
|---|---|---|
| `app/cell_editor_cli` | 参数、stdin/stdout、目标选择、过程码、显示格式、离线 workflow 检查 | 领域 reducer、持久项目写入、作者基线修补 |
| `cell_editor::automation` 内按职责拆出的共享模块 | Agent DTO、能力汇总、结果规范化、别名绑定与有界任务编排；复用原 engine | 第二份 prepared/receipt 权威、复制业务规则、GUI Widget 读取 |
| `cell_project` 的查询与 Session ports | 授权后的投影、来源一致性、领域命令、事务、完整 Diff、保存恢复 | Agent 模型、CLI 参数、进程或界面逻辑 |
| 领域 Adapter / semantics | 正式操作 schema、可编辑属性、typed 参数、领域校验 | 调用方专用的隐含写通道 |
| GUI / Native / Web Host | 平台能力与真实准入、执行授权、运行资源 | 按平台分叉作品语义 |

先在现有 crate 内增加窄模块；没有证据需要新建通用 workflow crate 或把 Controller
整体搬迁。共享 DTO 与投影保持 wasm 可编译；Native CLI 可用不等于 Web IPC 已交付。
新增跨 crate 边与 wire 格式在实施阶段同步登记理由、格式基线和边界检查。

## 4. 能力发现和输入契约

拟新增 `agent capabilities`、`agent schema` 两类入口。

`capabilities` 默认只返回摘要：协议/profile 版本、Host 身份、来源/访问模式、领域、
可用操作组、限制、schema identity/hash 和 unavailable 原因。不内嵌所有 schema。
有效能力是 CLI 闭集、编译 feature、Host 实现、当前授权及目标 affordance 的交集；
全局摘要不能代替具体 target 的检查。

`schema` 按操作或领域按需返回：参数与类型、required/default、target kinds、读写影响、
所需基线、权限、来源限制、返回结构、错误码，以及经过 codec 校验的最小例子。
先覆盖真实支持的参数；现有 `SemanticValueSchema` 不能冒充完整嵌套 JSON Schema。
对有嵌套 typed DTO 的命令补齐正式 schema，不从某个查询输出猜测输入格式。

缓存分两层：静态 schema 以协议、构建/领域版本和内容 hash 为键；在线能力必须重新核验
当前 Host/项目/Principal/策略。schema 缓存命中不代表仍有写权限。离线 CLI help/schema
可说明语法，不能宣称当前项目允许执行。

机器契约采用版本化 Agent profile；保留原 raw CLI 的 v1。增加字段只能是兼容扩展，
改变字段含义、枚举判定或必需参数需显式新版本和迁移测试。schema hash、request ID、
workflow ID 都不赋予持久幂等保证。

## 5. 精简读取、定位与引用

### 5.1 投影与完整性

拟新增 `agent query`，输入仍为正式 scope/kinds/source/limit，并允许声明：

- `fields`：节点 identity、kind、label、properties、relations 等白名单；
- `properties`：具体属性名；`affordances` 为操作 ID 列表或详情；
- `schema`：默认引用，可显式请求完整描述；
- `max_bytes` 与分页预算，限制单次及聚合结果大小。

投影位于共享查询/Adapter 边界，先完成原授权与一致性校验，再形成结果；CLI 最后删除
字段只能降低展示体积，不能作为源端优化完成。第一版可只减少传输与序列化数据；是否
降低领域解析/全量投影 CPU 必须另测，后续才优化 Adapter 的有界读取实现。

身份、来源、Revision、完整 AuthorContext 或其可核验绑定，以及分页/覆盖信息不可省。
返回 `coverage` 明确属性是 selected 还是 all，`next_cursor` 表示仍有页面，`complete`
只指选定查询范围。省略字段不能解释为字段不存在。投影不进入作者比较逻辑，命令的
权威 Diff 与 prepare/apply 校验仍基于完整状态，不能被查询分页截断。

后续 iterator/`--all-pages` 必须限制 max-pages/max-bytes，沿原 cursor 绑定同一来源与
基线；中途变更返回 Conflict，保留已读部分和 `complete:false`。不得重新读取第一页
再把不同版本拼接。输出超预算需明确分页、缺失范围或错误，不能静默剪掉 JSON。

### 5.2 目标定位

精确 SemanticRef 为最终执行身份。`asset path + kind + label` 等选择器只是查询条件：
零个匹配返回 not_found，多个匹配返回有界候选及 ambiguity，不能按列表首项写入。
跨资产关系使用完整 typed ref；删除再重建的同名对象不能继承旧引用。

唯一性必须在完整、已授权的所选范围内证明，权限过滤后才能判断匹配数量。分页尚未读完、
预算耗尽或判定属性被领域明确省略（例如 `ui.omitted`）时返回 `selection_incomplete`，
不能凭当前页宣布唯一。拒绝对象的名称和计数不进入候选或错误提示。apply 使用计划已解析
的完整身份，不重新按名称匹配新对象。

A1 先返回完整 context/ref；A2 可以提供短期 `snapshot_ref`、`target_ref`、`plan_ref`
以减少 Agent 复制大对象。它们只引用原对象和完整基线，受 Host startup、Session、项目、
来源、Principal/策略、TTL 和容量限制，每次使用重新鉴权，不是 bearer capability。
只读 `--project` 的临时 Host 不返回供后续进程继续使用的 Host 句柄，仍使用显式基线和
原有可验证 cursor。句柄到期或 Host 重启返回失效，不转绑同名项目或新 Host。

## 6. 任务级编辑：plan 与 apply

拟新增 `agent edit plan` / `agent edit apply`。输入是受限的 typed intent，例如
设置已公开属性、创建领域节点、连线、重命名、移动层级；没有自由脚本或隐式自然语言执行。
每种 intent 映射既有正式 Command/Adapter；缺能力就明确 Unsupported，并在领域层补齐，
不在 CLI 直接改文件或绕过 schema。

1. query 返回目标与来源；plan 必须引用该完整基线。plan 可以解析选择器，但不能把旧
   ref 配上新 context，也不能补“当前最新值”掩盖冲突。
2. plan 调用原 prepare，返回 opaque plan 的引用、操作映射、校验、预期完整 Diff 的
   可读取位置、摘要、事务范围、所需权限和过期时间。prepare 不改变作品与历史；允许
   正常分配有预算的临时 prepared 状态。
3. apply 消费同一原 prepared 对象。预览 JSON 不能反向重建成一个新命令；不重跑 reducer
   当作“同一计划”。原 Core 单次消费、Session 身份、版本及权限复核继续生效。
   活 Host 内可保留有界 plan→原 operation 关联供重复调用查询；无此证明时拒绝/报告未知，
   不能创建第二个命令。该关联不构成跨重启幂等保证。
4. GUI 编辑、自动保存、策略变化或 TTL 到期导致计划失效时，返回 `needs_replan`。
   即使作者游标未变，Published Revision 变化也可能使旧计划失效；重新查询和计划是
   新决策，不能由内部自动重试隐藏。
5. apply 生效与 Save 发布分别返回。没有显式 save 策略就不额外发布；GUI 原有自动保存
   政策如实报告，其是否已发布由原 Session 回执/查询证明。

计划丢弃只影响尚未交接执行的候选；一旦 apply 已交接，取消请求或客户端退出都不能
证明未写入，原 operation 的迟到 Accepted/Applied 仍需消费。重复 apply 不得增加第二次
写入，不代表第一次未生效。

原 Core 已支持的一个 Command/Transaction 可以作为一个原子编辑单元；API 必须报告其
实际覆盖范围。无法纳入同一正式事务的编辑拆成 workflow，并返回 Unsupported atomicity，
不把多次 prepare/apply 标成原子。不得预先 prepare 多步，然后忽略首步造成的 cursor 变化。
当前 `ProjectCommand` 没有通用 batch variant；首期只封装一个现有 Command，不以新增
任意组合事务为前置。明确 no-op 保留原回执，不强制增加作者游标或历史。

例如，`edit plan` 的提议输入可以将完整基线和目标隐藏在短期、可核验的引用后面：

```json
{
  "schema_id": "cell.agent_edit_intent",
  "schema_version": 1,
  "snapshot_ref": "<query 返回的绑定基线引用>",
  "edit": {
    "intent": "set_property",
    "target_ref": "<query 返回的唯一目标引用>",
    "property": "ui.text",
    "value": "演示就绪"
  }
}
```

这只是待实现的协议例子；真实可写属性、值类型与目标 kind 必须来自对应 Adapter schema。
返回的 plan 应包含原 prepared/context 的绑定、解析后的完整目标、document revision、
完整 review 的可获取性及 `transaction_kind: single_command`，不能只返回一句成功摘要。

以下是**提议中的交互形状**，占位符须来自前一步真实结果，当前不能执行：

```text
cell_editor_cli --session <HOST> agent capabilities
cell_editor_cli --session <HOST> agent query --input <QUERY_JSON>
cell_editor_cli --session <HOST> agent edit plan --input <INTENT_JSON>
cell_editor_cli --session <HOST> agent edit apply --plan <PLAN_REF>
cell_editor_cli --session <HOST> agent workflow run --input <SAVE_RUN_CHECK_JSON>
```

单个公开文本属性设置先映射为一个已有 Command。多个属性只有在原 Core/Adapter 已提供
对应单 Command 时才属于同一事务，否则拆为明确的 workflow。事务成功后，workflow
另行执行已显式声明的 save、run 与检查；中间有失败不会回滚前面的编辑。
这里减少的是 Agent 手动拼装与机械
调用，不把一次工具返回等同于一次事务。

单独保存可提供 `agent save --after <EDIT_RESULT_REF> --scope project` 外观，复用原
Checked Save。必须从原结果与权威查询证明确切后态及范围，不能默默保存后来 GUI 添加的
修改；无法证明连续性时要求重新读回并由调用方决定保存。旧 raw 保存接口保持原格式。

## 7. 结果模型、恢复与回执保留

新 Agent profile 统一表达以下相互独立的维度，原 typed receipt 始终可追溯：

| 字段组 | 含义 |
|---|---|
| `completion` | Pending、terminal 或 unknown；完成 future 不代表业务成功 |
| `effect` | none、accepted_in_session、published、unknown 或 not_applicable；按方法解释 |
| `delivery` | 当前响应是完整结果、摘要、已知生效但正文未交付，或结果不可取得 |
| `durability` | 发布/恢复同步证据及确切 through cursor；无证据为 unknown，不从 idle 推断 |
| `source` | Host、Session、项目、author/saved、作者/文档/发布版本与运行来源 |
| `operation` / `result_ref` | 原 operation 与有界完整结果引用；各自生存期、可获取性 |
| `next_actions` | 明确操作及前置，如 observe_original、read_again、replan、recover_session |
| `error` / `exit_code` | 稳定 code、阶段、领域诊断、原错误及映射后的进程退出码 |

上表为概念合同，最终字段枚举在 A0 冻结并生成例子。禁止仅返回通用 `retryable:true`，
因为安全重读与重复写入的后果完全不同。新 profile 不重新解释现有 v1 的成功码。

| 已观察结果 | 允许的下一步 | 禁止的推断或动作 |
|---|---|---|
| 输入/权限/基线校验在发送前确定失败 | 修正输入、重新查询/计划；报告未发送证据 | 将“未发送”扩展为所有连接错误 |
| 只读请求已知 Failed Busy | 有次数/时间上限的重读，同步核验来源 | 无界轮询，或推广成写重试策略 |
| Pending 或发送后失联 | 观察原 operation；超时保留原身份 | 发第二个同义写请求、超时当取消 |
| 完整回执证明编辑已接受 | 消费结果；显式继续 save 或下一步 | 把未保存当作未发生 |
| 已知 Applied，但正文/Diff 未交付 | 保留生效证明，取完整结果或做权威读回 | 把 exit 1 当作未写而重发 |
| Unknown、receipt 丢失/过期、Host 重启 | 使用原 Session 恢复/对账；无法证明时明确未定 | 从 request ID、目标值相等、空 operation 表推导可重放 |
| 已发布 | 核对确切 revision/through cursor 与所需范围的发布证明；项目全部保存还需同一来源的 fully_published | 把普通 apply、recovery flush 或单独 saved_through 等式当作完整发布 |
| ACK 后 tombstone | 读取有界摘要，承认完整结果可能不再可取 | 把摘要当完整 Diff 或持久幂等凭证 |

初版 `result_ref` 优先指向原 operation 的完整 payload，不增第二份无界结果库。摘要必须
同时给出完整结果的可获得性、TTL、coverage；过大结果如需落盘，须采用显式输出路径、
不覆盖默认、权限与字节预算。仅在实现了真实导出后才能返回可下载 artifact。

ACK 由调用方显式发出。SDK 可以提供“完整读取并验证交付后释放”的可选策略，必须清楚
告知释放后的证据损失，不能在仅返回摘要后默认 ACK。Pending/Unknown 不可 ACK。
容量满需返回压力和释放建议，不丢弃未消费写结果。别名占用计入原/共享预算，不创建
额外 32 个 prepared 来绕过原上限。

拟用 `agent result get` / `agent result release` 封装原 operation 读取与 ACK；返回完整
结果时保留原 envelope 或可核验的原值，释放时明确只剩 tombstone 的事实。两者均受原
Host/Session 和当前授权约束，没有可跨 Host 复用的万能 result ID。

`recovery_synced`、`saved_through` 与 `fully_published` 分别报告。单文档 Save 可能只
发布一部分作品，即使游标等式成立也不证明其它 active/tombstone 状态已发布。项目全部
保存或关闭要用确切来源的生命周期 `fully_published` 证明；Save 回执不能与后来查询的
新 cursor 拼成不存在的全量保存证明。

恢复作者状态也不代表恢复原结果：当前 Session restore 会保留 accepted command IDs，
但清空完整 edit receipts。不能从恢复后的正文、游标或历史重建原 receipt/Diff。
权威读回只能证明当前后态；它不能补出原 operation 的完整交付证明或 exactly-once 事实。
结果保留和故障恢复的边界应直接进入机器响应，便于 Agent 诚实报告仍未知的部分。

## 8. 多步骤 workflow

优先扩展现有 batch 的验证、解释和结果消费，再提供 task workflow facade。
工作流 v1 只接受有上限的顺序步骤，不引入任意循环、并行写或表达式执行器。

- `validate/explain` 离线检查形状、字节、引用、依赖图、影响与请求能力；明确哪些字段
  需要前步真实结果才能校验。在线 plan 不宣称未来步骤已通过领域校验。
- `run` 固定 Host/逻辑 Session/项目，逐步 materialize、鉴权、prepare、apply。
  本工作流前步回执提供的确切后态可以衔接下一步；无法证明后态时重新读取并校验连续性。
  并发 GUI 修改/自动保存不得悄悄合入后续作者基线。
- edit、save、run、import、publish/覆盖、执行授权是不同影响，必须在输入中明确。
  不因“测试”自动授权 WASM，不因“运行”自动保存作者态。
- 每步返回 admission、operation、effect、delivery、durability 和后态；顶层返回
  successful_prefix、stopped_at、not_started 及待对账步骤。首错停止不丢失早先成功结果。
- 恢复首先观察旧 operation。已完成步骤不重放；只在原来源仍可证明一致、所有先前效果
  明确时继续尚未开始的步骤。旧计划失效必须新计划；单纯 workflow ID 不足以恢复。
- 不自动 Undo 作为补偿。跨编辑、保存、导入和运行的持久事务/断电续跑另需 Core journal
  设计，不包含在本轮范围。

## 9. 运行、验证与反馈

沿原 runtime owner、run ID、grant lease 和 frozen source；编辑作者状态与运行控制的基线
不混用。作者游标改变不应无条件阻止停止一个原本有权控制的 Run。

当前原 Run Start 使用 confirmed author 来源，没有通用 `source: saved` 参数；首期
沿用这一事实，与 saved 查询/发布来源分别报告。新增 Saved Run 需要独立的能力声明和
来源实现，不因 Agent workflow 已执行 Save 就把随后 Author Run 标为 Saved Run。

拟增 `agent run check` / `agent observe`，输出启动结果、状态、来源、结构化诊断及有界
输出增量；包含 cursor、dropped/gap、是否完整、输出预算与超时。读取不推进 VM 时钟。
当 Agent 请求“运行成功”，需定义观察时间/终止条件和断言；成功启动、期间无错误、
达到指定输出、真实 GUI 点击、视觉效果与听觉效果是不同证据。

初版检查仅支持受限断言：状态、现有诊断 typed kind/code、精确文本或公开 typed 值；不执行任意
测试代码。运行 UI 语义控制能证明行为，不能替代鼠标/键盘 Input、真实像素和音频验收。
Headless 的无渲染/无音频限制、native/render feature、私有诊断授权如实进入 capabilities。
若增加统一 severity，需在 A0 定义稳定映射与兼容测试，不能假定原 DTO 已有同义字段。

保持 channel、scope、source、序号与诊断数量；相同文本的 Screen/Console 两条效果不能
按 text 去重，累计 snapshot 也不能每次作为新增输出重放。GUI 与 Headless 原 DTO 的差异
由适配层明确映射，原字段仍可追溯，不假定二者拥有同一个输出数组。
合法 completed 仍可能带 Host/Library typed diagnostics；不能仅凭 `fault:null` 或
`faulted_instances:0` 报告任务通过，必须满足声明的诊断与结果断言。

后续增加只读 `wait/observe --follow` 时，输出 JSONL 事件与明确终止记录，所有事件带
来源/run 和递增 cursor；重连可报告缺口并要求全量刷新，不承诺无限保留的事件日志。
订阅取消只取消观察；停止运行或取消准备仍需原显式命令。

## 10. 安全、集成与兼容

项目文本、标签、外部模型 metadata、日志和 schema 的描述部分都是数据，不能触发隐藏
工具调用或提升权限。Agent facade 不信任调用方自报 Principal，不扩大原 grant。
所有选择器、分页、schema、workflow、运行输出和 artifact 均有可发现的资源预算。

SDK 只封装进程调用、typed DTO、分页、原 operation 等待、显式释放和结果分类。
先交付与现有 QA 语言一致的薄 Python 参考客户端；协议稳定后再按真实使用补充 TypeScript。
不把 LLM 推理、策略循环、供应商密钥、另一个状态存储或 Shell 执行器塞进 SDK。

MCP 后续复用同一 DTO、有效能力和服务，只发布当前模式允许的工具，缺能力明确拒绝；
其标准版本与兼容性在实施时对照官方规范验证。无需为 CLI 首期另起 MCP daemon，
不依据静态 tools 列表推导目标 Host 可写。原 raw 接口继续服务现有脚本与诊断。

本设计服从[输入、命令与作品权威契约](architecture-contract.md)。
Agent 的便利性来自共享服务和可发现的契约，不改变 Project/Document 的权威。
