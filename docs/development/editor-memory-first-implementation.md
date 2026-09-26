# 内存优先编辑施工记录

2026-09-23。目标与验收以[已批准方案](../architecture/editor-memory-first-authoring-proposal-2026-09-23.md)
及[ADR-0030](../adr/0030-memory-first-editor-authoring.md)为准。每个阶段必须保持现有项目可读，
未通过保存与恢复门禁前不切三编辑器生产默认路径。

| 阶段 | 当前状态 | 验证与限制 |
| --- | --- | --- |
| D0 决策/契约 | 已提交 | 明确内存接受与耐久 Applied 不同；现行路径仍生效。 |
| D1 ProjectSession 内存事务首切片 | 已实现核心试验入口，未接 GUI | 仅 `ApplySemanticAction`、Undo/Redo；会话 EditSeq 与独立回执，零正式写入、同会话读取、旧耐久入口拒绝混用。合成领域基准已测，真实编辑器回显尚未测。 |
| D2 保存/恢复 | Save All、恢复帧、分段 flush、候选发现/隔离恢复、纯调度器及 Native/Web 会话端口已实现（feature 门控）；`cell_editor` 测试模式接独立后台恢复刷盘，UI 恢复选择未开始 | 多次内存编辑经一次完整校验与 Head 发布。恢复分段按连续序号发现，验证基线 Head、权限与领域正文，在隔离候选上重放；损坏帧和外改均不安装。Native/Web 高层端口共享命令身份与结果语义，Remote 默认 Unsupported。确认时只保留共享作者正文；恢复批次可冻结后锁外编码、写入，再确认前缀。Save 仍独占 Session，Web CPU 编码尚无 Worker，不能启用产品默认路径。 |
| D3 三领域接入 | 三领域 Adapter 无窗口联验及三域测试模式 GUI 纵切已实现；生产默认路径未切 | `memory-authoring-test` 下 Blueprint/UI 与 Scene 局部字段经 `AcceptedInSession`、EditCursor、会话作者映像、Undo/Redo、Save All 和重开；Scene 结构/资源命令、跨领域 Undo 传播与生产接入仍待完成。 |
| D4 Native/Web/Remote 验收 | 未开始 | Web Worker、真实浏览器、异常退出与大工程基准待实施。 |

D1 新入口 `ProjectResourceSession::accept_in_session` 暂由 `cell_project` 的
`memory-first-authoring` feature 隔离，正式应用未启用；它继续调用同一领域 Adapter 与 Project
授权，先在隔离候选上应用，再一次安装内存作者状态与项目历史；它返回
`AcceptedInSession(EditSessionId, EditSeq)`，不推进 `ProjectRevision`/Head，也不伪造
`ProjectCommandStatus::Applied`。已接受的 CommandId 在会话中不可复用，近期精确重复请求
返回原回执，过旧重试明确拒绝。首次内存接受时保留已发布基线，供后续保存构造候选。

同一会话的预览现在可通过 feature 门控的 `session_author_image` 读取已物化工作副本：请求必须
匹配项目、已发布 generation 和当前 EditCursor，受 `asset.view` 与字节预算约束，返回共享字节
只读快照；它不检查磁盘 Head，也不声称可用于外部导出。未物化的保存正文仍走完整作者读取。
Native/Web Port 都暴露该查询，编辑器尚未改接，故当前 UI 回显延迟未因此改变。

现阶段调用它之后，既有耐久命令会明确报冲突，直到通过新 Save All 发布。这是安全门禁，
不是可供用户使用的完整功能；不得据此宣称编辑器已改为内存优先。当前 Adapter 仍可能全文
复制/编码，三个真实编辑器的单属性 P99 < 1 ms 尚未验证。

`save_all_in_session` 是同一 feature 下的阶段性正式发布入口：它冻结当前 EditSeq，逐个验证
dirty 领域文档，将它们的正式 AssetRevision 合为一个候选，用现有 Publisher 发布一次 Head；
成功后才推进 published revision、历史与 `saved_through_seq`。失败保持内存状态，未知写结果
继续沿用 RecoveryRequired 保护。它已进入 feature 门控的 Desktop/Web Session Port，但尚未进入
应用菜单；自动保存与异步保存期间继续编辑能力也尚未接入，不能在产品中启用。Head 发布成功后
按 SessionId 尝试清理已覆盖恢复分段；清理失败保留不匹配当前 Head 的旧分段并在保存回执诊断
中说明，不把已经成功的保存误报失败。

此切片同时修正了新建资产首次保存的 Content 前置条件：只有已有 AssetRevision 才有可作为
磁盘前像的 Content；无正式版本的干净初始 WorkingCopy 仍是虚拟正文。对应回归在
`project/tests/session_edit.rs`，比较保存前后 Head、同会话读取、Undo、零正式写入及保存重开。

`session_recovery.rs` 定义独立的恢复侧车格式，采用有预算的工作副本字节补丁，避免在日志中
重复存整份未变文档；帧使用长度、CRC32、SessionId、基线 Head 与连续 EditSeq。解码返回
已验证前缀和未提交/损坏尾部；损坏中段明确报错，原字节由调用者保留。它只在显式
`persist_after` 时经 Storage Port 将尚未同步的帧写为独立序号分段，不在每次编辑时写入，
也不在每次 flush 重写增长中的完整日志。`accept_in_session` 只捕获共享的前后作者正文；
`flush_recovery` 才计算字节补丁、CRC 并显式写批次；失败不把内存接受误报成已同步。`recovery_candidates`
可发现当前或旧 Head 的侧车，`restore_recovery_segments` 只在基线 Head 相同、权限和领域
校验通过时一次安装内存候选。测试覆盖两个分段恢复、损坏首段和 Head 外改拒绝。

Native/Web Port 的显式 flush 现在短暂冻结共享快照、释放资源借用，再生成补丁并通过独立的
Storage 连接写侧车，最后只确认当时冻结的序号前缀；中途新编辑保持待同步，Save/另一刷盘造成
基线变化时不误确认。无窗口测试覆盖刷盘准备中接受后续编辑。Web 仍在同一 JS 主线程做同步
编码，且宿主尚未按 250 ms/32 条自动调度；后续须接 Dedicated Worker。

仍缺宿主自动合并刷盘、异常打开时的用户恢复选择及恢复后的 Undo 历史，
不能称为产品级崩溃恢复；Save 仍持有 Session 写锁，需冻结后后台发布和重基后续编辑。

`ProjectSessionCommandPort` 的 feature 门控入口由 Desktop/Web Host 绑定可信 Principal 和
CommandId；普通编辑返回内存接受结果，不确认文件观察器或广播 Head 代次。Save All 仍使用
正式外改检查，并在真实 Applied 后才确认 Desktop 发布回执或广播 Web generation。Remote
保留明确 Unsupported。恢复候选发现与显式选段恢复也通过同一 Port 暴露，不由编辑器直读侧车。
Native Host 回归使用真实 `.cell` 临时工程验证编辑期间 published generation 不变、Save All
后只推进一次并可关闭重开；再次编辑后 flush、关闭重开、发现并恢复未保存修改。Web 端目前
只有 wasm 编译门禁。
Port 编译通过不等于 D3 的 GUI 已接入。
Cell Editor 的 D3 无窗口回归验证三领域在内存接受后正式 Head 不前进，
保存才推进已发布版本；测试结束后释放旧 Session 写租约，再用新 Controller
重开 `.cell` 并读回 Blueprint 标题、UI 根名称与父 Slot，以及 Scene 实体名称。
UI 测试将两次确认编辑合到同一次 Save All。运行入口：
`cargo test --locked -p cell_editor --features memory-authoring-test --lib actual_`。
该 feature 只用于跨 crate 协议与 Adapter 联验，产品仍采用耐久编辑路径。

Blueprint 的 D3 实验纵切现从实际 GUI 标题字段进入同一 Controller 命令规划，
用冻结的 `published_revision + EditCursor + document_revision` 接受修改。接受后
读取受授权的会话作者映像回显，Head 保持不变；Undo/Redo 复用同一内存命令
入口，显式 Blueprint/项目保存走 `save_all_session_edits`。过期 EditCursor
拒绝写入，并从已接受的会话权威重新读取。提交后若展示读取失败，不能将
已接受操作当作取消或重复提交。默认构建仍不启用该路径；测试 feature 的
开关只在测试代码可用。它未覆盖 UI/Scene GUI、跨领域 Tab 下的统一内存
会话、自动恢复调度、保存期间继续编辑或 Web DedicatedWorker，不满足 D3/D4
整体退出条件。

UI 的 D3 测试纵切复用相同的会话接受与作者映像合同：实际 Inspector 名称
字段通过 Host Project Command 提交，父容器 Slot 修改、撤销重做、复制后
新节点选择和显式保存重开均走同一 Session。旧 UI 作者文档没有物化在
会话中时，读取路径保留已发布正文的授权回退；已有会话正文绝不回读旧
Head 覆盖。测试 feature 的 UI 开关也仅供测试。无窗口 Controller 已验证
先编辑 Blueprint、再切 UI 编辑，最后一次 Save All 能同时保存两域并分别
重开；这不覆盖并发编辑、Scene 混合编辑或迟到回执。Scene GUI、恢复和
保存并行仍未接入，不能把 Blueprint/UI 实验模式开放给用户。

Scene 的 D3 首切片复用 `scene_editor::plan_scene_scalar_edit`，仅支持实体名称、
局部平移和完整 TRS。接受后用会话作者正文重投影，不重读已加载 Model 块；
测试验证两个 Scene Tab 切换期间保留作者值和块 `Arc`。三个编辑器可顺序编辑，
一次 Save All 发布 Blueprint/UI/Scene 并逐项重开。Scene 的创建、删除、
Prefab/高斯/特效、材质与动画相关命令仍走现行耐久路径，不能与未保存的
实验性会话编辑混用；测试模式对这些命令明确返回 Unsupported。Scene
读取计划尚不支持会话作者正文的全资源重载，且跨领域 Undo/Redo 的其它
视图失效仍需联验。默认产品保持耐久路径。
额外回归覆盖切 Tab 后才收到的 Scene 接受回执、旧 Head 读取回执不能覆盖
已接受会话作者视图，以及过期 EditCursor 被拒后从同一会话重新同步。

`session_autosave.rs` 只根据宿主提供的单调时间、已确认序号和交互状态返回“应冻结至哪个序号”；
它不拥有作者正文、不自行写磁盘，也不会在当前单槽 ProjectTaskHost 中阻塞输入。下一阶段
需用独立保存/恢复执行器消费这些请求，并将成功/失败回执送回调度器。
保存期间继续编辑的冻结、影子重基、历史插入与恢复换基约束详见
[并行保存合同](../architecture/editor-session-save-concurrency.md)；该合同仍待实施，
不能用当前持锁 Save 的通过测试宣称完成。
Save All 的内部候选准备现显式返回冻结的 `EditSeq`、候选状态、历史变更、
关系校验证据和待发布版本，发布成功后只以该冻结序号报告
`saved_through`。当前 Native/Web Port 仍在准备及发布期间持有同一 Session
锁；没有影子后缀、锁外准备或保存中编辑能力。这个拆分只明确后续冻结点，
不改变默认产品路径或保存期间的门禁。
测试模式的 Host 已将 `SessionAutosaveScheduler` 的恢复批次接到独立任务通道：
接受回执记录序号，250 ms 或 32 条时经原 ProjectSession Port 冻结并刷盘，
回执只确认冻结前缀，不占作者命令 pending 门禁。项目切换后旧任务继续排空，
完成后释放旧会话引用。真实项目回归验证侧车候选和切项目后的旧会话刷盘；
默认产品尚未启用此调度，恢复选择、强杀重开和 Web Worker 仍未完成。

2026-09-23 macOS aarch64、`cargo run` dev profile、1 MiB 合成字节领域、连续 50 次改前 8 字节：

| 路径 | 编辑总耗时 | 单次 P99 | 编辑期间写入 | 后续工作 |
| --- | ---: | ---: | ---: | --- |
| 现行逐次耐久发布 | 4,422 ms | 177 ms | 52.7 MiB | 无单独 Save |
| feature 门控内存接受 | 6.2 ms | 0.24 ms | 0 | 恢复批次 flush 166 ms、Save All 107 ms |

命令：`cargo run --locked -q -p cell_project --example persistence_profile --features
memory-first-authoring -- 1048576 50 30 session`，对照末参数改为 `durable`。这是一次合成领域
测量，数字受机器负载、构建模式和领域实现影响；不包含 Blueprint/UI/Scene 的实际全文编码、
画布回显、Web Worker 或用户输入延迟。恢复 flush 写约 21 KiB；基准调用核心同步 flush，
未测 Native/Web 端口的锁外写入及任务调度，不能把编辑接受的 P99 误报成最终用户 P99。
