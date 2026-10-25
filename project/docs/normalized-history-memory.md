# 保存选择与可逆历史的内存内核

状态：P3.1b 限定内存实现已完成独立源码审查，以及同组 Native／真实 Chrome 八项用例
验证。[源码](../src/normalized_history.rs)仍未接入生产 ProjectSession 的历史、保存或恢复
路径。本页只说明 resident scalar 子集；此前纯 codec 与共享根的交付见
[阶段记录](../../docs/development/large-document-p2-p3-progress.md)。

## 范围与唯一权威

内核使用现有 `ProjectResourceState` 和一个 `OperationHistory`，为驻留标量文档的 Execute、
Undo／Redo、保存选择与已接受 tail 准备隔离候选。不存在第二套 Session、作者值表、Revision
或历史账本。首包只有两个已有保存 revision 的 resident owner，非结构标量编辑及一个已有
依赖边的 literal pin；结构编辑、Settings、混合 legacy、未打开正文和无 revision 的初始资产
在修改前明确拒绝。生产接线与支持范围扩展分别验收。

历史条目冻结原 delta、双向语义 Diff 与前后 endpoint，clone 只共享不可变 payload。
Undo／Redo 移动原条目，不为同一历史操作重新生成 command 或 effect。
根捕获与来源检查复用[共享历史根](shared-history-roots.md)，保留稳定计费和安装前预算检查。

## 原始命令与来源

Edit 绑定保留完整 `ProjectSessionEditRequest`：Project command ID、Project revision、
principal、label／merge／dry-run、完整 Command 参数及 edit cursor。语义 request ID 与
ChangeSetId 都不能替代 Project command ID。Undo／Redo 方向只来自该原始 Command。
Save 同样冻结原 `ProjectCommandRequest`、cursor、owner 范围与 history policy。
首包不支持的 merge／dry-run 模式在修改前拒绝，不悄悄丢掉参数。

准备结果绑定原始请求、当前权限来源、Session generation／state epoch／Project revision／
cursor、精确历史根、保存解释根和所触及正文的 installed binding。即使历史为空，清空再
重建产生的不同根也不能冒充原来源。Save-only 改变同样推进保存解释的 opaque 身份。
检查来源与安装使用一次独占访问；失败不改变作者、历史、选择或接受记录。

accepted tail 只能由成功安装产生，保留原 command binding、精确 cursor 边与实际移动的
条目。完成保存时使用已经检查连续性的原 tail，区分冻结来源与完成时来源；不能刷新
request baseline、重新发命令，或要求合法 late tail 发生后历史仍与 freeze 相同。

## Semantic endpoint 与正文 wrapper

可见的作者 revision 是可随 Undo 回退的 u64，不能单独作为语义图像身份。
`ProjectDocumentBytes` 在 reducer 返回新状态时也可能得到新 wrapper root，不能据此把
恢复同一语义图像的 inverse 判断为不同内容。Core 私有 endpoint 证据由已验证的 resident
bootstrap 和受限、已审阅 scalar factory 的实际 prepare／transition 归纳产生。

原条目持有前后 endpoint；成功 inverse 可将新 wrapper 重新绑定到原 endpoint。
Project 不 downcast 领域标量、不保存平行标量表、不为热路径身份编码全文，也不凭公开
schema 字符串或调用者 boolean 信任任意 working-state 实现。普通 replay 的 encoder trap
应保持未触发。no-op 复用 `verified_noop_action`，同时要求两个 Diff 为空与领域对该
精确请求的 no-op 证明；空 Diff 本身不足以忽略真实修改。

## 保存选择与发布元数据

保存解释使用 Project 私有持久 owner map。手动 Save checkpoint 冻结 K 个 owner 的前后
选择；UndoSave／RedoSave 只在当前 map 更新这 K 项，不恢复整张旧 map 或旧物理 Head。
Preserve 保存不追加作者 checkpoint、不清 Redo，也不遍历和重写所有历史条目。
这里的局部 map 成本不代表完整候选克隆或整次保存已达到相同复杂度。当前来源快照、
候选克隆与比较仍涉及完整 catalog metadata，包含 revision records、policies 和依赖，
不能仅按资产数计算成本。首包只支持两个 owner，不声称任意规模的端到端保存复杂度。

| 当前字段 | 归属及规则 |
| --- | --- |
| working copy 正文／domain／作者 revision | 实际语义 endpoint；标量 delta／inverse 改变，保存选择不改变 |
| working copy dirty | 当前作者 endpoint 与当前保存选择的关系；每次实际转换重算，不重放旧 dirty literal |
| asset current_revision／asset updated_at | K owner 的已验证保存选择；不能混入全局 catalog 时间 |
| 已有 dependency edge 的 literal pin | 明确 producer 分类并检查精确旧值；保存选择不能覆盖它 |
| immutable revision records | 经校验的保留并集；同 ID 不同 record 拒绝，UndoSave 不删除已发布记录 |
| catalog updated_at | 每次转换统一取当前值、准备时 observed_at 和适用物理发布时间的最大值，不随某个 owner 回退 |
| manifest hash 与当前物理发布身份 | 当前全局事实；只由已验证完成推进，UndoSave 不恢复旧物理值 |
| K 外 owner 的全部字段 | 保留当前状态；不能被旧 checkpoint 的整表快照覆盖 |

关键交错用例先让 B 变脏，再手动保存 A：UndoSaveA → PreserveAutoSaveA → PreserveSaveB →
RedoSaveA。最后一步恢复 A 原手动保存选择，保留 B 的全部当前状态、最新全局物理事实及
revision 保留集。SaveB 不插入会清 Redo 的新 Execute／手动 checkpoint。
这里验证内存内核的 K 选择语义；当前生产 Preserve 保存的 SaveAll 准入规则尚未改变。

## 有界内存发布证明

私有 `save::Facts` 核对原 Save、精确 K、冻结 endpoint、已检查 tail、
当前因果来源及前驱发布身份；目的 revision 必须存在、属于正确 owner、parent 合法且
内容绑定精确。缺失／外来 revision、同 ID 不同 record、错误内容、重复 owner 或陈旧来源
都在安装前拒绝。本片没有 manifest producer，manifest 改变直接拒绝，不接受任意 hash。

仅这个显式 Save-proof 边界可对所选 K 正文作有界物化和 digest／length 校验，单独计费；
它不把历史正文编码用作 entry／endpoint 身份。该证明只认证本进程内受控 fixture 的
因果关系，不证明磁盘 Head、CAS、flush、fencing 或耐久。真实发布回执接线另行完成。

## 验证边界

已在实际 `cell_project` 私有模块中，以同组函数分别执行 Native 和真实 Chrome：
不可变条目／根和无 H 遍历、保存交错、endpoint／分支／no-op、来源与空根 ABA、已接受
tail／隐式 checkpoint crossing、显式初始 endpoint、完整 typed-state oracle 与实际 Diff、
失败原子性。原生同步 pollster 测试只作精确 target gate，保留原 Native 用例；不导出公共
作者 API、不复制内核到外部 harness，也不以 Wasm 编译替代浏览器执行。八项 Native 与
Chrome 各通过一次，不是十六个独立用例；其中一项含 1000 次 resident 内存操作，不是
P3.4 的持久化混合矩阵。四个原 Native 同步用例各通过一例；新增的只读
`OperationHistory::shares_root_with` 及空根 ABA 用例通过。默认 Native／Wasm lib、
feature-on Native all-targets 与 fmt 通过。

独立审查修正了 seed 的可替换来源字段、准备后 tombstone／成员集合遗漏和保存尾部临时
wrapper 覆盖已接受 root 的问题。最终回绑仅在 body／root／reducer 实际不同时更新，
未选 B 子树的共享有精确指针断言。上述首轮问题按源码路径归因；原 r2 首轮实际测试则为
编译成功、八项均因 fixture `MissingNamespace("value")` 失败。修正版使用合法的
`scalar.*` 语义名称，没有放宽校验，原失败日志保留。

完整状态 oracle 比较 revision records、依赖及顺序、owner／global timestamps、manifest
和正文；现有 `ProjectChange` 另核对其能表达字段的完整覆盖。它不是覆盖所有内部字段的
可执行状态补丁，额外 metadata 由完整状态 oracle 核对，不为测试扩展公开 Diff 协议。

本片的八项内存断言通过后，以下仍单列待验：生产 Session／GUI／CLI 接线、真实存储和
Head／CAS／flush 故障、Unknown／reconcile／late Applied、WAL 连续恢复、cold reopen、
legacy 转换与能力迁移。新[历史 payload codec](history-payloads-codec.md)的结构凭据也不能
替代这些门。正式容量与 UI 预览同步策略在本阶段均不改变。
