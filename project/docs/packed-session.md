# 既有 packed / Reference 项目会话

此页用于维护仍存在的独立会话及追溯技术合同，不描述[当前文档工程入口](../README.md)。
packed 使用 `cell-packed-project/1` 与 `packed_v1`；更早 Reference 阶段和 P1 迁移是历史证据。
全局历史、旧 Catalog 上限和已发布主入口预览不得套用到文档分区会话。

- 旧冷恢复的行为与版本绑定在[完整生命周期](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/blueprint-cold-lifecycle-verification.md)、
  [性能对照](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/blueprint-cold-open-performance.md)、
  [分配与代码整理](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/blueprint-cold-open-refactor.md)及
  [长历史驻留计费](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/blueprint-cold-open-resident-accounting.md)；测试数、阶段提交与
  收敛计划的原收据以这些记录和 [CI 配置](../../.github/workflows/cold-open-convergence.yml)为准。
- [引用 WAL 与预留](reference-wal-reservations.md)、[原准备命令结果](prepared-outcomes.md)、
  [接受态与恢复](accepted-root-commands.md)、[内存增量](session-incremental-authoring.md)、
  [共享历史根](shared-history-roots.md)、[历史来源](entry-producer-origin.md)为对应细节入口。
- [历史对象 codec](history-objects-codec.md)、[历史 payload codec](history-payloads-codec.md)、
  [恢复记录对象传输](recovery-record-object-transport.md)是局部合同，不凭其存在推断生产路径接线；
  早期未接线的 `history_sequence_wal.rs` 已删除。
- 原 Reference 普通资源能力见 [P3-R4 矩阵](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/large-document-p3-r4-capability-matrix.md)；
  导入依赖与真实 SDK 见[引用格式资源导入](../../docs/architecture/reference-resource-import-design.md)和
  [G1 证据](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-storage-g1-2026-11-01/README.md)。

## 保存后的派生身份恢复

保存可将同一 ImageId 的增量改写为完整正文。独立蓝图的正文只包含存活成员，工作根还记录
已删除的节点、引脚、处理器及插入证明。领域通过 `recover_reanchored_identities` 声明这种差异。
[冷打开](../src/reference_format/load/reanchored_identities.rs) 在校验检查点、日志和历史端点后，
从仍在撤销栈内、首次改写为完整正文的增量前像继续应用已验证操作。后续未保存的日志修改与
再次保存的修改都按原顺序接续。每次重放使用原有预算，恢复结果须匹配当前资产、镜像、版本、
引用和正文，且只交给作者会话。独立 Saved 读取及按原始字节复用完整正文的逻辑不继承该根。

这一步只覆盖仍有连续历史证据的身份。它不应用重做栈、猜测已裁剪的记录或跨整份文档替换拼接身份。
工程格式和历史保留上限不变。当前 v3 文档会话的历史生命周期见[工程入口](../README.md#当前文档会话)。

## 桌面首次打开的 Saved 视图

`ProjectStoreProvider::read_saved_open_preview` 可在完整恢复前提供主入口的已发布正文。
Desktop 读取规范 Bootstrap、Ready HEAD 和 PublishedCommit，从已发布 Settings、Catalog、
owner 索引和精确版本记录定位正文，按 CAS 长度和摘要校验。调用者使用独立的只读展示模型，
交接时释放证明，由普通 Session 提供作者状态、历史和命令能力。

Web 与远程 Provider 默认返回空结果。Desktop 使用本机主体评估
`project.view` 和目标 `asset.view`。检查点及至多 8 帧未覆盖 WAL 的每个作者根必须
选中同一份已发布 Catalog，帧的序号、游标、来源与目标均须接回检查点。已保存工程还核对
检查点引用的 Save 与当前发布的对应关系。正文上限 2 MiB，Catalog 上限 512 KiB；
带辅助块或外部依赖的入口交由完整打开处理。读取证明持有共享只读挂载，展示前
`recheck()` 再核对目录身份、Bootstrap、HEAD 和写租约。有活动写入者、并发换根、
未决发布或校验失败时，调用者继续常规打开。

## 引用格式对象盘点

`retention::reference_retention_inventory` 接受 Storage、当前领域适配器、历史限制和确切
HEAD 摘要。调用方取得逐对象的摘要、角色、保留原因和逻辑字节，以及去重的保留和候选集合。
盘点复用只读冷开对作品、Undo/Redo、checkpoint 和 WAL 的校验，并额外保护历史发布目录和
版本正文。磁盘分配量须由具体文件系统单独测量。原有通用 retention 报告继续用于诊断。

只有完整盘点成功才返回清单。存储入口发生变化、存在未决发布、未知控制根、损坏对象或
冷恢复预算不足都会中止盘点。候选集合描述这次读取的持久状态；后台回收还须独立取得
读写排他保护并重新确认持久入口。保留政策沿用项目现有的 Undo/Redo 步数和字节限制。

## 冷恢复的费用及复用合同

不可变领域根可以通过 `requires_transition_budget_for(delta)` 为特定增量请求额外的
预付费用；默认实现保留原根级契约。该选择器只检查固定局部标记，不执行验证、分配或
遍历正文。前向持久校验、正反重放均先预付相同规则的输入和峰值，再执行原 reducer。
未选中的既有增量保留原顺序与收费；验证复用的资格继续独立、保守判定。
数值上界的访客通过 `prepare_quote_work_upper` 或 `transition_quote_work_upper`
预付本次读取请求及精确来源记录所需的总 Work。两个预付方法只读取固定标签、输入长度和
当前根的 O(1) 缓存统计。Core 保留已有请求选择器或增量编码长度的收费下限，在真正访客
之前扣费。热准备、冷重演及来源复核各自收费，合法 None 与失败均保留已消费的 Work。

完整根的保守 opener 若按当前来源和实际校验范围报价，可以另行声明
`uses_conservative_retained_open_settlement`。Core 在同一份原始正文已鲜读、当前
owner／profile／digest／完整根校验成功且回调没有新增留存后，按此次 opener 的完整
Work 和 Stage 结算。若返回覆盖全部临时分配的报告，只按该报告结算 Stage；旧查询行
大小不再代替实际 opener 的成本。此合同独立于普通保守打开，默认关闭；超界、资格撤销
与失败照常消费原预留。

当前 Session 的未保存作者来源可以独立选择
`supports_native_typed_source_validation_for(request)`，默认关闭。它只提供候选资格：
Core 还要求本次真实 typed 尝试已经支付完整 `Some(A)`，并重新核对原 ticket、实际
不可变根、owner／Image／codec、当前权限与规则，以及鲜读的来源表和物理提交边界。
它不授予 cause 留存结算或 transition 复用信用；无 A 时仍走完整原路径，已消费的
捕获费用不会退回。证明不可序列化，也不能从调用方提供的作者 DTO 构造。
### 既有 Reference 资源容量

Reference 的普通资源生命周期已将创建、复制、路径、目录、选择保存、SaveAll、
历史账本、witness 与冷恢复统一到同一个有界 owner 合同：活动作者、逻辑 Saved 和
物理 Saved 每层最多 16 项；两个完整层的稀疏差异／image 并集最多 32 项；已知
活动与退役身份总计仍最多 2048。16 与现有 canonical Index 单 leaf 容量一致，
不是无限普通项目或多层 owner proof 已完成。原作业总访问、字节、工作与驻留预算保持，
跨资源依赖和导入按已注册Adapter/profile开放。当前Reference v4通用ImportResourceGraph
已接入精确来源、多个blob角色、强依赖与Saved/历史/冷恢复闭包，并以真实外部SDK完成
限定Native验收，见[导入设计](../../docs/architecture/reference-resource-import-design.md)和
[G1证据](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-storage-g1-2026-11-01/README.md)；未登记profile的其它
领域不因此变为支持，不增加旧项目格式兼容。

新多 owner 资源元数据作业在捕获时，从同一原 Cold 总池的历史余量中一次切分
访问额度：按有界 active（含原请求可新增／恢复的目标上界）与 Saved 行数，最多
4352 visits；不增加原总量，不改变字节轴，不在失败或续接时重置。旧不超过两
owner 的有效路径分配不变，领域 ApplySemanticAction 仍使用原 Hot slice。完整
单 leaf owner membership 批量生产复用同一根，输出 wire 与逐项证明相同，消费方
仍全量校验实际 leaf、key/value 和每个 owning 端点。

大集合历史的驻留计费保持原总额度，完整输入编码和原 JSON×16 工作预留不变。
真正的完整 Catalog 克隆通过闭合原生字段树计算容器、字符串和节点上界：固定工具链
Rust 1.100.1 的 BTree 节点布局／占用约束、Vec 实际 len、全部版本、权限和业务堆字段
均计入。BTree 按 B=6 的 11 KV／12 子边完整节点计算，非空节点数上界为
`1 + (len - 1) / 5`，空 clone 不分配根；固定头部与对齐余量单独计入。
工具链或容器实现变化时须复核该数学边界；原 JSON×16 独立保守上界仍作 fallback。已解析 Catalog 的 typed 原生费用
继续原 JSON×16，不能把 serde 容器容量当作精确 clone len。正文仍共享原 owning root，
原始 Copy 新版本／较大已知身份集合也保留原保守费用。Archive hydration 另外按
完整 `ProjectResourceTombstone` 输出计入目录、ID、依赖、入口和 working-copy 容器：
不复制的归档 AssetRecord 字段只保留原输入审计费用，正文继续共享同一 Arc root。
冷重放先核对原请求、全部来源与规范化候选，再把已拥有的候选移入同一 topology
finalizer，避免再次克隆并计算相同候选；提交端与冷开仍比较相同 Diff、角色身份和
完整资源状态。该计费是受控作业分配上界，不宣称等于进程 RSS 或仅以峰值替代累计费用。

同一次冷恢复可复用已经完成的 Delta 派生结果。领域 Adapter 的
`supports_same_job_delta_transition_reuse` 默认关闭；只有持久 Delta 验证与 immutable
root reducer 对完整输入确定、没有可变外部规则或必需副作用时才能启用。私有证明绑定
原 `Images` 实例、Adapter、owner、完整 codec／ObjectRef、前后 image／revision 和
两端 root 的实际身份。历史 entry 仍新读并验证原 Delta、重建原 cause、复核当前权限
及完整双向 Diff；命中才省去第二次 validator／transition 和未发生工作的预算。
证明自身的分配和比较照常预收，Full 及未命中路径保留独立验证。局部证明保留在
原 resolver 内，格式、历史和预算总量沿用原口径。实现见
[冷恢复 Delta 复用](../src/reference_format/load_transition_reuse.rs)。

冻结 Save N 的恢复另有默认关闭的 `supports_same_job_frozen_save_reuse` 合同。
它只在同一次冷恢复中，对无并发 tail 的 `Preserve` 保存、同一 Adapter 实例与稳定
作者业务／权限上下文，借用已验证的闭合 Domain 历史。领域必须保证固定环境中完整
Full 解码／规范化／打开、Delta 派生和原 typed cause／双向 Diff 的结果确定；这个
合同覆盖 Delta 链中的 Full 祖先。完整 Image 引用不相同、Full action、外部资源
引用、pin 或 auxiliary 材料继续走原路径。完整 Entry 复用要求 SavedPresent。

SavedAbsent 的完整原始来源仍独立验证，包括 cursor、owner／revision、Saved 缺席
和两份 Archive。如同一冷作业的 Save 后态已完成前向 reducer，且 N 对完全相同的
前后 Image 闭包鲜读并核 hash，可在两端根、完整 Delta 和当前 Adapter 精确匹配时
借用该次 transition。仅显式启用 `supports_verified_forward_cause_for` 的操作可用该
证明重新验证原始请求并产生双 Diff。物理 Diff 仍鲜读并逐字节比较。Core 在 Diff
读取后和 N 完成时重核不可变规则代次。

N 仍独立读取自己的 StateRoot、Catalog、Saved、索引与历史，并建立自己的完整
RequiredCollector／HistoryLedger／coverage。完整 Entry 仅在前后 Image、创建时
Saved 和闭包内 Image 别名均为完整 ObjectRef 交集时借用。每份材料在 N 中鲜读并核
hash，读取前后核当前 opening profile，当前原因 validator 和 N 权限仍执行。已有借用后规则变化会
明确拒绝，N 返回前还会复核一次。新分配与比较从原 Cold
预算预收，不继承 M 的库存信用，也不改变保存语义、持久格式或预算总量。实现见
[冷恢复原因复用](../src/reference_format/load_entry_reuse.rs)。

Saved 正文证明与最终物理 Saved 组装使用独立、默认关闭的
`supports_same_job_saved_image_reuse`。它只借用同次冷恢复中已完成验证的闭合 Image；
不借用历史 Entry 或 cause。资格要求相同 publication／generation、Adapter 实例、
Image 索引和完整 Catalog；最终物理组装还要求 Catalog、Settings、Folders 与 Archive
的完整持久引用不变。条件不满足时保留原打开流程。

每个正文解析器独立鲜读并核 hash 完整材料闭包，建立自己的 scratch 与 ledger；
借用前后及解析器完成时复核当前领域 profile。已借根后资格变化明确拒绝。
原 Saved revision／content 绑定、历史原 Image 的独立证明和 canonical 正文比较仍执行。
这只省去同一 Full／Delta 已验证结果的重复构造；不继承 coverage、改变 Cold 总预算、
清除历史，或扩大单 resolver 的 Delta 证明范围。

单个冷恢复解析器还避免实际重复分配。Image 库存扫描只在当前不可变 Index 的
遍历 key 与 canonical ImageId key 都绑定同一完整 ObjectRef、且本解析器已经完成
该 Image 的解析时，借用已解析 record；仍鲜读同一对象并核长度、身份与 hash。
非 canonical 别名指向其它 Ref、额外未解析声明及独立 `get_exact` 表均不获得此信用。
这里仍为 owning canonical key 自身的分配预付费用；其余声明默认完整 decode 和校验。

复用已验证记录时，还消除以下三处实际分配：

- 普通 Forward 库存扫描只有完整 canonical key 和 prior／current ObjectRef 一致时，
  才从 prior 取得 owner 导航。先按原顺序鲜读并核 hash，再执行原 get 的当前规则与
  完整闭包验证，省去一次临时 Image decode；owner hint 本身不授予验证信用。
- RetainedCause 创建时预付并保留不可变 before key，后续原 cause 校验借用同一 key。
  key 分配和新增 String 载体照常收费，当前权限、材料鲜读与动作预算检查不变。
- try_reuse_image 在 await 前用 48 字节栈缓冲构造完整 authorimage:UUID key。
  原格式化 Work 和完整 Ref 查找保留，只删除不再分配的临时 String 的 Stage／Resident
  预留；栈 key 不跨 await，也不改变之后的当前 profile 与鲜读检查。

已解码的不可变 Image record 由 Arc 共享，原 Strings／Vecs 随记录移动，首次保留
先按完整 Image 载体、Arc 控制块及既有 64 字节余量预付 Work／Stage／Resident。
需要 owning Image 或 WorkingCopy domain String 的边界仍单独预付真实深复制费用。
共享 record 不包含 typed body 或 resolver 的验证证明；鲜读、完整 Ref、当前领域规则
及权限校验不变，exact profile 也不因此延长 body 生命周期。实现见
[Image record 所有权](../src/reference_format/load_image_record.rs)。

Saved 内容仍执行原 revision／auxiliary／codec／当前 profile 绑定并鲜读 RawBody。
只有当前 Full 的完整正文 Ref 相同、已有不可变 baseline 已物化，且预付比较后实际
字节完全相等时，才共享该 baseline 的 Arc，避免把新读出的 Vec 再保存为第二份正文。
读取缓冲的 I/O、Work、Stage 和新 metadata 继续收费；少收的 Resident 只对应未发生
的第二份 owning baseline。资格或比较失败明确拒绝，不能少付预算后退到留存新正文。
实现见 [Saved baseline 复用](../src/reference_format/load_saved_baseline.rs)。

无已验证 prior state 的历史叶任务先执行原 ObjectRef 检查，直接进入原 entry 解析，
不分配一个必定立即返回 `None` 的 reuse Future。存在 prior 时保留原叶任务的
Work／Stage 预付和 32 KiB 上限；当前叶任务内联于下文已完整付费的 walker 容器。
SavedSelection 的重放子任务仍使用原先独立的受控 Box 容器，只在实际执行该分支时
构造，普通 Domain 任务不再内嵌其异步状态。
子任务仍先预付全部容器费用，再执行原完整保存证明；没有新增作业额度。
Entry 的归档恢复和 SavedAbsent 原始来源验证也仅在实际分支创建受控子任务，保留
原参数、来源与验证顺序，以及全部 Work／Stage／Resident 预付和 32 KiB 容器上限。
上述计费节省不等同于 RSS，
不减少鲜读验证、重置预算、删减历史或改变恢复结果。定向验证见
[Image 库存测试](../src/reference_format/load_image_inventory_tests.rs)、
[Saved baseline 测试](../src/reference_format/load_saved_baseline_tests.rs)及
[冷 future 门](../src/reference_format/load_future_budget_tests.rs)。

当前领域身份比较允许 Adapter 返回与其当前 `domain()` 相同的只读借用名称；
该窄接口默认关闭，并要求返回过程无分配。Core 每次仍重新查询持久化 descriptor
和当前名称，逐字段比较 domain、canonical codec/version、working schema 与 delta
version，不缓存当前身份。原身份比较 Work／Stage 预付保留；只在确实借用名称时
不消费原临时身份 String 的 Resident，默认返回 None 时保持原完整收费和 owning
`domain()` 调用。材料鲜读、权限、当前能力与 profile 复核均不因借用而省略。
见[领域身份预算回归](../src/reference_format/load_entry_reuse_domain_identity_tests.rs)及
[Blueprint 实际分配对照](../../editor/blueprint/src/project_adapter_domain_identity_tests.rs)。

完整保存后恢复及历史往返进一步区分预算预留与实际消费。canonical 正文的
Work／Stage 仍锁定原 `16 × bound + 65536` 临时工作上界；Resident 只需覆盖
本次新物化的输入与返回 Vec。已有不可变 OnceLock 输入仅被借用，不再重复收费；
输入尚未物化时预留 `bound + (2 × bound + 128)`，已物化时只预留返回容量
`2 × bound + 128`。物化输出仍必须在本次 `bound` 内，所有 schema／descriptor、
输入输出校验与 canonical 编码保持；新增输入与返回 Vec 按实际收费，原错误结算不变。
该判断只属于当前 Body，不能把相同 typed root 或字节视为另一 Body 的已物化信用。
这不是任意 native Adapter 的分配沙箱。

历史材料目录的普通 Vec 扩容仍先支付原 Work／Stage，并锁定原完整 Resident 峰值。
实际分配及容量守卫成功后，按整个新 buffer 的真实 capacity 和载体余量结算；
不扣旧 buffer、不继承 clone/import 的付款、不改变账本事实或验证信用。失败仍消费
完整预留，已发生费用不退回。对应回归检查先拒绝、累计扩容、失败和容量边界，见
[canonical 预算测试](../src/reference_resource_save_budget_tests.rs)和
[历史复用预算测试](../src/reference_format/history_ledger/reuse_tests.rs)。

Saved 的 acted proof 仅在同一已取得资格的 SavedImages resolver、原 Delta 与当前
Full 完整等价时，移动已经生成并付费的旧 canonical Vec 给随后一次比较使用。
目标的完整 Ref、record／Body／Adapter 身份与实际鲜读凭据均须一致；Saved content
真实读取后重新检查当前资格和 profile。普通路径、未 opt-in、相同 Ref 与 exact
缓存命中保留原算法；最后 RawBody 读取和独立 frozen 比较继续执行。
见[真实移交回归](../src/reference_format/load_saved_canonical_handoff_integration_tests.rs)。

空辅助内容验证使用独立、默认 false 的无分配合同，不借 SavedImages 资格少计费用。
Blueprint 的 begin hook 继承原 `Ok(None)`，没有辅助验证器或正文分配。Core 仍保留
`32 × document.len() + 65536` 的完整 Resident 峰值准入，原 Work／Stage、4096
辅助费用与环境准备费用也保持；同步 callback 得到与原路径相同的可用额度。
只有实际成功返回 None 且资格仍有效时，未使用的正文预留才不消费。错误、意外 Some
或资格变化均完整计费，Some 仍执行 finish 后拒绝。默认 Adapter 和非空辅助内容
继续执行原全部读取、hash、逐块与跨块验证。见[辅助验证预算](../src/reference_format/saved_anchor.rs)
及[六项边界回归](../src/reference_format/saved_anchor/auxiliary_budget_tests.rs)。

历史树恢复使用有界的迭代后序遍历，每个 undo／redo 根只分配一次由原预算预付的
walker Future；每条叶子的 retained／ordinary Future 内联在这个已付费容器中。
原叶子的 Work／Stage 和 32 KiB 类型门保持，新增的 33 帧显式栈独立预付实际容量。
只有确实不再分配的逐叶 Box 不再消费 Resident；Saved／Full 等子路径保留原容器。
节点仍按原左到右 DFS 鲜读与记账，两个根共享重复节点和 Entry 检查；原深度、AVL、
计数、费用与完整历史树校验顺序保持。见[有界历史遍历](../src/reference_format/load_history_walk.rs)
及[真实遍历回归](../src/reference_format/load_history_walk_tests.rs)。


## 既有会话读取与命令 API

以下接口的支持与授权取决于实际 Provider；不要从 packed 的 Session 能力推断 v3 已接入。

`query_projected_domain/query_saved_projected_domain` 是原查询来源上的显式字段投影；返回独立
`ProjectDomainProjectedView`，不伪装完整 SemanticSnapshot，不改变权威 Diff。先按完整关系
解析 scope，再投影与分页计费，cursor 绑定来源、权限/策略、投影参数和源 schema fingerprint。
默认零属性，保留完整身份/state、coverage 与源 `*.omitted` 标记；预算包含完整 Project DTO。
schema-only 只取已授权 Adapter schema，不构建完整快照。Desktop/Web 保留原租约/外改规则，
其它 Port 默认 Unsupported；Native/Web CLI 传输能力另由 Host 声明。接入与本轮验收见
[Agent 阶段记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-editor-cli-agent-progress.md)。

同步 `ProjectSessionQueryPort::authorize_saved_publication_asset_views` 为延迟发布交付提供
窄 Saved 验权：先核当前 project.view，资产存在性来自最后 Published Catalog，asset.view 来自
当前 Principal/policy，
同时核完整 Project/PR/recovery；已有未保存删除不使仍授权的 Saved 资源消失。Desktop/Web
转发同一 Core，默认 Unsupported；不读取 Storage/正文、不扩大原 CurrentAuthor 授权。
调用方仍须在交付前经 Saved snapshot 核 Head 与确切 inventory，不能拿此短授权替代来源
新鲜度或运行许可。Saved 策略预算包含去重资产与额外 project.view 的检查项，原 CurrentAuthor
asset-only API 保持不变。4 MiB 编码策略预算只属于新 Saved 分支；CurrentAuthor 不新增策略
序列化，也保持原策略检查计数/错误顺序。新接入当前状态见 [C5a 记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-editor-cli-c5a-evidence.md)。

`ProjectSessionQueryPort::current_project_revision` 只读取绑定 Session 的当前发布游标，Native/Web
不物化 Explorer、正文或目录。Native 锁竞争与 Web 借用竞争明确返回 Busy；Web 已观察到外部
generation 时拒绝陈旧来源。其它 Provider 保留完整 Explorer 的默认兼容实现，并校验其项目身份。
该查询不授予权限，也不替代物理 Head 新鲜度、作者游标或具体资产授权。

原 `ProjectCommand::UpdateProjectSettings.settings` 使用局部 whole-settings decoder：
只接 name/author/description/version/icon/raytracing_enabled/main 完整 map，main required nullable，拒
duplicate/unknown/missing/sequence。`raytracing_enabled` 是必填布尔命令字段，避免 whole-settings 替换时遗漏并意外关闭光追。
持久 ProjectSettings/Metadata/Manifest 在旧项目缺少该字段时默认 false；当前 Manifest 与 Catalog
均保持原格式版本。该值随原 ProjectSettingsChanged Diff、Undo/Redo 和 Settings 保存重开链发布。调用方须保原 SettingsView 的
manifest_hash/context/PR，经 prepare/Apply 接受作者事务，正式保存发布与接受分离；本阶段用
显式 Settings save 接入，
不能自动刷新 hash 或以缺 main 隐式清空入口。C5b 接入与定向证据见
[阶段记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-editor-cli-c5b-evidence.md)。

`ProjectSessionQueryPort::supports_local_paths` 只表示定位能力；默认false，Web／Remote不提供
本机目录。Desktop的`query_local_project_root(project, expected_revision)`核实project.view、
完整项目身份、精确PR、recovery与settled Head，返回绑定Session的真实根。该查询不读取main、
不物化作者正文、不保存或写历史；目标asset仍须单独授权asset.view。OS启动由应用窄Host负责，
不会把文件管理器依赖引入Project。接入见[资源定位](../../app/cell_editor/docs/project-browser-file-manager.md)。

可选的 [Project 读取布局准入端口](../src/read_admission.rs) 只转发调用方已有的
数值预算；opaque handle 按真实 Arc 所有权比较，既不授 Project 权限，也不自建账本。
Native 严格原始文件读取在 Vec 分配前准入 FD 长度与已知控制布局，并拒绝增长、截断
和非普通文件；Manifest 不新增 64 KiB 上限，Head 沿调用方原有限额。默认 None 保持
原读取入口。JSON／catalog／session 及平台私有堆仍没有由此获得完整预算资格。

ProjectStoreProvider的可选最近项目端口属于用户导航状态。Desktop在已有用户存储中保存
有界索引并用跨进程文件锁保护读改写；Web复用既有项目索引。作品版本与历史不受影响。
接入与预算见[最近项目导航](../../app/cell_editor/docs/open-recent-projects.md)。
领域创建操作可显式请求 Project 分配本次候选的局部身份 nonce；
`ProjectDomainActionContext` 提供真实项目与提交版本，客户端参数不能冒充该上下文。
既有 source-aware reducer 默认行为保持，细节见[命令执行与审阅后应用](architecture.md#命令执行与审阅后应用)。

所有 Editor / GUI / Agent / CLI 的作品修改遵守
[Input、Command 与作品权威契约](../../docs/architecture/editor-interaction-command-contract.md)。
ProjectWorkingCopy 是已接受修改的项目权威，不是交互中的临时 Draft；领域接入通过同一
ProjectDomainAdapter / Command 路径，不另建历史、保存器或作者 Revision。

会话内 typed 正文、可逆 delta、惰性字节物化及明确回退范围见
[会话内增量作者正文](session-incremental-authoring.md)。

领域可通过默认关闭的 no-op 准入与实际 working-state 证明，确认一个正式命令没有作者
效果。Project 先检查权限、身份、基线和来源，再要求正反 Diff 均为空及领域对当前正文的
严格无变化证明；空 Diff 本身不能使真实修改被忽略。证明只用于原准备计划，不是客户端
可提交的授权或作品字段；未选择该能力的 Adapter 保持原路径，不额外物化全文。

完整字节回退另有默认关闭的 `supports_byte_noop_action`。普通 reducer、文档和引用验证
完成后，Project 要求完整候选字节逐字节等于原正文、正反 Diff 为空、依赖图和领域不变，
并且来源关系完整验证，才形成同一内部 verified no-op。该路径不打开 typed body；UI
单字段/批量 setter 显式启用。任一证明不足则保留普通编辑路径；权限、精确身份、原基线
和原计划应用时的 CAS 检查不变，不从 CLI 的 getter 值或空语义 Diff 猜测无变化。

已验证无变化的内存命令返回 `AcceptedInSession`、空 changes 和相同 EditCursor，持久
命令返回 `Validated`，都不新增历史、发布、恢复帧或保存记录。原 command ID 回执、
异参拒绝以及审阅后应用的 Head/Session/权限/游标检查仍生效。具体领域的证明和测试
由所属 Adapter 提供，不能用 GUI 不发送请求替代 Agent/CLI 的相同行为。

自动保存使用 `save_all_session_edits_with_history(..., Preserve)`：发布正式版本，保留
作者 Undo/Redo 分支，不插入保存检查点。手动保存继续使用 `Checkpoint`，保留现有
UndoSave 语义。Desktop/Web 共用同一冻结发布协议；未知保存结果仍只允许原请求、
原作者游标和原历史策略进行恢复，不按命令标签判断保存策略。

`retry_immutable_session_read` 只重试一个原参数、原来源的不可变读取阶段，最多 9 次；
仅 Busy 退避，权限和版本冲突不重试，每次检查取消/预算。Native 与 Web 保持相同规则，
平台等待留在该窄工具中。不能用于 accept/apply/publish 写入，也不重读已成功的前置正文。
原 edit_receipts 为接受的 prepared import 额外关联 exact opaque preparation ticket，
`prepared_session_edit_outcome(ticket, expected_edit)` 只返回原完整
`ProjectSessionEditResult`；None 仍未知，不是 NotApplied。返回前核原 Principal、project.view
与所有受影响/引用目标资产的当前 view 权限。已消费 import 不能因磁盘 Head 未变而退休。
Core 在接受导入前以既有有界编码器检查完整 forward Diff ≤8 MiB−64 KiB，预算失败不安装
作者状态或消费 import；不截断或按磁盘结果重建成功 Diff。retained prepare 错误仅保留
清理未确定时的原 ImportRun，原 facade 与新入口共用同一正式准备主体，无第二账本。

## 多 Blob 导入

[有界资源导入暂存](import-staging.md)记录显式暂存、封存、取消、预算与保留根。
Session 与 Desktop/Web 正式端口提供分块暂存、候选图准备和一次性发布；领域 Adapter
负责规范正文与块布局，项目层统一分配身份、核对权限和依赖，并最后推进一次 Head。
Remote 在可信上传协议接通前明确返回 Unsupported。
`ProjectSessionQueryPort::read_resource_blob` 从活动会话按资产、确切版本和 role 读取不可变块，
先授权并验证版本归属、Head、预算、长度和摘要；只读会话可用，不创建工作副本。
`read_author_document` 在固定项目版本读取完整当前草稿或保存/初始正文，并分别返回作者 revision
与已保存 AssetRevisionId；Desktop/Web 均实现有界读取，Remote 暂时明确 Unsupported。

运行发布使用独立的只读保存合同：`saved_publication_snapshot(project, expected)` 从同一
Session 的最后 Published 根读取 Catalog、入口与确切 Revision 库存；存在 Accepted 作者
metadata 时复用 `published_state`，不会把未保存的 main、改名、移动、创建或删除混入发行闭包。
`read_saved_publication_blob` 与普通读取共用唯一预算/摘要/Head 实现，但从该保存根选择
资源与版本。资产权限始终按当前 Principal 和当前策略重新核验，旧保存策略不提供授权。
读取不改变作者状态、历史或保存游标，期间修订/Head/作者游标变化由发布调用方拒绝。
Desktop/Web 明确实现这两个端口；未实现的 provider 返回 Unsupported，禁止回退当前 Catalog。
作者预览与资源交换的当前 metadata 合同保持各自原有语义。

面向 CLI 等外部只读调用方，`query_saved_assets(ProjectAssetQuery)`、
`query_saved_domain(ProjectDomainQuery)` 与 `query_saved_entrypoint(ProjectEntrypointQuery)`
提供同一保存根的资产页、领域视图与入口 DTO，不外露 `SavedPublicationSnapshot` 内部 Catalog。
Desktop/Web 明确实现；其它 Provider 的默认行为为 Unsupported，不回退当前作者 Catalog。
保存根只决定读取内容，授权仍使用当前 Principal/策略；入口同时要求 project.view 与 asset.view。
已保存领域视图标记 `read_only=true, dirty=false`，正文、确切版本及依赖均从保存根读取。

资产分页沿原 `ProjectAssetQuery` 的 1..4096 条限制、2 MiB 结果与 100,000 条扫描预算；
cursor 绑定来源、访问模式、Principal、当前策略、筛选条件和 ProjectRevision，不能在 author/saved
间混用。可写 Session 另绑定 Session epoch；ReadOnly 绑定核验后的不可变 Head，可在同一根的
独立进程间继续分页，不因重新打开而产生随机 cursor 基线。
领域读取沿原语义分页与正文预算，Desktop/Web 保留 Head/Revision 复核。未保存的入口、
改名、移动、新建和删除不会混入 saved 结果；当前权限撤销仍可拒绝旧保存内容。
ReadOnly 打开期间和读取时核对实际加载的确切 Head 字节；即使 ProjectRevision 相同，
retained author root 或已加载权威映像变化也返回冲突，要求重新打开，不能把旧状态标为新来源。
CLI 只读接线及本轮验收状态见 [C3 记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-editor-cli-c3-evidence.md)。
`ProjectSessionQueryPort::query_assets(ProjectAssetQuery)` 是独立的授权资产枚举入口。
Desktop/Web 共用资源会话实现和其绑定 Principal，先检查 `asset.view` 再返回资产 ID、类型、
名称、相对路径和保存版本；不会返回隐藏条目计数、策略、目录骨架或完整 Catalog。
它不解码作者正文、不创建 WorkingCopy、不推进作者／项目版本或历史，只读会话也可查询。
`current_catalog` / `current_explorer_snapshot` / `current_browser_snapshot` 仍是可信宿主视图，
外部端点不能把它们当成此授权 API 的回退。Remote 尚未实现该枚举协议，明确返回 Unsupported。

`has_unsaved_author_changes` 从会话权威 WorkingCopy 查询是否仍有 dirty 作者修改，
不读取正文、不把 Undo 可用或 Explorer 状态当 dirty 证明。Desktop/Web 为窄同步查询；
不支持的 provider 返回 Unsupported，恢复调用方不得据此假定项目干净。

`ProjectStoreProvider::open_project_readonly_recovery` 是用户显式选择的独立只读恢复视图：
Desktop 使用同一正式 Project 打开、身份和权限校验，核对预期 ProjectId；
不替换 Registry 的 writer、不自动重载、不释放旧租约、不复制原会话 Undo 历史。
旧 writer 及未知命令见证由调用方保活，确定核实后才退休。普通 open 的同项目复用规则保持；
Web/Remote 默认 Unsupported。此能力只提供读取资格，不宣称自动完成存储发布恢复。

`recover_failed_publication_and_reset_history(expected_revision)` 是另一项显式恢复能力：
原 writable Session 确认存在 publication fault、基线未变且无 dirty 作者修改后，
沿既有 publication journal 恢复并完整读取已验证的 Head。成功才安装状态并清除原已保存
Undo/Redo；失败保留旧状态和恢复标记。Native 检查原租约健康，Web 保留在途写保护；
普通 reload 的保护条件不变，健康会话不能把此入口当任意清历史操作。

`prepared.outcome_ticket()` 返回可 Clone、不可序列化且绑定原 Session/具体准备/Principal 的票据。
`prepared_command_outcome(&ticket)` 从最多32条、64 KiB的实际Core回执查询 Applied / NotApplied / Unknown，
重新校验 `project.view`，不读取正文或完整Diff。发布不确定仅在用户显式writer恢复后，凭结构化commit ID、
完整原Head及已终结journal/真实安装Head确证；证据不足或过期继续Unknown，不自动重试。详见
[Prepared终态查询](prepared-outcomes.md)。Remote/default provider保守Unsupported。

`retire_import_if_not_published` 使用原 Session 的 opaque ImportRun、绑定 Principal、
完整原 Head 及 settled intent 证明未发布，再退休暂存 manifest，包含已消费但未发布的 seal。
它不凭路径缺失或仅相同 revision 推断结果，不删除任何发布字节，false/错误仍为未知。

`read_asset_metadata(project, asset, expected_revision)` 提供同 Principal 的点查：先验证
`asset.view` 再返回同一 `AuthorizedAssetEntry`，不要求资源拥有领域 Adapter。它保留原项目版本并
核验读取前后的权威 Head，可用于打开缓存视图前的授权预检；Host 在预检返回后的安全调度点仍须
复核项目／实例身份和原版本。查询为异步，不能以可信缓存 Catalog 或 Unsupported 错误冒充授权成功。

`read_asset_metadata_batch(project, assets, expected_revision)` 为精确资源集合提供同一
权限和权威发布检查：逐项校验并返回完整 metadata，不分页、不过滤拒绝项、不返回部分结果。
非空且无重复的组最多 4096 项，保留元数据预算 32 MiB，单项仍遵守原 2 MiB 预算。
Native/Web 共用一次权威 Catalog/Session 读取与验证，结束时复用 publication settled 门并
复读原始 Head 镜像；依赖既有 CAS 对象不可变合同，不把缓存授权当成 Head 验证。
Web 仍检查外部 generation。提供者未实现时明确 Unsupported，不回退到可信 Catalog。

`authorize_asset_views(project, assets, expected_revision)` 是运行前的同步授权检查：Native/Web
使用会话绑定的 Principal，从当前 ResourceState 校验整个非空资源组（最多 4096 条）与
确切 Project Revision，再逐资产校验 `asset.view`。未知／已退休资产、权限撤销、版本冲突
和 Busy 明确失败；只读会话可用。查询不读字节、不创建草稿、不发布 Head，也不替代 provider
独立的外部 Head／generation 观察。Remote 未实现同步可信协议时明确 Unsupported。

`query_entrypoint(ProjectEntrypointQuery { project, expected_revision, role })` 从当前
ResourceState 读取一个入口，返回确切项目版本、`policy_generation`、授权 metadata 与
已注册类型政策；不读取打开时缓存的 Manifest。查询先校验 `project.view`，非空目标再
校验 `asset.view`，跨目标错误保持 code 并隐藏未知资产身份。Desktop/Web 共用该端口；
Remote 未实现时明确 Unsupported。本机可写 Host 的既有权限 bootstrap 补充
`project.view`，Deny 优先；仅只读打开的旧项目若尚未具备该权限，查询明确拒绝。

组合层通过 `register_entrypoint_policy(ProjectEntrypointPolicy { role, allowed_kinds })`
声明不可变入口政策。相同声明幂等；改变只推进本机会话 epoch/policy_generation，
使旧 prepared 失效，不推进作品 revision/dirty/history。`main` 非空设置必须有政策；
清空允许。类型校验统一覆盖准备、发布与历史候选，不允许通过 Undo/Restore 绕过。

查询协议版本为 `ASSET_QUERY_SCHEMA_VERSION`（1），默认页长 256，范围 1–4096；
按 AssetId 稳定排序，可按最多 64 个 AssetKind 过滤。单响应最多 2 MiB，cursor 最多 1024 bytes，
一次最多扫描 100,000 资产并限制估计策略匹配工作量；超预算明确拒绝，不返回截断权威结果。
分页仅包含可见条目和 next_cursor，没有隐藏资源总数。cursor 绑定项目、Principal、真实项目版本、
会话实例／状态 epoch、策略、访问模式及过滤条件／页长；变化后返回 RevisionConflict。
可传 expected_revision 固定首屏基线；cursor 只是观察位置，不是授权凭证。

`ProjectPreparedCommand::authorization_requirements()` 向可信 Host 只读提供本地冻结计划的完整
权限需求，包括关联资源读取；`affected_assets()` 提供影响资产。Host 可据此核对更窄的代理
write grant，Session 应用时仍重新授权。Remote 协议尚未提供完整 requirements，返回 Unsupported，
不能用空列表冒充没有权限需求。此能力不实现 Principal 降权或资产子集读取隔离；首版本机代理
使用同用户在该项目已有的读取权限，任何额外能力限制由可信 Host 管理。

不支持 prepare 的 Undo/Redo 等命令可通过
`execute_command_at_revision(command, label, expected_revision)` 复用原执行内核。
Desktop/Web 按调用者冻结的版本构造请求，陈旧版本返回 Conflict，不自动换成派发时版本；
Remote 暂不提供该直接命令合同并返回 Unsupported。历史命令的跨资源影响不能由空 prepared
requirements 推断；受限代理首期须持完整项目 write grant 才能调用项目历史。

## 根读取与接受回执

`ProjectDocumentBytes::root_identity` 是 Project 创建的 opaque 身份，共享克隆保持同一身份，
正文替换与 Undo/Redo 产生新身份。`ProjectDomainWorkingState::component(schema)` 只借用不可变
域组件，不编码正文；outer UI root 可组合原 embedded Blueprint。`materialize(max_bytes)` 是
显式完整物化边界，先核保守字节上界。`DocumentMaterializeRequest` 记录包括已缓存 bytes 在内
的每次完整读取请求，`DocumentMaterialize` 单独记录真实编码；缓存命中不能伪装热路径无全读。

`session_author_root_lease` 按确切 Project/Asset/PublishedRevision/EditCursor 创建 opaque lease，
强持原 root、绑定实际 Principal 和弱 Session 生命周期。`read_component(port, schema)` 每次
通过原 Port 复核当前 project.view/asset.view；旧 root 可在同一有效 Session 下自洽观察，不能
作为写凭据。恢复安装、discard 或关闭重开退休旧生命周期。Arc 仅保护进程内数据，不提供磁盘
chunk 保留或 P4 GC 承诺。

`accept_session_edit_receipt` / `apply_prepared_session_edit_receipt` 沿原唯一接受实现返回结果。
已接受回执的 inline 上限为 16 KiB；超限返回精确 `ProjectChangeSetRef`，包括原 CID、Project、
from/to、PR、完整结果摘要与长度、根元数据摘要和覆盖数。根元数据在原接受点冻结，不能由迟到
查询的当前 root 替代。结果最多保留 256 条；其额外正文强引用另以 64 MiB 保守逻辑上界
计费（共享子根可能重复计费），超限只释放最旧结果的正文引用。精确旧 root 不再驻留时明确
返回 Conflict，完整结果元数据与 Diff 页仍可读取；该限额不包含外部已发 lease 或作者历史。`session_edit_change_page` 返回完整 Change 与根元数据覆盖；单项过大或
包含诊断时可用 `session_edit_result_byte_page` 有预算分段取得完整原结果，并通过
`with_complete_result_bytes` 核摘要后解码。引用过期、错 Principal/身份或撤权明确失败，不能
返回空 Diff。分页复用 prepared outcome 的完整受影响/引用资产验权，不只检查当前工作副本。
接受状态应先消费，再独立投影；读取失败保留“已接受，视图待恢复”，不能重发作者命令。

`ProjectChangeSet` 的不可变 payload 通过 Arc 共享，冻结恢复 seed 仅枚举 O(H) 条目句柄，
不深克隆 operations、Diff 或作者正文。单条显式修改使用 copy-on-write；恢复编码及现行保存
仍可能遍历完整历史，P1 不宣称 P3 的持久 HistoryRoot/WAL 成本已解决。

## 未接线专项：受限作者与 Saved 读作业

[P4-A0-1 Full作者读作业](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/p4-full-author-read-job.md)在原QueryPort和
opaque author lease上提供累计额度、逐次授权与取消检查；当前只支持已有working copy的
ConfirmedAuthor，未接生产消费者，Saved/页/GC保护留后片。[P4–P6进展](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/large-document-p4-p6-progress.md)
分别记录接口、只读保留准备和证据账本的验收，不据此开放正常项目容量或真实删除。

[精确Saved读作业A0-2](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/p4-exact-saved-read-job.md)固定历史AssetRevision
与内容锚点，原Session权限/生命周期/严格PR和含cache的source检查，以及同一Budget/IO
累计收费均经限定Native/真实IDB验收。它不自动选择Selected/Published，不提供GC pin，
当前只支持已登记Blueprint Fullprofile且未接生产消费者；旧API补验及基线阻塞见交付记录。
