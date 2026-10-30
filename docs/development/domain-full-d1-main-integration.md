# DomainFull D1 主线集成与验证

本记录自 2026-10-29 起覆盖集成、各轮首红、修复与最终收口；当前采用范围及验证
结论见末尾“快速安全收口”。各旧候选的通过项不替代最终候选，也不回写旧失败。

用户明确选择保留 main 现有能力，补齐并验证 D1 后合并。集成基线为
`7955a848fa729f4e9c9ec219f9a7b333a7264e07`；来源为
`codex/r4d-domain-full-d1-wip-20261029` 的
`122b8c6ee9b85f39aa2b8cf3c0912b9392f070b9`。原 WIP 提交和 NOT RUN 状态保留，
不能把该提交本身当作验收结果。

隔离源码工作树为 `/Volumes/App/worktrees/domain-full-d1-integration/Cell`。
本机生成物统一在 `/Volumes/App/codex/cell-domain-full-d1-integration-20261029`，
主目录原有蓝图注释改动保持未提交，后续切换主线时需单独备份并恢复。

## 集成合同与主线能力

- Reference Envelope/ObjectRef/Head 与 Bootstrap/Manifest 使用单一版本 3；拒绝旧项目，
  不引入 v1/v2 兼容或迁移，不改 RawBody、领域作者 codec、发行包或 IndexedDB 数据库的版本。
- 保留 main 已交付的 Blueprint 第四版属性、类型、参数、确定性 Pin 和拓扑操作；
  不带回 WIP 较早的四标量属性 gate。
- 保留 UI 的八种 typed 属性/结构操作、4 MiB 结构 Delta、8 MiB 正反 Diff、原领域正文上限；
  通用 canonical、创建和打开不因 Full 首片 profile 被无条件收窄。
- 原 typed prepare 具有优先权：Some 沿原确认与持久路径，Err 原样拒绝，
  仅合法 None 且 Adapter 显式支持时进入 Full；不能为触发 Full 故意让既有 typed producer 返回 None。
- Full 专用准入保留 Builtin、六种操作、text/name/visible 属性、1 MiB 正反 Diff 和完整来源验证；
  接受前在原预算中预收，缺上界、权限/身份变化和超限均拒绝，不扩池或失败后另开预算。
- 资源创建继续保持五类、16 active owner、32 Saved 差集及原查询、菜单、保存和冷恢复规则。
  Scene/Prefab 原 typed 基础能力保留，不以本次 D1 自动开放其 DomainFull producer。

## 与原 G0 验收配方的映射

main 已经用 typed StructureEffect 覆盖六类结构操作。因此原“两次各 260 次结构 Full”
不能直接作为当前正式 UI 的路径事实：不得删除类型断言后仍声称走了 Full，也不得抢走 typed。

本轮保持两次自然结构 checkpoint 的原操作与历史/冷恢复断言，并精确验证实际 typed effect；
新增正式 UiProjectAdapter 中超过原小属性 Delta 上限、由原合法 None 进入 Full 的属性操作，
验证真实 Full、typed/Full 混合、原 CID/Entry、保存 tail、自然 checkpoint 与新进程恢复。
Full 创建的 nonce/local ID 继续由独立原领域 reducer oracle 和 Core 正式 Full producer 验证。
所有自然 checkpoint 使用生产阈值，不手改阈值或 mock 持久消费者；历史保留和字节预算保持原值。

## 预算与统一权威

首次 canonical decode/owning root 打开也属于本次费用边界：模板 populate、
Runtime.initialize、普通 CreateAsset 与 stage 接入同一原创建/准备 Budget，
不在后置 open 才补计，不重复开 Cold 池。Full open 和冷 replay 使用受控 escrow：
先按经过证明的上界准入，成功后核实际受控工作与保留字节，错误仍保留已消费额度。
来源 IO、权限和安装回执沿原 Session/Command/StorageHost，不创建第二作者会话。

独立审查发现并要求修复两项预算顺序/范围缺口：

1. typed 尝试可能先克隆旧大字段再返回 None。新增独立 typedTry(A) 上界，
   在唯一 typed prepare 前预收；A 不调用 Full profile/F 上界或 Full CAS，
   合法 None 后 Full 仅补不足的 A 与 F，错误不退款、不重试 reducer。
2. 含 Inline Blueprint、公开 Slot/Plot 等宽 UI 的语义行数不由 Builtin 节点数证明。
   新 root-open escrow 与 preparation metrics 使用一致的可证明 Builtin 资格；
   宽 typed 根保留原受控算法；新 typedTry 上界同样在计算前返回 None，
   不因同名 Full 声明累计新的临时 A，也不获得新退款信用或计作本轮新上界证明。
   不使用全域扫描后的事后扣费冒充分配前准入，不新增未经证明的 Blueprint 元数据常数。


## 文档身份

WIP 中同号的 ADR 在集成时重新编号：原受限属性 ADR-0048 为历史
[ADR-0052](../adr/0052-restricted-blueprint-properties.md)，不替代主线
[ADR-0048](../adr/0048-blueprint-node-properties.md)；DomainFull 原 ADR-0049 为
[ADR-0051](../adr/0051-bounded-domain-full-candidates.md)，为主目录既有注释决策保留身份。
这只解决文档身份冲突，不改变持久对象身份或格式数字。

## 实际验证

尚在进行。编译、测试、Native 文件、真实 IndexedDB、CLI 新进程、GUI 与渲染分别记录。
环境首轮发现新工作树 LFS 指针尚未实体化；从本地缓存 checkout 并核实际大小/哈希后通过。
Core 首次编译发现创建预算参数遮蔽同名错误函数的两处 E0618，原始日志保留，修复后重新冻结验证。
任何旧失败、空测试筛选、未执行平台或源码漂移均不计为通过。


冷恢复复审进一步确认两项真实可达的累计缺口：typed 最坏 A 固定驻留和 Full 的
`8 × paired Diff` 都会在 260 条合法历史下超过原 256 MiB Cold。修复以原作业的
escrow 预留峰值，成功后按闭合结果的 Vec/String 实际 capacity、固定 Rust BTree
表示、真实双 Diff 与 ChangeSet 局部 shell 结算；失败烧尽剩余预留。
Full 前后正文必须分别 `ptr_eq` 已由 Images 计费的根，才不重复收根的驻留。
双 label、requirements、容器与 Full 的两个 Box 都显式计量，未用一个固定余量代替。
这只证明受控生产结构投影，不是 allocator 或 RSS 全局硬上限；自然 checkpoint
与实际跨进程结果仍须逐项取得。


Core r4b 实际结果（仍不代表整个 D1 已验收）：锁定工具链 no-run 通过，
14 项精确功能门各实际执行 1 项并通过。六种 valid-hash 损坏分别命中 allocation、
source/header、完整 body digest、wire-exact Diff、WAL 声明集合和原命令 label 拒绝；
未篡改副本先冷开通过，拒绝后原文件哈希保持。原 helper 未覆盖 PublicationPlan 的首红保留，
补齐强类型祖先重哈希后重新执行，没有删掉负例。UI/Native/IDB/CLI 门尚待后续结果。


## 自然维护配方的实际触发条件

新增 None 路线长历史测试首轮失败后保留了原始日志；r6 每 16 次 ordinary recovery
flush 的复验确认 cached Head 与实际文件 Head 一致，260 次都已接受，但第一个自然
checkpoint 在 sequence 220，由原 `wal_upper >= 8 MiB` 条件先触发。原实现的条件是
未覆盖事件数至少 256 **或** WAL 上界至少 8 MiB，并不保证每个 260 次窗口的 covered
增量都至少 256。因此旧配方的该覆盖断言不成立，不能将其归为生产预算失败或缓存错位。

本轮不修改生产 256／8 MiB 阈值，不显式请求 maintenance／checkpoint。每个 260 次窗口
核真实新 CP 身份、covered 单调且不超过实际 last sequence，完整保留 520 次接受、全部
历史 ID、每轮 260 个实际 effect kind、冷恢复和继续写断言。Core 额外在实际触发前采集
COUNT／BYTES 见证，核触发条件与新 checkpoint 覆盖原来源前缀。UI 正式 Host 验证同一
生产实现的物理 Head，而不把“恰好在 count=256 触发”当成唯一自然路径。

## 元数据上界的独立反例

默认源码 T=64 KiB 被真实完整 metadata 反例推翻，原红门保留。第一版逐条断言首先
命中 Slider 78,090 bytes；随后完整枚举的 default 最大 85,860、all-widgets 最大
86,768。该次枚举仍只覆盖 Palette 可见 tags，且 behavior.owner 的原 affordances
被覆盖，不能当作最终闭集证明。最终探针按 codec 实际接受的 trusted Builtin 集合
枚举 root／child／TextInput 模式，并将原实际 affordances 与全部 UI 项取并集。
候选内部分项 T 调整为 128 KiB，所有 open/A/F 上界真实使用新值；Hot／Cold／History
总池不变，完整闭集最终超界时仍必须失败，不能删模型字段或限制原作者能力来过门。


## 正式 Provider 路线的首红与修复边界

UI T128 的闭集上界、15 项 oracle 和 4 项 typed 结构门通过后，正式 Provider
长 typed 流程在 cursor 39 仍触发原 Hot 256 object visits 门。独立源码核对发现
`supports_full_action` 将已 SavedPresent 的 typed 请求提前转入完整来源验证，
在执行 typed 之前读取整条 Delta 来源链。这不是提高 visit 池可以解决的问题。
集成方案为显式 SavedPresentTyped 标签：绑定原 owner/image/revision/SavedOwner，
原 ticket、liveSource、当前权限和物理来源完成端继续验证；不以任意 None witness
免除证明，不授 verified_sources/CAS 信用。Absent Some 仍须完整 witness，并复用
同一次准备；合法 None 才进入原 Full 来源与同一预算，不重复 reducer。

独立 Full 首请求的 65 KiB 文本被报 `payload budget exceeded: string`。实际原因
是 Full paired Diff 上限 1 MiB 与 CONTROL_BYTES 数值相同，原 generic encoder
按 cap 数值误选控制消息的 4 KiB 字符串 profile。Request 本来已经使用 Data profile，
不能凭报错盲目放宽控制输入。修复使用显式 role-aware 有限 cap 编码，共用原 formatter
和 canonical 字节；Diff/Delta 由真实角色选择 Data 分项，仍保持原调用 cap，控制
Head/bootstrap/save binding 的 4 KiB 规则不变，不改变原 CID 或 cause 哈希。

None 长历史在真正自然 CP 与 260 次接受后，首次只读冷开另报 decoded resident，
已进入真实预算失败，不再归为 coverage 假设。下一步仅按 cfg callsite 贡献诊断，
选择同一 cold job 的最小重复作业修复；不扩大 Cold、不清历史、不授 None Full metrics，
不以源码相似冒称已独立实跑 baseline。原始全部失败收据保留。


## 冷原因复用的收口范围

Future 分支提取后实测普通容器 21,824 B、Full child 5,248 B，尺寸都符合原门，
但 None 首次长冷仍被拒：9,157 次普通容器累计约 199.8 MB，decode 约 61.6 MB。
尺寸改善不足以证明长期预算可达，因此下一片仅在同一次冷打开、完整旧状态上下文
和 image 映射不变时借用已验证 Entry／owning root。

资格包含完整 `frame.source`、Catalog／Settings／Folders／Archive 及其 selected roots、
Saved index／saved_through、publication／generation、cursor session 与域注册身份。
只优化已验证的 Domain／DomainFull；新 leaf、上下文或完整 ObjectRef 变化走原完整算法。
每个新状态仍鲜读并 hash 全部已验证 Fact 闭包材料，强／浅边含义不变；只有本状态已经
鲜读的完全相同引用才去重。当前授权和 generic／Full 准入仍重核，原 AVL、重复项、
端点、frame 和 declared／RequiredCollector 校验不省略。

实际 Action 从已验证原请求 move 入 Arc，不克隆全文，首次在原池按闭合 native 容量
计量。首片只优化空 roles／groups／claims 的原 simple Principal，其他主体继续原路径，
不收窄其作者权限。root 命中也须当前 index 的完整 Ref、owner、revision、codec 与
鲜读材料相符，logical ImageId 或旧 prior 非空都不是 CAS 存在信用。

缓存免去的是不变原因的重复纯 reducer／Diff 构造；当前 validator 的成功临时费用
结算必须有显式受控验证器 opt-in，缺证明回完整算法。Full 还须当前 Full profile、
真实 stored body／paired Diff 上界和原 Hot 可行性均成立，预留 max(Atyped,Afull)，
不能用 UI 两个 A 恰好相同来泛化任意 Adapter。没有新池、跨 await 任意退款或
“缓存已验证”持久标记；实现与否证门仍在进行中。

## 重 Full 工作负载的正常保存节奏

65 KiB 级 Full 请求和完整变更明细会在原 16 MiB 结果明细池前背压，原 r11 在
cursor 167 真实拒绝。该上限和原 CID 终态事实规则保留。配方改为每四次 ordinary
恢复同步后独立观察自然 CP，仅已观察到自然 CP 后才正式 Preserve Save 退休明细；
Save 自己的物理 CP 不计自然，比较基线在 Save 后重设。

每轮仍恰好 260 个指定 Effect、520 个不同原 CID；每次 Preserve 前后完整剩余
undo／redo EntryRef、charge、state 和 producer 顺序相等。全 CID 在 Save／冷重开后
仍要求原 AuthorAccepted 事实一致、details Expired；不得把详情过期当作命令未执行。
小 typed 负载要求全部历史保留；大 Full 负载允许原 64 MiB／1000 项 bounded admission
仅裁旧 undo 前缀，最新条目、作者结果与 CID 不丢，不强制清历史或扩大预算。
最终冷恢复精确比较剩余历史、作者字节和节点身份后继续写。


## 同状态冷恢复的保留项目诊断

r17 在冻结的 `load.rs`（SHA-256 `062d8becb4323f5c086ba108a558aa30912b1f25c74052f7e47c57322ff56116`）
和 `load_entry_reuse.rs`（`b844a3b97fb80558e404b7fcee8d91d9c63b2165795afd4ca71137be0b4296aa`）上，
实际执行 Native retained-project 只读诊断 1 项通过，测试耗时 184.26 秒。
原项目全部 17,498 个文件的前后 SHA-256 相同，`changed={}`；日志依次命中
`COLD_EXACT_STATE_MATERIALS_VERIFIED`、`COLD_EXACT_STATE_CURRENT_RULES_VERIFIED`、
`COLD_EXACT_STATE_BORROWED`，不是仅由源码推测复用生效。

公有查询读到 UI 作者 revision 522、正文 2,388 字节、3 个节点，Published revision 3；
Undo 524、Redo 0、历史 charge 18,357,501，524 个原 producer CID 的 details 均为 Expired，
covered 与 physical last 均为 525。成功路径未输出最终预算余额，不能据此宣称具体剩余 Cold 配额。
原件保存在本任务 `qa/ui-readonly-cold-trace-sol-r17/{receipt.json,stdout,stderr}`。

这仅证明同一保留项目的只读冷恢复和公有查询。后续生产修改、精确复用否证、fresh 520 次
长历史、真实 IndexedDB 与 CLI 新进程仍须分别验证。历史替代表示若未随 ValidatedState
保留完整 profile 资格，采用保守回退完整状态验证；不把后续验证机会当作局部资格证明。

Full 暖流程的 r12 日志最后记录 364 次编辑及 Preserve 成功，后续 prepare 耗尽 Hot 256
object visits，最后失败 phase 为 ResultIndex。该日志未给出确切失败 author cursor，也未证明
全部费用来自 ResultIndex。源码已确认 archive-context 每次全量加载 Images 索引，以及
原 membership 的重复投影；最小修复改为按实际 CAS 路径校验需要的成员，仍使用本次完整
source header、原 mixed 来源和当前权限，不增加总池。此处方案和实现均不计为运行通过。


## 2026-10-30：精确表示与定向门

Warm 使用实际 mixed/CAS 路径生成成员证明，再调用原 `save_witness::member` 校验；
资源准备和 Archive loader 共用同一 source/完整 IndexRoot。Cold 构造仍完整加载 Index，
Warm 与 Cold entry reuse 互斥。临时 ImageId key、路径容器和暖 Future 在分配前消费原预算。

Checkpoint 会把当前 Image 保存为 Full，而原 SavedSelection 历史仍可能引用同 ImageId
的旧 Delta。r19 新增 Cold 测试揭示：简单按 exact map 非空禁用整状态复用，会把这条合法
路径全部送回完整验证。当前改为私有受控 `ExactImageProfile` Vec：移动原已验证的完整 Ref
和 Image record，保留正文上界与 canonical 长度，释放独立 typed body；不新增持久字段。
鲜读前后均核其在原完整 observed 库存中的身份、对应 current Image 身份、当前 codec/schema
及正文、RawBody、Delta 上限。材料仍全部鲜读并 hash，当前授权与验证 hook 继续执行。

本轮新增正例最初漏算 Checkpoint 前保留的四条历史，错误要求 reducer 为 8 次。
独立复核后修正 oracle，未更换 fixture 或修改生产来满足该错误常量：实际 current 和 frozen
各含八条 Domain 与一条 SavedSelection，严格要求两次独立验证共 16 次；多出的第三遍会
得到 24，仍被拒绝。测试正式读取两个 StateRoot、HistoryRoot 和 PublishedCommit，确认
current/frozen StateRef 不同，HistoryRoot 的 publication context 分别为新发布和 parent，
而 undo/redo 完整子树 Ref、count 和 charge 相同；原 CID、历史和文件 hash 断言均保留。

r19 的错误 oracle 和 r20 的剩余首红保留原始收据。r21 仅修正 cfg oracle 后实际通过：

| 定向组 | 实际执行结果 |
| --- | --- |
| Cold 实际材料、当前 hook/profile、保存与原身份 | 11 通过 |
| Cold 完整上下文与 exact metadata 边界 | 4 通过 |
| 强浅材料与完整 Ref | 3 通过 |
| Cold Future 原三轴和容器 | 4 通过 |
| 正式 Warm Full 生命周期复验 | 4 通过 |
| 格式枚举源码组 | 41 组通过 |
| P5 source binding | 43 sources、22 Role、16 holder，通过 |
| Inventory / graph Python 单测 | 12 / 21 通过 |

P5 的 `root_coverage=BLOCKED` 和 `deletion_authorized=false` 保持；此表不宣称根遍历或 GC
删除可用。Future 初次空筛选的 harness 退出码 124 原收据保留，只计实际列表纠正后的四项通过。

r19 另有 Warm primitive 六项、原 Hot 十二项、paired-envelope 一项及原 Hot256 下 520 次
Full 长历史一项通过；长历史耗时 257.94 秒。四项正式 Warm 生命周期与上表重叠，不重复
累计为独立测试。该长历史使用 Core fixture，不代替大文本 UI 两轮 260、真实 IndexedDB、
CLI 新进程或 GUI 交互。r22 已开始正式 Native UI 长门，最终状态仍待后续收据。

测试由 GPT-6.1 Sol 轻度统一执行，Astra 高负责困难问题的独立只读复审。当前生产候选：
`load.rs` SHA-256 `d07d71aca6d563326837dfe9a6d0c8527034d49137f8d42bb98acb47f97c131b`，
`load_entry_reuse.rs` 为 `c28cfb0f5175a725a21dcbbef38485f07d1af2de45537e37282a9910f242c2e9`。
原始结果位于本任务的 `qa/*-sol-r19`、`qa/*-sol-r20`、`qa/*-sol-r21*`；静态冻结清单为
`static/sol-ready-static-final-freeze-r20.json`，aggregate SHA-256
`613b7491b9be221b2847013f01088c70220a31c8ffd7bc5c831307c85d56a7ac`。


## r22 Native 长门与 r23 只读归因

r22 的正式 Native UI 短 history 和拒绝不变性各实际一项通过。typed 结构长门实际通过
一项，478.88 秒：两轮各 260 个指定 effect、四次自然 CP、Undo524 无裁剪、原 520 个
终态事实、完整保存冷重开及继续写均完成。项目与执行 PID 的精确绑定保留在
`qa/ui-typed-long-sol-r22/project-binding.json`，不根据最新目录猜测。

大文本 Full 长门暖阶段完成两轮各 260 个真实 Full、十二次自然 CP；按原 64 MiB 政策保留
Undo325、裁旧前缀199、charge67,089,425，Preserve 后 520 个原终态事实均已核对。
随后冷开在 `load_domain_full.rs:200` 的 A+F 同步 escrow 被拒：resident 需预留
25,028,512 B，仅剩23,987,752 B。r22 实际一项失败，356.36 秒，不计冷恢复和继续写通过。
实际项目绑定在 `qa/ui-full-long-sol-r22/project-binding.json`。

r23 直接对该保留项目执行独立 Native 只读 trace，一项失败，15.36 秒；18,103 个文件
前后全部 hash 相同，`changed={}`。尚未出现 ExactState 三阶段标记，问题在首次 state
的 Full 原因验证，不是此前二次相同 StateRef 去重再次失效。实际累计 resident：

| 来源 | 次数 | 已消费字节 |
| --- | ---: | ---: |
| owning root opening 结算 | 154 | 123,609,320 |
| Catalog decode/clone/project | 757 | 51,720,905 |
| opening 来源形状预检 | 154 | 21,740,976 |
| Full 原因结果/双 Diff | 150 | 21,612,450 |
| 通用对象 decode | 4,736 | 11,358,047 |

上面的 A+F 25,028,512 B 是失败阶段的峰值准入要求，与表中的已消费字节不同，均不解释为
进程 RSS。不能按约 1 MB 差额调预算，也不能据此判断其后的全部历史和 frozen 验证都能通过。

独立只读 CAS 统计确认，325 个保留 Full 的326个端点，按 owner、完整 codec 和完整
RawBody Ref 只有两组，各163次，正文为2,382 B和68,942 B。650次 source/selected Catalog
读取也只有十个完整Ref，其中同一selected Catalog重复325次。后续最小修复据此处理相同
不可变数据的重复构造/解析，保留实际材料鲜读、hash、当前规则与权限。

泛型 opener 的当前 Err/None 不能仅靠 action validator 或 canonical 等价替代。retained
opening 采用独立、默认关闭的能力；UI 仅对已证明的 Builtin、无外部引用根启用，在原
opening upper和同步escrow内复核当前开根条件。Source-shape原费及完整A+F准入仍保留，
未知或宽typed根走原完整算法。Catalog解析复用作为独立小片，真实clone/project费用不省。
目前这些后续修复尚待独立编译、否证和同项目只读复验，不计通过。

r22 CLI 仅编译通过，277.088秒；没有运行该产物。后续源码改变后须重新绑定最终产物，
不能沿用旧二进制做最终G7/G10。G7/G10配方已准备，分别要求成功长门项目副本上的真实
新PID冷开继续写，以及新普通项目的三个真实Host PID；原长门项目与user-state hash保持。


## r24–r26：当前开根规则、Catalog 与原项目复验

retained opening 使用独立的、进程内默认关闭合同，不沿用 action opt-in；没有新增持久
seal、Root 字段、wire DTO、Role 或版本。每次仍鲜读并 hash 完整 RawBody Ref，重新核
当前 owner、codec、schema、正文上限与开根规则；缓存限于本次 Cold state，独立 frozen
验证使用独立缓存。Warm 和不支持合同的 Adapter 保持原完整路径。

Catalog 缓存命中也鲜读并 hash 完整 Ref；省掉的是重复解析。每次 DB／Settings 校验的
临时路径集合、revision／role 集合、字符串复制和比较工作均在实际调用前预付。原始
None 路径保持原算法，不能把借用 Catalog 当成元数据校验或临时分配的免费凭据。

r25 实际通过 Core retained-opening 五项。r26 的 41 项实际定向门全部通过：Cold root
四项、Catalog 七项、UI retained-opening 四项、原 Cold 十一项、上下文四项、强浅三项、
Future 四项和正式 Warm 四项；各收据均确认源码稳定。上述 Core 五项单独列示，不重复
计入 41 项。r24／r25 的测试编译与非法语义名夹具首红原件保留，修正仅限测试准备。

r26 随后对 r22 的同一 Full 长历史项目执行只读冷恢复，实际一项失败，24.86 秒。
18,103 个文件前后全部 hash 相同，`changed={}`。这次依次命中 ExactState 的材料、当前
规则和借用三个标记；root opening 降至六次，累计结算 3,845,498 B。但独立 frozen 验证
仍在 `load_domain_full.rs:201` 拒绝：resident 峰值准入要求 24,762,120 B、剩余
24,484,277 B。该结果仍不计 Full 冷恢复通过，也不能按 277,843 B 差额调整总池。

该轮主要累计费用为 SourceShape 548 次／77,767,412 B、Full 结果结算346次／49,852,718 B、
Catalog／Settings 1,058次／38,763,123 B、通用 decode 11,499次／23,366,433 B。这里的
SourceShape 次数包含必须验证的全部 Images 和 frozen 状态，不将这些校验本身省略。
后续两处最小修复为：把同一次 source 验证已生成并付费的 selected Catalog 投影移交给
Full 使用；UI SourceShape 继续使用原 serde 解析器，并在解析前按实际候选字符串、scratch、
数字解析及有界错误路径预付费用。原 Full opening upper、T128、Cold／Hot 总池和全部
Images／Archive／权限／reducer／Diff 校验保持，尚待新冻结与原项目只读复验。

原始收据在本任务 `qa/*-sol-r24`、`qa/*-sol-r25`、`qa/*-sol-r26`。
本节不替代 fresh Full 两轮长历史、真实 IndexedDB 与 CLI 新进程验收。


## r27–r28：来源预付修正与 stage 归因

r27 实际通过 60 项定向门：UI 来源形状八项、完整领域 oracle 十五项、retained opening
四项，以及 Core Catalog 七项、Cold 十一项、完整上下文四项、强浅三项、Future 四项和
正式 Warm 四项。UI／Core 测试编译分别为 75.249／76.129 秒，执行收据均绑定源码稳定性。
这组结果不重复计入 r26 的测试，也不代替最终候选复验。

随后仍对 r22 同一 Full 长历史项目执行只读冷恢复，实际一项失败，31.06 秒；
18,103 个文件前后哈希一致，`changed={}`，ExactState 三阶段均命中。SourceShape 累计
resident 降至 3,741,132 B，但失败轴变为 stage：峰值准入请求 40,351,312 B、
剩余 35,908,910 B。该结果不能解释为 Full 冷恢复已经通过。

r28 仅增加默认关闭、由显式环境或测试 Guard 启用的 stage 调用点归因；真实
`Budget.stage` 扣费、总池和准入要求均保留。UI 诊断编译实际通过，52.681 秒；
同项目只读复验实际一项失败，31.71 秒，仍仅 stage 不足，全部文件哈希保持。归因共
49 个调用点、92,227 次调用，requested 与 admitted 总和均为 2,111,574,738 B；
失败时的 40 MB escrow 请求不重复计作已消费费用。

| 累计 stage 来源 | 次数 | admitted bytes |
| --- | ---: | ---: |
| retained opening 结算 | 685 | 847,493,620 |
| Full 原因结果与双 Diff | 489 | 607,827,978 |
| CAS 原始字节读取 | 24,921 | 192,857,284 |
| History ledger | 18,366 | 139,117,824 |
| JSON 编码输出 | 7,388 | 113,081,084 |
| retained cause validator 结算 | 325 | 72,042,364 |

这些数字是逻辑预算归因，不是进程 RSS。下一片仅处理 retained UI 验证的实际临时分配
和重复构造；默认 Adapter 继续原结算，原 opening upper、同步峰值、Err／None burn、
完整 codec／canonical／当前规则和权限保持。实际新验证完成前，不计 fresh Full 两轮
长历史、真实 IndexedDB 或最终 CLI 新进程通过。原始收据在本任务
`qa/*-sol-r27` 和 `qa/*-sol-r28`；r28 完整 stage 表保存在
`qa/ui-full-readonly-stage-trace-sol-r28/stderr`。


## r29 受控 UI stage 计量候选

Core 新增默认返回 `usage=None` 的进程内 retained-opening 报告；原 Adapter 继续原
费用。显式报告也不减少 work，统一取原结算与报告的最大值。opening upper、同步
escrow、Err／执行后 None 的 burn、身份／权限和完整 canonical 比较保持。没有新增
持久字段、格式版本、Role 或 holder，也没有扩大 Cold／Hot 总池。

UI 原生路径在同一 registry、同一未改文档下完成两次 tree、三次 lower、一次作者
build，再用原 borrowed writer 与 retained 根逐字节比较。Custom 路径保留原两次
registry／build。新 stage 计量只用于原 canonical 字节、空 CSS／作者 attributes、
无引用的 Label／OverlayPanel／AnchorPanel／HBox／VBox 子集；其它合法文档继续
原验证和原结算，不因没有费用证明而拒绝作者。

计量借用原验证已生成的 IR，不重新 lower 或克隆计量树。它显式覆盖 Serde Content
缓冲、typed ID 解码临时字符串、真实属性和 Slot 字符串、容器增长、descriptor 克隆、
空字体上下文和两个 canonical 输出。EUI 在拥有私有类型的模块提供无分配的尺寸投影；
默认空字体路径不加载字体或生成 glyph。共享字体缓存 Drop 的 work 未重新认证，因此
保持原 work 费用。Cow 仅在完整原属性解析后逐字节相等时借用原节点；Slot 浅构造保留
原全部属性并与旧清空 children／text 的结果等值。

该候选经 Astra 独立源码复核，未发现剩余确定 P1；Root 独立核对全部 18 个源码 SHA。
这不是编译或运行通过。新增 Core 三项、UI 三项、EUI 五项回归共十一项，后续仍须由
唯一 Sol 测试 agent 实际执行，先验证原 18,103 文件项目的只读冷恢复，再推进新的
长历史、真实 IndexedDB 和 CLI。关键候选 SHA：helper 为
`f377cfc92799189b5c3bca23f154efe25b330c517218b5fcb97438f847d5d743`，
UI Adapter 为 `7cb774b69a1c8b08c6267ba3d3617413bb2768b956b37396f9d9606115514906`。


## r29–r31：新增计量回归的实际首红

r29 实际环境检查通过，含 957 项 LFS 检查；Core／UI 联合测试编译 149.139 秒，
Core 独立配置编译 79.194 秒，收据确认源码稳定。Core retained-opening 八项全部通过，
包含本轮新增三项。UI retained-opening 七项实际六通过、一失败，停止后续 EUI、
Cold 和原项目 readonly，不把未执行的组计为通过。

r30 仅在失败用例加入数字诊断，保持原生产文件、fixture 和断言。单项实际失败，
源码稳定：24 B Unicode 文本、1,454 B 正文的 registry／IR／全部资格均成立，
完整 stage 投影 494,387 B，高于原成功费用 456,340 B，差 38,047 B。返回成功报告但
`usage=None` 正是防止新计量提高旧费用的守卫，不能为此把守卫改成 opening peak。
原测试错误要求所有简单小输入都必须得到费用信用；经独立复核，仅修正测试 oracle，
小 Unicode／数字仍要求成功、完整 canonical 和 IDs 一致，任何 Some 仍须正且不增费。

r31 保持两项 65 KiB 普通／全换行大文本必须实际 Some 的强制门。UI 七项再次实际
六通过、一失败，源码稳定；失败的是普通大文本：文本 66,560 B、正文 67,990 B，
registry 与 IR 证明均成立，stage 投影 2,086,643 B、高于原费用 1,787,060 B，差
299,583 B。生产没有为了通过该断言降低费用或扩大预算。

后续最小候选处理两份 canonical 输出的真实 Vec 增长：沿原视图和 serializer，
只给 retained 原生验证增加私有容量提示；只有实际初始／最终 capacity 相同、完整
字节相等且原字节 canonical，才可按各一次分配计量。其它容器的累计增长公式不变，
公开 encode、原费用守卫和大文本强制门保持。该候选尚在实现，未计为运行通过。

原件为本任务 `qa/*-sol-r29`、`qa/ui-usage-diagnostic-one-sol-r30` 和
`qa/ui-retained-seven-sol-r31`。r29 与 r30 首红记录为测试假设错误；r31 大文本门仍是
未通过项。原来的 Full 冷恢复、fresh 520、真实 IDB 与 CLI 继续待验。


## r32–r35：实际局部通过与完整冷开限制

r32 私有 canonical 容量提示及相关默认／all-widgets 精准验证合计 111 项通过；
原 18,103 文件项目的完整只读冷开仍因 stage 预算失败。r33 对项目中的四份实际
RawBody 诊断，发现三节点大文本的真实投影仍高于旧费用，保守返回 None 正确。

r34 只收紧已有费用模型的两个实际计量边界：StoredSlot 按真实字段数量计数字，
真实空 children Vec 不计不存在的 heap capacity，非空容器保留原累计增长上界。
精准十一项和四 Raw 诊断通过；三节点大文本实际获得 Some，stage 为 1,783,266 B，
低于原 1,911,180 B。完整只读冷开仍失败，不能据局部费用降低计 Cold 通过。

r35 将同次原完整 decode 的文档、实际 registry 与 budget 封装成私有不可替换输入，
供未改文档的 build 复用该次 tree 校验；公开／Custom 验证保留原路径。实际工作为
一次 tree、两次 lower、一次 build，各条边仍按真实 parent descriptor 支付。
all-widgets 编译 23.017 秒通过，retained 十一项、allocation 两项、原 oracle 十五项
合计 28 项通过，四 Raw 诊断一项通过。三节点大文本实际 stage 为 1,448,610 B。
这些用例的收据均确认源码稳定。

r35 原项目完整只读冷开实际一项失败，33.67 秒，源码稳定；18,103 个文件前后完整
hash 一致，三项 ExactState 标记均命中。此时已执行 547 次 Full 原 reducer，目标
current／frozen 共 650 次。失败 escrow 请求 stage 40,354,944 B，剩余 37,037,047 B；
resident 请求 25,030,328 B，剩余 32,073,401 B。已准入 stage 总计 2,110,446,601 B，
其中 retained opening 743 次共 728,588,726 B、Full 547 次共 682,902,150 B。
终点差额不是完成剩余 103 次原因验证的总费用，也不能据此承诺 resident 最终足够。
原件保存在本任务 `qa/*-sol-r32` 至 `qa/*-sol-r35`；旧失败收据完整保留。

## r36：封闭 UI 纯语义成功证明候选，尚未运行

在 r35 实际 stage 归因后，新增限定范围的进程内证明，具体合同与发行／失效规则见
[计划第七节](r4d-full-candidate-plan.md#7-封闭-ui-opener-的进程内成功证明)。
原完整 Adapter opener 独占实际 decode／build 结果，Root maps／snapshot／metadata／
预算全部成功后，以原 canonical 测量写流 Compare／Count 完整原输入，再发行私有
OnceLock 证明。普通低层 open、结构 transition、值 Clone 与所有派生修改无证明；
同一不可变 Root 的 Arc 句柄可保留。每次消费仍核完整当前 hash／长度、owner、
codec／schema／版本、Budget、静态 registry／feature／Theme recipe。

本候选仅覆盖五类实际原生工厂、全 visible、空 CSS／作者 attributes／资源／附件／
public slots／plot／引用的封闭文档。它证明固定作者规则下的语义可建性，不重采样
临时 Widget UUID、资源分配失败或字体缓存清理。通用可变 Adapter 和任何不匹配条件
继续原完整重核；原 opening upper、work、权限、物理来源、650 次原 Full reducer、
完整双 Diff 和总池均不变。新增 inline 证明槽与检查 frame 显式计量，没有持久成功位。

目前为实现与独立源码审查阶段；新增六项发行／失效回归、四实际 Raw 诊断及原完整
只读冷开均尚未运行。必须先通过这组，再推进 fresh Full 520／Core None 长历史、
真实 Chrome IndexedDB、最终 CLI 新 PID 与 main 既有能力保留门。此处不记编译、测试、
运行或合并通过。


## r36–r37：封闭证明实际通过，完整冷开转为 resident 阻断

r36 首次测试编译在 cfg 测试文件报 E0599，原因是缺少
`ProjectDomainWorkingState` trait import；未运行测试。r37 仅补该 import，
其余 25 项冻结文件不变，原静态 22 文件及 65 个 P5 来源绑定保持。
UI 编译 12.28 秒、Core 编译 79.79 秒通过，收据确认源码稳定。

r37 UI retained 十七项、allocation 两项、codec 五项、原 oracle 十五项，共
39 项通过；Core generic 八项、root 四项、Cold 十一项、context 四项、trace
两项，共 29 项通过。四实际 Raw 诊断一项通过，正式调用的四份 actual_usage
均为 Some，stage 均为 400 B。诊断额外重算的原完整 A 路径费用不计作正式 C
调用费用，也不能以局部命中声称完整冷恢复通过。

原 18,103 文件项目完整只读冷开仍实际失败，33.95 秒；源码稳定、全部文件前后
hash 一致，三项 ExactState 标记均命中。已执行 565／650 次 Full 原 reducer。
下一 escrow 的 stage 请求 40,354,944 B，剩余 729,980,740 B；resident 请求
25,030,328 B，剩余 24,726,044 B，当前阻断轴转为 resident。终点差额不能代表
剩余 85 次工作的总费用，也不能直接与不同执行终点的旧轮次比较退化。

resident 归因中，Full 565 次共 81,406,895 B，settings 共 42,548,769 B，
codec 共 36,188,656 B。后续限定候选是同一 Cold 作业中，在 frozen 逐条完成
原独立构造、reducer、当前规则、完整 after、双 Diff 与 expectedRef 后，共享
current 已付费的两份不可变 Diff payload；合同见
[计划第八节](r4d-full-candidate-plan.md#8-独立-frozen-验证后的双-diff-数据共享)。
原外层 requirements、estimated charge、producer、StoredEntry 与 cause 步骤
保留原顺序；共享不给这些检查任何验证信用。

原临时分配的 stage／work 与 peak 保持，只有本条真正新增的 resident 按独有
shell／handles 计量；没有已消费费用退款。可选扫描与 native 比较仅使用原成功
work 之外的余量，不足时回原路径。此候选仍在实现／独立审查阶段，尚无新运行
信用。fresh 520、Core None 长历史、真实 IDB、CLI 新 PID 和最终 main 合并门
均未因本轮局部通过而解除。

原件位于本任务 `qa/ui-raw-usage-four-sol-r37`、
`qa/ui-allwidgets-full-readonly-trace-sol-r37`，以及对应 UI／Core 精准组收据。


## r38–r42：共享专项与原项目冷恢复实际通过

双 Diff 数据共享及原构造费用分离完成后，Astra 对冻结 Core／Cold 和新增 N
专项实码审查未发现 P0／P1；该结论没有替代运行。随后实际门禁保留了三类首红：

- r38 格式检查发现旧“最近 fn”解析把 Compare writer 的外层序列化调用误归到
  已结束的局部 `flush`。r39 改用真实函数 body span，逐项纠正 16 个调用归属；
  Serde 调用总数仍为 812。r40 只同步两处旧测试的模块级 rustdoc 归属期望，
  显式 token inventory 仍必须排除文档伪调用，伪登记仍必须拒绝。
- r40 Core 测试编译发现新 N fixture 对 enum 错误访问不存在的 message 字段；
  r41 只改为严格匹配正式 `Command(ProjectCommandError)` 再核原拒绝文本。
- r41 Core 六项在 fixture 初始化时因无 namespace 的 `x` 全部失败；r42 仅将
  kind／property 改为最短合法 `a.b`。费用公式和生产断言均未改变。

r40 完整 checker 自测实际通过，304.068 秒，内含 explicit 十二项和全部四十一组；
P5、inventory 十二项、声明图二十一项通过。新增实际修改的自测文件纳入后，静态
来源共二十三项；P5 来源为七十一项，Role 二十二／holder 十六，仍 BLOCKED 且
不授权 deletion。后两次 Rust cfg 修复未改变这些静态输入，按精确来源继承。

r42 Core 编译 71.598 秒、UI 缓存重绑定 1.109 秒通过，scope 为完整 code。
精准实际通过八十七项：Core 四十八项、UI 三十九项；Cold 十五项已包含新 N
四项，未重复计数。Core 覆盖真实 Arc 共享、COW、不同 capacity、Weak／非唯一、
NaN／正负零 wire 边界、原 work floor 和短名称大量 NodeRemoved；N 四项覆盖
M 完整成功后原鲜 Diff 缺失／损坏、当前规则拒绝及十二次原构造正对照。

原 18,103 文件 Full 项目的完整 ReadOnly 冷开实际一项通过，38.83 秒；所有
文件前后 hash 一致，三个 ExactState 标记均命中。公开查询为作者 revision522、
2,382 bytes／三个 node，Published revision15，Undo325／Redo0，history charge
67,089,425；三百二十五个 producer CID 的 details 均已正常 Expired，covered537
等于 physical last537。成功路径没有打印五轴余额、Top 或 Full 实际次数，故不
宣称具体剩余数字或实际 650 计数。原件在 `qa/ui-allwidgets-full-readonly-trace-sol-r42`。

## r42 最终 Native 长门：UI Full 通过，legacy None 尚阻断

fresh all-widgets UI Full 长门实际一项通过，391.46 秒，完整 code 源码守卫稳定。
两轮各 260 个 Full effect，十二次真实自然 CP，五百二十个原 CID facts 均核验；
正常历史准入裁掉一百九十九条旧前缀，Undo325、charge67,089,425。测试包含最后
冷重开、继续编辑和保存，不能把此前旧轮次的暖状态当作此通过。

成功项目的创建前目录清单、唯一 Backend 差集、实际 test／capture PID、argv、
artifact SHA、lsof、birthtime／mtime 与完成区间均已绑定。进程均退出后，记录
关闭项目 18,162 文件和空 user-state 目录的完整清单，保留原源数据不作 CLI 写入。
原件在 `qa/ui-full-final-native-sol-r42`，包含 receipt、project-binding 与
closed-source-inventory。G7 准备件现要求 Native／CLI 完整 code guard 严格相等，
不会降级为排除 Core cfg 的 ui-tests scope。

随后 Core legacy/None 长门实际一项失败，118.48 秒，源码稳定。首轮 260 次
接受与自然 CP 已完成；原 8 MiB 条件在 seq219 触发，cached／physical covered
均为219，physical last260。ReadOnly 冷开在 history ledger reuse 插入计量耗尽
stage：request11,242 B、remaining7,413 B；该 caller 累计143,607次，admitted
1,971,835,888 B。它没有通过，不能由 UI Full 通过抵消。原件在
`qa/core-none-final-native-sol-r42`。

下一片仅按[计划第九节](r4d-full-candidate-plan.md#9-legacy-none-冷恢复的单调目录累计分配计量)
修正三张 new-empty、只增不删目录的累计 node stage 上界，保留原 work、验证和
全部总池。此后仍需先通过原 B，再用最终同源码重跑 A、重新绑定 G7 来源；上述
r42 A 保留为该候选的成功证据，不冒充后续改变源码后的最终来源。保留能力 C、
真实 Chrome IDB、CLI 新 PID、最终 main 保护与合并门尚未完成。


## 合并前收口决定

2026-10-30 用户补充要求：先收口并尽快合并，全面代码审查及 P4／P5／P6 开发放在
合并后。后续按[计划第十节](r4d-full-candidate-plan.md#10-合并前收口范围2026-10-30-用户补充)
执行；不再将新增优化或完整平台矩阵扩展为当前合并前置。

r45 已保留真实 None 520 项目并完成只读取证，17,277 文件前后 hash 全同；其
resident 失败仍是失败。分项实际为 ledger_facts 88,434,688 B、scratch facts
31,706,880 B、scratch pending2,995,200 B。catalog.entries 在当前源中确为 Vec，
但不在 Top12，不能把通用 tree helper 的费用推给它。

当前 r46 只收束两张受控 scratch 的留存结算，不改变 mixed ledger、事实验证或
原 work／stage／峰值。Astra 对最终两文件未发现 P0／P1。最终候选 Core 锁定编译
实际通过（82.127 秒），reuse 十三项全部通过；保留 None 项目只读诊断实际完成
（17.442 秒），但明确输出 `result=error NOT_COLD_PASS`，仍未冷开成功。

本次失败在 `load_entry_reuse.rs:204` 的 mixed `ledger_facts` 增长准入处：requested
263,296 B，remaining114,365 B。该 caller 累计 admitted100,198,656 B；不能将此
累计费用等同于 allocator 峰值或直接据此减少收费。17,277 个原项目文件前后 hash
全同，诊断未修改源项目；文件不变和 ignored 测试一项通过均不能替代冷开通过。
原件为 `qa/core-compile-sol-r46`、`qa/core-reuse-thirteen-sol-r46` 与
`qa/core-none-readonly-closeout-sol-r46`。

该已知限制目前仍阻止把 D1 整体标为验收通过。收口继续进行主线能力保留、文档、
格式与必要编译检查。用户随后明确选择先修冷重开阻断再合并，不带此失败合入 main。
旧 Full 520 通过和后续未跑平台仍分别保留，不冒充最终候选的完整平台验收。

收口另发现 Bootstrap 已为 v3，而 db 测试的独立 wire oracle 仍为 v1；实际首红
为三项通过、七项失败。仅同步 cfg 的独立字面量为 v3，保留 unknown field／非
canonical／未知格式原拒绝原因，并明确增加旧 v1、v2 与未来 v4 的拒绝覆盖。
修后 `project_layout::tests` 十项全部通过，原首红不覆盖。生产格式未因此变化。

冷开最终修复限定为[计划第十节的两个精确 no-op](r4d-full-candidate-plan.md#冷开阻断的最终限定修复)：
只省去账本和来源库存都已完整继承的重复 Object fact carrier。两个独立复核均未
发现该局部实码的 P0／P1；原物理鲜读、强浅信用、虚拟事实、冲突拒绝和 mixed Vec
原收费保留。此处仅记录修复合同与源码审查，实际冷开和回归结果待后文收据。

r48 编译及 reuse17／boundary6 共二十三项全部通过，保留项目的冷开越过原
resident 失败点后仍在 1,000,000 visits 上限拒绝，未计冷开通过。r49 仅用 cfg
调用点诊断定位实际访问：Index.get571,707、物理 CAS read197,352、保留的原
define no-op visit127,731、其它 define58,647、Index.entries30,394。诊断开启 Cold
归因的临时 `matches!` 条件触发严格格式 profile 首红；仅按明确诊断授权取证，
源码和差异另存，随后恢复正式候选的原诊断条件及 profile，不将静态首红记为通过。
两轮取证均保持原项目 17,277 文件 hash 全同。

r50 的访问修复先将 `EntryReuse::new` 的旧映射子集校验由“枚举旧键后逐键从根 get”
改为两份已验证、有序 Index entries 的线性归并，继续比较每个完整旧 key／ObjectRef。
缺键或完整身份不同仍回退，新额外键仍允许；后续逐 cause 的双 get 与所有鲜读保留。
两份临时借用 Vec 在构造前预收完整累计增长费用与比较 work，保留原 entries 节点
visit 和 stage，不手工删除 visit，不改总池，不退回丢弃 carrier 的费用。

r50 编译及 reuse17／boundary9 共二十六项通过，但同一保留项目仍在 visits 上限
拒绝。r51 继续复用本 state 刚完成的子集证明：将已付费的旧行 Vec 移入私有
`RetainedImageMappings`，同时借用绑定原 before／current Index。后续同指针对
已知旧 key 用预付 work 的二分查询，不再访问两棵树；未知旧 key 仍查当前树，
保持 `None == None` 的原含义；任一指针不同均按原顺序执行两次 get。

该载体仅活在当前 state 的 `EntryReuse` 内，没有新增 Index API、持久身份或跨
state 验证信用。原 Vec 不 clone，新 shell 由原 `sizeof(Self)` 收费覆盖，未降低
任何实际节点费率或总池；物理材料仍鲜读。此处为限定实现与独立审查记录，运行
结果须另列，r50 首红及所有原项目 hash 守护继续保留。

r51 的访问修复通过二十八项短回归，但原项目随后在 `reference_resources.rs:154`
耗尽 resident（requested7,180 B／remaining4,877 B），仍未冷开成功。实际最大
分项是三张临时 append-only 标记树，累计101,816,715 B。r52 只改变这些标记的
内部表示：沿原不可变 HistoryLedger Map 的真实 inorder rank 建立一块至多每行
16 B 的数组，分别记录 plan epoch／强度、当前 state 鲜读和已完整验证事实强度。

排名与原 Fact 由同次真实树查找返回，数组绑定 source root／project 与实际 len；
不能用相同长度或相同 key 集合替代根身份。新 state 从零初始化，source 换根时
新建全零数组；若整块分配在当前余量内不可行，在扣费／分配前回原完整 loader。
分配、清零、查找及比较均在原池预付，失败不退款。物理读取成功才置 fresh 位，
整个计划的完整事实预检全部成功后才统一 OR 升级事实强度；epoch 不清除同 state
已完成的鲜读和事实信用。Actor Request 的终门仍核来源完整引用及 fresh 位。

旧三张生产标记树已移除，没有并行的第二份标记权威；通用 append-only helper
及其原回归保留。该变化不增加 wire、Role、持久 ID、Index API 或跨 state 验证
信用。新 rank 实现也纳入现有 fail-closed P5 来源登记，因此来源从七十一项增为
七十二项；Role 二十二、holder 十六、BLOCKED 与 deletion=false 均保持。以上
记录表示本片实现边界，实际冷开及完整原流程通过仍须由最终测试证明。

r52 编译与 reuse23／boundary11 共三十四项通过，原项目继续到 visits 上限后
拒绝，仍不记冷开成功。r53 将“整批已经完成的完整 Fact 比较”以私有只读
`CommittedPlan`／`CommittedFact` 返回；facts 私有化，借用在回执有效期间冻结
正文和来源 Map。完整 Object 由此省去第二次相同 Map 查找／Eq／define 判断，
而不是保留重复操作后少收 visit；普通 define 及其费率未改。

回执仅从整批 commit 成功入口产生，消费时仍核同一 source root／project，并
独立执行 coverage 完整引用检查；虚拟／浅事实继续原追加。两项新回归覆盖异根、
部分鲜读、事实变化及工作不足均不发有效回执。为后续失败取证，原 Native test
visit 诊断以普通 OR 同时支持 Hot256 与 Cold1M；严格 checker 的三个精确 token
literal 同步该唯一条件，宏豁免与检查算法未变。源码与静态独立复核未发现 P0／P1，
实际编译、三十六项短回归和原项目结果由最终收据决定。

r53 编译、三十六项短回归及诊断谱系三项通过，但同一项目继续后在 stage 拒绝。
通用 tree helper 的实际 admitted 为1,587,012,944 B／89,437 次；总 stage admitted
2,147,445,367 B。r54 经全量所有权审计，只将另两张空表建立、无删除／clone／
导入的 `EntryReuse.entries` 和 `RetainedCauses` 接入原 append-only 前缀付款：
任意前缀已付节点上界覆盖该表全部累计 node 分配，旧 worst work 先付且保持。

entries／remember 保留重复拒绝；try-reuse 原允许替换，故用独立
`insert_or_replace`：Occupied 只原位替换，无 node 分配费或退款；Vacant 先付
同表 Native 前缀增量再插入。RetainedCause／Action 的独立 payload 费用保持，
八处构造仍新建空表。`resolved` 混有其它写入口，完全保留原算法。两项新增回归
核工作不足、替换、分裂边界和新表从零付款；源码独立复核未发现 P0／P1，运行
结果待最终收据，不将任何此前失败的 ignored 一项通过记作冷开成功。

r54 编译及三十八项短回归通过，同一项目仍在 visits 上限拒绝；实际 Index.get
440,467、物理 read368,163、普通 define107,857，文件 hash 仍全同。r55 继续使用
既有同对 Index 子集载体，覆盖尚未接入的 `try_reuse_image` 双查询及
`Images.image_reference` 已知旧行查找。完整旧映射直接提供已证明的完整 Ref；
新增／不存在 key、不同指针仍按原语义查询，缺 prior 行不能取得 image 复用。

查询与 Ref 副本先付 work，临时 key 使用已有受控 formatter 并在 await 前释放，
没有新 heap 的 Ref 载体。无 EntryReuse 的原 Cold 分支不改，owner／profile／
物理鲜读照旧；两项新增回归核身份、缺键、回退和预算。Index.get 仅增加 Native
test 的 caller 归因属性，查找和费率不变。源码独立复核未发现 P0／P1，实际四十
项回归与冷开仍以最终收据为准。

## 快速安全收口

2026-10-30 用户最新指示：“以快速安全收尾为目的，有问题，我后续统一分析，设计。”
本次据此停止继续扩展冷开优化。候选采用已完成源码复核、编译、四十项专项及
静态检查的 r55 生产代码与 r56 有界归因诊断；完整 code guard 的 3,602 个来源
逐项与 r56 编译收据一致。所有预算总池、权限、格式与历史断言保持，不扩池过门。

**已知未通过：legacy／None 520 次真实项目的 ReadOnly 冷开仍会 BudgetExceeded。**
r55／r56 均在 decoded resident 拒绝；后者 requested544 B／remaining541 B，
不能据差额把问题解释为只缺三字节。类型归因前三项为 HistoryNode29,631,938 B、
Image24,161,202 B、IndexNode22,827,982 B。原项目 17,277 个文件每轮 hash 全同，
未发生取证写入；ignored 诊断的 test pass 从未作为冷开通过。该容量不在本轮合并
的通过承诺内，D1 整体验收仍未完成，后续统一分析设计时必须保留此项。

R57 的 HistoryNode 元数据／native tree 复用处于未编译、未测试状态。本轮将其
六个 Rust 文件、相关文档及完整差异保全至任务生成物
`deferred-history-node-reuse-r57` 后，逐文件恢复到已验证候选，没有混入合并。
主目录原有二十九份未提交修改另有完整备份，合并时独立保留，不归入本次提交。

原件均在 `/Volumes/App/codex/cell-domain-full-d1-integration-20261029`；最终收口的
主线保留能力、共享目标、格式和文档验证以 `qa/merge-final-*` 收据记录。真实
Chrome IDB、CLI 多进程、GUI／视觉、完整复审和 P4／P5／P6 留后续，不继承为已通过。

### 最终必要验证

最终候选的新增实际执行为九十二项，全部通过，源码守卫稳定：

| 范围 | 实际通过 |
| --- | ---: |
| Core：多 owner 双向替换、Saved reader、冷恢复否证和 future | 29 |
| App：资源创建及 Blueprint v4 属性 | 11 |
| Blueprint：独立 oracle、正式保存重开生命周期、SavedReader 和动态 Pin | 9 |
| UI：结构、retained、allocation、codec 和 oracle | 43 |
| 合计 | 92 |

UI retained 的一项 ignored 单列、不计通过。r55 四十项专项、r56 诊断谱系三项与
db 修复后十项，按未变来源／依赖及仅诊断差异继承，没有重复计数。App／Blueprint／
UI libtest 最终重绑定均成功；Core／UI `memory-first-authoring`／`all-widgets`
的 wasm `--locked` 检查通过（58.306 秒），仅代表编译兼容，不代表浏览器运行。
最终格式、P5、docs、fmt、工作树及暂存区 diff 检查通过。汇总为
`qa/merge-final-summary.json`，包含十六组独立收据、计数、秒数和继承／未验证范围。

本轮据此完成代码收口并合入 main，不扩大为 D1 整体验收或新容量承诺；已知失败
和后续统一分析设计范围按上一节保留。
