# 运行中编辑器的本机自动化与 MCP

本机端点属于运行中 `CellEditor` Host，所有作品查询和修改复用该窗口已有的唯一
`ProjectSessionHandle`。桥接进程不打开项目、不创建第二个可写会话、不接受调用者自报的 Principal。
协议版本为 `1`；C2 在该基线内升级作者输入为严格 context 合同，旧弱写明确拒绝。
C4a 的独立 CLI 另提供长期无窗口 Host，复用本协议和原 engine；启动、精确 `--session`
选择及阶段验收见 [CLI README](../../cell_editor_cli/README.md)和
[C4a 记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-editor-cli-c4a-evidence.md)。本页的 Bridge/MCP 仍描述
连接 GUI 的入口，不能据此推导无窗口 Host 具有全部 runtime/view/import 能力。
C4b 的 lifecycle status、Settings save、project-wide discard、close 与明确 recovery
restore/reconcile 已接入原 Request/engine/receipt；语法及本阶段门禁见
[CLI C4b](../../cell_editor_cli/README.md#关闭状态与恢复选择c4b)和
[C4b 记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-editor-cli-c4b-evidence.md)。这些新增 Request 不使旧
Bridge 子命令或 MCP 自动获得相同入口；以实际 frontend/Host 准入和原 Session 授权为准。
C5a 增加同一 Checked Request 内的 ValidateSaved/PublishSaved，profile 与 NativeOutput
是现有协议的 nested DTO，完整 context/PR 沿用原 engine/operation；阶段结果分别说明
build/report 与 delivery/error/receipt，不传包字节或 private SourceEvidence。可信本地
CurrentSaved没有wire variant。本轮真实GUI/Connected/LocalSaved包同字节与正式状态不变、
空闲交付和旧资源候选/endpoint失败分别见
[C5a 记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-editor-cli-c5a-evidence.md)与
[CLI 保存发布](../../cell_editor_cli/README.md#保存来源校验与发布c5a)。旧 Bridge/MCP
工具不因 Request 增加就自动开放相同命名入口。
C5b 原 import3d/function-package/package prepare/cancel 与资源包 export 均要求单层
Checked 完整 caller context，tool/MCP 同步，不留 revision-only 旁路；导入仍原 opaque
plan/Apply/完整 Diff/cleanup，Unknown 核原 Core edit_receipts，不按 Published Head
清理。C5b exact close 排了原 Prepared cleanup 时，原 Completed result 明确 failed/
close_accepted:false/cleanup_queued:true、busy 与原 context（CLI1），排空后须显式第二次
close；普通 active Busy 仍7。ProjectIntent 授权后在 callback 前挡住 Unknown，Known
Prepared 先排原清理并 Busy，不调用 Provider。
prepare-failure 在从未暴露 Apply
handle 且原 run cleanup 确证后才返回 known failure phase preparation_failed_cleanup_confirmed，
保 original_error/context 并允许 ACK；cleanup attempt 失败 phase cleanup_failed 可 ACK，
但父 reservation/close-block 保留。Unknown Apply 保 exact apply_operation，只由原 Core
完整 Accepted receipt 消费，不能 cleanup/ACK。ProjectSettings 为正式只读 Port/manifest_hash 加原 whole context；资源包 export
actual closure evidence 非 wire，严格 .cellpack output 与既有 .cellapp 分开验证。实现、
最终 frontend、本轮验收及限制见 [C5b 记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-editor-cli-c5b-evidence.md)。

C6的可选headless-runtime沿原Runtime/Debug/UI/FunctionPackageExecution plain Request与
run/owner/object/grant lease；普通控制不收作者Checked/context，source-stale仍允许原Stop。
只有独立headless_graph_trial为完整AuthorContext Checked+strict7中立selection，内部
RuntimeIntent变体skip_deserializing、GUI/MCP不advertise。运行与GUI共用author_run_service/
完整player_input/原drive_frame，service0与normal固定时钟分开；helper排空看原jobs+credits、
stickyq独立。observation保原diagnostics_total/有界窗与typed kind、scope/source，
library_error仅bounded code与typed身份，message/field/path/reference/private值脱敏，不授
debug/capture/grant。本轮限定macOS验收、最终诊断exact与新GUI窗口见
[C6记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-editor-cli-c6-evidence.md)，不把本页旧GUI/runtime
历史回归移作新candidate通过；代码与记录按同一独立阶段提交交付。

正式内嵌行为作者操作由 UI / Scene / Prefab 自己的 Domain Adapter 发布，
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

Host 安装后台唤醒器后创建 Unix 本地监听器。注册表位于 `/tmp/cell-editor-baseline-1-<uid>`
（当前短 IPC 路径，兼容 macOS Unix socket 长度上限；路径名不是文档格式标记），目录为 `0700`，
socket 和实例 JSON 为 `0600`。客户端、服务端均验证
Unix peer 的有效 UID。实例包含随机启动 ID、PID、启动时间、可执行文件与构建身份（版本、二进制长度和修改时间）；PID 不是
单独的身份凭据。退出清理自己的注册项；崩溃留下的无效项不会成为新的写会话。

Native Host/客户端允许以 `CELL_EDITOR_AUTOMATION_DIR` 显式选择任务专用的绝对私有目录；
本机新生成物按约定放在 `/Volumes/App/codex` 下，并保持在 Unix socket 长度限制内。未设置
保留上述短 IPC 默认位置，以连接已有 GUI。原 Instance v1 可携带 headless 的
`host_kind:"headless_session"`、`project` 与 `writable`；GUI 的默认字段省略，原形状保持。
GUI 发现只返回 GUI，独立 `session list` 只返回 headless；headless attach 另核对完整 Instance
与所选 startup/project/access 一致，注册表元数据不授予作品权限。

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
| `prepare` | `command.prepare` | `command, label, expected_revision, expected_context`；不写，返回 operation ID |
| `apply` | `command.apply` | `prepared, expected_context`；消费原 opaque plan 一次，返回 operation ID |
| `operation` / `wait` | `operation.get` / `operation.wait` | `operation`，wait 可指定 `timeout_ms`（0–30000） |
| `ack` | `operation.ack` | 消费已读的确定终态；直接响应，不再产生新的回执 |
| `entrypoint` | `project.entrypoint` | `query: { project, expected_revision, role }`，当前状态与授权类型政策 |
| `saveall` / `save` | `project.save_all` / `document.save` | 原 `expected_revision, expected_context`，单文档另带 `asset` |
| `undo` / `redo` | `history.undo` / `history.redo` | 原 `expected_revision, expected_context`，完整项目写 grant |
| `view` | `editor.view_intent` | 明确 asset 的激活、Layout/Logic 导航、UI 布局预览、fit、实际倍率 |
| `observe` | `preview.observe` | 可选 `expected_generation`；运行态敏感内容脱敏 |
| `perform` | `preview.perform` | 固定 `asset, expected_generation, target, action`；Focus / Activate / SetValue / UTF-8 selection / scroll |
| — | `model.preview.observe` | 可选 `asset`，观察当前模型视口、光追进度、降噪、灯光、展台形状参数与相机 |
| — | `model.preview.control` | 固定 `asset, action`，纯视图控制模型视口、光追开关、À-Trous 实时降噪、OIDN 完成帧降噪与抗噪/灯光/展台/相机参数 |
| `cancel-prepared` | `command.cancel` | `prepared`；释放尚未消费的普通作者候选计划，不撤销已提交命令 |
| `project-settings` | `project.settings` | `query: { project, expected_revision }`；正式只读 SettingsView |
| `run-diagnostics-revoke` | `run.diagnostics.revoke` | `run, expected_grant_generation`，撤销确切当前运行的诊断能力；需要写 grant，不改作者历史 |

旧格式迁移工具 `domain.migration.prepare` / `domain.migration.apply` 已移除，不在 capabilities
或 MCP 工具目录中发布；`request` 的 `migration_prepare` / `migration_apply` 方法也严格拒绝。
当前只支持新建的现行格式项目，不提供迁移票据、旧格式升级或历史 decoder 回退。

### C2 作者读取与严格写来源

`catalog`、`query`、`discover` 和 `entrypoint` 的完成结果对象新增 `context`。
Host 在读取前捕获原 Session/ProjectId/published revision/author cursor，并在读取后复核同源；
变更期间不拼接结果。`context` 的全部字段如下，`author_cursor` 必须出现，可明确为 null：

```json
{
  "host_startup": "<原 Host 启动 UUID>",
  "session_generation": 1,
  "project": "<ProjectId>",
  "published_revision": 3,
  "author_cursor": {"session":"<ProjectEditSessionId>","seq":7}
}
```

客户端完整保留查询结果的 context；不能手写或从新 state 补成最新 cursor。
MCP 上表作者工具对应的五类请求和 Bridge 分组参数要求 `expected_context`，它们经同一
`checked_request_value` 归一为正式请求：

```json
{
  "method":"checked",
  "expected_context":"<替换为原查询 context 对象>",
  "request":{"method":"apply","prepared":"<原 opaque plan ID>"}
}
```

占位字符串仅用于说明，应替换成真实对象。raw `request` 也可接收带 expected_context 的扁平
原作者请求；没有 context 的旧 Prepare/Apply/SaveAll/SaveDocument/History 返回
`context_required`，不沿旧行为执行。checked 不可嵌套、不可包装查询或其它工具。
同 ProjectId 换 Session/startup/generation 返回来源失效；同源但 revision/cursor 变化返回版本
冲突。prepare 与 apply 都保留原 context；`command.prepare` 完成结果也返回该计划的 `context`，供 apply 原样使用。
后者还必须匹配原 opaque plan 捕获的来源。
权限与 complete affected requirements 仍由原 Host/Session 最终决定。

`capabilities` 声明 `strict_author_context:true`、`checked_request_method:"checked"` 和完整字段集。
新 CLI 写前检查这些能力，旧 Host 明确不支持；C1 读命令、原工具名和 reply v1 信封保留。
这是公共作者输入合同升级，旧 Bridge/MCP 脚本必须先读取 context 再显式传回，不能依赖自动填基线。
实际接入和兼容回归状态见 [C2 记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-editor-cli-c2-evidence.md)。

示例（ID、revision 和 context 必须由当前查询取得）：

```json
{"query":{"schema_version":1,"project":"<ProjectId>","expected_revision":null,"kinds":[],"limit":256,"cursor":null}}
```

```json
{"command":{"command":"create_asset","parent":{"entry":"project","id":"<ProjectId>"},"name":"login","kind":{"custom":"ui"}},"label":"AI 创建登录界面","expected_revision":3,"expected_context":"<替换为原查询 context 对象>"}
```

完整 domain query 示例（当前语义协议与资产目录协议各自使用版本 `1`）：

```json
{"query":{"schema_version":1,"asset":"<AssetId>","query":{"scope":null,"kinds":[],"include_descendants":false,"cursor":null,"limit":null}}}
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

当前 UI 作者格式的单内容容器支持公开 `ui.widget_replace_content`：目标为发现结果中带此
affordance 的 Frame 等内容容器，参数仅为 `ui.widget_kind` 和可选 `ui.name`。它删除
旧内容整棵子树并创建新内容，一次事务与历史；不会暴露无子节点的中间态。控件类型和
参数由 `capabilities.discover` 获取，旧内容删除可在 prepare 的完整 Diff 中审阅。
普通多子容器仍用 `ui.widget_create`。该操作不开放外部 fragment 或业务行为参数。

视图与预览请求也先返回 operation ID：后台经正式 `read_asset_metadata` 校验 `asset.view`
与确切项目版本，回到 GUI 安全点复核实例/项目 generation、Busy、版本和目标后才调用意图钩子；
不会以内部 Catalog 或缓存 Snapshot 代替权限。预览观察还固定原活动 asset，切页后的旧观察拒绝。

`view` 的 `set_mode` 接受 `design | preview | logic`，要求 `asset` 就是当前活动文档；
不自动打开资源或切换文档。UI、Scene、Prefab 的 `logic` 使用工具栏同一作者表面切换入口，
仅导航，不创建 attachment、事件或图；需要创建逻辑时另走已发现的正式 Command。
`design` 在 Logic 中对应原工具栏“布局／场景／预览”按钮，返回 Layout；UI 保留进入 Logic
前的布局 Design/Preview 状态。在 UI Layout 中 `design` 切换为 Design。`preview` 只适用于
UI，复用“布局预览”的运行／草稿／未决回执门禁；Scene/Prefab 的运行预演仍使用独立运行入口。
UI 测试中的 Layout/Logic 导航保留原 Run/Owner，不停止或重启运行，外部弹层仍阻止切换。

CLI `cell_editor_bridge --instance <startup-id> view` 的 stdin 示例：

```json
{"intent":{"intent":"set_mode","asset":"<当前 AssetId>","mode":"logic"}}
```

随后可用 `{"intent":{"intent":"fit","asset":"<当前 AssetId>"}}` 或
`{"intent":{"intent":"set_zoom","asset":"<当前 AssetId>","factor":1.5}}` 调整当前画布。
Blueprint 及 UI/Scene/Prefab Logic 共用真实蓝图画布；UI Layout 使用原布局画布。
Scene/Prefab Layout 不接收这两个蓝图画布意图，错误 asset、其它文档种类或越界倍率明确拒绝。
严格 schema 在 `schemas.view_intent` 与 MCP `editor.view_intent.inputSchema` 同源发布；
模式、倍率必填且不能附带其它 variant 字段。成功仍须消费原 operation 的终态回执。
`editor.state.active_view.surface` 返回 `Layout | Logic`；UI 原 `mode` 继续表示布局
`Design | Preview`，`zoom_factor` 指向当前实际画布。导航不改变作者正文、Revision、历史或游标。

Scene Logic Inspector 的有界遍历沿实际 owning 文档、表面和固定容器子节点索引访问画布，
不会退回全树搜索或放宽预算。`editor.ui.select_node` 仍只接受当前完整函数库节点引用；
来源或节点无效返回 `invalid_target`，合法来源仍有未完成操作、Draft 或浮层时返回 `busy`。
回执只公开固定错误类别，不携带作者内容、草稿值或未授权身份。

每条作者操作的顺序为：查询 → prepare → wait → 审阅完整 Diff → apply → wait → 根据实际结果
读取新基线。Prepared 是实例和会话内不可编辑的原始对象；网络 JSON 只返回 review material。
保存命令也先 prepare，在 Host 复核完整要求后 apply；不会把逐文档保存伪装成原子 SaveAll。

状态 `pending` 表示后台任务尚未终结。`completed.result` 保留正式 Session 的原类型化结果；
调用者必须检查实际 `status`、诊断与对应回执字段。默认生产作者会话沿原 edit cursor 使用
`prepare_session_edit` / `apply_prepared_session_edit`，返回 `AcceptedInSession`；显式保存使用
`prepare_session_save` / `apply_prepared_session_save` 才发布。明确的 PublishedOnly 使用其正式
durable prepare/apply。`AcceptedInSession` 不等于耐久 `Applied`，桥不借其他发布命令隐式保存
未发布作者修改，未知结果继续保留原请求和会话，不盲目重试。

操作 ID 由客户端预先生成，与启动、会话及回执关联。断连不丢弃已经开始的 Future；Host 继续
消费迟到结果。相同 ID 再次提交会被拒绝，不会自动重放，也不构成跨重启去重保证。传输错误如附
`operation`，先查询该 ID；Unknown/过期/InstanceChanged 都不能证明之前未执行。
`operation.get`、`operation.wait`、`operation.ack` 的错误 `operation` 始终指向请求中的原操作，
包括附着、读取、断连与解析失败；不会用这些读取 RPC 的随机 envelope ID 覆盖它。
读取传输失败可对原 ID 重试 get/wait；ack 也可按原 ID 幂等重试。这些重试不重新提交原写请求。
`operation.wait` 仅对 Pending 与读取 Busy 在原 `timeout_ms` 内退避重读同一 ID；
预算保持 0–30000 ms，零超时只读取一次。每次私有回执仍重新授权，期限结束返回最后
Busy；权限、来源退休、传输错误及确定终态立即返回，不自动 ack 或重新提交原意图。
切项目后旧回执不向新的 grant 披露作者内容，但 Host 仍消费原项目已成功的结果。
CLI 查询 Failed/Unknown 或 rejected/conflict/unsupported 结果时返回非零退出码；pending 为已交接请求。

调用者读取完整终态并保存需要的结果后，通过 `operation.ack` 释放响应和活跃槽。
原 ID 保留独立 tombstone，get 返回 `acknowledged` 摘要及 `retry_safe:false`；重复 ack
幂等，不能恢复已释放正文。Pending/Unknown，以及 Failed 或 Completed diagnostics
中带不确定写结果的回执不可 ack/过期。tombstone 按原终态时间保留 600 秒，ack 不延长。
同 startup 的旧 ID 在保留期内仍不能重提交，跨 generation 不披露原 payload。
期满后的 Unknown 不表示之前未执行，不能据此重放。

## Blueprint Inspector 的正式输入

`editor.ui.observe`、`editor.ui.perform` 与 `editor.ui.select_node` 是独立的编辑器输入通道。
首个范围仅为当前已加载、同图的独立 Blueprint 中 LibraryCall 节点的实际 Inspector；
不打开资产、不切换图、不定位未加载文档，也不借 `editor.view_intent`、预览或 Run 权限写入。
普通 view 通道不接受这些内部 Host 意图。

| CLI | MCP | 必需输入 |
| --- | --- | --- |
| `editor-ui-observe` | `editor.ui.observe` | `context`；可选原 `expected_generation` |
| `editor-ui-perform` | `editor.ui.perform` | `context, expected_generation, target, action` |
| `editor-ui-select-node` | `editor.ui.select_node` | `context, target`，其中 target 是完整 Node SemanticRef |

`context` 完整携带 `project, asset, graph, project_revision, document_revision`。
`graph` 使用正式 `{"Definition":{"definition":"<DefinitionId>","graph":"<GraphId>"}}` 编码。
Node 目标取自 `document.query` 的完整引用，保留 asset 所有者、Definition、graph、node 身份；
不能用 `nodes/<id>`、裸 UUID 或名称代替。精确 schema 由 `capabilities.schemas.editor_ui`
和 MCP 工具目录共用发布。

先选择当前同图的实际节点，再 observe，使用返回的 opaque generation 与实际 widget target。
控件动作仅 `{"action":"focus"}`、`{"action":"activate"}`、
`{"action":"set_value","value":"<实际控件选项 key 或文本>"}`。
Select 的 key 来自真实 options；Select 打开时 option target 才存在，不猜 UIAction、标签、
领域参数或 Command 名称。关闭 Select 可直接使用实际 key 的 SetValue。
SetValue 最多 4096 UTF-8 字节，值不回显。敏感控件的值与选项都省略。

observe 的请求可等待正常帧完成有界语义采集；等待期限从 Engine 接收起最多 30 秒。
新观察入队会请求一次正常 Host 帧，不能仅依赖窗口之后的系统重绘。
Host 通过已有帧需求进入正常 EUI 输入／布局帧，RPC 和后台通知不直接调用
`update` 或 `advance_frame`；该正常帧仍遵守原应用的时钟与运行规则。观察不派发控件输入。
成功采集后 Host 观察租约从采集时起最多 30 秒，
每个 perform 消费原观察一次。新 perform 另取当前写授权，
不刷新旧来源、作者游标、Inspector 范围或树；同源比较允许观察与执行的权限种类不同。
输入提交到真正控件消费的期限为 5 秒，包含异步授权时间。消费前再次验证实际 Session、
完整来源、作者游标、当前选择/视图、原语义树、正式 asset.view 和写权限。
执行需要 Host write grant、可写项目以及原 Project Command 的最终授权。
来源、授权、视图、控件状态变化或真实设备/其它输入冲突均拒绝，不自动重新观察、重排或重放。
同帧已有设备、命令或辅助技术输入时，Host 立即结束原请求并保留原输入批次；
不会持续请求重绘来等待手动输入消失。调用者须在之后取得新观察，再明确发起新操作。
Pending 的读取仅在当前来源、版本及正式 `asset.view` 授权下交付最小状态，
不另起持有 Session 资源锁的 metadata I/O，以免轮询阻挡原输入消费。
观察内容和其它终态仍执行完整的私有回执交付检查。读取 Busy 只影响这次读取，
应继续读取原 operation；不能将它当作原输入未执行而重新提交。

每次输入先返回 operation ID；`pending` 只说明排队，不能声称已派发。
只有原 EUI 控件在正常帧中消费后，operation 才可返回：

```json
{"status":"ui_consumed","dispatched":true,"author_acceptance":"not_reported","retry_safe":false}
```

该回执只证明输入路由，不等于作品接受、保存或业务成功。SetValue 仍更新 retained Draft，
必须经实际确认控件才进入原 Project Command；取消走实际取消控件。
确认后重新 Query 检查正文、Revision、Diff 与错误状态。确认推进作者游标不会抹掉已消费事实；
读取终态仍需当前原 Session 的授权。失去权限时保留 operation 身份但不交付私有 payload。
权限拒绝不证明输入没有执行；错误保留原 operation，并明确只重读原回执、不重放。
节点选择经原 Controller 更新视图后，在同一个正常 `process_frame` 的既有渲染完成处
复核原来源、完整上下文及实际 Inspector，再完成选择回执，不依赖第二次系统重绘。
渲染期间来源退休、超过输入期限或 Inspector 切换仍拒绝交付成功；已发生的视图选择
不会被补偿或重放。短暂资源锁竞争保留 `busy`，不误报为权限撤销，也不改写原终态回执。
Observe receipt 的 ACK 仅释放响应正文，不撤销 Host 尚持有的观察租约。
输入 lane 与作者 Busy 锁分离，原 Command 仍正常复核。取消已排队输入后，必须等实际队列
消费或丢弃该票据才能释放单输入 lane；窗口无帧时不反复取消重排。Unknown 始终禁止重放。

观察整体预算为 256 nodes、32 depth、64 options、单串 4096 字节、总串 32768 字节、
1024 个扫描 child slots；整个序列化结果最多 256 KiB。超额整体拒绝，不给部分 generation。
新 wire 解码还在构造自有 JSON 树前验证 16 depth、256 nodes、每集合 32、key 64 字节、
单串 4096 字节与总串 16 KiB，拒重复/unknown 字段。外层 transport 仍限制 4 MiB，
serde 的转义 scratch 在此上界内；该门不宣称精确预扣解析器全部分配。
Native Host 为同平台轮安全点之后到达的后台通知保留下一轮唤醒，空闲 `Wait` 不覆盖
尚未消费的待办；不以强制重绘、递归服务或增加模拟步推动 RPC。
可选 `RUST_LOG=cell_editor_bridge=debug` 记录窄输入拒绝的类别与租约检查布尔结果，
不记录观察正文或输入值。实际产品、后台回执与 Native/Web 窗口证据见
[Inspector Bridge 验收](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-inspector-bridge-2026-10-16/README.md)。

## 外部函数包

Native `.cellfn` 使用 `function-package-prepare` / `function-package-cancel`，
函数目录及本地执行权限分别使用 `function-package-catalog`、
`function-package-grant` / `function-package-revoke`。这些接口与 GUI 共用正式包导入和
精确来源验证，导入不隐含执行权限；输入字段、预算、准备与 Unknown 边界见
[项目函数库](function-libraries.md#gui-与-native-无窗口入口)。

## 内嵌行为的资产与版本边界

1. `project.catalog` 获取宿主资源；`capabilities.discover` 以原宿主 asset 查询完整公开能力。
2. `document.query` 返回同一个宿主作者 revision 的 UI/Scene 对象及 Definition/Graph/Node/Pin 等来源。
   复用完整 SemanticRef，不仅取节点 UUID，也不把 `graph/main` 当任意内嵌图别名。
3. 内嵌目标用 `behavior/{DefinitionId}/graphs/{GraphId}` 及完整 owner/project 身份，
   当前图只使用真实 Definition/Graph 地址，旧 `LegacyMain` 兼容入口已移除。显示名称不是身份。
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
| `blueprint.library_error_mode` | 完整 LibraryCall Node Reference | `blueprint.error_mode: Text` 为 `propagate` / `capture_business`；仅声明业务错误的 compute Task 可设置。确认一次修改模式及稳定端口，关闭捕获前必须断开新增失败/错误线；同模式零修改。 |

Host 事件目录来源于正式 Adapter：UI 对象/owner 的 `ui.behavior_events`，Scene/Prefab
owner 的 `behavior.host_events`；不要从展示文字或源码猜 `onClick` 字符串权限。
当前图操作通过同一 Project 校验、单次作者事务、完整 Diff、撤销与保存路径执行；
图尚未完成或不可执行不等于无法保存，运行能力仍有独立阶段门禁。

当前 Program、Library、UI、Scene、Prefab 均读取完整 schema 1 作者模型；旧 epoch 和旧正文
布局不再支持。旧格式读取失败时保留原输入，由调用者新建当前格式项目，不发送已移除的迁移请求。
合法的声明重命名、类型变更、引用重绑定和共享代码提取仍按各自当前领域操作执行；这些作品编辑
不属于旧文件格式迁移，其准备计划依旧绑定原实例、会话、作者版本与授权范围。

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

当前程序作者 Adapter 直接接收 schema 1 的完整作者模型，不保留旧 epoch、LegacyMain 或
NeedsMigration 升级流程。模板、Host ABI 和动态 Pin 的可用范围以当前正式发现目录为准。
`execution_budget` 来自执行内核：每次 invocation 最多 100,000 步、64 层调用、累计 16 MiB、
单值 1 MiB；Yield、等待/恢复和子调用共享同一预算，不因调度切片重置。
这里的累计分配是求值过程中按值大小保守计费的总量，不是当前进程的实际内存占用。
需要长期刷新界面时，应让一次 handler/task 有限结束，再由正式事件处理器启动下一次
独立 invocation；在同一次调用中经过 Delay 后循环不会获得新预算。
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

- `Automation::start(wake)`：原 Unix 监听器仅验证、解析、排队并唤醒 GUI。
- `Automation::with_transport(transport, wake)`：可信 Host 注入窄传输，继续使用
  同一个 engine/plan/operation；`AutomationTransport: Send` 只暴露启动身份与非阻塞接收。
  trait/opaque Incoming 可参与 wasm 编译；具体 in-process transport/client/pending 与工厂仅
  Native 提供。Web Envelope 内部非 Send 身份不跨线程，不放宽 Native Send 边界。
  有界 `InProcessTransport::new(wake)` 不发布 socket/registry、不签发 grant/Principal，
  入队仍经过严格预算/Envelope 校验和原 Host 授权。客户端断开不取消已交接 operation。
  factory 与 client 仅限可信组合根；接入远端前须先完成调用者认证。
- `pump(HostContext, view_handler)`：仅在 Host 安全点调度，最多消费 8 条排队消息。
  Context 给出已打开 session、generation、工作台观察、分类 admission 与操作/完整要求授权判定。
  admission 区分作者查询、作者写、保存/历史与作者冻结；apply 使用原 plan 的操作类别。
  原 Run Start/TestUi 在入场与 preflight 完成时复核作者冻结 gate；SavedPublication 仅是
  HostAdmission 预留字段，没有新增发布入口。原 GUI Draft 与未决操作分别返回
  `draft_active`/`busy`，查询不强行结束 Draft。
- 作者 Future 在后台运行，帧不阻塞等待存储。`is_mutating()` 纳入 GUI 作者命令 Busy；读查询不变成作者 Busy。
- `take_completed_results()` 返回原 ProjectId/generation 和完整 ProjectCommandResult；Host 每次 pump 后
  必须消费，复用原 controller 回执刷新、Diff 失效与 history 更新。切页不吞 Applied。
- view_handler 在 GUI 安全点接收类型化意图（含预览操作）；SetValue 最多 16 KiB，Debug 脱敏，结果不得回显输入值；不是 Project 命令，不允许绑定/事件业务旁路。
- 当前 engine/IPC 仍为 Native Unix 实现；transport/protocol 公共模块可参与 wasm 编译，
  不等于已有 Windows/Web engine 或 IPC。独立 Host/serve 属于后续 C3/C4。

请求最多 4 MiB、完整响应最多 16 MiB、监听并发客户端 8、请求队列 32、后台 Session 任务 1、
operation registry 2048（`MAX_OPERATIONS = 2048`，总回执预算 64 MiB，开始任务前预留完整响应空间）、prepared handles 32（总 review 预算 32 MiB）。Prepared 5 分钟过期，确定终态回执保留 10 分钟（`TOMBSTONE_TTL_SECONDS = 600`）。
tombstone 上限 8192 个（`MAX_TOMBSTONES = 8192`）、摘要最多 1024 bytes（`MAX_TOMBSTONE_SUMMARY_BYTES = 1024`）；
字节预算吃紧时先触发 TTL 过期并按最旧可确认终态回执提前退休为 tombstone 摘要；
达到 `MAX_TOMBSTONES` 时仅按 FIFO 淘汰最旧的已 `acknowledged` tombstone，未确认/不确定终态事实不会被自动淘汰。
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
[Editor 权威契约](../../../docs/architecture/architecture-contract.md)、
[实施计划](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/editor-authoring-ai-access-implementation-plan-2026-09-28.md)。

## 项目运行与运行界面（M6）

运行工具操作当前窗口的独立 `ApplicationRun`。`run.start` 读取项目 `main`；
`run.test_ui` 使用明确指定的 UI 资产，两者都不依赖活动作者 Tab 的事件选择。
它们复用本机 grant、原 ProjectSession generation 和 `operation.get/wait/ack`；不会创建作者历史、
修改已确认正文或执行自由 Host RPC。控制与 UI 输入需要显式 write grant。所有运行查询和控制
都重新授权完整冻结资源闭包，校验原 Run / Owner / Instance / Object generation；权限丢失、
作者写入 Busy 或观察退休时拒绝本次请求，不把输入延后重放。

| CLI | MCP | 必需输入 |
| --- | --- | --- |
| `run-start` | `run.start` | `expected_revision`，来自正式当前项目查询 |
| `run-test-ui` | `run.test_ui` | `asset`、`expected_revision`；完整测试指定 UI，不要求或修改 main |
| `run-pause` / `run-resume` / `run-stop` | `run.pause` / `run.resume` / `run.stop` | `run`，完整 `bprun:<UUID>` |
| `run-observe` | `run.observe` | `run: null` 发现当前运行；随后传确切 RunId |
| `run-ui-observe` | `run.ui.observe` | `owner`，完整回传运行目录中的对象 |
| `run-ui-perform` | `run.ui.perform` | `owner, expected_generation, target, action` |
| `run-interfaces` | `run.interfaces` | `instance`，完整回传目录中的行为实例 |

`editor.capabilities.schemas.runtime` 与 MCP `tools/list` 发布完整输入结构。Owner 包含
`run, owner, generation`；Instance 包含 `owner, instance, generation`；UI target 包含
`owner, kind: "ui_widget", object: "bpruntimeobject:<UUID>", generation`。只使用观察结果，
不能用作者 UiNodeId、裸 UUID、WidgetId 或任意对象文本构造运行目标。

`run.ui.observe.nodes` 的每条节点另提供 opaque `input_generation`，操作该节点时优先将
它完整传入 `expected_generation`。此租约绑定真实目标、Run/Owner/对象及挂载、视图、
焦点和输入上下文；目标自身标签、值、动作、布局、可见性或启用状态变化仍会失效。
其它控件的动态文本或进度变化不使稳定目标的租约失效。顶层 `generation` 保留原整份
观察的严格租约，旧调用方仍可使用；任一相关节点变化时需重新观察。两种 opaque 字符串
都不能截断、构造或与 Owner/target 的数值身份 `generation` 混用。

`editor.capabilities.schemas.runtime.region` 发布区域字段结构，MCP `run.observe` 描述同一目录。
已安装 Run 的 `run.observe` 另返回 `regions`：直接读取 RuntimeUiHost 当前注册区域，
即使 `ui` 尚为空，也包含未挂载和正在预留的区域。每条含确切 `run`、`name`、`generation`、
`size: { width, height }`、`available`、可空 `occupant` / `reserved`；两种 Owner 都是完整
Run / Owner / generation 身份。`available` 仅表示当前区域没有占用者或预留者，
不是挂载许可或事务租约；零尺寸仍按真实表报告。区域名来自当前观察，不从源码或静态
Name choices 猜测。尺寸、挂载、预留或退休后应重新观察；整个目录沿用确切 Run 与完整
冻结资源闭包授权，退休 Run 或授权不可用不能读取旧目录。无已安装 Run 的发现响应不含目录。

`run.start` 与 `run.test_ui` 的 operation 保持 Pending，直到正式冻结、编译及安装实际成功或失败。
`run.test_ui` 与 GUI 的“测试当前界面”共用入口，保留全部事件处理器，并挂载临时测试视图。
它读取已确认的未保存正文，仍受 Draft、待回执、权限与原项目版本门禁限制。
成功结果包含确切 RunId；取消、代际退休和安装失败返回确定错误。Ready 之后的业务故障在
`run.observe` 中观察，不把“已入准备队列”当作安装完成。读取确定终态后 ack；Pending 和
Unknown 不可 ack，Unknown 不可盲目重新启动。启动后的动态导航服务不受 receipt ack 影响。

外部函数 Task 的提交、完成通知和原 Runtime 接续由窗口所属的 Host 安全点消费，
不要求鼠标操作或可见绘制才能取得结果。运行准备仍只安装并排队，首次普通 tick 前的
旧通知不能提前启动新 Run。通知只推进原运行的零时间片；它不会增加
`active_seconds`，也不会代替 Delay、动画或场景采样所需的正常时钟。暂停只允许有界
结果进入原 FIFO，恢复后才继续 VM；停止后的迟到通知不能恢复旧 Run。

推荐的无源码操作流程：

1. 正式 `project.entrypoint` / `project.catalog` 获得当前项目基线，调用 `run.start`。
2. `operation.wait` 读取实际安装结果，再 `operation.ack`。
3. `run.observe {"run":null}` 获得 Owner / Instance 目录、已挂载 UI 和实际注册 `regions`；
   无 UI 挂载时也能从当前目录选择区域名，保留确切 Run 身份并在状态变化后重新观察。
4. `run.ui.observe` 在指定 Owner 查标签、源层级、geometry、supported actions 和目标的
   opaque `input_generation`。
5. 如果尚未聚焦，先使用当前观察的目标执行 `focus`，随后重新观察。
6. `activate`、`set_text`、`submit`、`toggle` 或 `set_value` 使用最新观察，动作通过正式 UI
   语义输入更新运行模型并进入共享事件 FIFO。回执只说明输入被接受；通过后续观察检查业务结果。

例如，输入动作（占位身份必须替换成实际观察结果）：

```json
{
  "owner": {"run":"bprun:<UUID>","owner":"bpowner:<UUID>","generation":1},
  "expected_generation":"<目标节点完整 input_generation>",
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
`command.apply` 消费一次。C2 的 apply 仍要求传回授权读取取得的完整 `expected_context`；
导入准备结果当前不附加 context，应在 import prepare 前实际 Catalog/Domain 查询并保留原 context。
不能因 prepared 来自导入工具而沿用旧弱 apply；期间作者 cursor 变化时拒绝，需重新查询并审阅新准备结果。迟到 Applied 仍由原 Controller 消耗并刷新对应项目，切项目
不会把其结果写入另一会话。准备本身不发布资源或生成作者历史。

最多保留 2 个独立导入作业，staging 输出预算总额 512 MiB；普通 prepared registry 的
review 字节额度不会替代此约束。`import3d-cancel` / `resource.import3d.cancel` 接收
`{"prepared":"原 opaque handle"}`，等待正式 job.cancel 清理回执。300 秒 TTL、已知
未消费票据的代际退休与显式取消复用该后台清理路径，清理失败保留预算/作业，不假报成功。
已开始 apply 的未知结果、panic 和不确定发布保留原 Session / job，不自动清理、不重试。
已知 Applied 的资产不能通过 staging.cancel 删除，正式撤销仍属于 Project History。

## M7：共享蓝图库、组合界面与受控数据

`editor.capabilities.schemas.m7_authoring` 发布正式 Attachment／Type／Local operation schemas；
模板和动态签名继续由 `blueprint_program.author_templates` 及当前文档发现。
共享蓝图库、组合 UI 与受控数据使用当前 schema 1 的完整正文，不提供旧 epoch 或旧文件
升级路径。资产分页用于发现，完整 Diff 和正式命令审查不截断；声明重构继续使用下述领域操作。

所有下列作者操作使用原 `command.prepare` → 审查 `review` → `command.apply` →
`operation.get/wait` → `operation.ack`。保留原 Project Revision 和 Document Revision；
不能把 Runtime 代际当作者 Revision。语义 target、graph/type/member/port/slot 身份均从当前
`document.query`／`capabilities.discover` 复制，不构造猜测 UUID。

- 真正 Library 资产：CreateAsset kind 为 `{"custom":"blueprint_library"}`，domain
  `cell.blueprint_library`。实际可用操作由该 Library 的发现结果提供。
- 从 UI／Scene／Prefab 提取共享代码：`extract_domain_artifact` 是正式 Project Command，
  字段为 asset、request、destination、name、pin_new_reference。request.operation 必须为
  `behavior.extract_shared`，target 是当前 `behavior.attachment`，arguments 为空，
  expected_revision 是原 Document Revision，dry_run=false。审查必须同时包含原宿主更新和
  新 Library；普通 ApplySemanticAction 不执行提取，用户不供正文或缓存签名。
- 选择共享来源：ApplySemanticAction `behavior.source_set`，按正式参数提供
  behavior.resource 和真正 Library definition 的完整 Reference。具体宿主 Slot／局部对象
  与 Library 的代码 Definition／Graph／Type 分开，原 Slot 配置必须仍能通过新来源校验。
- 命名数据：`behavior.type_create/set/delete` 支持有界 Array／Struct／Enum；
  `behavior.local_create/set/delete` 使用实际 Graph 和 lexical local Reference。
  变量、端口和字面量的 BehaviorTypeArgument 可是标量 Text，或 query 返回的 tagged
  named/imported SemanticValue；不可将任意 Object/Any 或 UUID 字符串转为名义类型。
- Array／Struct／Enum 作者字面量使用 BehaviorAuthorValueArgument：外层
  Object `{behavior.kind: Text, behavior.value: SemanticValue}`。compound value 是 Object，
  具有 behavior.type 与分别对应的 behavior.items、behavior.fields、behavior.variant。
  Struct field 项是 `{behavior.id: FieldId Text, behavior.value: nested literal}`；
  Enum variant 是现有 VariantId Text。完整嵌套 schema 可在 capabilities 中读取。
  默认深度 32／节点 16,384；Array≤4,096、Struct/Enum≤256；实际声明还会约束类型与数量。
- 公开 Task：`behavior.task_create`／接口发现支持多个稳定输入／输出端口。编辑已有端口时
  behavior.port 是完整现有端口 Reference。静态代码声明来源与实例实际端点分别核验，
  参数和结果经原目标 Owner FIFO 与 HostTask 回执传递，不将异宿主图塞进 caller VM。
- UI 资源组合：`ui.resource_instance_create/rebind` 引用真实 UI；`ui.public_slot_declare/remove`
  宣告公开槽，`ui.slot_content_attach/detach` 管理调用方正文，`ui.constructor_property_set`
  配置已声明公开 Property。按当前 UI schema 复制完整 UI resource、public export、Slot
  身份与签名。派生资源子树保持只读，不扁平化为外层作者节点。自由 `on*`／`bind*`／`command*`
  属性依然不开放；正式 typed 行为协议与 Runtime 公共能力另行验证。

## M7：私有运行调试

`run.debug.*` 复用运行中 GUI 的唯一 Runtime 和共享 debugger driver，Native CLI 等价命令
为 `run-debug-targets`、`run-debug-pause`、`run-debug-step-into` 等；也可使用通用 request。
全部 debug 工具（含 frames/variables 读取）要求独立显式 Host write/debug grant，
`CELL_EDITOR_AUTOMATION_WRITE=1`、项目 write access 及当前完整冻结来源权限。
它们不会将私有变量放入 `run.observe`，也不会创建作者历史。

1. 使用 `run.debug.targets` 的 run/limit 发现真实 Task、code_source、endpoint_source、状态
   和当前 lease。SourceOwner 指向代码 Library，端点指向具体 UI／Scene／Prefab。
2. `run.debug.pause` 接受完整观测 Task；不能抢占同 Owner 的另一同步段或重排 FIFO。
   等待一个稳定 pause／Waiting lease；pause_requested 只表示已请求。
3. Continue／StepInto／StepOver／StepOut／Cancel 接受完整原 lease，包含 Task／Invocation、
   pause generation、query epoch、Host generation、可空 core pause generation。
   操作返回 control_accepted 后，CPU Yield／异步来源准备由共享 driver 继续；再次查询 targets
   获取实际状态和新 lease，不能把 accepted 当作最终节点已经执行完成。
4. `run.debug.frames` 按显式 frame/value/byte 预算只读真实 arguments、lexical locals、outputs、
   temporaries；`run.debug.variables` 按 offset/limit/bytes 读取选定实例的私有变量页。
   旧 lease、运行/Owner 退休、查询 epoch 或 Host 代际变化明确拒绝，查询不重新求值。
5. `run.debug.breakpoints` 使用实际冻结 code source 的完整位置替换实例策略，
   与 GUI 缓存同步；不是作者修改。Default 字段不偷偷补成当前节点或来源。

Step 始终保持 Run Paused，不推进其他 Owner、输入或时钟；异步 Waiting 保留原真实 timer／
event／ticket。真正效果安装使用内部不可构造、不可克隆的 sealed permit；异步来源准备 Pending
时不消费它，Ready／明确 Failed 时才安装或拒绝。工具不能供 permit、自由 Host RPC 或 private
Widget 字符串。待安装效果完成前拒绝另一控制；`operation.ack` 只回收确定终态工具回执，
不消费安装许可、不取消 Task、不解除暂停。Unknown 不可 ack 或盲重试。

Text／Name／Object 和复合值正文默认隐藏，复合值不展开，因此嵌套文本、私有对象、长度不会
通过 Debug 格式输出。数值与布尔可见；完整类型/source 身份和声明名仍用于定位。
受保护 UI 输入能力仍沿原 protected policy；此接口不新增密码、剪贴板或源码写入旁路。

私有 debug 工具的 operation.get/wait 每次交付缓存结果也会异步核验当前完整来源权限，再在
Host 安全点复核 write grant、Run、Session 与 Host 代际。它只授权交付原结果，
不重新运行控制或求值。撤权／忙碌时保留已接受结果并拒绝载荷；ack／TTL 会清理私有标签。
内部授权探针不可由 Wire 反序列化，也不是额外公开 Host RPC。

### P4：Pin、轨迹、故障和终态历史的私有桥接

P4 工具沿用 `Request::Runtime → RuntimeIntent::Debug → DebugIntent`，在 Host 安全点
调用当前 GUI 所用的同一 `RunSession` / Kernel 服务，不创建新的执行器、作者状态或
`ProjectCommand`。所有工具仍要求 Host 显式 opt-in、项目 write access、原 attach grant，
以及当前项目、Run、Session、Host 和完整冻结来源闭包的授权。`run.observe` 的公开形状不变。

MCP 与 capabilities 使用同一严格工具声明。Native 可通过既有通用 `request` 发送相同
versioned Envelope，其中 request 为 `{"method":"runtime","intent":{"intent":"debug",
"control":{"action":"history","run":"bprun:<实际 UUID>","limit":32}}}`。
P4 本身不新增 Native CLI 命令行简写；现有 `run-debug-*` 简写保持原集合。
`schema_id`、`version`、实例和 grant 仍需来自当前正式连接。

| 工具 | 必需参数 | 私有结果与预算 |
| --- | --- | --- |
| `run.debug.pins` | `instance, limit, bytes` | 实际实例的完整 Pin catalog：`source, runtime_node, pin, input, type`；limit 1–4096，bytes 1–1 MiB。目录放不下明确拒绝，不隐式遗漏来源。 |
| `run.debug.watch` | `lease, pin_source, limits` | lease 是完整 Frame lease；只读已缓存值，返回 `cached / not_evaluated / unavailable / truncated`，不强制求值。 |
| `run.debug.trace` | `lease, limit, bytes` | 当前完整 Task lease 的捕获轨迹，事件只含 `sequence, steps_used, cursor`；limit 1–4096，bytes 1–1 MiB。 |
| `run.debug.capture` | `run, trace_events, trace_bytes, fault_limits, capture_faults` | 可选 `history_limits`，缺省 32 records / 2 MiB；原子 preflight 后返回 `accepted, policy, history_limits, lease`。trace 上限 4096 events / 1 MiB；两个 trace 容量同时为 0 才关闭轨迹。 |
| `run.debug.history` | `run, limit` | limit 1–32；返回完整的有界终态目录、count、完整 history lease、state、code_source 与 endpoint_source；消息正文隐藏。整个响应至多 64 KiB。 |
| `run.debug.history_fault` | `lease, limits` | 原 history lease 对应的不可变故障帧和 Pin；故障正文隐藏。`variables_tool` 指向同一历史上下文的 `run.debug.history_variables`。 |
| `run.debug.history_trace` | `lease, limit, bytes` | 同一 history lease 的不可变终态轨迹；limit 1–4096，bytes 1–1 MiB。 |
| `run.debug.history_variables` | `lease, offset, limit, bytes` | fault 时保存的实例变量，limit 1–256，bytes 1–1 MiB；返回 `values, next_offset, bytes, captured:true, truncated, total`，绝不改读 live 变量。 |

`limits` / `fault_limits` 是严格对象 `{frames, values, bytes}`，上限分别为 64 / 4096 /
1 MiB。查询 budgets 全部为正；关闭故障捕获时配置可为 0，开启时三者必须为正。
`history_limits` 是 `{records, bytes}`，上限 32 / 2 MiB；两个字段同时为 0 可关闭历史保留。
Runtime 缺省 capture disabled；Editor 默认 policy 为 trace 128 events / 32 KiB，fault
16 frames / 64 values / 16 KiB，`capture_faults:true`。实际安装默认策略由 App 运行组合入口负责。
改变 capture policy 不推进 VM，不改作者历史；返回新 Task lease 或无当前选择时 null，旧
Task/Frame lease 不能沿用。历史 lease 是终态记录的独立身份，由 Kernel 精确校验。

Frame lease 的 wire 形状为：

```json
{
  "task": {
    "task": {
      "instance": {
        "owner": {"run":"bprun:<UUID>","owner":"bpowner:<UUID>","generation":1},
        "instance":"<工具返回的完整 typed InstanceId>",
        "generation":1
      },
      "task":"<工具返回的完整 typed TaskId>",
      "generation":1
    },
    "invocation":"<工具返回的完整 typed InvocationId>",
    "pause_generation":1,
    "query_epoch":0,
    "host_generation":1,
    "core_pause_generation":1
  },
  "frame":"<工具返回的完整 typed FrameId>"
}
```

上述 UUID 与类型前缀必须使用真实工具返回值；示例不可直接提交。完整 `pin_source` 沿用
`DebugSource` 的 project / asset / definition / graph / node / pin / port，三个可空字段也必须
显式出现，不能从当前选择补齐。code source 指向冻结代码版本，endpoint source 指向实际宿主。

History lease 的 wire 形状为 `{scope, generation}`。scope 必须保留完整 InvocationScope：
`{run, owner:{run,owner,generation}, instance:{owner:{run,owner,generation},instance,generation},
invocation, task}`。顶层 run、owner.run 与 instance.owner 必须一致；Kernel 继续核验实际
Run/Owner/Instance 生命周期、记录 generation 和淘汰状态。读取终态故障不要求 Scheduler
仍保留 live Task，但仍要求真实存活的 Run 和当前授权 proof。停止、关闭 Owner 或淘汰记录
后不能用旧历史身份读取另一记录。`history_variables` 使用同一个 lease，只分页已保存的行；
`total` 和 `truncated` 表示捕获是否完整，`next_offset` 不承诺恢复从未捕获的值。

所有结果包含 `author_history_changed:false`。最终 JSON 在附加 `private_debug_context` 后
经 `encode_bounded` 检查：Pin / trace / history variable 用 bytes，watch / history fault 用
limits.bytes，history / capture 用 64 KiB；不能把内部 snapshot 预算当作无限 Wire 预算。
JSON 编码及身份元数据放不下时明确 `budget_exceeded`，调用者可提高显式预算后重新只读查询。
Text / Name / Object / Handle / Resource 和复合值正文复用原 `redacted` 策略；自由格式故障
message / fault_message 只返回 `{redacted:true}`，不通过 Debug 或错误 Display 回显私有正文。
数值、布尔及有限 vector/color 沿用原观察策略。

本切片包含严格字段、预算、Frame/history lease、版本、当前项目身份、grant 目录与输出
脱敏回归用例。按本次分工未运行构建、测试、格式化、Native GUI 验收或 Git 提交；这些由主代理
整合后执行，不能将新增用例或桥接实现视为已通过运行验收。


## 当前运行的 UI 数值函数授权

`run.ui_value.revoke` 要求原 `run` 和正整数 `expected_grant_generation`，与输出面板的
“撤销对象函数权限”共用 Runtime control。`run.observe.ui_value_access` 为当前使用该能力
运行的只读 `{run, grant_generation, enabled}` 投影；无此功能时为 null。旧 Run、旧代次、
已结束运行拒绝，不能转向后继 Run。该操作只减少当次可信内置 UI 数值函数的读写权限，
不保存权限、不修改作者文档，也不对已发生的 Runtime 模型写入作补偿或重放。

LibraryCall 的正式对象作者配置沿 `blueprint.property_set`，属性名 `blueprint.library_context`，
值为 Null 或精确 `{library.binding: BindingId文本}`。绑定须来自同一拥有者定义的授权查询。
上下文不接受 Runtime handle、WidgetId、自报Owner或名字；未配置节点可保存，编译明确失败。
Inspector Bridge 继续操作真实 retained 控件，同一当前 UI Logic 表面的 LibraryCall 也使用
owning UI asset/Definition/graph 和原 PR/doc revision；切到 Layout 会退休旧观察及输入。

## 模型浏览器与光追预览自动化

通过 `cell_editor_cli --instance ID mcp` 连接 GUI 后，可调用 `model.preview.observe` 与 `model.preview.control`。
两者面向当前已打开的模型浏览器（`EditorKind::Model`），只操作临时视图状态。

- **授权与边界**：经 `start_view` 后台通过 `read_asset_metadata` 按确切 `ProjectRevision` 校验 `asset.view`，
  回到 GUI 安全点复核后执行；不写入任何 Project 作者文档、不推进 `ProjectRevision`、不进入 Undo 历史，也不要求作者写租约。
- **单一执行路径**：视口模式切换（`wire` / `clay` / `material` / `trace`）与模型控制页签动作均与 GUI 共用
  `ModelDocument::set_viewport_mode_by_key`、`ModelDocument::handle_control_action` 和 `CellEditor::sync_model_controls`，
  控制完成后自动同步侧边栏 UI 并返回最新观察快照（`author_content_modified: false`）。
- **光追预览与降噪控制**
  - `set_viewport_mode`（`wire` / `clay` / `material` / `trace`）、`set_ray_tracing_preference`（`enabled`）
  - `set_trace_denoise`（`off` / `light` / `standard` / `strong`，实时 GPU À-Trous 引导降噪，不重置已累积 SPP）
  - `{"action":"set_trace_final_denoise","enabled":true}` 开启当前页签的 OIDN 完成帧降噪，传 `false` 保持实时效果。两种选择都保留已累积的 SPP 和实时降噪设置。
    `trace.settings.final_denoise` 记录页签选择，默认 `true`。`trace.final_denoise_available` 表示桌面应用已[选定库文件](../README.md#系统设置)。只有完整渲染达到目标样本数后才会尝试降噪，实际处理进度和结果见 `trace.status`。缺库或处理失败时保留实时效果。自动化请求不接受库路径。
  - `set_trace_filter_glossy`（`0.0..=1.0`）、`set_trace_clamp_indirect`（`off` / `strong` / `standard` / `relaxed`）
  - `set_trace_sampling`（`pcg` / `sobol`）、`set_trace_samples`（`16 | 64 | 256 | 1024`）、`set_trace_bounces`（`1..=32`）
  - `set_trace_display` 的 `mode` 可选 `filmic`（模型预览默认值）、`highlight_compress`、`linear_inspect`。切换输出曲线不重置已累积的 SPP。
  - `set_trace_scale` / `set_trace_batch` / `set_trace_diagnostic` / `set_trace_background`、`trace_pause_toggle` / `trace_cancel`
  - `set_control_tab`、`set_exposure` / `set_environment_rotation` / `set_environment_intensity` / `set_light_preset` / `set_camera_preset` / `reset_camera`
  - `set_light_preset` 的索引 0、1、2 分别为柔光三点、蝴蝶光、冷暖轮廓，3、4、5 为阴天柔光、日出、天窗，7、8、9 为金属条光、高调白棚、伦勃朗，10、11、12 为实拍 HDR 林间晨光、水城暮色、纱帘日光，13 为程序化天空。索引 6 保留给页签内本地导入的全景。异步加载完成后，观察结果中的 `lighting.preset` 才会反映新预设。
  - `set_procedural_sky` 接受 `field` 和 `value`。请等 `lighting.preset` 显示为 13 后再调节，其他预设下会返回 `view_blocked`。`lighting.procedural_sky` 在程序化天空生效时返回下列七项参数，其余预设返回 `null`。当 `lighting.sky_pending` 为 true，当前天空参数对应的环境图尚未应用。通过 `set_environment_rotation` 设置太阳方位，当前值见 `lighting.rotation_degrees`。

    | `field` | 含义 | `value` 范围（含端点） |
    | --- | --- | --- |
    | `elevation` | 太阳高度角 | 0–85° |
    | `size` | 太阳角直径 | 1–20° |
    | `sun` | 太阳强度 | 0–4 |
    | `sky` | 天空强度 | 0–3 |
    | `haze` | 雾霭 | 0–1 |
    | `warmth` | 冷暖 | −1–1 |
    | `ground` | 地面反照率 | 0–1 |

  - `set_studio_fill` 的 `value` 范围为 0 到 2，仅对影棚灯组有效。观察结果中的 `lighting.studio_fill` 返回该倍率。`reset_lighting` 保留所选预设，重置曝光、旋转、强度和辅光倍率。程序化天空生效时，天空参数也恢复默认值。
- **展台形状与参数**
  - `set_stage_preset` 用 `index` 选择展台。观察结果的 `stage.preset` 使用同一编号，编号与侧栏卡片的排列顺序无关。

    | `index` | 形状 |
    | --- | --- |
    | 0 | 圆形展台 |
    | 1 | 平面地面 |
    | 2 | 弧形摄影棚 |
    | 3 | 墙角影棚 |
    | 4 | 方形展台 |
    | 5 | 双层圆台 |
    | 6 | 阶梯展台 |
    | 7 | 光环展台 |
    | 8 | 拱形壁龛 |

  - `stage.parameters` 只列出当前形状支持的字段和对应值。`set_stage_parameter` 接受其中一个 `field` 和有限数值 `value`。未知字段或数值越界返回 `invalid_request`，字段不适用于当前形状时返回 `view_blocked`。长度以模型最长边为 1，旋转角度使用度数。

    | `field` | 含义 | `value` 范围（含端点） |
    | --- | --- | --- |
    | `width` | 宽度 | 1–12 |
    | `depth` | 深度 | 1–12 |
    | `height` | 台高 | 0.04–0.5 |
    | `diameter` | 直径 | 0.4–3 |
    | `radius` | 圆角半径 | 0.01–0.4 |
    | `wall_height` | 墙高 | 1.5–5 |
    | `wall_distance` | 墙距 | 0.9–3 |
    | `rotation` | 旋转角度 | −180–180° |
    | `step_inset` | 台阶内缩 | 0.05–0.45 |
    | `sweep_radius` | 弧形背景半径 | 0.1–1.2 |
    | `ring_diameter` | 光环直径 | 1.2–3 |
    | `thickness` | 厚度 | 0.03–0.22 |
    | `arch_width` | 拱门宽度 | 1.3–3 |
    | `arch_height` | 拱门高度 | 1.4–3 |

    例如，选择展台 8 后，向 `model.preview.control` 传入当前模型的 `asset`，将 `action` 设为 `{"action":"set_stage_parameter","field":"arch_height","value":2.5}`。回执的 `stage.parameters.arch_height` 显示调整后的值。

  - `reset_stage` 不带参数，只重置当前形状的参数，保留展台类型和表面颜色。
- 完整 JSON Schema 同源发布在 `capabilities.schemas.model_preview` 与 MCP `tools/list`。

## 模块分层与工具分发结构

`app/cell_editor/src/automation/` 保持全部公开路径与协议 v1 兼容，内部核心引擎按职责分层组织：

- `engine/mod.rs`：`Automation` 协调器、`HostContext`、`pump` 与 `dispatch` 入口。
- `engine/policy.rs`：请求分类、`HostAdmission` 准入闸门、checked context 规则与命令校验。
- `engine/source_lease.rs`：`SourceLease`、worker 端只读源复核与共享 `run_checked_source_query`。
- `engine/prepared.rs`：`PreparedPlan`、`Prepared` 审阅编码与单次应用生命周期。
- `engine/receipts.rs`：操作回执、tombstone、确定性摘要及共享槽位/容量/pending 准入原语。
- `engine/worker.rs`：`Finished` / `Completion` 与 panic-safe `spawn_completion` 后台派发器。
- `engine/capabilities.rs`：Host 能力投影、域视图过滤与归档交付权限复核。
- `engine/project_runner.rs`：后台 `ProjectSession` 查询、准备、保存与历史执行器。
- `engine/*_engine.rs` 与 `engine/tests/`：各领域子引擎（import/function/resource/lifecycle/runtime/breakpoint/editor_ui/publication/session/result）及单元测试。
- `mcp::tool_request`：MCP stdio 与 `cell_editor_bridge` CLI 共用的工具名到类型化 `Request` 分发入口，避免两套路由漂移。
