# 运行中编辑器的本机自动化与 MCP

本机端点属于运行中 `CellEditor` Host，所有作品查询和修改复用该窗口已有的唯一
`ProjectSessionHandle`。桥接进程不打开项目、不创建第二个可写会话、不接受调用者自报的 Principal。
协议版本为 `1`。正式内嵌行为作者操作由 UI / Scene / Prefab 自己的 Domain Adapter 发布，
仍通过 `ProjectCommand::ApplySemanticAction` 的准备、审阅与应用执行。Bridge 不按操作名称的
`blueprint.*` 前缀将请求重定向到另一份 Blueprint 资产：`asset` 永远是拥有内嵌定义的原资源。

Bridge 保持禁止通过 `ui.property_set` 写入 bind*/on*/command* 自由行为属性；旧 `ui.binding_set`
也不替代正式类型化行为合同。外部 `ui.fragment` 在正式领域行为复制策略可声明前返回 Unsupported。
定义、图、变量、事件和绑定只使用所属资产查询出来的正式能力与完整目标。


## 启动与实例发现

```bash
cargo build --locked --offline -p cell_editor --bins
cargo run --locked --offline -p cell_editor --bin cell_editor_bridge -- instances
```

Host 安装后台唤醒器后创建 Unix 本地监听器。注册表位于`/tmp/cell-editor-<uid>`（短路径兼容 macOS Unix socket 长度上限），目录为 `0700`，socket 和实例 JSON 为 `0600`。客户端、服务端均验证
Unix peer 的有效 UID。实例包含随机启动 ID、PID、启动时间、可执行文件与构建身份（版本、二进制长度和修改时间）；PID 不是
单独的身份凭据。退出清理自己的注册项；崩溃留下的无效项不会成为新的写会话。

零个或多个实例时显式选择启动 ID；任何连接失败都不会自动启动或接管另一编辑器。

```bash
./target/debug/cell_editor_bridge --instance '<实例 UUID>' attach
./target/debug/cell_editor_bridge --instance '<实例 UUID>' state
```

同用户 attach 获取 opaque grant，凭据不写注册表。该 grant 绑定原启动与 Host session generation；
切项目、权限范围变更应推进 generation 并撤销 grant/prepared handles。首版 Host 允许本机用户代理
读取当前项目已有的全部授权资源，写入限于声明的操作集合及完整 affected authorization requirements。
写操作须以 `CELL_EDITOR_AUTOMATION_WRITE=1` 启动 Host 才会启用；只读启动仍可发现和观察。
开发包可用 `python3 scripts/package_macos_app.py --offline --update --project <QA.cell> --automation-write`
显式启用；该选项拒绝无项目及只读 Startup。普通打包及 VS Code 默认入口不授予作者写能力。
不宣称资产子集隔离。原 Session 继续负责真实 Principal、权限、目标、版本、事务与恢复。

## 查询、准备、执行、回执

带参数的 CLI 子命令从 stdin 读取一个 JSON 对象，stdout 输出一个 JSON 对象。
`request` 接受完整 `Request`（包括 `method`）；其它命令补齐对应 method，不替换目标或版本。

| CLI | MCP 工具 | 输入 / 语义 |
| --- | --- | --- |
| `instances` / `attach` / `state` | `editor.instances` / `editor.attach` / `editor.state` | 选定原运行窗口、观察工作台 |
| `catalog` | `project.catalog` | `query: ProjectAssetQuery`，授权、版本绑定分页 |
| `query` / `discover` | `document.query` / `capabilities.discover` | `query: ProjectDomainQuery`，复用领域 snapshot/schema |
| `prepare` | `command.prepare` | `command, label, expected_revision`；不写，返回 operation ID |
| `apply` | `command.apply` | `prepared`；消费原 opaque plan 一次，返回 operation ID |
| `operation` / `wait` | `operation.get` / `operation.wait` | `operation`，wait 可指定 `timeout_ms`（0–30000） |
| `ack` | `operation.ack` | 消费已读的确定终态；直接响应，不再产生新的回执 |
| `entrypoint` | `project.entrypoint` | `query: { project, expected_revision, role }`，当前状态与授权类型政策 |
| `saveall` / `save` | `project.save_all` / `document.save` | 原 `expected_revision`，单文档另带 `asset` |
| `undo` / `redo` | `history.undo` / `history.redo` | 原 `expected_revision`，完整项目写 grant |
| `view` | `editor.view_intent` | 明确 asset 的激活、设计/预览、fit、实际倍率 |
| `observe` | `preview.observe` | 可选 `expected_generation`；运行态敏感内容脱敏 |
| `perform` | `preview.perform` | 固定 `asset, expected_generation, target, action`；Focus / Activate / SetValue / UTF-8 selection / scroll |
| `request` | `domain.migration.prepare` / `domain.migration.apply` | 独立原版本迁移审阅与原 opaque ticket 应用；不是普通 Undo |

示例（ID 和 revision 必须由当前查询取得）：

```json
{"query":{"schema_version":1,"project":"<ProjectId>","expected_revision":null,"kinds":[],"limit":256,"cursor":null}}
```

```json
{"command":{"command":"create_asset","parent":{"entry":"project","id":"<ProjectId>"},"name":"login","kind":{"custom":"ui"}},"label":"AI 创建登录界面","expected_revision":3}
```

完整 domain query 示例（语义协议当前为 `2`，与资产目录协议的 `1` 独立）：

```json
{"query":{"schema_version":2,"asset":"<AssetId>","query":{"scope":null,"kinds":[],"include_descendants":false,"cursor":null,"limit":null}}}
```

内层结构是 `SemanticQuery::default()` 的完整 JSON。非 null scope 必须使用前次 snapshot 给出的
完整 SemanticRef，分页 cursor 保留原 scope/filter/version。工具 schema 引用正式 Rust 常量，不猜版本。
预览 `expected_generation` 是观察给出的完整 opaque 字符串 lease，不转为整数或截断。

`AssetKind` 的实际 JSON 编码以正式查询返回值为准。领域参数通过 `capabilities.discover`
获取，不从 UI 展示字符串猜测。语义修改须保留 `SemanticActionRequest.expected_revision`
及完整 `SemanticRef`；请求中的 ProjectRevision 与作者 document revision 是不同基线。

`request {"method":"capabilities"}` 返回完整 `schemas`，包括正式 ProjectCommand、
Bridge 支持的 prepare 子集、SemanticValue、SemanticRef、typed ID 前缀和 Slot 的
原始/类型化编码。MCP `command.prepare.inputSchema` 内含同一 `$defs`。
schema 描述编码，实际目标 affordance、领域规则、权限与版本仍由正式 Session 校验。
`SetEntrypoint` 已通过 prepare/apply 发布；当前 main 政策由可信组合根注册，不能由代理改写。
编辑器文件菜单可将选中的 Blueprint/UI/Scene 设为主入口或清空主入口。

schema 3 的单内容容器支持公开 `ui.widget_replace_content`：目标为发现结果中带此
affordance 的 Frame 等内容容器，参数仅为 `ui.widget_kind` 和可选 `ui.name`。它删除
旧内容整棵子树并创建新内容，一次事务与历史；不会暴露无子节点的中间态。控件类型和
参数由 `capabilities.discover` 获取，旧内容删除可在 prepare 的完整 Diff 中审阅。
普通多子容器仍用 `ui.widget_create`。该操作不开放外部 fragment 或业务行为参数。

视图与预览请求也先返回 operation ID：后台经正式 `read_asset_metadata` 校验 `asset.view`
与确切项目版本，回到 GUI 安全点复核实例/项目 generation、Busy、版本和目标后才调用意图钩子；
不会以内部 Catalog 或缓存 Snapshot 代替权限。预览观察还固定原活动 asset，切页后的旧观察拒绝。

每条作者操作的顺序为：查询 → prepare → wait → 审阅完整 Diff → apply → wait → 根据实际结果
读取新基线。Prepared 是实例和会话内不可编辑的原始对象；网络 JSON 只返回 review material。
保存命令也先 prepare，在 Host 复核完整要求后 apply；不会把逐文档保存伪装成原子 SaveAll。

状态 `pending` 表示后台任务尚未终结。`completed.result` 是正式 Session 的原结果，包括
`command_id/status/revision/diff/history/diagnostics`；只有检查 `status` 才能确定应用成功。
生产 Applied 不能统一解释为“UI Content 已保存”：作者 WorkingCopy 与文档发布仍有区别。
feature 会话存在 unpublished edits 时，普通 durable prepare 按正式契约拒绝；桥不启用实验路径，
不把 `AcceptedInSession` 冒充生产 Applied。

操作 ID 由客户端预先生成，与启动、会话及回执关联。断连不丢弃已经开始的 Future；Host 继续
消费迟到结果。相同 ID 再次提交会被拒绝，不会自动重放，也不构成跨重启去重保证。传输错误如附
`operation`，先查询该 ID；Unknown/过期/InstanceChanged 都不能证明之前未执行。
切项目后旧回执不向新的 grant 披露作者内容，但 Host 仍消费原项目已成功的结果。
CLI 查询 Failed/Unknown 或 rejected/conflict/unsupported 结果时返回非零退出码；pending 为已交接请求。

调用者读取完整终态并保存需要的结果后，通过 `operation.ack` 释放响应和活跃槽。
原 ID 保留独立 tombstone，get 返回 `acknowledged` 摘要及 `retry_safe:false`；重复 ack
幂等，不能恢复已释放正文。Pending/Unknown，以及 Failed 或 Completed diagnostics
中带不确定写结果的回执不可 ack/过期。tombstone 按原终态时间保留 600 秒，ack 不延长。
同 startup 的旧 ID 在保留期内仍不能重提交，跨 generation 不披露原 payload。
期满后的 Unknown 不表示之前未执行，不能据此重放。

## 内嵌行为的资产与版本边界

1. `project.catalog` 获取宿主资源；`capabilities.discover` 以原宿主 asset 查询完整公开能力。
2. `document.query` 返回同一个宿主作者 revision 的 UI/Scene 对象及 Definition/Graph/Node/Pin 等来源。
   复用完整 SemanticRef，不仅取节点 UUID，也不把 `graph/main` 当任意内嵌图别名。
3. 新内嵌目标用 `behavior/{DefinitionId}/graphs/{GraphId}` 及完整 owner/project 身份，
   `LegacyMain` 只用于旧独立 Blueprint 兼容。显示名称不是身份。
4. 正式行为修改依旧保留宿主 `project_revision` 和 `document_revision`，
   不引入第二份 Definition 作者 revision、持久正文或历史。
5. 每条准备/应用/查询确定回执经 `operation.ack` 释放；Unknown/Pending 不确认也不重放。

`Request::Capabilities` 的 `schemas.behavior_operation_schema` 直接来自共享作者 helper；
真正可执行的目标和 affordance 以该宿主的 `capabilities.discover` / `document.query` 为准。
公开 `DefinitionId/GraphId/VariableId/EventId/ExportId/PortId/HandlerId/BindingId` 前缀，
变量、handler、interface 不要求调用者自己预分配或复用内部 Pin/Port ID。

AuthorValue 参数是 namespaced SemanticValue，而不是内部持久 DTO：

```json
{"kind":"object","value":{"behavior.kind":{"kind":"text","value":"integer"},"behavior.value":{"kind":"integer","value":0}}}
```

端口参数是 List<Object>，每个对象的 `behavior.name`、`behavior.type` 为 Text。
资源参数的 `behavior.asset` 是 typed AssetId Text，`behavior.expected_kind` 和
`behavior.pinned_revision` 是可选 typed Text；精确 pin 不能静默退回 latest。
来源 target、graph、variable、event 等则使用正式返回的完整 Reference。
模板参数所属字段、必填性、支持事件和类型以正式操作 schema 描述为准。

常用正式操作（完整字段及目标以发现结果为准）：

| 操作 | 目标 | 参数要点 |
| --- | --- | --- |
| `behavior.ensure` / `remove` | `behavior.owner` | 空 arguments；不另建资产或历史。 |
| `behavior.event_handler_ensure` | `behavior.owner` | 恰好 `behavior.host_event: Text` 或 `behavior.event: Reference` 二选一；Host 控件事件按公开目录提供 target，custom Event 禁止任意 host target。 |
| `behavior.graph_create` / `graph_rename` / `graph_delete` | Definition / Graph | name 或空参数；Graph 使用显式 Definition/Graph 路径。 |
| `behavior.variable_create` / `set` / `delete` | Definition / Variable | name、type、AuthorValue；变量初值用独立 `slot_initial_set/remove`。 |
| `behavior.event_create/set/delete` | Definition / Event | name、inputs；端口每次最多 256，总数受 Definition 预算限制。 |
| `behavior.interface_create/set/delete` | Definition / Interface | kind=property/command/event，inputs/outputs及匹配的 variable/event/graph完整Reference。 |
| `behavior.binding_create/remove` | Definition / Binding | kind=resource/local_target；创建稳定声明后再赋对应 Slot。 |
| `behavior.resource_bind` / `local_bind` | Binding | `behavior.resource` namespacedObject，或 `behavior.target` 完整宿主局部Reference。 |
| 既有 `blueprint.*` 图操作 | 内嵌 Graph / Node / Pin | 资产仍是原 UI/Scene/Prefab，模板允许值与字段约束从正式 schema 读取。 |

Host 事件目录来源于正式 Adapter：UI 对象/owner 的 `ui.behavior_events`，Scene/Prefab
owner 的 `behavior.host_events`；不要从展示文字或源码猜 `onClick` 字符串权限。
当前图操作通过同一 Project 校验、单次作者事务、完整 Diff、撤销与保存路径执行；
图尚未完成或不可执行不等于无法保存，运行能力仍有独立阶段门禁。

领域需要先迁移时，执行独立 `domain.migration.prepare` 并审阅全量 review，再消费原票据。
当前程序作者模式迁移目标为 Project epoch 9、UI 4、Blueprint 3、Scene 6（旧内嵌行为最低 epoch 8）；迁移可以涉及 saved/dirty、历史和退休资产
闭包，所选 assets 只是正式 Project 处理器的输入，不能假设全部修改范围仅为选中项。
备份、检查点、两次发布与历史屏障是正式迁移的一部分，不伪装为“迁移加创建处理器的一次 Undo”。
迁移结果确定后重新查询新基线，再建立行为请求。票据不可由 JSON 或作者 bytes 伪造。Migration handles 最多 4 个、总计划估算预算 256 MiB、
有效期 300 秒；完整 review 最大 8 MiB，超预算拒绝而不是截断。prepare 为后台纯准备，
apply 纳入 Host 作者 Busy；票据在原 instance/session/generation 及读取版本范围内一次消费。

## M3 模板、Host ABI 与动态 Pin 发现

CLI `capabilities` / MCP `editor.capabilities` 回应的 `schemas.blueprint_program` 发布 37 个正式作者模板，包含 template/kind、
意图、说明、静态端口、Definition 上下文要求、动态签名标记与配置属性。
目录直接来自 `BlueprintNodeRegistry`；`builtin_host_operation_specs` 来自运行内核的
`builtin_operation_specs()`，完整列出 operation/version/kind 及参数、结果类型和 object_kind。
`host_author_inventory` 是同一目录的 namespaced SemanticValue 投影，可与宿主的
`behavior.host_operations` 核对。Handle 与冻结 Resource 的类型不同，UUID/Text/Object
不得冒充实时对象；实时对象还校验 run/owner、对象类别及 generation。

这些 ABI 是声明目录。M3 运行内核已执行类型化调用、预算和等待协议，具体 UI、Scene、
Animator 业务 Host 按 M4–M6 接入；运行时必须再次验证实际注册的 operation/version/kind
及完整签名。目录出现一个 operation 不表示当前应用已实现它。

配置动态节点的正式流程：

1. 用 `document.query` / `capabilities.discover` 获取当前 Graph 的完整 Reference 和创建 affordance；
   `blueprint.node_create` 的模板参数使用发现返回的 kind。
2. 查询创建后的 Node。变量、事件、Binding、接口节点读取 `blueprint.symbol_schema`，
   按其中 declaration_scope、allowed_kinds 和 entry_graph 查询相应正式声明，选择完整 Reference。
   不能只拿最后一段 UUID 文本构造选择值。Host 节点读 `blueprint.host_signature_schema`，
   再读其 catalog_owner 的 `behavior.host_operations`，匹配 query/command/task 与精确版本。
3. 在完整 Node Reference 上提交 `blueprint.property_set`；参数
   `blueprint.property_name` 为 Text，`blueprint.property_value` 为下表的 SemanticValue。
4. review 后 apply；重新查询当前 Pin 身份再连接。签名变更不会静默删除旧连接；
   `NeedsRebind` 时先通过正式命令移除不兼容连接，再配置并重建连接。
5. 每次确定终态仍需 `operation.ack`；未确定的写入不确认、不重试。

| 属性 | value 及选择来源 |
| --- | --- |
| `blueprint.symbol` | Reference；当前 Definition 中相应 Variable/Event/Binding/Interface/Port 的完整身份。 |
| `blueprint.host_signature` | Object；两个 namespaced 字段 `blueprint.host_operation: Text` 和 `blueprint.host_version: Integer`，使用宿主正式目录中匹配 mode 的项。 |
| `blueprint.conversion_type` | Text；从当前 Node 的 `blueprint.conversion_choices` 读取。 |
| `blueprint.comparison` | Text；从 `blueprint.comparison_choices` 读取全部 6 种比较方式。 |

例：若正式目录声明当前 HostCommand 可选择 `runtime.log` v1，property_value 编码为：

```json
{"kind":"object","value":{"blueprint.host_operation":{"kind":"text","value":"runtime.log"},"blueprint.host_version":{"kind":"integer","value":1}}}
```

配置后动态 Host Pin 使用参数名；事件、接口与返回 Pin 携带稳定 PortId。
`Return` 输出从当前入口接口派生，无需自己指定 Pin/Port ID。以上选择校验与 GUI 共用
正式作者 helper，仍只通过 Project Command 修改作者状态，自由 on/bind 属性继续禁止。

M3 新程序特性最低 Project epoch **9**；旧内嵌行为格式仍最低 epoch 8，UI4/Blueprint3/Scene6
文档版本不变。启用程序作者模式的 Adapter 开启/迁移目标是 epoch 9；旧 17 模板的 LegacyMain
兼容入口保留，不能静默升级格式。收到 NeedsMigration 时先走正式迁移 review。
`execution_budget` 来自执行内核：每次 invocation 最多 100,000 步、64 层调用、累计 16 MiB、
单值 1 MiB；Yield、等待/恢复和子调用共享同一预算，不因调度切片重置。
函数可 Yield，但不能挂起；handler/task 可 Delay/WaitEvent/HostTask，Host 结果冻结注入，
恢复不会重复调用外部操作。变量和私有生命周期事件限定自身实例；跨实例事件需公开接口。

## MCP stdio 配置

`cell_editor_bridge mcp` 支持 MCP `2025-11-25` 和 `2025-06-18` 版本协商、initialize、
notifications/initialized、ping、tools/list、tools/call。JSON-RPC 每行一条消息；stdout 只包含
协议数据，错误日志走 stderr。EOF 关闭桥接进程，不取消 Host 已开始的作品任务。

客户端配置示例（按客户端文档加入配置，本工具不会自动修改 Codex 用户配置）：

```json
{
  "mcpServers": {
    "cell-editor": {
      "command": "/absolute/path/to/Cell/target/debug/cell_editor_bridge",
      "args": ["mcp"]
    }
  }
}
```

多个实例时先调用 `editor.instances` 和 `editor.attach`，或用
`args: ["--instance", "<启动 UUID>", "mcp"]`。工具返回结构化内容和文本内容；工具执行失败为
`isError: true`，JSON-RPC 格式错误使用标准错误回执。工具调用不会执行 OS shell 命令。

## Host 集成合同与预算

- `Automation::start(wake)`：监听器线程仅验证、解析、排队并唤醒 GUI。
- `pump(HostContext, view_handler)`：仅在 Host 安全点调度，最多消费 8 条排队消息。
  Context 给出已打开 session、generation、工作台观察、GUI busy 与操作/完整要求授权判定。
- 作者 Future 在后台运行，帧不阻塞等待存储。`is_mutating()` 纳入 GUI 作者命令 Busy；读查询不变成作者 Busy。
- `take_completed_results()` 返回原 ProjectId/generation 和完整 ProjectCommandResult；Host 每次 pump 后
  必须消费，复用原 controller 回执刷新、Diff 失效与 history 更新。切页不吞 Applied。
- view_handler 在 GUI 安全点接收类型化意图（含预览操作）；SetValue 最多 16 KiB，Debug 脱敏，结果不得回显输入值；不是 Project 命令，不允许绑定/事件业务旁路。
- Native Unix 实现；wasm 和不支持的平台明确 Unsupported，无空实现伪装连接成功。

请求最多 4 MiB、完整响应最多 16 MiB、监听并发客户端 8、请求队列 32、后台 Session 任务 1、
operation registry 128（总回执预算 64 MiB，开始任务前预留完整响应空间）、prepared handles 32（总 review 预算 32 MiB）。Prepared 5 分钟过期，确定终态回执保留 10 分钟。
ack 的 tombstone 不占这 128 个活跃槽，独立上限 4096 个、摘要最多 512 bytes；
任务入场为未来 tombstone 预留位置，容量不足施加背压。客户端应及时消费已知终态，
不能以重启、未知结果重放或无限提高预算代替回执管理。
Pending 及尚不确定的写结果不被自动淘汰，容量满明确拒绝新任务。Diff 超预算不得分页截断为
“完整 Diff”；准备先拒绝过大 review。等待最多 30 秒，超时仅返回当前回执而非重放写入。

## 实施与验证边界

协议、Unix peer/权限、真实 DesktopSession prepare/apply、单次 plan 消费、原版本冲突、
Undo、SaveAll、grant/Busy、切项目、IPC 重连与 stdio 协商有可执行回归。
实际 GUI/MCP 联通、Native/Web 编译和预览几何验收由实施记录分别报告；服务启动和配置示例
本身不证明 UI 制作流程通过。耐久回执、跨重启确切去重、公网、跨用户协作、Windows named pipe
仍按获批计划后续处理；行为运行与 UI 事件派发按内嵌蓝图后续阶段独立验收。

参考：[MCP transports](https://modelcontextprotocol.io/specification/2025-11-25/basic/transports)、
[MCP tools](https://modelcontextprotocol.io/specification/2025-11-25/server/tools)、
[Editor 权威契约](../../../docs/architecture/editor-interaction-command-contract.md)、
[实施计划](../../../docs/development/editor-authoring-ai-access-implementation-plan-2026-09-28.md)。

## 项目运行与运行界面（M6）

运行工具操作当前窗口的独立 `ApplicationRun`，启动入口始终为项目 `main`，与活动作者 Tab 无关。
它们复用本机 grant、原 ProjectSession generation 和 `operation.get/wait/ack`；不会创建作者历史、
修改已确认正文或执行自由 Host RPC。控制与 UI 输入需要显式 write grant。所有运行查询和控制
都重新授权完整冻结资源闭包，校验原 Run / Owner / Instance / Object generation；权限丢失、
作者写入 Busy 或观察退休时拒绝本次请求，不把输入延后重放。

| CLI | MCP | 必需输入 |
| --- | --- | --- |
| `run-start` | `run.start` | `expected_revision`，来自正式当前项目查询 |
| `run-pause` / `run-resume` / `run-stop` | `run.pause` / `run.resume` / `run.stop` | `run`，完整 `bprun:<UUID>` |
| `run-observe` | `run.observe` | `run: null` 发现当前运行；随后传确切 RunId |
| `run-ui-observe` | `run.ui.observe` | `owner`，完整回传运行目录中的对象 |
| `run-ui-perform` | `run.ui.perform` | `owner, expected_generation, target, action` |
| `run-interfaces` | `run.interfaces` | `instance`，完整回传目录中的行为实例 |

`editor.capabilities.schemas.runtime` 与 MCP `tools/list` 发布完整输入结构。Owner 包含
`run, owner, generation`；Instance 包含 `owner, instance, generation`；UI target 包含
`owner, kind: "ui_widget", object: "bpruntimeobject:<UUID>", generation`。只使用观察结果，
不能用作者 UiNodeId、裸 UUID、WidgetId 或任意对象文本构造运行目标。

`run.start` 的 operation 保持 Pending，直到正式冻结、编译及安装实际成功或失败。
成功结果包含确切 RunId；取消、代际退休和安装失败返回确定错误。Ready 之后的业务故障在
`run.observe` 中观察，不把“已入准备队列”当作安装完成。读取确定终态后 ack；Pending 和
Unknown 不可 ack，Unknown 不可盲目重新启动。启动后的动态导航服务不受 receipt ack 影响。

推荐的无源码操作流程：

1. 正式 `project.entrypoint` / `project.catalog` 获得当前项目基线，调用 `run.start`。
2. `operation.wait` 读取实际安装结果，再 `operation.ack`。
3. `run.observe {"run":null}` 获得 Owner 目录、已挂载 UI 区域及完整 Instance 身份。
4. `run.ui.observe` 在指定 Owner 查标签、源层级、geometry、supported actions 和 opaque generation。
5. 如果尚未聚焦，先使用当前观察的目标执行 `focus`，随后重新观察。
6. `activate`、`set_text`、`submit`、`toggle` 或 `set_value` 使用最新观察，动作通过正式 UI
   语义输入更新运行模型并进入共享事件 FIFO。回执只说明输入被接受；通过后续观察检查业务结果。

例如，输入动作（占位身份必须替换成实际观察结果）：

```json
{
  "owner": {"run":"bprun:<UUID>","owner":"bpowner:<UUID>","generation":1},
  "expected_generation":"<完整 opaque generation>",
  "target": {
    "owner":{"run":"bprun:<UUID>","owner":"bpowner:<UUID>","generation":1},
    "kind":"ui_widget","object":"bpruntimeobject:<UUID>","generation":1
  },
  "action":{"action":"set_value","value":{"kind":"number","value":2.5}}
}
```

文本使用 `{"action":"set_text","value":"文本"}`，单次最多 16 KiB；boolean/integer/number
值使用 `set_value` 的类型化 `kind/value`。工具不回显输入正文、原始 Frame、内部 UI Action 或
密码长度；密码节点只返回敏感标记。暂停、隐藏、窗口失焦、浮层遮挡、禁用目标和退休观察
都不接受业务输入。公开接口只观测正式 Export 签名与公开 Property；不开放 private 变量读写。
由于运行变量尚无独立敏感标记，文本及 opaque Property 默认脱敏，有限数值、boolean、
color/vector 和 null 可观察。暂停/恢复/重建后旧输入租约失效，必须重新观察。

准备期尚未产生 RunId 时，`run.observe` 的 `preparation.sequence` 和原 operation 的
`runtime_preparation.sequence` 提供确切准备序号。`run-cancel-start` / `run.cancel_start`
接收 `{"sequence":原值}`，通过原 Stop 路径取消该次准备；序号退休则拒绝，不取消另一运行。
原 Start 回执仍报告实际取消终态，ack 只释放回执。敏感 UI 字段只公布正式支持的动作；当前
password 内容写入和读取均不通过该桥开放，Focus / Submit 是否可用以观察结果为准。

UI 作者字段通过 `capabilities.discover` / `document.query` 的 `ui.widget` 节点发现：
`properties["ui.allowed_properties"]` 提供正式 role、允许的 `attribute.*` 名称、wire/literal
类型、单位、范围、示例与 null reset 规则，并指向类型化 `ui.layout_set`。字段库存由正式
Adapter / Widget 注册描述驱动，不从运行 Widget 状态猜测；保留 style 字符串明确 Unsupported。
`ui.stylesheet` 当前只读，不宣传未实现的 setStyleSheet 写能力。

## 项目创建/打开与正式 3D 来源导入（M6）

`project-create` / `project.create` 接收 `name, locator, expected_session_generation`；
`project-open` / `project.open` 接收 `locator, access, expected_session_generation`。
`locator` 保持正式 Provider 形状，仅允许 `kind/value`：Native 使用
`{"kind":"desktop_path","value":"/tmp/QA.cell"}`，必须为规范绝对 `.cell` 路径；
Browser 使用类型化 ProjectId，Remote 使用 Provider 项目标识。`access` 为 `writable` 或
`read_only`。平台支持由同一 Provider 决定，不创建另一套可写 Session。

这两项使用 Host 显式生命周期 grant，独立于当前项目是否可写；`operation_grants` 显示
具体委托状态。原 `expected_session_generation` 来自 attach，不默默替换当前代际。
Draft、Pending、未保存/从未保存的已确认作品和活跃 Run 阻止切项目；不隐式保存或丢弃。
回执等待真实 Provider / Controller 完成。一次被接纳的预期切换只有该 lifecycle sequence
可把自己的最小完成回执转移到新 Session grant，其它旧代际作者 payload 继续不可访问。
CreatedNeedsOpen / Unknown 必须保留实际发布语义，不能盲目重建同一路径。

`import3d-prepare` / `resource.import3d.prepare` 接收：

```json
{
  "path":"/tmp/triangle.glb",
  "destination":{"entry":"project","id":"project:<实际 UUID>"},
  "label":"QA 模型导入",
  "expected_revision":0
}
```

Root 与外部包内依赖通过原 Native source capability 获取，普通文件与字节预算受检；
不接受调用者给出的候选图、CAS blob 票据、作者 JSON 或直接资产文件写入。
正式 Scene 转换器自动判断节点 TRS 动画并通过同一 Project staging 产生完整 opaque plan。
仅开放 Standard：root 64 MiB、全部来源 128 MiB、输出 128 MiB；皮肤/morph 等未实现来源
继续由正式 converter 拒绝。`label` 是请求说明，真实作者历史 label 由 converter 生成。
Web 不把 Native 路径当作虚构文件能力，本机 Unix 桥在 wasm 返回 Unsupported。

完成结果包含 `review, prefab, prepared`。审查完整 Diff、原目标与资源身份，再用原
`command.apply` 消费一次。迟到 Applied 仍由原 Controller 消耗并刷新对应项目，切项目
不会把其结果写入另一会话。准备本身不发布资源或生成作者历史。

最多保留 2 个独立导入作业，staging 输出预算总额 512 MiB；普通 prepared registry 的
review 字节额度不会替代此约束。`import3d-cancel` / `resource.import3d.cancel` 接收
`{"prepared":"原 opaque handle"}`，等待正式 job.cancel 清理回执。300 秒 TTL、已知
未消费票据的代际退休与显式取消复用该后台清理路径，清理失败保留预算/作业，不假报成功。
已开始 apply 的未知结果、panic 和不确定发布保留原 Session / job，不自动清理、不重试。
已知 Applied 的资产不能通过 staging.cancel 删除，正式撤销仍属于 Project History。
