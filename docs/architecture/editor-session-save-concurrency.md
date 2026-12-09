# 编辑会话保存期间继续编辑：冻结与重基合同

> **历史施工设计。** 本文细化早期[内存优先方案](editor-memory-first-authoring-proposal-2026-09-23.md)的
> 保存并发；下文的重基、恢复 epoch 和 `memory-authoring-test` 是当时的候选，不是当前接口。
> 冻结精确保存版本、隔离后续作者状态、保留失败材料等现行要求见[内存与恢复契约](project-memory-persistence-contract.md)。
> 阶段事实见[内存优先施工记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/editor-memory-first-implementation.md)。

## 问题与边界

目前 `save_all_in_session` 在持有唯一 Session 写锁时完成校验与发布，成功后将
冻结候选安装为当前状态、把 `saved_through_seq` 设为当时的 `edit_seq`，并清理恢复帧。
若简单地放开锁，保存 S 期间已接受 S+1，这三个动作会抹掉 S+1、误报已保存，
也会破坏其 Undo 与崩溃恢复。不能把 UI Draft 或第二个会话当作规避手段；
Session 继续是唯一作品权威，保存仍由同一 Publisher 原子发布 Head。

保存操作跨三个域使用一份冻结点：`(ProjectId, EditSessionId, published Head,
EditSeq S, state_S, history_S, IDs, Principal)`。只有 S 及以前的修改进入该次
发布；确认后的 `saved_through_seq=S`，当时的当前 EditSeq 可以大于 S。
Snapshot、内存候选和历史可使用共享不可变字节；预算要计入 S、在途后缀和
新候选的峰值，不能靠无界全文副本掩盖阻塞。

## 执行阶段

1. **冻结**：在 Session 锁内验证项目、权限、Head、EditCursor 和唯一在途保存，
   记录 S 与不可变作者状态。随后释放锁。第二次保存请求返回 Busy 或并入同一个
   冻结点，不建立并行 Publisher。
2. **准备**：后台对 state_S 构造正式工作副本提交、关系证书、Undo Save 变更和
   candidate_S；使用与重开相同的完整校验。此时主会话仍可接受后续命令。
3. **后缀准入**：首期只允许能证明为单一 `SetWorkingCopy`、没有 Catalog/依赖修改的
   `ApplySemanticAction`。接纳时保留原 CommandId、已分配身份、前后作者正文、
   语义 Diff 和确切操作。不能重新运行领域模型“重做一次”来构造 S+1。
   Undo/Redo、结构/依赖变更和不满足证明的命令暂返回 Busy，后续扩展须带单独回归。
4. **影子重基**：在发布前把 Save 变更放在 S 与 S+1 之间，以 candidate_S 为基线，
   按序重建后缀每个 `SetWorkingCopy` 的精确前像，再应用其原后像并重建历史。
   `OperationHistory` 不能在现有严格栈的末尾直接插入 Save；影子状态、完整 Diff、
   关系与历史必须先通过一致性验证。发布进行中的新接纳同步应用到 live 与 shadow；
   影子校验失败时该新命令整体不接受。
5. **发布与确认**：锁外以冻结的旧 Head/candidate_S 做原子发布。失败保持 live、
   旧 Head 与恢复记录；发布结果未知进入 RecoveryRequired，不盲目重试。成功时
   短锁安装已验证的 shadow、新 Head、历史与来源证明，仅确认 `saved_through_seq=S`，
   S+1 以后仍 dirty、可 Undo/Redo。结果必须分别说明 Published Head 和冻结序号。
6. **恢复换基**：S+1 的恢复段必须以新 Head 为 base。旧与新 base 不能共用一份
   sidecar 目录；引入独立恢复 epoch/目录，保留当前 UI EditCursor 的
   `(EditSessionId, EditSeq)`。新 Head 的恢复段安全生成后才清理旧 epoch；清理失败
   仅作诊断，不撤销已经完成的发布。

`ProjectSessionSaveResult` 的 `saved_through` 指 S，而不是保存回执返回时的当前
EditSeq。`AcceptedInSession`、`RecoverySynced` 与 `Published` 仍是不同结果；
切 Tab、关闭文档只撤销未确认的 Draft，已发出的保存和编辑回执必须排空并按
原项目归属消费。

## 迁移映射和风险

| 现有位置 | 迁移责任 | 主要风险 |
| --- | --- | --- |
| `project/src/session_save.rs` | 冻结/后台准备与发布/短锁确认 | S+1 被旧候选覆盖、误改 saved_through |
| `project/src/session_edit.rs` | 后缀准入、精确操作记录、live/shadow 双接受 | 重跑语义分配新 ID；失败半安装 |
| `db/src/operation_history.rs`、`project/src/resource_operation.rs` | Save 插入与 `SetWorkingCopy` 精确前像重基 | Undo/Redo 栈错序或重放失败 |
| `project/src/session_recovery.rs`、`session_restore.rs` | 新 Head 的恢复 epoch 与旧段诊断 | 混合 base Head、误删未同步后缀 |
| Desktop/Web Session Port 与 Cell Editor Host | 独立保存执行器、编辑继续、迟到回执 | 同一可写 Session 分裂、Web 主线程长任务 |

首期只开放可证明能重基的操作，不能把“保存中 Busy”偷偷转为另一路耐久命令。
当前三个 GUI 的测试 feature 仍走单任务门禁；只有本合同的 Native/Web 端口、
Host 和恢复回归完成后才允许打开默认内存模式。

必须验证：同资产与多资产的 S+1、连续保存、后缀预算、Undo/Redo 准入边界、
保存失败/配额/未知结果、S 发布后的恢复侧车、强杀重开、跨 Tab 的迟到结果、
Native 与真实 Web 的单写者租约。5 组同条件长尾测量要区分“输入→Draft 可见”、
“确认→会话接受”、“保存准备/发布”与最终呈现帧；不得用合成 1 MiB 基准替代
三个真实编辑器。
