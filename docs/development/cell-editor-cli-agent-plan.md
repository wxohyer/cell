# Cell Editor CLI Agent 增强实施计划

日期：2026-10-20。状态：**A0–A5 本轮核心范围已实现、专项测试、实际运行与分阶段交付；扩大回归限制和MCP/TypeScript后续范围见阶段记录**。设计基线：
`30d04af02f848d815be9b1083d3bc7e2f56e6d97`。
实现与实际验收见[Agent 阶段记录](cell-editor-cli-agent-progress.md)。下列性能目标和未验接口
不能由计划文字推导已交付；未在阶段记录交付的接口仍保留设计范围。

架构与协议约束见 [Agent 接入设计](../architecture/cell-editor-cli-agent.md)。
原 [C1–C7 计划](cell-editor-cli-plan.md)及[阶段记录](cell-editor-cli-progress.md)保留历史；
Agent 增强使用独立 A0–A5 编号，不借用原阶段完成状态。

## 1. 交付顺序

先完成“发现 → 精简读取 → 一个正式事务 → 保存读回”的纵切，再扩展多步骤工作流和
运行验证。先改善现有安全接口的可消费性，避免同时引入新的作者执行器、持久日志和 SDK。

| 阶段 | 交付边界 | 前置与退出门 |
|---|---|---|
| A0：契约与基准 | Agent profile、能力模型、错误/恢复矩阵、可复现任务与计量工具 | 明确全部状态到原回执的映射；锁定 baseline 与无隐式副作用 |
| A1：发现与读取 | capabilities 摘要、按需 schema、字段/属性投影、安全分页 | GUI、Headless、独立只读来源正确；投影同值且可证明完整性 |
| A2：编辑纵切 | typed intent → 原 prepare/apply、目标定位、最小句柄与结果消费 | 两 Host 同 Command/Diff/历史；冲突与未知结果不重放；保存重开 |
| A3：有界 workflow | batch validate/explain、顺序任务、显式 save/run、恢复入口 | 部分成功可解释；故障后仅继续确定未开始且基线有效的步骤 |
| A4：运行反馈 | 有界观察、结构化检查、原 Run 控制与来源说明 | 启动/运行/断言/GUI 输入证据分开，断线/丢事件可判定 |
| A5：接入与交付 | 薄 Python 客户端、按需 MCP 适配、示例与兼容发行 | SDK 与 CLI 结果等价；安装包运行；旧 raw/v1 不回归 |

每阶段有独立证据和可回退提交，提交说明默认中文。阶段过大时在该阶段下拆只读投影、
作者映射或运行反馈等可解释边界；不得在关键故障门未通过时标记完成。无先验工期承诺，
A0 完成后依据真实改动面校准估时。

## 2. A0：冻结合同与可复现基准

范围：

- 将设计中的 result 维度冻结为 typed DTO、JSON schema/例子及 exit code 映射表，覆盖
  known-Applied-but-body-omitted、nested diagnostics 的 Unknown、ACK tombstone。
- 明确每种命令的 read/edit/save/run/import/publish 影响、授权、来源、预算与幂等性质。
- 建立固定输入作品、任务意图、目标引用与预期最终状态；保留旧 CLI 调用配方作为对照。
- 为计量程序区分 Agent 决策调用、CLI 进程次数、Host RPC/poll 次数与 ACK；禁止合并成
  一个“调用数”宣传。保存原 stdout bytes、规范化字段 bytes、延迟及输出完整性。
  每次调用使用不可覆盖的独立事件 ID；模型可见量包含随后取回的完整结果/artifact，
  同时单列实际 Host 传输量，不能靠只计第一段摘要降低数字。
  事件关联 task/step/original operation，记录原字节/hash 及 monotonic 起止时间；同 ID
  冲突让 harness 失败。A0 固定重复次数、warm/cold 条件和分位数算法。
- 核对新增 DTO 的归属；计划中的 wire 变化在实现时登记格式基线，不提前升级作品格式。

基准生成物统一在 `/Volumes/App/codex/Cell-editor-cli/agent/<phase>/<run-id>/`。
源码、可复现测试夹具与正式证据摘要按仓库约定版本控制；日志、QA 项目、截图、包和缓存
留在生成物目录。记录 commit、dirty diff、binary SHA、feature、Host 身份、项目来源、
工具链及实际命令，不能以旧二进制的结果验收新实现。

退出门：每个状态都有正/反例；基准能够复跑并区分失败任务；禁止对已有演示项目重放写入。
现有演示 94 次调用与 91.02% 查询输出仅作诊断样本，不作为规范任务最低成本。

优先复用现有 [receipt contract](../../app/cell_editor_cli/tests/receipt_contract.rs)、
[batch contract](../../app/cell_editor_cli/tests/batch_contract.rs)、
[engine 的真实 Session 回归](../../app/cell_editor/src/automation/engine/mod.rs)、
[来源查询测试](../../project/src/source_query_tests.rs)与
[runtime 测试](../../app/cell_editor/src/headless_runtime/tests.rs)。这些是已存在的代码与
历史证据，本规划未重新执行；新增验证聚焦 Agent 展开、结果消费、真实进程故障与成本。

## 3. A1：发现、精简查询与安全分页

所有权：CLI 负责命令/格式；共享 automation 汇总能力；Project/领域查询负责授权投影。

实施顺序：

1. 增加 capabilities summary 和按需 schema；按请求真实模式过滤能力并报告不可用原因。
   现有 raw capabilities 保持。静态 schema 缓存与动态 grant 分离。
2. 在已有 query DTO/port 边界增加兼容的投影请求，原 query 默认值保持完整输出。
   验证 source lease、权限与 cursor 后投影，不从投影结果构造作者 Diff。
3. 加入预算明确的分页 iterator，返回 coverage/complete/next_cursor；先实现原分页行为
   的正确封装，再考虑领域解析减量。
4. 输出精确 ref 和完整 context，增加只读唯一定位；不急于建立多个句柄 registry。

退出门：相同来源/Revision 下，每个投影字段与完整查询相等；多页数据无重复/缺失；
中途编辑、发布、策略变化、删除重建与超预算正确拒绝或标明部分结果；`--project` 不泄漏
写 affordance。唯一/未找到只在授权范围完整、谓词字段齐全时返回；`ui.omitted`、未读全
或预算中断需 incomplete。schema 例子经真实 DTO codec 校验。

## 4. A2：一个可审阅、可提交的编辑单元

首个正式纵切：查找指定 UI 文档中的唯一目标 → 修改一个公开文本属性 → 审阅原 Core
单个 Command 的 Diff → apply → 显式 save → 冷开验证。首期不增加任意多命令原子组合。
多属性组合仅在原 Adapter 已有对应单 Command 时按单事务验收，否则进入 A3 的明确
非原子 workflow；确需通用原子组合时另立 Core 设计。

随后覆盖 Blueprint 的正式属性与连线、Scene 的既有层级/属性操作。每个 intent
来自实际 Adapter schema，不把任意 getter JSON 直接当 setter 输入。

实施范围：

- `edit plan/apply` 映射原 prepared；只保存原对象引用与来源，不序列化候选重新执行。
- 选择器歧义/失效明确返回候选或冲突；短句柄绑定完整身份、TTL、Principal 和预算。
- 返回审阅摘要与可读取完整 Diff；实现 Agent 结果分类，保留原 receipt。
- 保持 Save 独立，报告原 Host 自动保存政策及真实发布证据，不主动改变 GUI 政策。
- 添加最小 operation 消费封装；默认显式 ACK，结果未完整交付不可悄悄释放。

退出门：GUI 与 Headless 对同一意图得到等价的持久语义变化、完整 Diff、一次历史事务
和冷开结果；已验证 no-op 允许零新增事务/游标。prepare 不改变作品/历史；未交接候选的
丢弃或过期不改变作品。中途 GUI 编辑/自动保存、撤权、Host/项目切换使旧计划拒绝；
重复 apply 不增加第二次写入。已交接 apply 的取消/客户端退出不证明未执行，迟到结果
仍需消费。原 GUI Draft 不被强制确认或取消。

## 5. A3：顺序任务与恢复

复用现有 batch，不建第二个通用执行引擎。先交付离线 validate/explain，再接共享任务
编排。只允许有限步骤、先前结果引用与明确预算，不引入并行写、循环或自由表达式。

规范配方：编辑提交后 → 保存确切后态 → 启动原 confirmed-author Run → 有界观察。
核对 frozen source 与工作流后态，不把“刚保存”解释为 Run 使用独立 saved 来源。每一步保留完整
operation、effect、delivery、durability；首错停止并报告尚未开始步骤。前一步确切后态
才能成为下一步基线；并发改动不能由一次“取最新”悄悄纳入。

退出门：在每个 dispatch/accept/result/save 边界注入断连、超时或失败，验证成功前缀
保留、未知步骤不重放、失败步骤可能生效的事实未丢失。恢复只观察原操作并继续有证明的
未开始步骤；重启后缺原证明必须显式返回未定或进入正式 Session recovery。

workflow 顶层不提供原子承诺，不自动 Undo，不把请求/流程 ID 当 durable dedup。
“跨崩溃自动续跑且 exactly-once”需要另立 Core journal 提案，不能作为本阶段隐性依赖。

## 6. A4：运行与任务验证

复用原 run/owner/grant lease 与准备工厂。先补有界 observe/check，再根据实际需要增加
只读 JSONL follow；若原 poll 已满足首轮任务，不为流式展示引入新常驻服务。

- 断言范围先限定状态、公开 typed 值、精确输出和现有诊断 kind/code；若引入 severity，
  先冻结稳定映射。所有检查都声明时间/输出预算。
- 区分 confirmed-author 运行来源与 saved 查询/发布来源，报告 frozen source 与 stale；
  Saved Run 不在首期默认范围。观察不增加模拟时间或额外 normal turn，
  zero-time service 可以消费已就绪的续接/异步完成；停止沿原 Run 授权。
- 保留输出 channel/scope/source/序号；同文本的 Screen/Console 不合并，重复累计快照
  不当作新增执行。GUI/Headless 的原 DTO 分别映射并测试。
- 输出 dropped/gap 和 cursor；中断后不能把不完整事件段报告为完整成功。
- 缺 native runtime、render/audio feature 或授权时，capabilities 与执行结果一致。

退出门：同一实际 Run 完成启动、观察、暂停/恢复、停止；有运行错误的启动不得报告整个
任务成功。completed、fault 为 null 或 faulted_instances 为零也不能覆盖 Host/Library
diagnostics，必须满足声明的断言。GUI 入口的语义行为测试与真实物理点击分别归档，作者状态/项目文件不变。
无窗口结果不宣称像素或声音验收。

## 7. A5：客户端、MCP 与发行

先提供薄 Python 参考客户端及三个短配方：

1. 只读检查项目并返回所需字段；
2. 计划并提交一个文本/属性事务，保存并重开；
3. 编辑后运行检查，并演示一次可安全恢复的中断。

SDK 调用同一 CLI/typed 协议，处理分页、Pending、显式 ACK 和来源检查；不复制 reducer、
执行授权或持久化。TypeScript 依据实际接入需求后续补齐，不设为首轮发布阻塞项。
MCP 适配复用同一能力/profile/服务，单独验证官方规范和现有 adapter 兼容性；不把它作为
A1/A2 的前置。无具体 MCP 消费方时可拆为独立后续提交。

退出门：脚本无需临时自写回执解包/分页胶水；CLI/SDK 对同一任务最终状态和故障分类一致。
运行实际安装包与受控 GUI/Headless，验证 stdout 只有约定格式、stderr 为诊断。
原 CLI 参数、raw JSON v1、退出码及 C1–C7 范围的相关回归保持通过。

## 8. 基准任务与衡量方式

| 任务 | 正确性判据 | 主要计量 |
|---|---|---|
| B1 发现当前项目能力并读指定节点 | 模式/授权准确、所需字段与全量同值 | 冷/热 schema bytes、Agent/CLI/Host 调用数 |
| B2 一个 UI 文本属性的正式事务 | 一个合法事务、完整 Diff、保存冷开同值；no-op 单列 | 手工拼装字段量、轮次、输出、延迟 |
| B3 Blueprint 修改及已支持的连线 | typed 输入正确、编译/运行反馈符合预期 | 失败修正次数、任务成功率 |
| B4 Scene 既有层级/属性修改 | 完整身份和层级不变量、保存重开 | 单/多页读取与变化范围 |
| B5 编辑、保存、运行检查 | 作者/发布/运行来源分别可证明 | 总轮次、各步骤延迟、反馈体积 |
| B6 并发修改与自动保存冲突 | 旧 plan 无写、明确 replan | 冲突分类正确率、无隐式重试 |
| B7 发送后失联/结果正文过大 | 已生效证据不丢、写入不重放 | 恢复判定、结果保留、额外 RPC |
| B8 超页/超输出/限额压力 | 有界退出、覆盖范围清楚、无权限泄漏 | peak RSS、bytes、超时/缺口 |

以下为**拟定目标，尚未实测**，A0 需锁定夹具、字段和测量方式；若不适用应解释并修订，
不能更换较小数据集后宣称达标：

- 正确性：上述确定性正常与故障场景全部通过；Unknown 场景允许明确未定，自动重复写
  为零，不能以“最终值碰巧正确”代替安全证明。
- 首轮摘要能力清单不超过 16 KiB；超过时按领域分页/按需发现，不能隐藏授权或限制。
- 对已有 21 节点级别夹具，仅请求身份、kind、label 和两个公开文本属性时，响应不超过
  32 KiB，且相对原完整查询至少减少 80%；缺失属性必须明确，不以删除必要字段达标。
  计约定 Agent JSON 的实际 UTF-8 字节，含 context/coverage 等必要元数据；独立请求的
  schema 单列，并计入 cold 全流程成本。
- schema 命中后同一版本的重复查询不再次内嵌完整 schema/affordance 定义；冷缓存全流程
  成本单独报告，避免把首次查询成本移走后隐藏。
- A2 的标准编辑任务在发现/schema 已缓存、目标 Host 已选定时，最多 5 次 Agent 决策
  调用完成 query、plan、apply、save、readback。内部 poll/ACK 与 CLI 次数另计。
  这是 warm 子流程目标；完整 B2 另计首次发现、Host 启停、冷重开和全部恢复成本。
- A3 的标准配方将重复机械步骤放入显式 workflow；不得为少一次调用省略计划审阅、
  来源核验、完整结果消费或恢复分支。
- 单独报告 warm/cold 的 p50/p95、CPU/RSS 与最大结果；A0 前不承诺延迟改善百分比。
  投影只证明传输减量时明确说明，不宣传领域解析成本已同步下降。
- 若接入真实模型，再固定模型/配置、任务集、重复次数和 tokenizer 统计成功率/token；
  不将原始 bytes 换算成未经测量的 token 或费用节省。

## 9. 必须保留的故障与兼容矩阵

| 场景 | 必须验证的结果 |
|---|---|
| 旧 raw/v1、未知 Agent profile 版本 | 旧行为兼容；未知版本清楚拒绝，无降级写入 |
| 同名多个 target、删除再重建、属性省略 | 授权后完整范围内判断唯一；未读全/省略则 incomplete，旧 SemanticRef 不复用 |
| 分页中编辑、策略撤销、来源变化 | Conflict/Denied；不拼接跨版本页 |
| GUI Draft、已有 writer lease | 遵守原 admission/lease，不偷占、不确认 Draft |
| prepare 后 GUI 编辑或自动保存 | 原计划失效；无自动更换基线 |
| plan 跨 Host/项目/Principal、TTL/容量超限 | 拒绝，引用不可作为授权；原额度不被别名放大 |
| 已知 Failed Busy 的读取 | 有界安全重读；与写结果未知严格区分 |
| Pending、超时、发送后无响应 | 原 operation 保留；无隐式重发/取消 |
| Applied + result_body_omitted | 生效与结果交付分开，不能当普通失败重发 |
| Completed 内部含 Unknown 诊断 | 仍按未定处理，不自动 ACK |
| ACK/receipt 到期、Host 重启 | 不承诺仍有完整 Diff或可重放，进入对账/恢复 |
| 长会话超过 active operation 容量 | 消费/释放有界、不丢未消费写结果，不 ACK Pending/Unknown |
| workflow 中间失败/并发外部写 | 成功前缀保留，未知步待对账，后续未开始 |
| author 与 saved、save 返回 NoOp | 使用确切 cursor/revision/发布范围与 fully_published 证明，不将 NoOp 当新发布 |
| Run 输出丢失、来源过时、缺 feature/grant | 反馈缺口与限制明确；不编造运行成功 |
| 新 profile 输出到 stdout/文件 | 有界有效 JSON/JSONL、无混入日志、默认不覆盖 |

## 10. 验证与交付记录

按 [验证矩阵](validation-matrix.md)及根 AGENTS 执行：

- 文档：`python3 scripts/check_docs.py`、`git diff --check`。
- Rust：锁定工具链与 `--locked`，fmt、受影响包测试；新增跨 crate 边更新依赖理由和检查。
  构建输出明确使用 `/Volumes/App/codex`；EUI 构建前确认 LFS 实体化。
- 共享 DTO/查询/Session 改动增加 wasm 检查；跨 crate 调用方按影响面验证。依赖检查不能
  代替 Command/Input 边界或运行证明。
- 实际运行：精确二进制分别连接受控 GUI 与 Headless；保存重开、正常退出、原 operation
  恢复与项目文件对照。发生崩溃先取日志/堆栈或最小复现。
- 视觉/听觉：只有实际检查的界面、像素、交互、声音才列为通过；CLI 任务成功不代替它们。

每阶段记录实现范围、commit/binary、自动测试、实际运行、视觉证据、指标、生成物及未验
项目。计划描述目标，实际交付以阶段记录为准。
