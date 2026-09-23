# 内存优先编辑施工记录

2026-09-23。目标与验收以[已批准方案](../architecture/editor-memory-first-authoring-proposal-2026-09-23.md)
及[ADR-0030](../adr/0030-memory-first-editor-authoring.md)为准。每个阶段必须保持现有项目可读，
未通过保存与恢复门禁前不切三编辑器生产默认路径。

| 阶段 | 当前状态 | 验证与限制 |
| --- | --- | --- |
| D0 决策/契约 | 已提交 | 明确内存接受与耐久 Applied 不同；现行路径仍生效。 |
| D1 ProjectSession 内存事务首切片 | 已实现核心试验入口，未接 GUI | 仅 `ApplySemanticAction`、Undo/Redo；会话 EditSeq 与独立回执，零正式写入、同会话读取、旧耐久入口拒绝混用。尚无保存、恢复或性能达标证据。 |
| D2 保存/恢复 | Save All、恢复帧、分段 flush、候选发现/隔离恢复、纯调度器及 Native/Web 会话端口已实现（feature 门控），后台任务与 UI 选择未开始 | 多次内存编辑经一次完整校验与 Head 发布。恢复分段按连续序号发现，验证基线 Head、权限与领域正文，在隔离候选上重放；损坏帧和外改均不安装。Native/Web 高层端口共享命令身份与结果语义，Remote 默认 Unsupported。当前补丁捕获仍在编辑调用栈、flush/save 仍独占 Session，均未达响应目标。 |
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

`save_all_in_session` 是同一 feature 下的阶段性正式发布入口：它冻结当前 EditSeq，逐个验证
dirty 领域文档，将它们的正式 AssetRevision 合为一个候选，用现有 Publisher 发布一次 Head；
成功后才推进 published revision、历史与 `saved_through_seq`。失败保持内存状态，未知写结果
继续沿用 RecoveryRequired 保护。它已进入 feature 门控的 Desktop/Web Session Port，但尚未进入
应用菜单；自动保存与异步保存期间继续编辑能力也尚未接入，不能在产品中启用。

此切片同时修正了新建资产首次保存的 Content 前置条件：只有已有 AssetRevision 才有可作为
磁盘前像的 Content；无正式版本的干净初始 WorkingCopy 仍是虚拟正文。对应回归在
`project/tests/session_edit.rs`，比较保存前后 Head、同会话读取、Undo、零正式写入及保存重开。

`session_recovery.rs` 定义独立的恢复侧车格式，采用有预算的工作副本字节补丁，避免在日志中
重复存整份未变文档；帧使用长度、CRC32、SessionId、基线 Head 与连续 EditSeq。解码返回
已验证前缀和未提交/损坏尾部；损坏中段明确报错，原字节由调用者保留。它只在显式
`persist_after` 时经 Storage Port 将尚未同步的帧写为独立序号分段，不在每次编辑时写入，
也不在每次 flush 重写增长中的完整日志。`accept_in_session` 捕获普通作者变更与 Undo 的补丁，
`flush_recovery` 显式写批次；失败不把内存接受误报成已同步。`recovery_candidates`
可发现当前或旧 Head 的侧车，`restore_recovery_segments` 只在基线 Head 相同、权限和领域
校验通过时一次安装内存候选。测试覆盖两个分段恢复、损坏首段和 Head 外改拒绝。

仍缺宿主后台合并刷盘、异常打开时的用户恢复选择、保存后侧车清理及恢复后的 Undo 历史，
不能称为产品级崩溃恢复；补丁捕获的全文 CRC 成本也必须移出热路径或由类型化局部 Delta 替代。

`ProjectSessionCommandPort` 的 feature 门控入口由 Desktop/Web Host 绑定可信 Principal 和
CommandId；普通编辑返回内存接受结果，不确认文件观察器或广播 Head 代次。Save All 仍使用
正式外改检查，并在真实 Applied 后才确认 Desktop 发布回执或广播 Web generation。Remote
保留明确 Unsupported。恢复候选发现与显式选段恢复也通过同一 Port 暴露，不由编辑器直读侧车。
Native Host 回归使用真实 `.cell` 临时工程验证编辑期间 published generation 不变、Save All
后只推进一次并可关闭重开；再次编辑后 flush、关闭重开、发现并恢复未保存修改。Web 端目前
只有 wasm 编译门禁。
Port 编译通过不等于 D3 的 GUI 已接入。

`session_autosave.rs` 只根据宿主提供的单调时间、已确认序号和交互状态返回“应冻结至哪个序号”；
它不拥有作者正文、不自行写磁盘，也不会在当前单槽 ProjectTaskHost 中阻塞输入。下一阶段
需用独立保存/恢复执行器消费这些请求，并将成功/失败回执送回调度器。
