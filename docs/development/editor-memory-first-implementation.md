# 内存优先编辑施工记录

2026-09-23。目标与验收以[已批准方案](../architecture/editor-memory-first-authoring-proposal-2026-09-23.md)
及[ADR-0030](../adr/0030-memory-first-editor-authoring.md)为准。每个阶段必须保持现有项目可读，
未通过保存与恢复门禁前不切三编辑器生产默认路径。

| 阶段 | 当前状态 | 验证与限制 |
| --- | --- | --- |
| D0 决策/契约 | 已提交 | 明确内存接受与耐久 Applied 不同；现行路径仍生效。 |
| D1 ProjectSession 内存事务首切片 | 已实现核心试验入口，未接 GUI | 仅 `ApplySemanticAction`、Undo/Redo；会话 EditSeq 与独立回执，零正式写入、同会话读取、旧耐久入口拒绝混用。尚无保存、恢复或性能达标证据。 |
| D2 保存/恢复 | 未开始 | 必须完成冻结快照、Save All、恢复日志、失败和未知结果处理。 |
| D3 三领域接入 | 未开始 | Blueprint、UI、Scene 当前仍走原有逐命令持久路径。 |
| D4 Native/Web/Remote 验收 | 未开始 | Web Worker、真实浏览器、异常退出与大工程基准待实施。 |

D1 新入口 `ProjectResourceSession::accept_in_session` 暂由 `cell_project` 的
`memory-first-authoring` feature 隔离，正式应用未启用；它继续调用同一领域 Adapter 与 Project
授权，先在隔离候选上应用，再一次安装内存作者状态与项目历史；它返回
`AcceptedInSession(EditSessionId, EditSeq)`，不推进 `ProjectRevision`/Head，也不伪造
`ProjectCommandStatus::Applied`。已接受的 CommandId 在会话中不可复用，近期精确重复请求
返回原回执，过旧重试明确拒绝。首次内存接受时保留已发布基线，供后续保存构造候选。

现阶段调用它之后，既有耐久命令会明确报冲突，直到 D2 有正式发布路径。这是安全门禁，
不是可供用户使用的完整功能；不得据此宣称编辑器已改为内存优先。当前 Adapter 仍可能全文
复制/编码，单属性 P99 < 1 ms 尚未验证。
