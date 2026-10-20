# Cell Editor CLI Agent 阶段记录

用户于 2026-10-20 批准实施 [A0–A2](cell-editor-cli-agent-plan.md)，每阶段测试、实际运行、
文档同步后独立提交。原 C1–C7 历史不变；设计基线为 `30d04af0`。
A0 实际提交：`efd4d00e65eaaa3f6cedb001d1053ca72f91bdff`。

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
- 作者编辑/GUI 与 Headless 事务等价归 A2；Web 本轮只做共享编译，不声称浏览器实际执行。

## A2

待 A1 完整收口与提交后实现；复用原 opaque plan 完成三域编辑、GUI/Headless 等价、
取消/冲突与保存冷开，不把 A0/A1 查询通过计为作者验收通过。
