# Prepared Command 的有界终态查询

本能力用于确认原 Session 中一次真实 `apply_prepared` 的结果。它是本机会话的元数据观察，
不创建第二份作者状态、不保存正文或完整 Diff、不重放命令，也不创建新 Session 或自动 reload。

## API 与身份

```rust
let ticket = prepared.outcome_ticket()?;
let command_id = ticket.command_id(); // 日志/关联投影，不是查询或重放凭据。
// 将 prepared 交给原 session.apply_prepared；若回复丢失，保留 ticket 与原 Session。
let outcome = original_session.prepared_command_outcome(&ticket).await?;
```

- `ProjectPreparedCommand::outcome_ticket` 返回 `Result<ProjectPreparedOutcomeTicket, ProjectSessionPortError>`。
- Ticket 可 Clone/Debug，没有 Serialize/Deserialize，私有字段绑定原 Core Session、具体 preparation、Project 与 Principal。
- `ProjectSessionQueryPort::prepared_command_outcome` 接受 `&Ticket`，返回 `ProjectPreparedCommandOutcome`。
- 同一个裸 command ID 的两次 preparation 有不同票据；旧票据不会读到新 preparation 的结果。
- 实际 local apply 同样检查 owner/preparation。即使项目、完整 Head、epoch 与 Principal 相同，另一 Session 也不能消费它。
- default provider 与 Remote 返回 Unsupported；不能据此退回正文、Catalog、历史 Blob 或裸 command ID 推断结果。

## 返回值

| 结果 | 含义 |
| --- | --- |
| `Applied { revision }` | Core 已完成并安装该次命令，或显式 writer recovery 后以真实发布证据确证。它说明这次命令已发生，不表示当前正文尚未被后续命令改变。 |
| `NotApplied { revision, code }` | 本次 Core 尝试已明确终止且没有应用修改；包括提交前失败、拒绝及没有修改的 Validated。`code` 保留有限错误码，不保留完整诊断文本。 |
| `Unknown { reason }` | 未观察到实际 apply、执行未形成可观察终态、发布仍不确定、另一 Session 或回执已过期。不能据此重试。 |

每次查询均使用当前 Session 绑定的 Principal 并重新校验 `project.view`；票据的 Principal
必须一致，撤权后查询拒绝。查询不读取存储、不推进 Revision/dirty/history，不发布 generation。
Desktop 使用 try_lock、Web 使用当前 resource borrow，正在执行时返回 Busy；Web 有更新的外部
generation 时拒绝使用陈旧会话授权。历史回执不是外部 Head 或当前作品内容的证明。

## 有界缓存与生命周期

Core 只保留最近 **32 条**实际准备后应用尝试的元数据，逻辑容量上限 **64 KiB**。
缓存包含不透明票据、原完整 Head、状态/Revision/错误码及未决 commit ID；不持有 command body、
ProjectChangeSet、完整 Result/Diff、作者正文或资源 Blob。准备本身不登记终态。

确认前丢弃 plan 不产生事务；其票据仍为 Unknown。成功/失败回执在 Core 返回给 Host 前记录，
Host 传输、索引更新或广播不是作品终态的权威。相同 opaque plan 被再次尝试会被拒绝，原终态保留。
淘汰、原 Session 结束后均不从磁盘“补造”回执；旧票据只能是 Unknown。调用方保留已经确认的
终态即可，不能通过重复查询延长缓存或从过期状态自动开始新写入。

## 发布不确定与显式恢复

`PublishIncomplete { id, .. }` 的结构化 commit ID 在被折叠为对外诊断之前捕获，并关联票据
冻结的完整原 Head。普通 Core 成功来自实际 state/history 安装；明确提交前失败来自实际执行路径。
`RecoveryRequired` 等不能确证结果的提交错误保持 Unknown，不根据当前正文恰好相等作结论。

调用方必须另行调用现有 `recover_failed_publication_and_reset_history(expected_revision)`。
其原 writer、完整基线、租约、dirty 作者保护与历史清理规则保持：有 dirty 修改不能以核实为由丢弃。
恢复先完成 journal、读取验证后的候选 Head，并在安装前收集未决回执证明；最后复核完整 Head，
再一次无 await 地安装 state/history/receipt。future 被丢弃时，原内存权威、已确认历史和恢复标记保持：

1. 原完整 Head 必须与受校验 journal.before 相同；journal.after 的 commit ID、父链与版本由既有内核验证。
2. Applied 需要 journal 已终结为 Applied，且其完整 after Head 真正在本次候选 Head 及其连续祖先链中。
3. NotApplied 需要 journal 已终结为 Aborted，且完整原 Head 仍是本次候选 Head。
4. 检查前后当前磁盘 Head 必须仍等于安装的完整 Head；相同 ProjectRevision、历史对象存在或正文相等均不足够。
5. journal/归档缺失、损坏或证据读取失败时维持 Unknown；不会把已知成功的 writer recovery 再变成 Err。

查询不会自行恢复或重复发布。普通 reload 不升级 prepared 回执；只有显式 writer recovery 路径进行该证明。
所有可选证明和权威读取都在内存安装前完成；可选证据失败只保留 Unknown。
恢复成功只做一次已有状态安装和既有历史处理；之后重复查询不写存储。
对于早于 journal 留存的未知错误或被中断且未取得 commit ID 的尝试，证据可能不足，必须继续 Unknown。

## 平台与验证

Desktop 在 Core 改变状态之前取得 external watcher 的 fallible guard，避免 Applied 后锁错误伪装失败。
Web 保持既有逻辑：Core 已 Applied 后的 BroadcastChannel 失败只附加诊断，状态与 receipt 仍为 Applied。

相关回归位于 `src/prepared_outcome_tests.rs`、`src/prepared_outcome_web_tests.rs`：
真实成功但回复丢失、真正提交前失败、Applying-before-HEAD 恢复、Prepared journal abort、完整同PR
Head置换、同command ID不同票据、重复opaque plan、跨Session/Principal、撤权、32条过期、dirty、
取消与可选证明失败，并在真正 Pending 的归档读取处 drop future 后复核旧 state/history。Web 用真实关闭的 BroadcastChannel 验证通知失败及重复查询；构建和实际浏览器运行
须分别记录，不以 wasm 编译结果代替 Web 运行证据。

本能力没有新增 JSON envelope、持久 ID、作者格式或恢复日志格式。文件格式仍见[当前格式基线](../../docs/architecture/format-baseline.md)。
