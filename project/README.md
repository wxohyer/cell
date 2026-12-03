# cell_project

## 文档分区存储的实施进度

阶段二的 `document_storage` 提供不可变段、按文档 ID 点查的目录页和局部替换。当前作者与精确 Saved 分别选根。在单写者保护下先写冻结段，再原子发布 HEAD；一个检查点后的日志尾最多 64 帧。已提交尾部断链拒绝恢复。定向测试覆盖桌面存储重新挂载、同一发布计划的结果确认、旁支缺失和局部修改保留旧根。

文档格式由 ProjectLifecycleCommands 创建，ProjectStoreProvider 按明确的格式入口打开。打开会话从同一 HEAD 验证检查点和有界日志尾，按项目权限取得元数据。打开文档时再点查资产、精确 Saved 及必要权限，领域 Adapter 解释该文档自己的页组。准备与应用命令绑定会话、项目代、文档修订和目标权限。桌面、Web 和本地 CLI 默认使用新版文档会话。Web 通过浏览器写锁和 IndexedDB 接入共享会话，也可从磁盘导入完整的 v2 工程。门槛与实测分别见[实施计划](../docs/architecture/document-scoped-project-storage.md)和[首编验收](../docs/evidence/document-storage-baseline/README.md)。

显式空目录由 `CreateFolder` 更新项目元数据，`RenameEntry` 可重命名没有资源的显式目录及其子目录。资源路径隐含的目录由目录投影派生。
项目使用现有的 Author 与 Saved 元数据选择，保存项目时发布空目录。没有该扩展的工程仍按原有资源路径读取。

离线 v2 → v3 升级（`DesktopProjectStoreProvider::upgrade_v2_document_project`）仅由桌面 Provider 执行。
原始资源转换的输入、输出与升级报告只是数据类型，可由跨平台调用者引用；在 Web 上导出这些类型不提供离线升级入口，也不改变浏览器的打开和导入路径。

每个打开的编辑文档在会话内共享至多 100 项 Undo/Redo。追加视图取得独立句柄；
最后一个视图关闭后释放该历史。Undo/Redo 使用已验证的页组与正反语义 Diff 创建
新的作者事务。SaveAll 原子选择所有脏文档的精确版本，保留各文档历史。进程重开后
作者和 Saved 各自恢复，历史从空列表开始。

对于仅含 `content` 的导入资源，注册了分页编辑能力的领域可以按原资源 ID 打开。
打开时在内存中建立页组，首次有效编辑把转换后的前后页组纳入同一事务，支持撤销。
在首次编辑和首次发布前，项目使用有界目录读取及领域声明的依赖检查原导入版本。
如果其他资源固定引用该版本，操作返回冲突并指出引用方。

Native 文档会话在支持挂载锁的本地文件系统上固定读代。成功保存与释放最后视图
可调度后台段回收。显式调用 `maintain_document_storage` 可取得盘点数量、删除
逻辑字节和读者延期状态。收集器按作者、Saved、检查点和日志尾、未确认结果及
活动历史标记不可变段，复用已验证的目录子树和索引。完整段退役后轮换读代，
待旧读者释放才删除。新代的只读会话仍可打开项目。目录清单与根校验有独立预算，
来源不一致或持久发布待确认时停止删除。每批最多处理 16 段，文件系统删除期间前台可以继续
编辑和发布。重试同一未提交段时等待该段的在途删除。

干净且没有编辑视图或 Saved 预览的会话可进一步压实。当前 Saved 文档目录跨至少 16 个段时，
后台按记录校验复制领域页，按原身份和顺序重建目录、页索引和检查点，并原子切换 HEAD。
这次发布保留作者、Saved、资产版本和结果水位。单次压实的输入限 32 MiB、输出段限 8 MiB；
超限仍可回收完整的死段。回执包含新致密段的写入字节；实际释放的文件系统分配量另行测量。


原生 Provider 支持通过 `create_empty_document_project` 创建空工程，再通过项目作用域的
`CreateAsset`、`SetEntrypoint` 和 `SaveAll` 修改。新文档来自已注册领域的有界工厂，
标准 Diff 返回新资产身份。项目入口和文档目录可按 Author 或精确 Saved 查询，目录按
资产 ID 分页并检查每个资产的查看权限。创建时在现有目录预算内检查路径唯一性，
发布只复制受影响的目录索引路径。

已接受的创建与入口修改立即保留在作者态，`flush_document_recovery` 完成后即使未保存也可恢复。
项目级 `SaveAll` 可从空工程或没有打开文档的工程执行，选中当时的完整目录和入口。
这三项项目命令可通过 `prepare_project_command` 审阅其 Diff、影响资产与权限，
通过 `apply_prepared_project_command` 提交。计划绑定原会话、作者修订和物理 HEAD，
关闭编辑视图后仍可使用，只要这三项绑定仍有效。

文档格式 2 在同一 HEAD 提交中选择命令效果和原回执索引。原票据绑定项目、命令、
原项目和文档修订、身份及规范请求摘要。未确认回执最多保留 128 个顺序位置、2 MiB
单份结果与 32 MiB 结果总量。回读验证原票据、当前权限及完整结果。显式确认验证所见完整
回执的摘要，退役详情并推进连续水位。已确认详情的退役只推进物理 HEAD，保留原作者和
Saved 修订。整理保护所有未确认的结果页。已过水位的原请求明确过期，原待发布计划保留
到可靠同步。请求方可在命令返回后使用 `ticket.confirmation(&result)` 加
`acknowledge_command_result`，或传完整结果调用 `acknowledge_observed_command_result`。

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

以下为文档分区格式上线前的封存基线。该阶段的可编辑工程 Bootstrap 为 `cell-packed-project/1`，HEAD 使用同一标识及 `packed_v1` 读取协议。control 文件使用规范 JSON，typed CAS 独立使用有界二进制信封。阶段及验收见[格式基线](../docs/architecture/format-baseline.md)和[实施计划](../docs/development/packed-project-format-plan.md)。
下方日期、提交和
Reference v4 等表述属于各阶段收据，不表示重置后的版本或新的通过结论。

作者状态、编辑回执、持久队列、保存、关闭与恢复必须遵守
[项目内存权威、异步持久化与可靠恢复契约](../docs/architecture/project-memory-persistence-contract.md)
和[存储与具体类型解耦契约](../docs/architecture/storage-type-independence-contract.md)。
Session拥有唯一已接受作者状态；后台写冻结版本，完成只推进对应持久范围，不覆盖
更新的作者状态。以下阶段记录保留实际范围，不代表新契约已全部验收。

不可变对象写入确认已按[核心持久化记录](../docs/development/storage-core-persistence-progress.md)
完成限定收口：新CAS等待原子写入成功，已有CAS保留完整校验，去掉外层重复正文读取；
source/intent/final HEAD及Unknown读取不变。两遍字节预算是保守上界，不是物理I/O统计。

冷开性能提交 `8790c6a` 在已通过完整生命周期的 `5f48b02` 基线上消除两类实际重复工作。
CAS `read_raw` 接入 Storage 的 `read_if_length_matches_async`，透明 Host 转发到后端；
默认实现保持 metadata → read，Core 继续核对新读正文的真实长度和 hash，原 ObjectRef、
访问／字节／Work／Stage 预付与错误诊断保持。同步历史 transition 使用
`borrowed_ledger_plan` 按原顺序取事实，避免整份计划 Vec 克隆；普通 define 和 stepper
只构造最终使用的 Fact Arc，保留原 full／shallow／baseline 计数与全部预算预收。
可续接作业仍持有 owning 计划，存储和作品规则不按具体节点或后端分叉。
该提交保留原 180 项定向门，额外独立执行 48 项 Native 回归及 3 项真实 Chrome 条件读取
回归，已在[同提交 CI](https://github.com/wxohyer/cell/actions/runs/41825254361)通过；
实际性能由同一完整输入的两二进制对照证明，见
[冷恢复性能审查](../docs/development/blueprint-cold-open-performance.md)。

后续代码整理把单个 StateRoot 的完整验证放在
[load_state.rs](src/reference_format/load_state.rs)，由原 load 模块私有引用，保持原受控
Future 和校验入口。临时 canonical 正文、已回放 WAL 帧及完成用途的验证缓存在最后
使用处释放，作者／Saved／历史持有的不可变根继续存活；释放不归还已消费预算。
账本的共同校验和计数更新归入私有同步方法，普通同步调用借用事实计划，可续接作业
仍拥有计划。具体边界和本轮独立验收见
[代码整理与内存优化](../docs/development/blueprint-cold-open-refactor.md)。

既有owner的正文与精确依赖现可经Adapter显式结构动作，一次进入原ResourceTopology
事务，普通typed动作仍走原Domain增量。[领域资源事务设计](../docs/architecture/domain-resource-transactions-design.md)
说明四个hook、预算、来源和双向权限；[中立Native/Web验收](../docs/evidence/domain-resource-transactions-2026-11-01/README.md)
覆盖原子接受、Undo/Redo、Saved/作者分离、Unknown与新PID。当前Reference v4不改字段，
未登记的业务动作不自动开放。

长历史恢复进一步区分转换峰值与返回根的新增留存，并消除私有账本、历史载体、终态回执及
精确索引比较的重复分配。Ready 顶层冷开可按显式不可变规则 epoch 承接同作业的精确旧材料，
最终对包含冻结 N-only 原因的完整义务并集鲜读，再核 HEAD、当前规则与权限后返回会话。
默认、Intent 和不合格路径继续使用原完整验证，Cold／Hot 原额度保持。
实现边界、验证时点与最终收据见
[长历史冷恢复的驻留计费与 Ready 验证复用](../docs/development/blueprint-cold-open-resident-accounting.md)。

## 当前普通多资源创建边界

Reference 的普通资源生命周期已将创建、复制、路径、目录、选择保存、SaveAll、
历史账本、witness 与冷恢复统一到同一个有界 owner 合同：活动作者、逻辑 Saved 和
物理 Saved 每层最多 16 项；两个完整层的稀疏差异／image 并集最多 32 项；已知
活动与退役身份总计仍最多 2048。16 与现有 canonical Index 单 leaf 容量一致，
不是无限普通项目或多层 owner proof 已完成。原作业总访问、字节、工作与驻留预算保持，
跨资源依赖和导入按已注册Adapter/profile开放。当前Reference v4通用ImportResourceGraph
已接入精确来源、多个blob角色、强依赖与Saved/历史/冷恢复闭包，并以真实外部SDK完成
限定Native验收，见[导入设计](../docs/architecture/reference-resource-import-design.md)和
[G1证据](../docs/evidence/blueprint-storage-g1-2026-11-01/README.md)；未登记profile的其它
领域不因此变为支持，不增加旧项目格式兼容。

新多 owner 资源元数据作业在捕获时，从同一原 Cold 总池的历史余量中一次切分
访问额度：按有界 active（含原请求可新增／恢复的目标上界）与 Saved 行数，最多
4352 visits；不增加原总量，不改变字节轴，不在失败或续接时重置。旧不超过两
owner 的有效路径分配不变，领域 ApplySemanticAction 仍使用原 Hot slice。完整
单 leaf owner membership 批量生产复用同一根，输出 wire 与逐项证明相同，消费方
仍全量校验实际 leaf、key/value 和每个 owning 端点。

大集合历史的驻留计费保持原总额度，完整输入编码和原 JSON×16 工作预留不变。
真正的完整 Catalog 克隆通过闭合原生字段树计算容器、字符串和节点上界：固定工具链
Rust 1.99 的 BTree 节点布局／占用约束、Vec 实际 len、全部版本、权限和业务堆字段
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
[冷恢复 Delta 复用](src/reference_format/load_transition_reuse.rs)。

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
[冷恢复原因复用](src/reference_format/load_entry_reuse.rs)。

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
[Image record 所有权](src/reference_format/load_image_record.rs)。

Saved 内容仍执行原 revision／auxiliary／codec／当前 profile 绑定并鲜读 RawBody。
只有当前 Full 的完整正文 Ref 相同、已有不可变 baseline 已物化，且预付比较后实际
字节完全相等时，才共享该 baseline 的 Arc，避免把新读出的 Vec 再保存为第二份正文。
读取缓冲的 I/O、Work、Stage 和新 metadata 继续收费；少收的 Resident 只对应未发生
的第二份 owning baseline。资格或比较失败明确拒绝，不能少付预算后退到留存新正文。
实现见 [Saved baseline 复用](src/reference_format/load_saved_baseline.rs)。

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
[Image 库存测试](src/reference_format/load_image_inventory_tests.rs)、
[Saved baseline 测试](src/reference_format/load_saved_baseline_tests.rs)及
[冷 future 门](src/reference_format/load_future_budget_tests.rs)。

当前领域身份比较允许 Adapter 返回与其当前 `domain()` 相同的只读借用名称；
该窄接口默认关闭，并要求返回过程无分配。Core 每次仍重新查询持久化 descriptor
和当前名称，逐字段比较 domain、canonical codec/version、working schema 与 delta
version，不缓存当前身份。原身份比较 Work／Stage 预付保留；只在确实借用名称时
不消费原临时身份 String 的 Resident，默认返回 None 时保持原完整收费和 owning
`domain()` 调用。材料鲜读、权限、当前能力与 profile 复核均不因借用而省略。
见[领域身份预算回归](src/reference_format/load_entry_reuse_domain_identity_tests.rs)及
[Blueprint 实际分配对照](../editor/blueprint/src/project_adapter_domain_identity_tests.rs)。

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
[canonical 预算测试](src/reference_resource_save_budget_tests.rs)和
[历史复用预算测试](src/reference_format/history_ledger/reuse_tests.rs)。

Saved 的 acted proof 仅在同一已取得资格的 SavedImages resolver、原 Delta 与当前
Full 完整等价时，移动已经生成并付费的旧 canonical Vec 给随后一次比较使用。
目标的完整 Ref、record／Body／Adapter 身份与实际鲜读凭据均须一致；Saved content
真实读取后重新检查当前资格和 profile。普通路径、未 opt-in、相同 Ref 与 exact
缓存命中保留原算法；最后 RawBody 读取和独立 frozen 比较继续执行。
见[真实移交回归](src/reference_format/load_saved_canonical_handoff_integration_tests.rs)。

空辅助内容验证使用独立、默认 false 的无分配合同，不借 SavedImages 资格少计费用。
Blueprint 的 begin hook 继承原 `Ok(None)`，没有辅助验证器或正文分配。Core 仍保留
`32 × document.len() + 65536` 的完整 Resident 峰值准入，原 Work／Stage、4096
辅助费用与环境准备费用也保持；同步 callback 得到与原路径相同的可用额度。
只有实际成功返回 None 且资格仍有效时，未使用的正文预留才不消费。错误、意外 Some
或资格变化均完整计费，Some 仍执行 finish 后拒绝。默认 Adapter 和非空辅助内容
继续执行原全部读取、hash、逐块与跨块验证。见[辅助验证预算](src/reference_format/saved_anchor.rs)
及[六项边界回归](src/reference_format/saved_anchor/auxiliary_budget_tests.rs)。

历史树恢复使用有界的迭代后序遍历，每个 undo／redo 根只分配一次由原预算预付的
walker Future；每条叶子的 retained／ordinary Future 内联在这个已付费容器中。
原叶子的 Work／Stage 和 32 KiB 类型门保持，新增的 33 帧显式栈独立预付实际容量。
只有确实不再分配的逐叶 Box 不再消费 Resident；Saved／Full 等子路径保留原容器。
节点仍按原左到右 DFS 鲜读与记账，两个根共享重复节点和 Entry 检查；原深度、AVL、
计数、费用与完整历史树校验顺序保持。见[有界历史遍历](src/reference_format/load_history_walk.rs)
及[真实遍历回归](src/reference_format/load_history_walk_tests.rs)。

[冷开收敛 workflow](../.github/workflows/cold-open-convergence.yml)当前配置的定向回归
列表下限为 180 项：SemanticName 3、Blueprint 42、Core 135。Core 包含四个独立的
Folders／AssetPaths／Settings 缺失与篡改冷开、非空 Archive 联合历史回放用例；每项
先确认列表至少命中一项，再实际执行。另将真实 SavedAbsent typed 编辑的原 source
证明、冷开与 SavedPresent tag 伪造拒绝放在同一现有测试中，独立要求至少命中一项。
canonical 预算 5 项与历史复用模块 34 项也必须实际执行，其中保留原 27 项账本测试。
有界费用诊断模块的 4 项回归另核默认关闭、精确 env 开关、费用不变与计数表上限。
Saved canonical 输出移交的 3 项真实项目回归另核编码次数、原读取序列、读取期间
资格撤销及最后 RawBody 读取故障；独立 frozen 比较继续执行。
空辅助内容验证的 6 项预算回归另核显式无分配合同、默认与非空回退、环境准备费用、
逐轴拒绝、错误及意外返回验证器时的完整计费与 finish。
有界历史遍历的 4 项回归另核实际 Native 容器、显式栈与叶子预算、真实 CAS 的遍历
顺序和完整结构拒绝，不替换上述任何既有测试。
当前领域名称的 3 项 Core 回归核借用身份和全部 codec 字段的逐次复核、默认 owning
回退及逐轴预算拒绝；Blueprint 的 2 项回归使用已有真实 allocator observer，核对
借用返回与 owning 返回的身份一致、借用无分配和旧 owning String 的实际分配对照。
这里记录门禁范围，同提交 CI 收据才证明通过。

正式 Native S0 还验证四个独立冷进程：原未保存作者恢复与续编保存、重开后逐步
Undo、在非空 Redo 栈与独立 Saved 下再次重开并逐步 Redo、最终保存后的重开。
12 个原配方动作加续编共 13 步，各步使用操作发生时独立冻结的完整正文与原作者
revision 作 oracle；cursor 每次历史命令前进一步。真实 Chrome 后端测试另列，
不把 wasm 编译或小图 Provider 重连等同 Native 800 节点或 GUI 运行证据。
同提交首次 100／600／800 完整门通过后，workflow 还独立重建 600／800 项目并重复
四阶段，保留原命令、预算、配方和子进程超时，以验证已出现过的索引形状差异风险。
具体判据见[冷恢复生命周期验收](../docs/development/blueprint-cold-lifecycle-verification.md)。

各类资源创建仍经唯一 `CreateAsset` 和已注册 Domain Adapter 的确定性小工厂、
canonical codec、typed working root。`query_effective_capabilities` 可由 Host 在
`create_kinds` 中请求最多 16 种类型，返回去重后的 `asset_creation` 明细：分别表示
该 kind 的 producer 声明、当前授权和可用状态。Custom kind 名最多 128 UTF-8 字节，
拒空和控制字符。查询不运行工厂、不读取正文或分配作品 ID；最终 prepare 仍复核
目标目录、实际工厂、typed state 和预算。旧未请求类型的序列化字段保持省略，
不能把聚合 `create_asset` 能力当作所有 kind 都可创建。

`ProjectPreparedCommand::is_verified_domain_noop()` 仅观察已授权本地准备的正式
领域 no-op 标志，远程缺同等事实返回 None；不能仅凭空 preview Diff 推断无变化，
也不能拿该观察跳过原 apply 的来源和授权复核。

本节描述当前源码合同；具体类型的创建、基础编辑和 Native/Web 验收须由各领域与
应用的本轮结果单列，不能用通用 Core fixture 代替。

当前P3-R2b已独立提交`4d0d85e5`，完成实际声明/角色闭包计费、latest Save proof及
原预算内冷恢复，见[当前阶段记录](../docs/development/large-document-p2-p3-progress.md)。
R3-A1已收口原失败完成回执与owning lane隔离，实际Native/Blueprint/Chrome分层门见
[R3-A1合同](docs/reference-wal-reservations.md#r3-a1原完成回执的收敛与归属)；
R3-A2已闭租约/外来Head/原query预算故障边界，分层合同见
[R3-A2](docs/reference-wal-reservations.md#r3-a2原unknown租约与查询额度)。
R3-B 已接入正式 `RecoverCreation` Command、Native/Web Provider 与共享 Host/CLI 消费者，
沿原 plan 续接，不重发 Create 或模板；位置、预算、租约与交接合同见
[R3-B](docs/reference-wal-reservations.md#r3-b创建的原-plan-恢复)及
[ADR-0037](../docs/adr/0037-original-creation-recovery.md)。实际验收按阶段记录分层登记，
R3-C已接入原结果事实/详情分层、明确过期状态和有界Host回执防重，合同见
[R3-C](docs/reference-wal-reservations.md#r3-c原结果事实与可退休详情)及
[ADR-0038](../docs/adr/0038-command-result-facts-and-details.md)。本轮按CLI/无界面核心流程、
Native真实文件与真实浏览器IDB验证收口；界面接线保留，GUI/属性/渲染验收另开阶段。
R3-C核心范围的Native/真实Chrome、实际CLI关闭冷开与失败恢复已通过，最终交付见阶段
记录；R3-D接续真实进程中断、OS租约接管及真实IDB故障恢复，合同见
[R3-D](docs/reference-wal-reservations.md#r3-d真实进程租约与idb故障边界)，本轮三轴实际门及
受影响回归已通过，最终交付见阶段记录。本片仍仅CLI/无界面核心，GUI接入与验收后置；
正常项目能力现按[P3-R4矩阵](../docs/development/large-document-p3-r4-capability-matrix.md)
分片推进，首片R4A设置事务/有效能力的CLI/无界面核心门已通过，合同见
[ADR-0039](../docs/adr/0039-reference-project-settings-and-effective-capabilities.md)；尚未
代表普通目录/资产/三域全部可用。R4B1目录三层根与正式CreateFolder的CLI/无界面核心门已通过，
边界见[ADR-0040](../docs/adr/0040-reference-project-folders-and-creation.md)，
分层测试、实际运行与source继承见阶段记录；R4B2纯空子树改名/移动与seed-only默认策略的核心门已通过，见
[ADR-0041](../docs/adr/0041-empty-folder-subtree-rename-and-move.md)。R4B3接入纯空子树删除/恢复与
目录bundle删除记录，CLI/无界面核心门已通过，合同见[ADR-0042](../docs/adr/0042-folder-trash-bundle-and-restore.md)，
分层验收状态以阶段记录为准。R4C已按当前源码重新核对资产生命周期矩阵；首片R4C1
已有合法owner的Asset改名/移动、三来源路径选择及保存冷恢复的CLI/无界面核心门已通过，合同见
[ADR-0043](../docs/adr/0043-reference-asset-paths-and-saved-selection.md)，分层实际验收与复用见阶段记录。
缺少本片原来源proof的旧effect明确拒绝，不猜测补齐历史；普通创建、资产删除/恢复和
复制后续分片，normal_project_ready保持false。C2–C5现按用户要求联合开发、统一验收，设计见
[ADR-0044](../docs/adr/0044-resource-lifecycle-and-sparse-saved.md)。共同能力包含含资产目录
路径、普通Blueprint创建、一般Archive删除/恢复及正式复制；稀疏Saved和原身份恢复由
同一Core负责。本批Core、Native真实文件、真实IndexedDB、Host及实际CLI原项目
恢复/冷开/正常关闭均已通过，证据与独立提交见阶段记录，不能据此开放完整正常项目能力。以下旧片段保留其当时
边界，不代替当前状态。2026-10-27用户已将UI属性面板按行更新移出本次，后续统一规划
界面刷新；Preview优化继续暂停。

P3-R1a 的[受限引用项目与WAL预留](docs/reference-wal-reservations.md)接入正式
ProjectSession路径：接受前完整typed-ref及驻留预留，原worker精确WAL记账，原ordinal
前缀ACK、固定目标public flush和coverage checkpoint。限定Blueprint scalar-pair的
Native/真实Chrome功能链、实际GUI与新进程冷开已验；normal-project、
R2 canonical/Saved anchor及UI行优化仍待后续。下列较早codec/内存阶段说明保留其当时
边界，不能替代本片证据。新策略以[ADR-0036](../docs/adr/0036-canonical-author-documents-and-staged-persistence.md)为准。

R1b-1 来源双guard、A1 Index上界与A2普通事件承诺之后，R1b-B候选已将四Index及
StateRoot/WalFrame组装接入原worker，保fixed-prefix、原CID/Entry与Save N/tail M。
[派生投影合同](docs/reference-wal-reservations.md#r1b-b事实接受与派生投影)和
[实际验证记录](../docs/development/large-document-p2-p3-progress.md)分别绑定双端测试、
1000完整链、同包实际GUI/进程冷开及保留限制。完整P3、History热路径后续、canonical、normal-project
及UI行级仍有阶段边界；类型/容量政策不扩称完整Session或实际RSS。

R1c接续普通作者History热路径：原语义/Entry/IDs只准备一次，精确History投影、ledger与
必要trim经owned任务在接受前完成；Host归还锁后推进，完成后重验原来源，终态只编码一次。
[History续接合同](docs/reference-wal-reservations.md#r1c接受前的可续接历史准入)与
[当前验收进展](../docs/development/large-document-p2-p3-progress.md)分别说明预算、缓存证明和
已验/待验门。R1c功能链、双端实际GUI与新进程冷开已通过，阶段提交前完成最终身份核对；
canonical/Saved、后续保存恢复与正常项目能力仍按原计划推进，Preview暂停。

R2a已验正式创建/冻结N保存的canonical实际content、不可变revision内容锚点及同候选
logical/physical Saved、历史与proof读取闭合，见[R2a合同](docs/reference-wal-reservations.md#r2a规范内容与不可变版本锚点)。
Native/Web三路actual content、Preparing N/tail M、两自然CP/1000身份与冷恢复及实际GUI
通过；当前canonical Full合法范围不扩nonFull，actual new_objects union/R2b、正常项目、
UI刷新实施已移出本次，完整P3仍未完成。R2a当时留下的实际声明项现由R2b完成，
实际运行与原异常路线分别记录，Preview继续暂停。

大文档 P0 增加默认关闭、有界的作者链路诊断；开启、导出及计时边界见[实施与观测记录](../docs/development/large-document-authoring-progress.md)。诊断不改变当前格式、容量或保存语义。

P1 当时增加 owning root 的 opaque 身份、受当前权限约束的进程内只读 lease 与小接受回执。
旧格式迁移、升级门和完整正文兼容路径已从当前实现移除；其原实施和验收仅保留在
[历史阶段记录](../docs/development/large-document-authoring-progress.md)，不再作为当前调用入口。

P3.0a 的 [历史对象与单帧 WAL codec](docs/history-objects-codec.md) 提供严格、受预算的
纯对象合同和 exact-byte 身份校验。该模块尚未接入生产历史／保存／恢复，也未开放新的
history/WAL capability；codec 测试不代表项目已具备 P3 运行支持。

P3.0b-1a 的[历史 payload codec](docs/history-payloads-codec.md)增加独立的 entry origin、
binary sequence node/root 与双向授权需求载荷，以及受共享预算约束的冷路径结构校验。
该纯包仍未接入生产 Session／WAL／迁移；结构校验不代表完整 effect 闭包、当前授权或作者根准入。

P3.1a 的[共享内存历史根](docs/shared-history-roots.md)接入首 epoch、review
和 save-tail 的 O(1) 根捕获，保留显式的旧 seed 编码与 Preserve rebase 成本。App 对已接受
Reference 结果继续分页消费元数据，视图退休不丢同 Session 的必要状态；当前项目 capability
和正式恢复 wire 不因此变化，实际运行门按阶段记录单列。

P3.2a 曾实现未接线的 `project/src/history_sequence_wal.rs`（历史基线 `cce021c8`，当前已随文档存储 v3 收口删除）。

[恢复记录对象传输](docs/recovery-record-object-transport.md)已通过独立源审和真实 Native
文件／Chrome IDB 同组十项验证，完成 publication CAS 写入／去重／限额读回；它只保留
现有 recovery 投影与正文精确字节，不自动安装作者状态，也未接生产 WAL。

[历史条目生产来源](docs/entry-producer-origin.md)已接入真实 ProjectSession 的新条目接受、
move 和 SaveFlight 路径，通过 Native 十项及真实 Chrome 同组九项验证，保留原 creator
关联；它仍不是持久 origin、hash seal 或接受凭据。

`cell_project` 是 UI 无关的项目会话编排层。当前已实现 Project Revision、Command、Snapshot、
Diff、领域 Adapter、Desktop/Web Session、单写者租约、Explorer 投影、项目级历史、Catalog /
Session State / Content 联合发布和恢复，以及可注入的 HTTP Remote Gateway。

`query_projected_domain/query_saved_projected_domain` 是原查询来源上的显式字段投影；返回独立
`ProjectDomainProjectedView`，不伪装完整 SemanticSnapshot，不改变权威 Diff。先按完整关系
解析 scope，再投影与分页计费，cursor 绑定来源、权限/策略、投影参数和源 schema fingerprint。
默认零属性，保留完整身份/state、coverage 与源 `*.omitted` 标记；预算包含完整 Project DTO。
schema-only 只取已授权 Adapter schema，不构建完整快照。Desktop/Web 保留原租约/外改规则，
其它 Port 默认 Unsupported；Native/Web CLI 传输能力另由 Host 声明。接入与本轮验收见
[Agent 阶段记录](../docs/development/cell-editor-cli-agent-progress.md)。

同步 `ProjectSessionQueryPort::authorize_saved_publication_asset_views` 为延迟发布交付提供
窄 Saved 验权：先核当前 project.view，资产存在性来自最后 Published Catalog，asset.view 来自
当前 Principal/policy，
同时核完整 Project/PR/recovery；已有未保存删除不使仍授权的 Saved 资源消失。Desktop/Web
转发同一 Core，默认 Unsupported；不读取 Storage/正文、不扩大原 CurrentAuthor 授权。
调用方仍须在交付前经 Saved snapshot 核 Head 与确切 inventory，不能拿此短授权替代来源
新鲜度或运行许可。Saved 策略预算包含去重资产与额外 project.view 的检查项，原 CurrentAuthor
asset-only API 保持不变。4 MiB 编码策略预算只属于新 Saved 分支；CurrentAuthor 不新增策略
序列化，也保持原策略检查计数/错误顺序。新接入当前状态见 [C5a 记录](../docs/development/cell-editor-cli-c5a-evidence.md)。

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
[阶段记录](../docs/development/cell-editor-cli-c5b-evidence.md)。

`ProjectSessionQueryPort::supports_local_paths` 只表示定位能力；默认false，Web／Remote不提供
本机目录。Desktop的`query_local_project_root(project, expected_revision)`核实project.view、
完整项目身份、精确PR、recovery与settled Head，返回绑定Session的真实根。该查询不读取main、
不物化作者正文、不保存或写历史；目标asset仍须单独授权asset.view。OS启动由应用窄Host负责，
不会把文件管理器依赖引入Project。接入见[资源定位](../app/cell_editor/docs/project-browser-file-manager.md)。

可选的 [Project 读取布局准入端口](src/read_admission.rs) 只转发调用方已有的
数值预算；opaque handle 按真实 Arc 所有权比较，既不授 Project 权限，也不自建账本。
Native 严格原始文件读取在 Vec 分配前准入 FD 长度与已知控制布局，并拒绝增长、截断
和非普通文件；Manifest 不新增 64 KiB 上限，Head 沿调用方原有限额。默认 None 保持
原读取入口。JSON／catalog／session 及平台私有堆仍没有由此获得完整预算资格。

ProjectStoreProvider的可选最近项目端口属于用户导航状态。Desktop在已有用户存储中保存
有界索引并用跨进程文件锁保护读改写；Web复用既有项目索引。作品版本与历史不受影响。
接入与预算见[最近项目导航](../app/cell_editor/docs/open-recent-projects.md)。

## 边界

- 依赖 `cell_id`、`cell_permission`、`cell_storage`、`cell_semantics` 和 `db`；
- 不依赖 `eui`、`eui_components`、`eui_winit`、渲染、应用或具体领域实现；
- 领域文档能力通过 `ProjectDomainAdapter` 注册；资源变更由 `ProjectResourceOperation` 与 `ProjectChangeSet` 统一提交；
- `db` 继续拥有 Catalog、Revision、Blob、Checkpoint 和可逆历史内核。

领域创建操作可显式请求 Project 分配本次候选的局部身份 nonce；
`ProjectDomainActionContext` 提供真实项目与提交版本，客户端参数不能冒充该上下文。
既有 source-aware reducer 默认行为保持，细节见[命令执行与审阅后应用](docs/architecture.md#命令执行与审阅后应用)。

所有 Editor / GUI / Agent / CLI 的作品修改遵守
[Input、Command 与作品权威契约](../docs/architecture/editor-interaction-command-contract.md)。
ProjectWorkingCopy 是已接受修改的项目权威，不是交互中的临时 Draft；领域接入通过同一
ProjectDomainAdapter / Command 路径，不另建历史、保存器或作者 Revision。

会话内 typed 正文、可逆 delta、惰性字节物化及明确回退范围见
[会话内增量作者正文](docs/session-incremental-authoring.md)。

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

`memory-first-authoring` 的现有 Command 接受范围、CAS 对象暂存、冻结项目保存、
Undo/recovery 与尚未覆盖入口见[AcceptedRoot 命令与恢复 API](docs/accepted-root-commands.md)。
同一 API 记录 C4b 新增的准确 lifecycle status 与显式项目级 discard：状态读取原 accepted/
recovery-synced/saved prefix；放弃经原冻结 SaveFlight 发布已保存候选，真实成功后重置作者
历史与 epoch，未知结果保留原请求 reconciliation。局部保存 retained 作者字节不冒充 saved
AssetRevision。当前接入与验收状态见 [C4b 记录](../docs/development/cell-editor-cli-c4b-evidence.md)。

资源包可先取得原密封计划，再选择显式发布或按冻结作者游标接受；准备不隐式保存其它
dirty 正文。身份、清理和未知结果合同见[可移植资源包](docs/resource-package.md)。

`export_saved_resource_package(session, selection, expected_revision, context)` 为发行准备提供
只读的已保存内容导出，复用同一个 `.cellpack` codec 与既有资源包预算。它从确切保存版本读取
current 与历史 pin 的正文、引用和所有 Blob，缺保存内容或完整性/权限不符时拒绝，不保存或
导出 dirty 草稿。原 `export_resource_package` 继续导出当前已确认作者正文，行为不变。

Saved 导出首尾复核原 ProjectRevision 与作者游标；目录选择、名称、路径和标签来自同一次
捕获的当前 Catalog 元数据，不能称作历史路径快照。返回 `SavedResourcePackageExport` 保留
原 bytes/asset_count，并提供实际项目、修订、游标及每个确切版本的正文 SHA/长度、完整引用和
含 content/auxiliary 的 BlobReference 清单，供 App 对照其冻结运行闭包。该清单从同一编码包
派生，不是第二份项目或依赖权威。此 API 不生成执行授权、不实例化 guest、不包含 Session
权限、个人状态、缓存或运行输出，也不单独证明 Native/Web 离线发行验收通过。


C5b 新增 `ResourcePackageExport.source` 为同一次实际导出闭包的非 wire
`ResourcePackageSourceEvidence`：原 opaque Session/Head/PR/cursor、同次当前 Catalog 资产
metadata、正文摘要/长度及最小确切版本 id/asset/blob-role/hash/len 库存；不保存正文、不额外克隆未入包的 AssetRevision
作者/时间/parent/message metadata；原 AssetRecord 的 created_at/updated_at 等当前 metadata
仍保留作 exact record 比较。不 Serialize，也不授读取/执行权限。author/saved 两种
exchange 都保持当前 selection/path/name/tags；saved 仅改变内容/精确 pin 来源。

延迟交付先用 async `verify_fresh` 经原授权读口复核同 Head、正文/精确块，再由原 Host
安全点调用非阻塞 `verify_current` 检查同 opaque Session、PR/cursor/recovery、当前
project.view 与实际资产 asset.view/metadata/pins。物理 CAS 内容按 (hash,len) 去重读取，
每资产/每 pin/每 role 的 metadata 和当前 ACL 仍逐项核对，读后再核；不能把共享 Blob
当作共享授权。当前策略预算为 (actual assets + 1 project.view) × rules ≤4M 与 4 MiB
编码策略，原其它 CurrentAuthor 路径不因此改变。Busy/Unsupported 不能当通过，不重导出
或展开一个新闭包。当前接入与未验证项见 [C5b 记录](../docs/development/cell-editor-cli-c5b-evidence.md)。

原 edit_receipts 为接受的 prepared import 额外关联 exact opaque preparation ticket，
`prepared_session_edit_outcome(ticket, expected_edit)` 只返回原完整
`ProjectSessionEditResult`；None 仍未知，不是 NotApplied。返回前核原 Principal、project.view
与所有受影响/引用目标资产的当前 view 权限。已消费 import 不能因磁盘 Head 未变而退休。
Core 在接受导入前以既有有界编码器检查完整 forward Diff ≤8 MiB−64 KiB，预算失败不安装
作者状态或消费 import；不截断或按磁盘结果重建成功 Diff。retained prepare 错误仅保留
清理未确定时的原 ImportRun，原 facade 与新入口共用同一正式准备主体，无第二账本。

## 多 Blob 导入

[有界资源导入暂存](docs/import-staging.md)记录显式暂存、封存、取消、预算与保留根。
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
CLI 只读接线及本轮验收状态见 [C3 记录](../docs/development/cell-editor-cli-c3-evidence.md)。

## 当前入口

- [项目设置与 Manifest 双向适配](docs/project-settings.md)：基本信息和主入口通过一条
  `UpdateProjectSettings` 原子发布；显式接收 project.json 外改。

- `ProjectCommand::ExtractDomainArtifact`：由领域 Adapter 准备不可改写的双资源提取候选，
  一次事务创建新资源并更新来源宿主。宿主已保存镜像与当前作者镜像分别保留，完整来源
  读取和创建权限在发布前复核；Undo/Redo 复用已分配身份。领域地址迁移映射由 Preview
  返回，不自动重写其它消费者。durable 入口不隐式发布 pending root；内存作者会话可通过
  `accept_session_edit` 在 pending root 上接受同一提取候选，之后由显式 ProjectSave 发布。
  实现见 `src/domain_extraction.rs` 与 `src/extraction_prepare.rs`。

- [资源包导入与导出](docs/resource-package.md)：选中资源和传递依赖打包为 `.cellpack`；
  导入按领域重映射新身份，复用正式候选图并一次事务发布，Desktop/Web 共用协议。

- [本机项目文件夹导入浏览器](docs/project-folder-import.md)：完整 `.cell` 文件列表经生命周期
  Import 命令验证并暂存，保留资产身份，最后登记浏览器项目索引；重复身份不覆盖。

- [领域发现与准备命令](../docs/architecture/project-domain-discovery.md)：三个领域返回当前草稿、
  参数 schema、Affordance 与绑定版本的分页；Desktop/Web/Remote 共用 query/prepare/apply 端口。
  本地可信编辑器还可通过 `DesktopProjectSession::read_domain_document` 读取当前作者正文，
  复用授权、恢复、Blob 完整性与预算检查；不会为了显示摘要创建工作副本。

- `ProjectSessionPort` / `ProjectSessionHandle`：编辑器业务层唯一持有的高层会话边界；内部拆分
  Query、Command、Adapter Registry、External Change 四个子接口，具体 Desktop/Web/Remote
  Session 的存储、租约和并发机制不暴露给调用方；
- `ProjectSessionQueryPort::current_browser_snapshot`：按当前目录返回项目根、完整目录骨架和直属
  资源；完整 `current_explorer_snapshot` 保留为兼容查询，Desktop/Web 直接从 Catalog/Resource
  State 投影，Remote 从会话缓存快照裁剪；
- `ProjectSessionErrorCode` / `ProjectStoreErrorCode`：稳定区分 ReadOnly、Busy、LeaseBusy、
  PermissionDenied、AuthenticationRequired、Offline、Conflict、Unsupported 等失败；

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
[Prepared终态查询](docs/prepared-outcomes.md)。Remote/default provider保守Unsupported。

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
- `ProjectStoreProvider`：统一项目 Locator、Capabilities、Record、创建/打开/列举/删除能力与
  项目级用户状态；Desktop Provider 封装 `.cell` 工作区和原生文件存储，Web Provider 封装
  IndexedDB 项目索引，应用不直接构造存储后端；
- `ProjectLifecycleCommands`：在 Session 存在之前接受有命令 ID 的 Create，绑定 Host 主体/策略，
  再委托原 Provider 的原子创建。Mac GUI、scene-demo 与三维验收生成器共用此入口；
  `CreatedNeedsOpen` 保留已发布工程的身份/位置，`Unknown` 不承诺未写入或自动重试。
  创建不伪造 ProjectRevision、不进入不存在项目的 Undo；其余生命周期存量入口仍按 EBC-2 收敛。
- `HttpRemoteProjectGateway` / `RemoteProjectStoreProvider`：Desktop `ureq`、Web Fetch 的 REST v1
  客户端；支持 Bearer Token、列表、创建、打开、删除、命令、刷新和用户状态，并允许测试注入
  `RemoteHttpTransport`；未配置生产 Gateway 时不虚构联网能力；
- `DesktopProjectSession::open`：只读预检后取得写租约并恢复当前事务，受管读取验证 Head、Catalog 与 Session；只读打开不进行恢复写入。每个已打开会话都持有 `ProjectResourceSession`，当前 Catalog、Explorer/Browser、历史和 Revision 均从同一内核查询，不保留打开时的独立作者快照；
- `DesktopProjectSessionRegistry`：同一进程中一个规范化工程路径只返回一个 Session Handle；
- `WebProjectSessionRegistry`：使用独立的 `user://` IndexedDB 项目索引按逻辑 `ProjectId`
  创建、列举和重新打开浏览器项目，并在同一页面复用 Session Handle；项目 Session 使用
  IndexedDB 权威 + OPFS Content 镜像的 `WebHybridStorage`；
- `ProjectWriteLease`：Desktop 单写者锁；当前记录使用三态进程探测和启动身份，Linux 结合 Boot ID，
  macOS/Windows 使用绝对启动时间。Unknown、权限不足、远程 host 和缺少可靠身份的旧记录保持
  Busy；确认旧进程死亡或 PID 已重用才回收。owner 生命周期驱动三秒心跳，心跳失败后 Session
  拒绝后续写命令。回收协调文件保留，OS 文件锁在进程退出时自动释放；其它平台无法取得可靠
  身份时拒绝可写打开；
- `ProjectUserStateWriter`：按 `(ProjectId, state key)` 串行合并最新 generation，提供完成诊断、
  debounce 和 flush；不同 key 独立推进。Native Provider panic 转为错误，下一次更新可重试；
- `project_explorer_snapshot`：从 Manifest/Catalog 生成确定性、Content 扁平的只读投影。
- `ProjectResourceSession`：执行 Create/Rename/Move/Duplicate/Delete/Restore/SetEntrypoint，
  校验 expected Revision 与权限，并统一管理有预算的 Undo/Redo。`prepare` 为异步且无持久化副作用；
  复制可按需读取保存基线，Scene 基线/草稿共享身份重映射。`prepare_command` 返回不可改写的审阅对象，
  `apply_prepared` 消费其已分配身份和候选操作，重新核对 Head、状态、Adapter 注册及当前授权。
  `dry_run` 仍是仅校验入口，不是后续提交令牌；要提交审阅的精确 Diff 应保留 PreparedProjectCommand。
- `ProjectResourceState`：M4A 的隔离资源工作状态，保存显式目录、可恢复 tombstone 和入口映射；
  `project_explorer_snapshot_from_resource_state` 可投影包括空目录在内的树。
- `ProjectPublisher`：通过唯一 Head 发布不可变 Catalog/Session；Prepared 与 Applying 分离，
  恢复验证父 Head 链，避免旧日志倒写新内容。未接入的 Delta Journal 实验协议已退役；
  `.cell/session/delta-journal.json` 只视为无权威的历史旁车文件，打开不会重放、改写或删除它。
  当前发布恢复与 `session_recovery` 的作者恢复帧继续使用各自现行协议。
- `ProjectDomainAdapter` / `ProjectWorkingCopy`：领域编辑器提供编码、Action 和提交校验，
  ProjectSession 统一提供权限、Revision、Diff、Undo/Redo 和保存发布；领域适配器不拥有第二套历史。
  Adapter 可显式启用[跨资源关系校验](docs/domain-relations.md)，对保存描述中的成员身份执行
  有预算的纯校验；候选与作者读取共用规则，发布和恢复保护所读对象。既有领域默认不启用。
- `DesktopProjectWatcher` / `WebProjectGenerationChannel`：Desktop 检测外部文件变化并区分 clean
  reload 与 dirty conflict；Web Session 使用 BroadcastChannel 传播最新 ProjectRevision，并在提交前拒绝
  已观察到新 generation 的陈旧写入。
  Desktop 打开工程时将磁盘 `HEAD.json` 的原始字节摘要交给文件观察器，同时保留规范化 Head
  摘要给授权读取；有效的格式差异不会误报为外改，打开后的真实磁盘变化仍会被检测。
- Checkpoint、策略更新、普通命令及 Undo/Redo 共享发布失败隔离；有持久日志的未知结果阻止新写入。
  Prepared 命令绑定会话内状态 epoch，状态安装或同 Revision 重载均使旧计划失效；
  准备/应用不再为单属性命令重复序列化全部工作副本来计算状态摘要。
  提交候选调用 db 的重开不变量校验。外部 Content 通过[摘要绑定的接收计划](../docs/architecture/project-external-changes.md)
  处理更新、新增、删除与 dirty 冲突；成功只确认本事务发布的路径，其他外改保留告警。
- 多文件 Import、Explorer 批量 Move/Copy 与 Checkpoint 均保持单一 ChangeSet/独立生命周期。

整资源复制通过 `ProjectDocumentIdentityMap` 传递全批次 AssetId 与
`(源 AssetId, 精确 AssetRevisionId)` 映射。`duplicate_document_with_identities` 在保存基线、
未保存 WorkingCopy 和被引用历史镜像上使用同一映射；内部稳定身份仍由领域按目标资产确定性重建。
Project 先扫描全部镜像的 `referenced_assets` 并展开所选资源之间的 pinned 版本闭包，再分配和
重写正文；输入总量最多 64 MiB、精确镜像最多 16,384、累计声明引用最多 65,536，超预算整批拒绝。
有限循环引用可用预分配版本 ID 重建，不需要替换为 latest。映射内缺少某个精确版本时明确拒绝，
映射外的资产与版本保持不变。领域复制只接受完整 `ProjectDocumentIdentityMap`；
未实现当前精确复制能力的 Adapter 明确返回 Unsupported，不再委托只含 AssetId 的接口。

包导入通过 `prepare_package_document_with_identities` 或其来源证明版本传递同一完整映射，
源资产的多个保存镜像和各自精确 pin 不能压平为单版本。包声明之外的 pin 明确拒绝，
不会回退到 latest 或任意导入版本。Project 不解码领域正文，各领域完整声明引用并校验
类型、域内身份、辅助块与当前格式。所有 query projection 都接收真实 ProjectId；
当前来源查询可另携受授权的 descriptor 证明，不存在 context-free 投影回退。

`ProjectCommand::SaveAll` 将会话中的所有 dirty 作者 WorkingCopy（包括没有打开编辑页签的资源）
作为一个完整候选，通过领域保存校验、引用读取授权和跨资源关系校验后一次发布 Head。
普通 `prepare_command` / `apply_prepared` 可审阅并应用这一个冻结批次，不逐文档发布。
某一资源校验、权限或发布失败不会提前接受其他资源的保存；未知发布结果沿用项目恢复门禁。
整批只增加一个保存历史项：Undo 恢复保存前资源版本与 dirty 状态，保留已确认作者正文；
Redo 恢复整批保存。没有 dirty 副本时返回 `Validated`、空 Diff，不推进 Revision 或历史。
检查点仍是独立能力，不能代替保存作者副本。

`memory-first-authoring` 的 `save_all_session_edits` 继续检查冻结的 published revision 与
EditCursor，返回 `saved_through`。若会话仅含从生产模式重开的 dirty 副本而没有未发布会话编辑，
该接口复用生产 SaveAll，编辑游标保持不变；有未发布会话编辑时不能绕过专用保存协议。

Desktop 第二个写入者会得到显式 Lease Busy；同进程只读 Session 不会被静默升级。
`DesktopProjectStartup` 为正式编辑器与 Arena 统一解析启动环境：`CELL_PROJECT_PATH` 指定工程，
`CELL_PROJECT_ACCESS=writable|read-only` 指定此次启动打开的访问模式，缺省为 `writable`。
非法值（包括空值）会报告错误并阻止启动打开，不会退回可写；只读启动不抢占已有写租约。
该契约仅适用于 Desktop 启动打开，不改变 Web 或之后的菜单打开行为。
Desktop 创建在隐藏 staging 内初始化 Workspace、Catalog 并验证 reopen，然后一次发布到最终路径。
macOS/Linux 使用不覆盖目标的原子 rename；发布前失败清理 staging，发布后打开失败仍保留有效项目。
`ProjectResourceSession` 只接受由固定角色、版本和完整正文校验的当前格式，不写入格式代际标记。
当前 Bootstrap／Manifest 投影／Head／对象引用与信封均使用初始 1.0（wire 整数 `1`），
严格核对当前身份、完整结构和来源。旧格式 reader、P1 capability 协商、迁移计划／执行／
查询／恢复及升级回退入口已移除，不保留旧 writer 或退役 API 壳。Reference 只读取当前
Bootstrap／HEAD 选中的对象闭包；未引用的旧项目残留不作为恢复材料，不自动改写或删除。
未知版本或不符合当前完整结构的输入在作者修改前拒绝。
打开在任何写租约与恢复之前只读检查 Manifest、Head、Catalog、Session、pending journal 与恢复帧，
取得当前写租约后再次复核。删除保留退休身份与永久历史，Undo/Redo 发布新的事务代次。
Web 使用浏览器 Web Locks API 持有 `ProjectId` 级非抢占写租约；另一个 Tab 默认得到显式 Busy，
不静默覆盖。Web Locks 不可用时拒绝可写打开，不把 generation 通知冒充写租约。
命令已 Applied 后若 BroadcastChannel 通知失败，结果仍报告 Applied，并附带通知诊断；
调用方不得因通知失败重试已经完成的作品修改。

架构见[项目会话、单一 Explorer 与统一事务系统](../docs/architecture/project-session-explorer.md)，
远程协议见[远程项目 Gateway 与会话协议](../docs/architecture/remote-project-gateway.md)，
执行顺序见[实施计划](../docs/development/project-session-explorer-implementation-plan.md)。
crate 内部分层、运行时对象所有权与源码索引见[内部架构](docs/architecture.md)。

## 验证

组合根可通过 `configure_domain_adapter` 更新缓存本地 Session 的正式领域配置。
这是可信 Host 注册端口，未对作者 Command 开放；它只使 prepared 失效，不改作者正文、
已发布 Revision 或历史。远程不支持时明确拒绝，不由客户端替代服务端规则。
当前 Head、Session、Journal 与关联 query/snapshot 文档使用初始 1.0；DraftRef 保存完整
当前草稿，领域 Adapter 严格校验当前正文。各版本字段保留所属职责，不再协商旧能力集。
Web 项目库、索引、用户状态、锁和通知使用独立基线命名空间，不读取旧项目列表。
[项目设置协议](docs/project-settings.md)记录当前 Manifest 双向适配。

```bash
cargo test -p cell_project
cargo check -p cell_project --target wasm32-unknown-unknown
# 需要与本机 Chrome 主版本匹配的 CHROMEDRIVER
CHROMEDRIVER=/path/to/chromedriver \
CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER=wasm-bindgen-test-runner \
  cargo test -p cell_project --target wasm32-unknown-unknown --test web_session
```

`wasm-bindgen-test-runner` 的版本必须与当前锁定的 `wasm-bindgen` schema 完全一致。

创建用于三个 Workbench 只读运行检查的临时工程：

```bash
cargo run -p cell_project --example create_project_fixture -- /tmp/ExplorerDemo.cell
```

草稿引用、当前事务恢复、完成日志归档和只读对象保留报告见
[状态格式](../docs/architecture/project-state-format.md)。`retention_report` 示例只生成诊断，
不会删除对象；会话方法额外包含当前内存 Undo/Redo 根。

参数事件输出、程序节点与公开接口均由当前领域格式完整保存；Project 不按功能设置格式 epoch。

### Imported author view domains

`cell.import` is an internal working-copy marker for accepted file imports.
`session_author_image` and complete author reads expose a read-only domain view
resolved from the authoritative Catalog asset kind and its registered Adapter.
Resolution does not infer type from the filename, mutate the working copy,
materialize or replace its byte image, publish Head, or advance history/cursor.
Missing Adapters remain Unsupported; identity, authorization and byte-budget
checks still precede the view. The import marker remains in the original accepted
state until a formal domain command transforms it.

## Publication 对象无损精简

Publication 私有 CAS 支持 `CELLOBZ1`（8 字节标记、8 字节 little-endian 原长度、
zlib 数据）物理封装。CAS 文件名、Head、引用长度和所有校验身份仍以**解压后的原字节**计算；
小对象和压缩无收益对象保留 raw。旧 raw 文件继续可读；`.cell/objects` 资源库、Content、
恢复日志和公开工程格式不改。读取先核 raw digest，避免旧原文恰好以魔数开头时误判。
解码最多 512 MiB，Catalog/Session 的 header 验证仍限制 64 MiB；拒绝超限、截断、
尾随数据和错误 digest。调用方的逻辑字节预算不会被压缩绕过。

`ProjectPublisher::compact_objects(expected_head, check_writer)` 只改变私有 CAS 的物理表示，
保留全部版本、恢复帧、撤销重做和旧说明文字，不做垃圾删除或历史截断。调用方必须先完整备份，
在候选副本上持有原有 Project writer lease，使用 `check_writer` 复核租约所有权/健康；
入口、每次替换前和出口复核 Head，拒绝未决 publication intent。每个对象先验证逻辑身份，
再原子替换并读回；中途失败只留下可共同读取的 raw/压缩混合对象，可安全重试。
候选必须通过会话打开、保存、冷开和撤销重做验收，才由 Host 在无写者时替换原项目。

**兼容范围**：新 reader 同时读旧 raw 与新封装；旧版本程序不能读压缩文件。
部署新程序后再交换项目，旧程序回退必须使用完整备份。此能力节省磁盘重复 JSON，
不声称消除全量语义历史的内存/序列化成本；领域适配器仍应产生局部 Diff。

新 Project Command 请求的 `label` 和 `merge_key` 各最多 1024 UTF-8 字节；
共享会话准入在任何作者写入之前以 `BudgetExceeded` 拒绝超限请求，不静默截断。
旧历史说明继续完整读取，撤销重做不会因旧说明超限而失效。

完整执行顺序、兼容边界和验证语义见[项目历史无损精简](../docs/development/project-history-compaction.md)。


## P1 根读取与接受交付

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


### 旧格式迁移记录

P1 的迁移注册表、迁移前领域材料验证、升级／回退与半态恢复 API 和实现已移除。
原材料与原验收保留在[历史阶段记录](../docs/development/large-document-p1-progress.md)，
当前 reader 不读取或转换这些迁移材料。现行 Adapter 的正文、增量、身份、来源、权限、
预算与完整 Diff 校验继续由正常 Project Command、保存和恢复路径执行。

## P4 读取前置

[P4-A0-1 Full作者读作业](../docs/development/p4-full-author-read-job.md)在原QueryPort和
opaque author lease上提供累计额度、逐次授权与取消检查；当前只支持已有working copy的
ConfirmedAuthor，未接生产消费者，Saved/页/GC保护留后片。[P4–P6进展](../docs/development/large-document-p4-p6-progress.md)
分别记录接口、只读保留准备和证据账本的验收，不据此开放正常项目容量或真实删除。

[精确Saved读作业A0-2](../docs/development/p4-exact-saved-read-job.md)固定历史AssetRevision
与内容锚点，原Session权限/生命周期/严格PR和含cache的source检查，以及同一Budget/IO
累计收费均经限定Native/真实IDB验收。它不自动选择Selected/Published，不提供GC pin，
当前只支持已登记Blueprint Fullprofile且未接生产消费者；旧API补验及基线阻塞见交付记录。
