# Cell Native 和 Web 共用工具能力与 WebMCP 实施方案

日期：2026-10-12。状态：待用户审阅，尚未授权编码。

2026-10-18 衔接：[CLI/GUI 共用架构](../architecture/cell-editor-cli.md)将连接 GUI 与独立
无窗口 Host 纳入同一工具目录和应用服务；共用层实施应合并推进。本文的旧基线计数、格式与
状态描述需按当前源码重核；CLI 方案不代表本计划的 WebMCP 外部接入已获实现授权。

2026-10-19 范围更新：CLI V2 已批准独立 `app/cell_editor_cli` 项目，已完成 C1 连接 GUI
只读查询，实际状态见[CLI 实施记录](cell-editor-cli-progress.md)。已有 Player/Publish
直接复用；本提案中相关来源/工具合同作为最小接入前置协调，不展开 WebMCP 或全面 GUI
重构。当前事实与旧任务替代见[源码重审](cell-editor-cli-review-2026-10-19.md)。

目标是让模型通过正式工具查询和操作正在运行的 Cell Editor，Native 与 Web 共用能力定义、
命令执行、权限和回执规则。Native 保留本机 MCP 接入，Web 增加浏览器 WebMCP 接入；
两端始终使用当前窗口唯一的 ProjectSession。

建议先整理现有自动化执行层，补齐 Web 宿主唤醒和版本前置条件，再分阶段开放查询、编辑、
项目生命周期、运行与调试。WebMCP 不拥有作者内容、存储、历史或运行语义。

## 走查基线和范围

源码基线为 main 的 `5730aef2`；开始走查时工作区干净。结论来自当前 Cargo manifest、
源码、机器格式登记及官方 WebMCP 资料。本轮未构建、启动应用或操作浏览器；下面的
“现有”表示源码已提供相应实现，不表示本轮实际验收通过。

遵守[输入和作品命令契约](../architecture/editor-interaction-command-contract.md)、
[平台模型](../architecture/platform-model.md)和
[当前格式基线](../architecture/format-baseline.md)。

### 当前自动化能力

入口位于 [automation 模块](../../app/cell_editor/src/automation/mod.rs)，
工具列表由 [mcp.rs](../../app/cell_editor/src/automation/mcp.rs) 装配。
当前静态目录为 44 项：

| 分组 | 数量 | 已声明工具 |
| --- | ---: | --- |
| Native 连接 | 2 | `editor.instances`、`editor.attach` |
| 状态和领域查询 | 5 | `editor.state`、`editor.capabilities`、`capabilities.discover`、`project.catalog`、`document.query` |
| 作者命令和回执 | 5 | `command.prepare`、`command.apply`、`operation.get`、`operation.wait`、`operation.ack` |
| 入口和保存历史 | 5 | `project.entrypoint`、`project.save_all`、`document.save`、`history.undo`、`history.redo` |
| 视图和布局预览 | 3 | `editor.view_intent`、`preview.observe`、`preview.perform` |
| 项目生命周期 | 2 | `project.create`、`project.open` |
| 三维来源导入 | 2 | `resource.import3d.prepare`、`resource.import3d.cancel` |
| 运行 | 10 | `run.start`、`run.test_ui`、`run.cancel_start`、`run.pause`、`run.resume`、`run.stop`、`run.observe`、`run.ui.observe`、`run.ui.perform`、`run.interfaces` |
| 调试 | 10 | `run.debug.targets`、`run.debug.pause`、`run.debug.frames`、`run.debug.variables`、`run.debug.breakpoints`、`run.debug.continue`、`run.debug.step_into`、`run.debug.step_over`、`run.debug.step_out`、`run.debug.cancel` |

`command.prepare` 当前公开 11 种 ProjectCommand：创建目录、创建资源、重命名、移动、复制、
删除、设置入口、领域语义操作、领域资源提取、单文档保存和全部保存。
[schema.rs](../../app/cell_editor/src/automation/schema.rs) 中完整 ProjectCommand 的 `$defs`
还包含内部操作，不能将这些变体全部视作已经开放的工具。

蓝图、UI、Scene 的具体操作通过 Domain Adapter 的 schema 和目标 affordance 发现。
例如函数、任务、节点、连接、Entity 和组件的创建，应继续走 `apply_semantic_action`，
不在 WebMCP 中重新实现领域规则。53 个蓝图节点模板来自当前
[NodeTemplate](../../blueprint_definition/src/types.rs)，不等于 53 个独立 MCP 工具。

### 现有执行规则可以复用

[engine.rs](../../app/cell_editor/src/automation/engine/mod.rs) 已保留启动身份、会话代际、原 Session
对象身份、published revision 和 author cursor。prepare 生成完整 Diff 与不可编辑的计划句柄；
apply 复核原来源和完整影响范围，一次消费计划。

默认构建启用 `memory-first-authoring`。存在 author cursor 时，实际使用
`prepare_session_edit` 和 `prepare_session_save`；编辑被会话接受与正式保存已有不同结果类型。
共用层必须保留这些正式结果，不能把“已编辑”描述成“已保存”。

Pending、Completed、Failed、Acknowledged、Unknown，以及 ack 后的 tombstone、容量背压和
迟到结果消费均已有实现。Unknown 不证明未执行，不能重新提交原写操作。
运行、预览输入和私有调试读取有独立来源及授权，不属于作者修改。

### 当前不能直接搬到 Web 的部分

| 位置 | 实际耦合或缺口 | 方案中的处理 |
| --- | --- | --- |
| `automation/mod.rs`、`engine.rs` | 整个 engine 限制为 Unix 非 wasm；持有 native Server、mpsc、thread 和阻塞等待 | 拆出共享执行与回执，平台只负责传输和调度 |
| `automation/mcp.rs` | 工具目录、参数解码、实例选择、JSON RPC I/O、阻塞 wait 混在一起 | 共用目录和 codec；Native stdio 保留在适配器 |
| `automation/protocol.rs` | Instance 含 PID、executable、socket；capabilities 固定 Unix transport | 共用 Host identity，平台连接描述独立；不为 Web 伪造 socket/PID |
| `ui/automation_host.rs`、`project_controller/automation_port.rs` | 观察、授权、来源获取及结果消费大部分被 Unix cfg 包围 | 平台无关 Host Port；环境变量授权留在 Native |
| `project_controller/lifecycle.rs` | 跟踪生命周期及完成事件限 Native | Web GUI 和工具收敛到同一个受跟踪用例 |
| `automation/lifecycle_protocol.rs`、`project/store.rs` | Create 必填 locator，而 Web Provider 创建只接受默认存储且生成 ProjectId | 类型化 Create destination 与 Open locator 分开建模 |
| `automation/import_protocol.rs` | 三维导入要求本机绝对文件路径 | 首版 Web 不开放该工具；后续以已授权 source handle 接共享导入 |

还有一个必须补齐的并发前置条件：目前 `command.prepare` 公开参数只有 expected_revision，
author cursor 由 engine 在请求处理时捕获。已有 SourceLease 能防止 prepare 后来源变化，
但不能据此认定模型读取和 prepare 之间的所有作者变化均被公开合同完整约束。
新合同须明确绑定模型读取时的作者游标，并覆盖该时间窗口的回归。

现有自动化 Busy 主要来自 Controller pending、作者读取和 Scene queued edit，并未完整覆盖
Inspector 输入、拖动和项目设置等未确认 Draft。P2 由共用 Host Port 提供作者意图 gate，
核对并复用当前 `ui/application_run.rs` 的多作者表面 Draft 判定，在 prepare/apply/save/history
前复核；查询不因此全部禁用。不能把自动保存的交互安静期标记当作完整 Draft 门禁。

当前不存在通用的“多个工具调用合成一次作者事务”公开工具。一次领域操作可以原子改变多个
对象；多次 prepare/apply 仍是多次命令。首版不在桥接层拼装作者正文或伪称整个模型任务可一次撤销。

### Web 入口和实际存储

[index.html](../../app/cell_editor/index.html) 已有 `get_editor_startup_status` WebMCP 工具，
通过 `document.modelContext` 注册，仅读取启动 DOM 的 ready、stage、error；它未连接作品能力。

[lib.rs](../../app/cell_editor/src/lib.rs) 的 `run_web` 启动同一个 CellEditor，
[eui_winit](../../eui_winit/src/lib.rs) 用 spawn_local 初始化 WebHost 和 Canvas。
目前没有导出的作品工具调用桥。

Web 项目由 ProjectStoreProvider 和 WebProjectSessionRegistry 管理。IndexedDB 是项目元数据、
事务和恢复的权威；Content 可镜像到 OPFS，差异由 Storage Provider 处理。
Web Locks 管理同 ProjectId 的单写者租约，BroadcastChannel 通知 generation。
工具不得直接操作这两个存储后端或另外打开可写 Session。

Web 当前有 pending 时通过持续帧消费异步任务，不能因此认定现有 GUI 异步全部失效。
但 WebHost 初始化没有安装 application HostWaker，也没有对应的 Web user_event 服务入口。
闲置时 JS 新请求的到达、绘制暂停时的完成消费，必须补齐类型化通知与 `service_host_work`。
HostWaker 是 Send/Sync 回调，不能直接捕获 WebHost 的 Rc/RefCell。

### 已发现的文档漂移

[automation.md](../../app/cell_editor/docs/automation.md) 仍描述已移除的 domain.migration 工具、
历史 epoch/LegacyMain、语义协议 2、37 个模板、旧 socket 目录及“桥不启用实验作者路径”。
这些不能作为本次实现规格。

[当前格式机器登记](../architecture/format-baseline-registry.json)及格式文档说明：
Program、Library、UI、Scene、Prefab 作者信封当前为版本 2，其余按登记各自取值。
app README 的“全部为 1”已经落后；自动化协议当前为 1，不能与作者格式版本混用。
实施时同步修正本次涉及的说明，不借此改作者存储格式、添加历史格式兼容或扩大迁移范围。

## 共用工具能力设计

### 结构和所有权

```mermaid
flowchart TD
    N[Native CLI 和 MCP] --> NT[Native 传输适配]
    W[浏览器 AI] --> WT[WebMCP 和 WASM 适配]
    NT --> C[共用工具目录和参数解码]
    WT --> C
    C --> E[共用执行 引用校验 授权和回执]
    E --> H[当前 CellEditor Host Port]
    H --> P[唯一 ProjectSession 和 Domain Adapter]
    H --> R[已有视图和运行控制]
    P --> S[现有 Storage Provider]
```

先在 `app/cell_editor/src/automation` 内重组，不为本次接入新增 crate。
工具组合属于 App；Project、语义和存储层不依赖浏览器协议。

| 层 | 职责 | 拟落点 |
| --- | --- | --- |
| Tool Catalog | 工具名、标题、简洁说明、参数 schema、类别、影响类型与平台需求的唯一登记 | 新 `automation/tools.rs` 和 `tool_codec.rs`，复用现有 schema 模块 |
| Tool Engine | Host 绑定、授权、Busy、prepare、apply、来源、回执和预算 | 重组 `engine.rs`；拆出共享 execution/receipts，去掉对 Server 的所有权 |
| Editor Host Port | 提供当前 Session；处理视图/运行意图；消费原结果、刷新投影 | `ui/automation_host.rs`、`project_controller/automation_port.rs` 与现有 runtime/debug/lifecycle 模块 |
| Native Adapter | 同用户连接校验、实例发现、socket、stdio 和 Native 授权激活 | `native.rs`、`mcp.rs`、bridge executable |
| Web Adapter | 有界 JS 参数输入、Promise、入队、生命周期与 WebMCP 注册 | 新 `automation/web.rs`、Web JS 模块、`index.html` |
| Host 调度 | 通知、非阻塞执行、完成消费、时间和等待 | 复用 `ProjectTaskHost`、HostWaker 和 `web-time`；补 `eui_winit` Web user_event |

共用层只接受类型化请求；不认识 socket、DOM、文件选择器或任意 JavaScript。
Native 可以在其后台执行器内部阻塞驱动 Future，Web 使用本地异步执行；共享函数本身采用 async，
不含 thread::spawn、阻塞 sleep 或 pollster::block_on。
读请求不抢作者写权，但遵守现有会话与任务背压；预览和运行控制在 Host 安全点执行。

### 能力目录和开放范围

保留现有逻辑工具名。Native 的 instances/attach 只属于连接管理，Web 在当前页面绑定 Host。
`get_editor_startup_status` 保持独立启动工具，不能代替 editor.state 或 document.query。

每个能力分别报告 supported、authorized、available 及稳定原因：平台实现、已授权范围、
当前前置条件是不同概念。未运行、无项目、Busy 或只读项目不应被描述为永远不支持。
工具目录不随每次选中对象切换重建；目标级能力从正式领域发现结果取得。

首版覆盖作者编辑、项目创建/打开、现有视图/预览、运行和可移植调试。
三维导入保持 Native 已有能力，Web 返回清晰的平台缺口，不注册可执行的假路径入口。
后续导入需要单独开放文件来源授权和 source handle，不属于首版必达范围。

建议补 `project.list`，经当前 Provider 列举授权项目，以支持 Web 打开已存在项目；
默认不扫描 Native 任意目录。建议补按工具名/类别读取 schema 的接口，让模型逐步发现，
避免 editor.capabilities 一次返回所有节点模板和巨大 `$defs`。
新增工具与现有工具来自同一个 registry，两端的目录、解码器和能力投影使用相同元数据。

| 能力类别 | 作者历史 | 首版 Web 开放条件 |
| --- | --- | --- |
| 查询和发现 | 不改变 | 页面会话授予对应项目读取 |
| 作品编辑 | 正式命令一次确认形成一次作者历史 | 已授予编辑、目标可写、原版本一致、无冲突 Draft |
| 保存和 Undo/Redo | 使用正式保存/历史合同 | 完整范围权限、精确作者基线 |
| 文档导航和布局预览 | 视图或运行状态，不写作品 | 已授权目标与有效 view/preview lease |
| 创建和打开项目 | 使用现有生命周期；不丢弃当前未保存状态 | 生命周期授权、默认存储/合法 locator、原会话代际 |
| 运行和运行界面输入 | 不写作者历史，使用冻结来源 | 独立运行授权及真实 Run/Owner/target lease |
| 私有调试 | 不写作者历史 | 独立调试授权，每次读取复核实际来源；默认脱敏 |

领域操作示例：蓝图函数和任务、节点与连接、内嵌行为和资源引用；UI 控件和参数；Scene 的
Entity、Transform、相机、光源和参数化模型。能力以 Adapter 实际发现为准。
对 GUI 独占操作先核对正式 Command，必要的小缺口明确列入对应阶段；不从 Widget 或 JSON 旁路补写。

当前公开 view_intent 只有文档激活、design/preview、fit 和 zoom；蓝图逐层导航还需要明确的
Definition/Graph/Reference 意图。P4 补类型化目标，复用现有 blueprint_navigation 的来源读取、
只读引用和面包屑投影；不能把“打开所属文档”当成已经进入指定内嵌图。

### 明确的读取基线和结果

共用工具查询返回 `context`，包含 Host 启动身份、session_generation、ProjectId、
published revision 和可空 author cursor。memory-first 会话必须有有效 author cursor；
领域查询同时返回实际 document revision 与完整 SemanticRef。

修改类请求携带 `expected_context`，并在 prepare 时与查询基线严格比较；不自动填入“当前最新”
游标。内部 SourceLease 继续绑定 Session 对象身份，防止同 ProjectId 的不同句柄被误用。
读取结果的 context 要在查询前后复核一致；遇到变化返回 conflict，不把旧正文与新游标组合。
现有 expected_revision 与 context 有重叠时必须相等，不能让调用者任选其一绕过检查。

保存、历史、入口设置、运行准备和生命周期都保留各自真实来源合同。
`command.apply` 使用原计划句柄，句柄绑定原 context、授权代际、影响范围和有效期。
工具参数不接受调用者提供 Principal，不接受可编辑 prepared JSON。

工具 schema 如需破坏性调整，以机器登记更新 Cell 自动化协议版本，并同步 Native/Web
客户端；作者信封版本保持原样。不新增旧请求 decoder 或兼容转换器。
外部 MCP 标准的协议协商仍由 Native adapter 处理，与 Cell 作者旧格式兼容无关。

标准编辑流程是：授权查询 → 按能力构造请求 → prepare → wait/get → 读取完整 Diff →
apply → wait/get → 查询实际新基线。已被项目接受但未保存、已保存、已运行分别报告。

多次工具调用按实际命令分别进入历史。通用 batch、整项自然语言任务的一次 Undo、长时间
连续 Gizmo Draft 操作列为后续独立范围；首版参数设置仍经现有领域操作一次确认。

### 授权和用户界面

Native 维持现有同用户连接验证和开发包写激活策略，抽象为 Host 授予的能力。
Web 在编辑器内增加“AI 工具访问”设置：关闭、允许读取、允许编辑、允许运行、允许调试；
显示当前项目范围、活动操作及撤销访问。授权是页面会话级、项目绑定，不序列化进作品。
首版不持久记住编辑或调试授权，刷新后由用户重新开启。

未授权时只提供无项目内容的启动/基础支持信息。取得相应授权后才提供项目正文或写工具；
没有项目时，生命周期能力使用单独的工作台授权。
在授权范围内的普通可撤销编辑不逐次弹确认；破坏性生命周期或覆盖操作按原正式合同处理。
prepare 的 Diff 和实际结果可在活动记录查看，Unknown 有明确提示和原 operation 查询入口。

页面来源与有权限的扩展脚本都可能调用页面工具，不能声称 WebMCP 能可靠识别每个模型或
提供同来源脚本之间的安全隔离。权限检查必须落在 Rust Host 和 Session；浏览器工具提示
只用于表达影响，不作为授权依据。首版不开放跨 origin 暴露或任意脚本执行工具。

## WebMCP 接入设计

### 注册与调用

按当前规范使用 `document.modelContext` 的命令式 API。Cell 的主要界面是 Canvas，采用
JavaScript 工具注册；无需为每个控件额外建立一套 HTML 表单作者系统。

现有启动工具保留。WASM Host ingress 完成安装之后，才允许注册共用工具。
WebMCP 使用共用目录生成 schema，薄 JS 层只处理注册、参数有界序列化、Promise 和卸载。
JS 不拿到 Session 对象或读取作者存储；grant 在 Host/闭包内部绑定，不作为模型可选参数。

请求经过 WASM ingress queue → Host 通知 → 安全点校验/调度 → ProjectSession 或现有运行端口。
Promise 由 request_id 对应；耗时任务先返回 operation ID，等待使用非阻塞通知或计时器，
超时只结束等待，不重放操作。JS 调用过程中不直接借用 CellEditor，也不持有 RefCell guard 跨 await。

工具目录、请求队列和执行引擎只有一份，用户 GUI 与 AI 操作共享 Busy 和来源失效规则。
不靠常驻重绘轮询支撑工具；宿主无可绘制 Surface 时仍可消费已经到达的控制工作。
浏览器完全冻结时不承诺后台完成，恢复后继续核对来源和回执。

### 页面生命周期

注册的 AbortController 与执行取消信号分开。注销工具不代表已提交命令撤销。
未开始的查询或候选可以取消；已交给 ProjectSession 的写操作仍由 Host 消费原结果。
撤销授权会阻止新的写操作和尚未应用的计划，不丢弃已经被接受的命令。

pagehide、Host teardown、pageshow/BFCache 恢复和项目切换都处理代际与注册生命周期。
现有启动工具只在 pagehide 注销，返回 BFCache 不会重跑 WASM start，实施时要补恢复路径。
恢复后重新绑定 Host/权限，旧计划与过期视图租约不能继续用。
生命周期命令完成后只允许读取其原最小回执，不把原项目作者结果交给新项目授权。

首版回执不保证跨浏览器进程重启耐久；关闭页面可能丢失传输结果。重新打开后查询正式项目
状态及恢复信息，不将 Unknown 解释成取消或重新执行。不能通过 beforeunload 保证保存完成。

### 预算与结果完整性

共用引擎先保留现有安全上限：请求 4 MiB、完整结果 16 MiB、活跃回执 128、回执正文
64 MiB、prepared 32 项/32 MiB、prepared 300 秒、确定终态 600 秒、tombstone 4096 项。
队列满明确返回 Busy/budget_exceeded；Pending 和不确定写结果不被自动淘汰。

浏览器接收参数须在深层反序列化前检查大小、深度和集合数量，并在编码输出时执行上限。
查询默认采用较小页，模型按 scope 与版本绑定 cursor 继续读取；schema 按类别/工具索取。
大结果可给出摘要及取得完整结果的明确方式，但不能截断 Diff 后声称完成审阅。
首版继续使用有界完整 prepare review，超过上限拒绝；review 的不可变分页若后续增加，
必须同时绑定原计划和全部内容，另行验证完整性。

### 浏览器支持和标准变化

截至 2026-10-12，WebMCP 是 Community Group 草案，Chrome 提供 Origin Trial 和本地测试开关。
本方案锁定核对过的 `document.modelContext` API，通过 feature detection 接入。
不支持时显示“当前浏览器不支持 WebMCP”，普通编辑功能仍可使用；不假装注册成功。
发布验收记录实际浏览器版本和开启方式，不承诺全部浏览器或任意 AI 客户端已经接通。

使用安全上下文和同来源权限策略。权限、untrusted content、取消及注释差异留在窄 WebMCP
adapter 中，未知实验字段不成为共用执行合同。参考
[官方 API](https://developer.chrome.com/docs/ai/webmcp/imperative-api)、
[规范](https://webmachinelearning.github.io/webmcp/)、
[Chrome 支持说明](https://developer.chrome.com/docs/ai/webmcp)及
[工具安全说明](https://developer.chrome.com/docs/ai/webmcp/secure-tools)。

## 分阶段实施

每个阶段独立验证并形成中文提交。前一阶段的验收通过后再推进下一阶段，单个阶段失败不能
以增加 Web 功能掩盖 Native 回归。以下是实施顺序，不是当前完成状态。

| 阶段 | 工作和主要文件 | 阶段验收 |
| --- | --- | --- |
| P1 工具合同与目录 | 拆 tools/codec；统一 capability 投影；补 expected_context、当前格式/schema 与结果语义；修正文档。涉及 automation/protocol、schema、mcp、engine | 目录与解码一致；Native 现有 44 项逐项映射；不开放内部 Command；模型读后 GUI 插入编辑返回 conflict |
| P2 共享执行与 Native 回归 | 拆 Server、任务、时间和响应投递；async prepare/query/apply/save；共用 Host Port、未确认 Draft 作者门禁和原结果消费 | Native 正式 MCP 完成查询、prepare/apply、Undo/Redo、保存重开；文本/属性/拖动/设置 Draft 阻止冲突写、查询仍可用；Busy/Unknown/ack/迟到结果回归；共享层可编译 wasm |
| P3 Web Host 与只读接入 | eui_winit Web HostWaker/user_event/service；WASM ingress 和 JS 生命周期；最小会话读取授权/撤销 UI 与 Host grant；启动、状态、能力、catalog/query 注册 | 闲置无输入可唤醒；隐藏/恢复后可消费；授权后真实查询、撤销或切项目后拒绝旧读取；无项目、未授权、不支持浏览器明确返回；参数预算与 BFCache 回归 |
| P4 Web 编辑与生命周期 | 在读取授权上增加编辑/生命周期授权；共用命令/保存/历史；类型化内嵌图与引用导航；Create default destination 和 Open locator；Provider 项目列表；GUI 生命周期收敛 | 蓝图/UI/Scene 真实工具编辑可见、导航到指定图、历史与保存正确；无丢稿切项目；两 Tab 同项目写租约冲突；刷新重开一致 |
| P5 运行和调试 | 增加独立运行/调试授权；移除可移植 runtime/debug 的平台围栏；冻结来源、输出、输入、私有读取复核 | 运行蓝图和 UI；输出与 GUI 一致；调试真实帧/变量；停止和切项目使旧租约失效；未授调试不能读私有值 |
| P6 完整案例与交付 | 正式 QA 项目、Native MCP 客户端、WebMCP Inspector 和实际模型评估；README/automation/平台指南/证据 | 确定性工具调用、真实模型任务、运行、视觉、保存重开分别给证据；说明剩余限制 |

P1 内明确新 Cell 自动化请求版本和机器登记；P2 不要求旧请求转换器。
P3 使用当前依赖中的 wasm-bindgen、wasm-bindgen-futures、web-time 和 ProjectTaskHost，
不顺带升级 Rust、wgpu 或 MCP SDK。只有实际依赖缺口才新增依赖，并集中在 workspace.dependencies。

## 验收场景与门禁

### 正式项目案例

创建独立的 AI Tools QA 项目，用相同业务目标分别经 Native 工具和 WebMCP 实施：

1. 新建蓝图，创建函数和任务，添加节点、连接，查询真实稳定 ID 和端口类型。
2. 添加内嵌行为及另一蓝图/Library 的引用；使用现有声明、binding 和实例合同；
   打开所属资源和实现，导航意图存在缺口时明确补正式 Host 意图。
3. 设置运行入口，运行并取得预期输出；暂停、继续、停止以及真实调试检查。
4. 新建 UI，创建控件并设置属性，运行输入与作者版本隔离。
5. 新建 Scene，创建参数化 Mesh、相机和光源，编辑组件参数并查询结果。
6. Undo/Redo 后保存；Native 关闭重开、Web 刷新重开，核对资源身份、正文、版本和 dirty 状态。

每一步先记录确定性工具序列与结果，再让支持 WebMCP 的实际模型执行自然语言任务。
工具 Inspector 通过只能证明工具接通，不能代替模型可用性；模型完成也不能代替保存重开。
不同平台生成的 ID 不要求相等，比较语义结果、历史边界和实际保存内容。

### 必须覆盖的故障和协作

| 场景 | 必须成立的结果 |
| --- | --- |
| 模型查询后 GUI 编辑，尚未保存 | 旧 context 在 prepare 被拒绝，不能用相同 published revision 静默接受旧意图 |
| prepare 后 GUI 编辑或权限撤销 | 原句柄失效/冲突；模型重新读取，不能自动重基 |
| GUI 有未确认 Draft 时 AI 写入 | 明确 Busy 或按现有用例拒绝；不抢焦点并确认用户 Draft |
| 取消查询、停止等待、注销工具 | 没有新作者历史；已接受写仍完成消费，不能声称已回滚 |
| 断开/刷新造成 Unknown | 保留可查原 operation 或明确跨重启限制；禁止重新提交原写 |
| 切项目及同 ProjectId 新 Session | 完整对象身份和代际校验；不把旧结果应用到新投影 |
| 隐藏页面、冻结、BFCache 恢复 | 不依赖可见绘制处理已到达工作；冻结不宣称保证执行；恢复重核来源 |
| 两 Tab 可写同一项目 | 正式 Web Locks/外改契约生效，不另开 writer |
| 调试私有输出与过期 Runtime lease | 未授权/失效来源拒绝；默认脱敏，错误不回显敏感输入 |
| 队列、回执、prepared 或序列化超限 | 明确背压和有界错误，不吞终态或截断完整 Diff |

文档阶段运行 check_docs 和 diff --check。实施阶段先执行环境/LFS 检查，并按
[验证矩阵](validation-matrix.md)运行 fmt、受影响包测试和依赖边界检查。
共享模块增加 `cargo check --locked -p cell_editor --target wasm32-unknown-unknown --lib`，
Native 测试 cell_editor 自动化、project 和受影响 eui_winit；测试结构不得依赖 Unix socket
才能验证共享 engine。各领域若有修改再运行对应 Adapter/Frontend 测试。

Web 构建使用 locked，dist、专用 Cargo target、日志、截图、应用包及 QA 项目全部位于
`/Volumes/App/codex/cell/webmcp`。正式方案与需要版本控制的证据按仓库约定存放。
不以已有历史测试数量代替本轮验收；具体检查与原始错误在实施记录中报告。

## 范围和评审结论

本次建议批准 P1 至 P6：共用工具层、Web Host 接入、会话授权、作者编辑与保存、项目生命周期、
运行/调试及完整案例。Web 三维外部文件导入、通用 batch、长期 Draft 控制、内置聊天/模型账号、
公网 MCP 服务、跨用户协作和跨进程耐久去重后置；架构保留接入位置，不用空实现宣称完成。

本轮只新增审阅方案及导航，不修改 Rust、JS、作者格式或自动化行为。编码须等用户审阅并授权。
