# Cell Editor CLI Agent 阶段记录

用户于 2026-10-20 批准实施 [A0–A2](cell-editor-cli-agent-plan.md)，每阶段测试、实际运行、
文档同步后独立提交。原 C1–C7 历史不变；设计基线为 `30d04af0`。
A0 实际提交：`efd4d00e65eaaa3f6cedb001d1053ca72f91bdff`。
A1 实际提交：`b621f5aa667ca94f720072e0459667def0bd4609`；A2 代码与本节最终记录同一独立提交。

## A0：结果契约与可复现计量

状态：本轮 A0 范围验收完成，代码与记录按同一阶段提交。正式 owner 为
`cell_editor::automation::agent_protocol`，CLI 只选择格式，不增加作者执行路径。

### 实现

- 输出格式 `cell.agent_reply` v1，显式 completion/effect/delivery/durability/next_actions；
  原结果完整保留在 result，原退出码保留。`agent contract` 离线提供 JSON Schema、枚举和规则。
- `--agent` 可用于既有单结果命令；默认 CLI/raw v1 保持原格式。流式 serve、batch、Recipe
  明确不套此 profile。没有自动重发、ACK、Save 或授权。
- known-Applied 与正文未交付分别表达；补齐 Save/Discard 外层省略标记的退出分类，避免把
  缺完整正文报告为成功。保留 Applied 事实，返回 1 不允许重放。
- ACK 响应与已释放后摘要分别表达；无 operation 的写入传输故障仍为未定。
- 基准记录器使用独占 invocation ID、原三流字节/hash、原进程 wait 和 monotonic 耗时，
  cold/warm 分列 nearest-rank p50/p95。Host RPC/token 未测，分类和 decision 由调用者明示。
  计量产物是测试证据，不成为作品或幂等权威。

### 本轮验证

主证据根：`/Volumes/App/codex/Cell-editor-cli/agent/a0/`。

| 类型 | 实际结果与范围 |
|---|---|
| 环境 | rustc/cargo 1.99.0，锁定元数据通过；本机 LFS cache 实体化后 894 项、0 缺失 |
| CLI 测试 | `cargo test --locked -p cell_editor_cli --tests`：125 项通过，含 4 项新 Agent contract 回归 |
| 共享协议 | `cargo test --locked -p cell_editor --lib automation::agent_protocol`：8 项通过 |
| 计量工具 | 12 项受控 Python 子进程测试通过，含不覆盖、路径逃逸、三流 hash、启动失败与 incomplete |
| wasm | `cargo check --locked -p cell_editor --lib --target wasm32-unknown-unknown` 通过 |
| Native CLI/Session | 创建隔离项目，同一原 operation 的 legacy value 与 Agent result 完全相等；实际 ACK/摘要、fully_published 与 saved 冷开通过 |
| 原进程退出 | 最终主验收原 PID 6203，真实 Popen wait=0；未以另启进程替代退出证明 |
| GUI/视觉 | 本阶段未改 GUI 输入/作品逻辑；未执行 GUI，不声称界面或像素验收通过；A2 单列真实 GUI 门 |

测试缓存：`/Volumes/App/codex/cell-runtime/native-target`；测试原日志在 `a0/20261020-01/`。
最终 Native 候选及证据在 `a0/20261020-04/`，binary SHA-256 为
`ec95b4226da12229ef49dc33134f03a56ae115148c053d394a464524bb05a3e8`。
该候选在冻结 JSON Schema 后重跑 8 次 smoke，证明同一原 operation/ACK/摘要、保存来源
冷开及原 PID 正常退出。`03` 为补齐离线 schema 前的已通过候选，不合并为独立任务计数。

### 保留的失败窗口与限制

- `20261020-01` 初次服务启动返回 Unix socket 路径超过 SUN_LEN；未形成运行 Session。
  后续改用同属 Codex 的短端点目录。此处没有修改产品传输或路径预算。
- `20261020-02` 验收脚本误把两个独立状态请求的 operation UUID 纳入相等比较，断言失败；
  已停止原服务。`03` 改为读取同一个原 operation，并保留两个早期窗口。
- 8 次现存 Native 调用属于固定 smoke，不是编辑任务成本结论；性能、schema 投影与三域编辑
  目标留给 A1/A2。计量器不证明缓存真的 cold，也不从 CLI 启动数推断 Host RPC。
- 不新增跨重启去重、完整回执持久恢复或多命令事务。A0 对未知结果只描述安全后续动作。

## A1：发现与共享查询投影

状态：本轮 A1 范围验收完成，代码与记录按同一阶段提交。
基线为 A0 `efd4d00e`，无新增跨 crate 依赖边或作者数据格式。

### 实现与协议

- CLI 增加 `agent capabilities/schema/query`；参数解析失败也给 Agent profile。
  能力按当前 CLI 闭集、feature、Host 与 grant 交集判断，未知 Host feature 明确 unavailable。
  CLI 摘要以 host_protocol 表达来源版本，不用旧 automation_capabilities 身份标记新 features 结构。
- 共用 Project 查询内先求完整 scope/kinds，再投影、分页、计完整 DTO 预算；独立 projected
  DTO 带 field coverage/source_omissions，原 raw query/cursor 和权威 Diff 保持。
- author/saved 各走原 Session 来源与权限；Desktop 保留 writer lease/外改只读检查，Web
  接入相同语义，其它 Port 默认 Unsupported。schema-only 经授权后不创建完整 snapshot。
- 按 operation 取正式 schema，独立源 fingerprint、可见 cache key 与可见 content hash。
  readonly 不复用 writable 的可见缓存，不发布写 schema/affordance；缓存不成为授权。
- 有界分页只选择一次 Host，验证完整 typed context、资产、版本、覆盖/offset、cursor，
  保留原页/错误分类。预算不足显式报告省略与原 operation 身份，无隐式 ACK 或刷新基线。

### 自动与实际验收

生成物在 `/Volumes/App/codex/Cell-editor-cli/agent/a1/`，缓存沿用统一 native-target。

| 类型 | 当前实际结果 |
|---|---|
| Project 回归 | 完整 `cargo test --locked -p cell_project --lib`：227 项通过，其中 4 项新投影/来源/预算/schema-only 回归 |
| CLI 回归 | 全量 136 项通过；新增命名 parse-error 回归后，最终 Agent reads 12 项再次通过。唯一覆盖为既有 125 + 新 reads 12，不累加重跑次数 |
| Native smoke | `20261020-native-03` 三域 full/projected 必需字段精确相等，读取前后完整 lifecycle 相等 |
| 分页与来源 | 实际 5 页穷尽、顺序身份无遗漏；投影选项改变和正文版本改变均 Conflict；确认未保存 author 与 saved 值隔离 |
| 正式故障写恢复 | 故障注入只用原 Command，Known Accepted 后正式 Undo/Save 恢复原文本，fully_published=true |
| 原进程 | 来源/故障主 Native 原 PID 11568 wait0；最终 CLI 只读复验原 PID 15149 wait0 |
| GUI 查询 | `20261020-gui-01/gui-ready.json` 已确认三域同源 full/projected 字段相等，schema-only 与 capability 调用成功 |
| GUI/视觉/退出 | 实际双击 Agent UI，真实层级/文本与 Clean 状态已核；原 PID 11765 wait0、endpoint 退休；截图与即时 AX 均保留 |
| wasm | `cargo check --locked -p cell_editor --lib --target wasm32-unknown-unknown` 最终共享源码通过；无浏览器运行结论 |

正式夹具 `examples/agent_baseline.rs` 通过 Provider/Command 创建 50 次已确认编辑并显式保存，
包括 22 个 UI widget、已连线 Print String、Scene Parent/Child；没有手写作者 JSON。
UI 总 semantic nodes 为 23，选择 AgentPanel 的完整子树恰为 21；指标以真实查询集合为准。
Helper 的 inspect 用新只读状态读取正式保存正文/完整 view 与 blob/hash，不写作品。

来源/故障 Native CLI SHA-256：`3103c16e1a27df163eb67562c34121b8b5a5eeb41b0718a82d932c2efd389942`。
最终 CLI SHA-256：`95b5de352d643995a55ced0e8289e34ef51c701900bf57ff51b11abf4e761d4d`；
`20261020-native-04` 复验最后的 CLI 摘要格式身份变化和只读三域/分页，不重复作者故障写入。
最终 `04/proof.json` 与原 invocation 三流记录给出：

| 同一来源的实际输出 | UTF-8 stdout bytes |
|---|---:|
| 21 节点完整查询 | 597,220 |
| 同一 21 节点、ui.name/ui.text 投影，含 Agent/context/coverage | 14,296 |
| 查询输出减少 | 97.606% |
| capability 摘要（最终候选） | 9,427 |
| ui.property_set 按操作 schema（冷标签） | 3,143 |

这些只证明所声明字段精确等值与 CLI 输出减量，不代表解析 CPU/RSS、端到端延迟或 token
减少。独立 schema/ACK/故障注入调用均保存在计量记录中，不能从单次投影数字隐藏 cold 成本。

### 未通过窗口和限制

- `20261020-native-02/qa.log` 为 QA 脚本括号错误，在执行前拒绝，无进程/作品修改。
  修正后该窗口已做读取/计量与一次 Known Accepted，随后纯读遇 Busy；脚本退出后原
  Popen wait 无法取得，后续连接报告旧 startup unavailable。该窗口不计正常退出或完整恢复。
  原项目/回执/恢复数据完整保留，没有以新写请求重放原修改，也未强杀未知 writer。
- 最终 `03` 使用新正式基线，只对确定 Busy 的只读请求有界重读；写请求不自动重试。
  原父进程在失败时持续保留 Popen，成功时取得真正 wait0。
- GUI 查询由 App SHA-256 `5859569d8206f0766c9d162d519f83238402ad86505aa2a186f7c7e6c66e5a2d`
  与独立 bundle `dev.cell.agent.a1.qa` 验收；最后 CLI-only capability 身份修订不改变 App/Project
  查询代码。当前真实界面证据只证明该夹具打开和文本可见，不扩为全部布局或作者等价验收。
- GUI 两份有效截图/AX 曾暂存 `/private/tmp` 后经正常提权移入 Codex，偏离临时生成物也必须
  直接位于 Codex 的约定；最终原图完整且位置已核。后续请求直接归档的新 capture 超时，
  本机白名单 writer 未收到三文件，未当成成功或覆盖旧证据。该临时助手有 900 秒上限；
  按端口终止被自动审批拒绝（缺进程归属证明），未执行该动作，让其自行退出。
  A2 收尾读取原助手会话，确认上限到期后 `written:[]`、断言 exit1；没有写新 capture，未把它计为成功。
- 作者编辑/GUI 与 Headless 事务等价归 A2；Web 本轮只做共享编译，不声称浏览器实际执行。

## A2

状态：本轮 A2 实现、测试、真实 Headless/GUI、视觉、正常退出与冷开门已完成，代码与本节同一独立提交。
A2 以前一阶段提交 `b621f5aa` 为实现基线，复用原 opaque plan、ProjectSession、Command、
完整 Diff、历史和保存，不增加第二套作者执行器。

### 已实现

- `agent edit plan/apply/cancel`、`agent save` 自动选择 Agent profile，严格 DTO、未知字段与
  `--project` 写入拒绝都先于 Provider/Host 选择。写入仍带原完整 context；项目发布版本与
  文档 revision 分开，不用“latest”替换调用方基线。
- 共享 `automation::agent_authoring` 只做纯转换：UI setter、Blueprint 正式属性、Scene name
  或原 schema 的 typed `perform` → 原 Checked Prepare → ApplySemanticAction；一个 intent
  对应一个既有 Command，不引入任意多命令原子组合。
- selector 精确匹配 kind/reference_kind/label，可限定完整 scope。最多 16 页、累计回执超 512 KiB 拒绝候选，
  查询完整授权 scope、不预加隐藏 kind 过滤；完整同源且唯一才准备。歧义/无目标/不完整/
  来源改变不猜选，保留所有原读取回执；原失败/Pending/Unknown 不改成合成成功。
- apply 复用原 checked decoder 和原 request/receipt executor；命名 Agent 写只用精简
  AgentCapabilities 协商严格 context。原回执保留，可附已知完整接受结果推导的
  `continuation_context`，下条原 Checked 请求仍须验证。它不是最新状态或保存证明。
- 普通 `cancel_prepared` 是同步释放，不要求已经失效的作者游标，但验证原 Host/grant、
  Project/Session 指针、generation、TTL、原 prepare 和完整 affected requirements 权限。
  不接受 Save/Import 等专用候选，不 Undo、不新建 operation、不删除原 prepare receipt。
  apply 已消费的候选不能再被取消；unknown 不证明未修改。
- Save 必须显式 `scope:project` 和 context。默认不保存、不 ACK、不重试写入，GUI 原保存
  政策保留。原 operation 结果仍通过既有 get/wait/ack 消费。
- 实测发现并修复 UI 同值 setter 在完整 byte fallback 增加 Revision/Undo 的问题：新增默认
  关闭的 Adapter byte no-op opt-in，UI 单字段/批量 setter 启用。原 reducer、文档与引用验证后，
  只有完整字节相等、正反 Diff 空、依赖与领域不变且关系验证完整，才形成原内部 verified
  no-op。保持全部权限/来源/准备后 CAS；空 Diff 本身不够，不在 Agent 前端吞掉命令。
- 正式 QA helper 冷开读取精确 saved revision 内容，核 saved BlobId、原文与 clean author
  bytes；分别记录 saved projection 的文档 revision（可为 0）和 clean author revision，
  不把两个来源的计数直接相等当成持久正确性。

### 自动门禁

| 门 | 本轮最终结果 |
|---|---|
| CLI | `cargo test --locked -p cell_editor_cli --tests`：154 项通过，含 17 项新增 A2 真实边界 Fake transport 回归 |
| Project | `cargo test --locked -p cell_project --lib --features memory-first-authoring`：347 项通过，含 6 项新增 full-byte no-op 回归 |
| UI | `cargo test --locked -p ui_editor --lib --features memory-first-authoring`：92 项通过 |
| Automation | `cargo test --locked -p cell_editor --lib automation::`：201 项通过，包含共享 intent 5 项、cancel 3 项与原协议/授权/断连/ACK 生命周期；不把重跑重复计数 |
| wasm | `cargo check --locked -p cell_editor --lib --target wasm32-unknown-unknown` 最终源码通过；不表示浏览器实际运行 |
| 文档/静态 | docs 832 项 Markdown、format registry 88 families/90 header types、workspace dependencies、fmt、diff 检查通过 |

所有可控新生成物直接位于 `/Volumes/App/codex/Cell-editor-cli/agent/a2/`，缓存沿约定
`/Volumes/App/codex/cell-runtime/native-target`。工具链/锁文件未升级。环境检查为 894 个
LFS 资源实体化、0 failures。构建保留现有 unused/deprecated 与大 unwind-table 警告，不报零警告。

### 真实 Headless

最终目录 `20261020-native-02/`；不可变 CLI SHA-256：
`f035881d0e7186890f13d2a3cfe10293e1973c7b54c65aebf579aa2584effd12`。

- UI query → plan → apply → save → readback 五次标记决策成功；这 5 个真实 CLI 进程输入
  1,586 B、stdout 53,786 B、stderr 0 B。全套验收共 151 个 CLI 进程，含 70 个显式 ACK。
  内部协商/等待的 Host RPC 和模型 token 未测，不称五次 RPC，也不把验证/ACK 混入任务最低决策数。
- 三域属性、UI sibling reorder 前移/复位、Blueprint 原 pin 断开/重连、Scene Child 到 root/
  回 Parent 均通过。11 个非空编辑的原 review/apply 完整 changes 逐值等、每次 seq +1；
  UI text 同值 no-op 的 from==to、changes 空、历史/正文/文档版本保持。
- 三域 prepare/cancel 不改正文、文档版本或作者游标；允许后台 recovery_synced 推进，
  不将其误判为作者修改。其它 edit+save 使旧 plan apply 冲突，仍可取消；重复 apply 不二写。
- 原 Popen PID 23900、SIGTERM→communicate 真实 wait 0；最终 PR5/seq11/fully_published。
  正式 helper 独立新 state 冷开 exit0，完整节点身份/metadata/properties/relations/origin
  与关闭前逐值相等；正文分别为 Blueprint 4,492 B、Scene 2,000 B、UI 20,843 B，均核精确
  saved revision、BlobId、原文 hash。见 `proof.json`、`cold-semantic-proof.json`、`inspect.json`。
- 实际 selector 门 `selector-smoke/`：唯一 AgentLabel 成功原 plan 后取消；歧义/无目标明确
  ambiguous_target/target_not_found 且无 prepared。三个内部读回执实际 get 完整后显式 ACK。
  原 raw/v1 前后逐值等；再冷开精确 saved revisions/body blobs/完整 UTF-8/references/history
  与 Native02 原 inspect 全等。该补充 27 次 CLI（含 12 ACK），新原 server PID26025 wait0。

### 真实 GUI 与 Host 对照

最终目录 `20261020-gui-02/`；bundle `dev.cell.agent.a2.fixed.qa`，App SHA-256：
`1026dce31dbc31814fadc2be18b8be8f3fc43ebafbadfd1ca63204543d10b029`。
原 Popen PID 24091，Host startup `16ad07cf-ac57-4d81-b01b-085975b6f2b3`。

从 Native02 未编辑正式基准复制，项目与全部持久身份相同。GUI 通过原 Session 执行同一组
意图；`host-parity.json` 逐值比较 12 组（11 edit+1 UI no-op）的完整 changes、history、
from/to.seq，以及最终三域完整 SemanticSnapshot（Blueprint17/Scene6/UI23 节点），全部相等。
`qa-final/` 保原成功前缀，`qa-tail2/` 保剩余原接受结果，不以 UUID 全局替换掩盖身份差异。

- 三域真实选择与截图已由主代理逐图复核：UI Inspector 完整显示
  `Agent A2 文本已修改 FINAL`；Blueprint Inspector 显示 `AGENT_A2_READY UPDATED`，
  BeginPlay→Print 连线可见（2 节点/1 连线）；Scene 已加载 `Agent A2 Parent → Child`，
  Child Inspector 的位置/旋转为 0、缩放为 1。原 PNG 直接位于 `screenshots/`，未临时转存。
  UI Canvas 首行有裁切，Blueprint 节点内 Key 标签与文本有重叠；只验作者效果和 Inspector，
  不称完整布局/像素渲染质量通过。旧 `root-view-scene.png` 为加载 pending 空壳，不计最终视觉门。
- `post-visual-proof.json` 真实查询确认视觉选择没有改变三域完整 snapshot/doc revision，
  全部 dirty=false，PR6/seq11/fully_published，无保存进行中。GUI 原自动保存额外发布一次，
  Native PR5；不强求两 Host 发布 ID 或 PR 相同，不全局替换 UUID。
- 正常 CmdQ 后，原 Popen 的真实 wait0、endpoint 已退休；`cold-inspect.json` 正式只读新
  state 冷开通过。`cold-proof.json` 验每 Host 自己的精确 saved revision，三域完整持久语义与
  关闭前一致，完整 UTF-8、Blob、references 及冷开 history 与 Native02 相等。
- `view-helper-sha256.json` 记录既有正式 Bridge 只用于视图激活，A2 作者动作均为不可变
  `f035881d…` CLI。最终三图通过真实 CUA 选择；工具首次绑定 App 等待约 780 秒，未重复启动。
  一次与 GUI 浮层交互重叠的额外 ViewIntent 被原 view_blocked 拒绝，未绕过 admission。

### 原失败窗口与限制

- Native01 是修前不可变 CLI。发现真实 UI 同值空 semantic Diff 仍增作者版本/历史后停止，
  仅显式保存已知前缀，保原 failure；旧父异常循环未记录 server returncode，仍为 unknown，
  不计入最终退出门。旧 helper 冷开失败是混合来源 revision 的错误断言，修后 Native02 精确
  saved 内容读取通过；原错误与只读对照保留，不称持久正文损坏。
- GUI01 是旧 candidate：实际 UI Inspector 看到了修改文本、正常 CmdQ，原 wait0。
  其脚本将 recovery_synced 推进误判为 cancel 修改，修后只对真正作者事实逐值比较。
  CUA 图仅返回工具，没有使用临时目录/HTTP 转存；旧观察不充当修后视觉门。
- GUI02 第一次 driver 在 endpoint 文件就绪前停止、无请求；第二次误用 Native01 的资产
  清单，只读 NotFound、无编辑。两份原错误保留；纠正为相同 Native02 IDs 后才开始正式作者验收。
- GUI02 一次 no-op 准备遇到原 `storage_unavailable: file replaced during external scan`。
  原回执按未知语义保留，get 核原 Failed 结果；ACK 被原 Host 以 not_terminal 拒绝，未强制
  释放。后续重新读取、独立审阅准备，没有重放任何已接受的 apply。原 operation 与全部
  stdout/stderr/ACK 拒绝记录保留；不把这次失败描述为自动恢复或零故障。
- 第一次新增 Core 回归把 merge key 的原 Session Unsupported 误期望为 Accepted，原
  346 pass/1 fail 保留。修正测试要求原拒绝、无 reducer/作者变化，最终 347 项通过。
  两次错误文件名 filter 命中 0 项，未作为门禁通过计数。
- 本轮 no-op 真实运行证明限于 UI text setter；不能泛化为三域所有操作的无变化证明。
  本轮未做 A3 workflow、A4 新运行 facade、A5 SDK/MCP、Web 浏览器、声音或像素渲染质量验收。

## A3：顺序工作流与原操作对账

用户继续批准 A3–A5，每阶段测试、实际运行、文档同步、独立提交。实现基线 `62301b85`。
A3 复用原 batch parser/materialize/executor 与原 checked 请求，只新增显式严格 policy；
raw batch v1 的同 Host author epoch 兼容性保留。

- validate/explain 离线检查与有限前步引用，不宣称未来领域已验证；只有外部已审阅的
  literal prepared handle 才能 apply，不允许内部 prepare→apply 免审阅。
- 编辑后态沿原完整 AcceptedInSession，Save 沿精确 prefix 与原 publication edge；
  context 连续性逐值验证，不能混入“最新”GUI 修改或自动保存。
- Start/TestUi 可选原 Checked 包裹，传递同一个 SourceLease 贯穿原 preflight；裸 Runtime
  与原 Run 停止控制兼容，不为新保存来源另开 loader/VM。
- 每步原回执与 Agent 维度保留；workflow 停止码独立，不能把 known Applied/Accepted 或
  ACK summary 的已知效果降成没发生。预算先预留，首错停，未 dispatch 明确列出。
- 跨进程 recover 只观察原 operation，拒绝客户端伪造进度；缺受信 dispatch proof 返回
  reconciliation_required，不提供 exactly-once、durable journal 或自动续写承诺。

本轮实现、测试、真实 GUI/Headless、正常退出与正式冷开已完成；代码与本节同一阶段提交。

### A3 最终验证

| 门 | 本轮结果 |
|---|---|
| CLI 默认 | 完整 `--tests` 171 项通过 |
| CLI runtime | 完整 `--features runtime --tests` 188 项通过（含 23 项新 workflow 回归；两配置重复项不加总为新增） |
| Automation | `cell_editor --lib automation::` 206 项通过，其中 5 组新 Checked Start/TestUi/来源并发与旧控制兼容回归 |
| wasm | `cell_editor --lib --target wasm32-unknown-unknown` 通过 |
| 静态 | 文档、format registry、workspace dependencies、fmt、diff 检查通过；LFS 894 项实体化/0 failures |

故障矩阵由原真实 executor 上的 Fake transport 验证：发送前拒绝、编辑接受后结果丢失、
Save 断连、Save 外层正文省略、Start 断连/Pending/等待丢失/正文省略/Host diagnostics/VM fault、
ACK summary、预算及陈旧来源都保完整已知前缀/原 operation，禁止后续 dispatch/重发/自动 ACK。
workflow 停止码与原 Agent 维度分开，已知 accepted/published 不能因不能续接而被降成未发生。
本轮未另外制造真实 socket 断连；不将 Fake 故障排列称为真实网络故障验收。

所有新生成物在 `/Volumes/App/codex/Cell-editor-cli/agent/a3/`。固定 runtime CLI SHA：
`3f8d17e21b85aa55b282fb4264531299d791559a1e01844d9d3a2d3f13ec2b2b`。

- Native `20261020-native-01/`：外部完整 review 后 6 步 apply/save/status/checked Start/
  同 Run Observe/Stop 全部成功，真实输出 `AGENT_A3_WORKFLOW_REAL_OUTPUT`。作者 seq0→1，
  保存精确 seq1/PR3/fullpub；原 operation recover 返回 7/禁止续写且无作者变化。另一个
  apply 已接受 seq2 后，故意旧 context Save 在 dispatch 前冲突，成功前缀1保留，再显式保存
  已知前缀到 PR4。41 次 CLI、18 原 operation 在消费后显式 ACK，原 Popen communicate wait0。
- GUI `20261020-gui-01/`：正式包 `dev.cell.agent.a3.qa`，App SHA
  `9bd663529947a62d448c892dc94024c0a1ebe574f30f18664a18bb15292b4370`，同一原 Popen PID36875。
  6 步原 workflow 完成，作者 seq0→1，PR3/fullpub；原 Run Start/Observe/Stop 身份相同。
  只有指定文本改为 `AGENT_A3_GUI_WORKFLOW_REAL_TEXT`，完整连线与其它 attachment 保持。
  recover 无新写/自动 ACK，原已知结果随后显式消费。正式 Bridge 激活/Fit 后原窗口截图
  主代理实际复核，文字/BeginPlay→Print 连线可见；文字换行及 Key 标签重叠不称像素排版通过。
- GUI normal AppleEvent Quit exit0、原 Popen wait0。旧 registry `.json/.sock` 文件残留，原
  instance attach 已拒绝（6）；未删除路径、不声称目录全空。初始 QA 缺 calls 父目录在首请求前
  失败，同一原 Popen 保留；后续 driver 继续，无重启/重放。过强目录断言的原失败也保留。
- 两 Host 各自独立 Saved 冷读与所请求语义对照通过；正式只读 Session helper 增加可选
  精确 asset 参数，分别读取自己的 saved revision、完整原文与 Blob 并核 clean author bytes。
  Native body 4499 B、GUI body4503 B。两臂文本不同，不称跨 Host 正文字节相等；每臂完整
  review/apply、保存 prefix、冷开均保持自己的精确身份。见各目录 `exact-saved-body.json`。
- 原 GUI Observe 尚无 Headless output 数组或完整 frozen-closure 投影，原 Agent control
  元数据仍可能 source=null/effect=unknown；本阶段证明 Checked Start 严格输入与原 Host 同 Run
  行为，不称 A4 统一输出/游标/断言已实现。工作流明确 `runtime_assertions_evaluated=false`。
- 初始 runtime probe 发现旧 CLI decoder 全面拒绝 Checked Runtime，已最窄允许 Start/TestUi，
  其余控制仍拒绝；默认/runtime 完整回归通过。不同 Cargo feature 共用 target 覆写候选时，
  feature-off 探针失败在 launch 前发现并保留；真正验收使用固定副本与 feature-on probe。


## A4：有界运行反馈与显式任务检查（2026-10-20）

实现基线 `87d9b539`。新增 `agent observe`、`agent run check`，要求 runtime feature、明确
Host 与原 exact Run。复用原 Runtime/UiObserve、scope/owner/grant 和原 operation；没有
新运行器、作者 writer、权限状态、隐式 Start/Stop/ACK。输入/预算见 CLI README 与离线合同。

GUI/Headless 在原消息唯一消费点捕获同一借用消息，再继续原 Screen/Console sink；
`cell.run_output_window` v1 最多 256 条/256 KiB、完整单条 64 KiB，绑定原 Run 和随机 epoch，
分配单调序号，淘汰/超限/无效身份/饱和均明确 loss。重复观察不消费窗口或合并同文事件。
CLI cursor 再绑定 Host startup、Session generation、project、frozen fingerprint、Run、epoch，
同时追踪 output/diagnostic next counter；完整页、增量和缺口分别给出。坏 Host 窗口不能当
调用方输入错误或成功；所有已取得的完整原 receipt 继续保留。

断言限于状态、精确 channel/text、稳定诊断 kind/library code 与原 UiObserve 明确公开的
完整 typed target/value。GUI 原 raw diagnostic kind 拼写保持，新增 typed_kind 提供稳定
映射；Headless 原 snake_case kind 保持；message/field 不扩张为私有值。没有 severity 推断。
任务成功另需零诊断、无 Host fault、当前 frozen source，无流缺口/未读页；原 operation 的
completion/effect/delivery 保留在独立 operation_evidence，不因检查失败丢失。

默认仅观察当前快照；正 min_duration 声明至少观察指定墙钟窗口，不承诺未来无错。
有界读取不增加 VM normal turn，运行时钟仍由原 Host 调度。Headless Stop 保留原 Live
窗口，GUI Stop 退役 Live；后者消费停止前观察及原 Stop 回执，不另建 stopped Run cache。
首轮保留原 poll，不为 JSONL 展示引入常驻服务。实际语义输入、物理点击和视觉证据单列。

验证证据统一在 `/Volumes/App/codex/Cell-editor-cli/agent/a4/`。

- CLI 默认 172/runtime 218 测试通过，其中新 observer/check 30 个 runtime 回归与一个
  feature-off 前置拒绝用例。共享 window 8、Headless 13、Automation 207、GUI preparation/
  observation 5 个专项均通过；后者启用当前默认 memory authoring 配置，真实读原 Session。
- 锁定 wasm32 检查、LFS894/缺失0、依赖、fmt、diff 和格式登记通过；新 family 总计89、
  envelope/codec headers91，扫描器及登记负向自测通过。最终 runtime CLI SHA
  `6b51928da8a5f6a7fd0ebe91c7ca248ad2dd05563a3dd36ea6e81ec130595ccd`。
- 扩大 Editor lib 回归：1488通过、32失败、42忽略（555.77秒），不称全绿。原失败和完整分类
  见 `20261020-build/editor-accepted-tests.log`、`editor-failure-audit.json`。其中10项与该testbin
  未pin Native helper有关、8项作者激活探针预期、9项fixture未收敛、1项material权限即时
  假定、2项旧cellpack fixture缺新Port、1项错误枚举预期、1项sync截止。background及activation
  代表隔离仍失败，UI control及sync output代表隔离通过；不推广其它失败已解决，也未逐项
  在前一提交重跑而笼统标为既有。所有本次A4专项通过，保留扩大回归限制。
- `--no-default-features` GUI单测尝试被59处既有memory迁移API编译错误阻塞，原日志
  `gui-public-observe-test.log`；未把0 tests称通过。当前默认配置5项及实际GUI另行验证。
- 初期测试夹具曾在取消准备后hot-spin旧Live授权与worker读争抢同一Session，导致真实Busy；
  standalone测试改为等原completion waker再消费，不重发Start/吞错误。坏Host字节证明按
  unknown7分类，原输入错误仍为2。审计发现并补公开值后同Run健康尾读、截止后不派发和
  保守健康采样跨度；延迟/故障/stale/预算回归均纳入30项。

实际 Native `20261020-native-01/`：131次CLI、65次消费后显式ACK，原UiObserve/尾Run回执
全部保留。UI原Host用初候选，最终CLI在同Run复验：公开值健康尾读true、2个Run采样、
145ms>=80ms；两次真实Activate产生4条同文Screen/Console、不同invocation；cursor重复空，
Pause时钟稳、Resume成功，未命中预算不Stop。后续Logic/Stale/Guest均用最终Host+CLI。
四个原Popen（47175/48897/48919/48965）均wait0。纯运行三项目完整作者/生命周期/非lease
文件hash不变，cold Saved语义同值。Stale为独立正式edit/save，旧Run报告stale/检查4但Stop
仍合法，cold读新后态。Guest显式QA grant后实际helper_manifest unavailable诊断total1，
即使fault=null/faulted_instances0也检查失败runtime_healthy=false，随后显式revoke；不称Guest
外部代码执行成功。详见各phase proof、original-popen-wait及typed-diagnostic-evidence。


实际 GUI 最终 `20261020-gui-02/`：官方包 `dev.cell.agent.a4.final.qa` Main SHA
`0c90dc132b8494f0cc1564e3be8ab15f51c68731e65a7ad2b28c1fb681ffd203`，helper
`d6edafd763009408f6ca9581272a270b42669c324d765ee62c293564c29c1f21`，严格签名通过。
同Run `bprun:01a15947-6ec2-7411-be6f-8d2e44a92c74`：正式Focus/重读generation/Activate
得到seq0Screen/1Console；独立物理点击[745,411]得到seq2Screen/3Console、同次新call且与
语义call不同；各自cursor重读空。公开label+无诊断检查保原Run/UI/尾Run三回执并通过。
Pause双读active_seconds相等，Resume/Stop成功；退休原Run返回stale_run/exit1。
完整author query/status、project.json/Content字节不变，22个已消费known回执显式ACK。
43次归档CLI、212files有manifest。正常CmdQ后原Popen49764 wait0、原instance_changed，
endpoint目录实空。独立Saved冷读作品语义同值，Author DocRev7/Saved0与readonly/affordance
来源差异保留，不称同context。原PID窗口1820截图主代理目视，按钮/label原夹具重叠，不称
像素质量/声音通过；物理marker依据即时AX与新call记录，不伪静态图捕获toast。

探索 `20261020-gui-01/` 独立归档，原Popen45649 wait0。初始焦点阻挡、5个已消费旧只读
receipt因长等待TTL过期的ACK缺口、cold脚手架误判响应/来源字段均保留；不与最终GUI02
通过计数合并，无未知作者写重放。Native/GUI所有writer/App已正常关闭。


## A5：薄 Python 客户端、三个配方与伴随发行（2026-10-20）

实现基线 `7bb6a482`。新增 `app/cell_editor_cli/python/` 标准库客户端，原 AgentReply v1、
旧 CLI 聚合、raw Request、查询/分页、作者命令、工作流与 A4 观察检查全部调用同一CLI。
没有作者 reducer/正文/历史/权限或新持久化。SDK仅验证固定协议、保原状态，Target明确
Host或只读project/source；serve生命周期保持原CLI JSONL，不混入一次调用API。

Result保存提供adapter的stdin、原生argv、stdout/stderr、实际process returncode、原envelope
及本地failure；as_record使用canonical base64，导入重校原stdout/header/exit/envelope一致性，
仍为imported/没有当前进程或Host证明，不能使用便利release释放。专用release要求完整known
原结果与consumed=True；显式raw request/batch仍保原ACK，不增加第二套授权解析。预算、
watchdog和128层JSON限制均在客户端边界，超限只结束本次CLI，不终止Host/重发/自动ACK。

三个配方分别做有界字段读取；外部完整review→显式原apply/save→writer关闭后Saved冷读；
另一次reviewed edit/save→精确官方status见证→checked Start→原Observe no_wait/原operation
readonly recover→显式独立Run check/可选Stop。多动作输出每次原Result record，失败仍保
已知生效前缀、三流和实际故障分类；recover恒7、continuation_allowed=false，不称自动续写。

Python companion独立固定五成员归档，保原C7 bin/helper/manifest树及managed update合同。
首个C7构建期间源码/文档变化，被原source fingerprint守卫拒绝发布，未放宽门禁；原日志
`a5/build/installed-cli-package.log`保留。源码冻结后按原packager重新构建与验收。
新增MCP适配没有具体消费方，依已批准计划另留后续提交；TypeScript同样非首轮阻塞，原MCP
adapter不变，本阶段不声称MCP新映射、远端服务、Web/声音或画质完成。


验证：SDK22项+两个真实子进程recipe故障回归共24通过；companion打包2项、原C7打包17项
通过。read_result档案导入、128层JSON、非UTF8 argv、三流budget/watchdog、known effect与
任务失败分离均覆盖。实际GUI/Headless使用解包SDK及已安装CLI，PATH为专用empty-bin，
CLI/helper/Python均绝对路径，cargo/rustc实际不可发现；不是源码target内运行冒安装验收。

首个发布候选CLI SHA `ef925d84ce338e97e0ce7659105baa0147f5873c70f512312ca8ea781c5da63c`，
已安装helper `9ee7b4413e32fd3c672ee7a4f0efb29104bcf03c17067a9b68f3d9b2ed79412b`。
SDK固定五成员archive `b4e8e2bec1685a35a3637fdffede6a25b5d2ca781dcd00790fa0c7b83b835a63`，
18667B；解包module `e2dbca4914968e7178f41b0c5d510b00f56632ae00279ba8288ff060780e0632`。
SDK/recipe原文件没有QA hook，Result.as_record原字节与同次stdout/envelope/退出码逐值核验。

- `a5/20261020-native-01/`：read_project实际11页/21节点，保持来源/作者context，原53422
  writer不重启，close/cold Saved同值/wait0。初QA显式query缺必填字段被正确input2拒绝，
  全负例保留，同原writer仅修只读输入继续，没有作者写重放。
- edit_property外部完整Diff review→一次作者事务→save精确PR3/原cursor→原writer wait0→
  read-saved同project/asset/target/属性。第二次reviewed edit经check_run产生8个官方Result
  record：实际no_wait为Pending/exit7，原operation recover恒7/不授权续写，后续独立健康
  check与显式Stop成功，writer wait0/cold同值。四臂显式release计14+8+12+13=47。
- 已安装helper Guest在显式QA grant后实际成功 `C6_GUEST_OK` Screen/Console，健康检查通过，
  随后revoke/正常close/wait0；与A4缺helper失败门分列，证明本次安装helper正向可用。
- `a5/20261020-gui-01/`：复用A4同一签名App artifact（不是假称新build），新Popen53488、
  startup4d9684d1...、同Run bprun:01a15955-c50d-7773-9689-8598b2708966。解包SDK query
  projection与正式全量节点属性一致，语义Activate Screen/Console同call、重复cursor空；
  公开label健康尾读保三originals，Pause/Resume/Stop成功，完整作者query/status/bytes相等。
  主流程36个SDK Result、退出后2个Result、18个known original显式release；正常AppleEvent
  Quit原wait0、Saved冷语义相等。源DocRev/readonly/affordance差异保留。endpoint文件残留，
  原instance_changed6不可达，不声称删除。额外32B stdout预算本地负例保真实prefix/三流，
  CLI子进程-15而调用方7，不伪Host失败/ACK/重放；App仍按原路径正常关闭。
- 实测发现原离线read_inputs对显式SemanticQuery漏写required kinds/include_descendants。
  最窄补机器描述并加原DTO codec对照回归，省略query的原默认行为不变；max_pages正式
  范围1–64、默认1，16只是示例。安装包同步此描述修正后另有最终候选复核记录。

A4扩大Editor lib门的32失败及无default配置59编译错误仍为明确限制，没有因SDK专项成功
改写全套门为通过；本阶段不扩张恢复、权限、导出或fixture语义。所有原始stdout/stderr、
输入、source/二进制hash、Popen wait和通过/失败证据保存在上述Codex目录。


最终managed update发布的CLI SHA
`dc1c010a75c7d3f242f48e8b9521e2ec24e15e47a15c8407e40b142242483a48`，helper/SDKarchive/module
哈希保持上述值。旧完整安装独立保存在 `a5/installed-cli-before-query-schema/`，未覆盖旧证据。

最终描述修正后CLI默认173/runtime219测试全过、wasm32通过；Python24、companion2、C7包17
项不变。格式89families/91headers、docs/fmt/diff检查通过。本机Python3.14.6跑单测，8个Python
文件通过3.9语法检查；真实GUI使用系统Xcode Python，执行路径与身份单列，没有将语法检查
夸作全部Python版本运行验证。

最终候选新增实测：

- Native `20261020-native-01/final-addon/`：离线required合同正确；新writer55789实际SDK
  9页/17节点完整查询、作者context保持、Saved冷语义同值、11个original显式release、原wait0。
  新Guest55830再次实际`C6_GUEST_OK`/healthy，显式grant/revoke/Stop、12个release、作者cursor
  不变、原wait0。Headless全轮合计70个显式release；empty PATH、CLI/helper结束hash稳定。
- GUI `20261020-gui-final-02/`：新原Popen55797、startup9523b313...，同原App artifact；
  解包SDK与最终dc1cCLI离线核required，连接query显式提供两字段并与原全量属性同值；
  原Run bprun:01a1595d-7188-7a92-a2ca-f94698e1afb7语义输入、双channel、cursor空增量、
  public三read尾health、Stop均通过，完整作者query/status/bytes不变。16个known结果显式
  release，主32个SDK Result及退出后2个结果有218files hash索引。正常AppleEvent/原wait0、
  SDK Saved冷语义同值；原endpoint文件残留与instance_changed不可达分别记录。CLI/helper/
  App严格签名均0且结束hash不变。该补验未重跑物理/画质/音频，不重放旧作者recipe。

A3–A5各阶段已按实现、专项测试、实际运行、文档同步与独立提交交付。保留完整Editor门
未通过、AppleEvent残留endpoint文件及首轮新增MCP/TypeScript未展开的范围，不据这些阶段
结果推导整个产品、Web平台或所有依赖场景均已验收。
