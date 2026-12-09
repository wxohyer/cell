# 三编辑器单属性事务局部化设计

> 格式代际说明（2026-10-04）：本文保留当时设计与数字；其中旧格式兼容、epoch 屏障和迁移方案已被[当前格式基线](format-baseline.md)取代，不是当前可调用 API。

> 当前实施状态以[纠正记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/property-refactor-correction.md)为准。
> 下列 R1a–R7g 叙述为早期过程记录，未通过完整验收；其中关系证书和 Journal 会话接入已撤下。
> 2026-10-06 清理进一步删除未接入的 `cell_project::delta_journal` 协议模型与独立写入助手；
> 下文 R7 系列 API 均为历史记录。当前持久发布与作者恢复帧见 [cell_project 架构](../../project/docs/architecture.md)。

日期：2026-09-19。状态：**R0 外部变更基线修复已实施；R1 尚未开始，未取得优化后性能数据**。

依据：[三编辑器 Release 实测](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/three-editor-release-audit-2026-09-19.md)。
本次源码核对基线为 `main@b451a483c7326bac8ca57627ebbe3dcb11e3cdd0`；审计中的产品性能
基线为 `a82c95a68c2c53afe1e028721cb2dcbe240a6f5a`。本文没有重跑或改写审计数据。
施工顺序与验收门禁见[实施计划](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/three-editor-property-refactor-plan-2026-09-19.md)。

R0 已先修复启动时部分发布回执造成的 `ReloadAvailable` 误报：Watcher 保留完整的启动磁盘
扫描，只用回执覆盖确实列出的路径；对应回归覆盖部分回执、正常启动和回执路径的后续外改。
这项修复不计入单属性性能收益。

R0 的性能基础还加入了 `cell_perf::CommandPerformanceReport` 和 `CommandTimings`，固定命令
身份、完成数、fallback 原因及局部计算/耐久/视图边界。它目前只负责报告数据和完整性判定，
未接入实际 Project Command；不得用报告模型存在来声称已经采集新性能数据。

R1a 已在 UI Schema-3 文档中加入瞬时 `LayoutIndex`，语义快照一次建立父节点、Slot 和子序号
索引后复用；它不改变持久格式，也不代表 R1 的完整局部事务已经完成。完整 decode、校验、
编码、项目历史和耐久发布仍属于后续阶段，当前性能只能作为结构改造的中间证据。

R1b 增加 `LayoutPropertyDelta`，覆盖 name/text/visible/attribute 的旧值、新值、逆操作和
陈旧候选拒绝，并让 Schema-3 属性写入通过该类型安装。它仍在完整领域校验和发布前运行，
因此当前提交验证的是可逆性与身份安全，不是完整事务延迟。

R2a 已将 `db::OperationHistory` 接入准备/提交计划：普通执行、Undo、Redo 在隔离候选状态上
先应用，耐久发布成功后才安装历史条目或移动游标。R2a 消除了项目会话对整条历史的候选复制，
但候选 `ProjectResourceState` 和完整 ChangeSet 仍可能复制，状态根局部化仍待后续 R2。

R2b 为普通领域属性修改增加了直接的 `ProjectChangeSet` 构造：只记录目标 working copy 和
确实变化的依赖集合，不再先复制完整 `ProjectResourceState` 再逐集合比较。没有新增领域依赖
的标量修改不会复制完整 dependencies；带依赖的修改仍显式携带前后集合并承担相应成本。

R3a 增加会话内关系证书和根影响闭包。证书绑定主体、策略摘要和适配器集合；普通修改只重验
修改根及其反向依赖根，未受影响根复用证书。证书同时保留已验证对象摘要，局部验证仍会单独
复核这些对象的 CAS 完整性；外改、恢复、策略/适配器变化和主体变化会使证书失效并回到全量验证。

R4a 为 UI Schema-3 的简单属性回执增加原位语义补丁：name/text/visible/attributes/Slot 等
支持的 `PropertyChanged` 会直接作用于已加载的 `LayoutDocument`，保留节点身份和当前选择；
结构、NodeAdded/Removed、连线或未知属性自动回退完整刷新。项目权威回执、revision、dirty 和
失败语义不变，补丁只在 Applied 已确认后安装。

R6 基础门禁补充了 Native/Web/Remote 能力矩阵，明确未知耐久能力返回 Unsupported 或
RecoveryRequired。R7 协议模型 `cell_project::delta_journal` 已提供带校验和的 Prepared/Committed
记录、连续序列、恢复时的 prepared 尾部裁剪和状态转换测试，但尚未替换旧 `.cell` 发布器；
格式 epoch、真实存储栅栏和迁移 ADR 仍是启用前置条件。

R7a 增加了通过 `AsyncStorage` 写入 `.cell/session/delta-journal.json` 的独立存储助手，并在
MemoryStorage 上验证写入、读取、校验和恢复。该助手显式要求调用者传入上下文并执行 flush，
不会被 ProjectResourceSession 默认调用；启用前仍需旧写入者屏障、格式 epoch 和断电恢复证明。

R7b 增加 `ProjectResourceSession::enable_delta_journal` 作为显式恢复门：它只在可写、支持原子
替换和 durable flush 的后端上加载 Journal，校验并裁剪 Prepared 尾部，然后持久化裁剪结果。
该门禁不把 Journal 变成第二权威，也不自动改变命令提交顺序；正式双写和恢复重放仍需独立
迁移 ADR。

R7c 将启用会话的普通 ChangeSet 和 Undo/Redo 接到 Journal 边界：先写 Prepared 并 flush，
再执行旧 `.cell` 发布，成功后写 Committed 并再次 flush。任一 Journal 边界失败都会把会话标为
RecoveryRequired；默认未启用的会话路径完全不变。Journal payload 是可审计的操作备份，不被
当作独立作者权威；真正恢复仍先经过旧发布器状态和迁移屏障确认。

R7d 在真实 DesktopFsStorage 临时项目上验证了启用、Applied、关闭重开和 Journal Committed
记录的持久读取；MemoryStorage 因 durable flush=false 会被明确拒绝。该证据覆盖实际文件后端，
仍不等同于断电测试或 Web 浏览器关闭重开测试。

R7e 将 Journal payload 改为可反序列化的 `ProjectResourceOperation` Delta，并提供方向和原子
应用/回滚校验；普通 ChangeSet、Undo/Redo 都写入该形态。恢复 API 只返回经过校验的 replay
payload，是否应用仍需比较当前 Head、precondition 和旧发布器状态，不会在打开时盲目覆盖作者状态。

R7f 增加可信 Principal 驱动的 `recover_delta_journal`：只有当前 root hash、revision 连续性、
typed Delta、关系验证和旧发布器持久化全部通过才安装恢复结果；恢复成功后清空瞬态历史并刷新
关系证书。任何 gap、precondition mismatch、payload/关系/持久化失败都会保留 RecoveryRequired。

R7g 在 DesktopFsStorage 临时项目中验证了 committed typed Delta 领先作者状态时的真实重放：
Session 重开后校验 precondition，应用 SetFolder Delta，经旧发布器发布到 revision 1，并在内存
状态中观察到恢复结果。该测试不覆盖断电，但证明了跨进程文件 Journal → typed Delta → legacy
publication 的完整路径。

## 1. 结论和目标边界

采用一条正式命令链：**会话托管的类型化文档 → 局部可逆 Delta → 局部项目候选和关系证明
→ 现有耐久发布 → 安装权威根与历史 → 原位更新界面**。

主要工作是消除随文档、项目和历史规模增长的重复计算，不是调整线程数量或把保存推到后台。
继续演进 `ProjectResourceSession`、`ProjectChangeSet`、`db::OperationHistory` 和现有
`ProjectCommandResult`；不另建 Editor 私有正文、事务、撤销或成功回执。

用户的“ms 级别以下”按 **小于 1 ms** 制定目标，但必须同时区分：

| 指标 | 计时边界 | 本方案承诺方式 |
| --- | --- | --- |
| `local_edit_compute` | 正式命令参数/目标解析、授权、基线核对、局部候选、正反 Delta、关系证明检查、发布后权威安装及本次局部界面投影的互不重叠计算段之和 | 暖态普通单属性：P50 ≤ 0.35 ms、P95 ≤ 0.75 ms、**P99 < 1.000 ms**；目标，待实测 |
| `legacy_transaction_wall` | 与原审计完全相同：每次 prepare 与 apply 各自墙钟区间先相加；两段之间的调度间隔另计 | 保留同口径对比；不得用上行的数字替换 |
| `command_wall` | 语义确认开始，包括请求构造、任务排队、存储、同步和回执返回 | 全链路报告；阶段一不承诺 < 1 ms |
| `receipt_to_view_compute` | 当前文档收到 Applied 到局部控件/渲染属性安装并标脏 | 纳入第一行；布局、文字整形和 GPU 工作另计 |
| `confirm_to_view_wall` | 语义确认到对应作者 revision 的局部视图安装，含回执等候 UI 消费的排队 | 防止计算很快但画面长期停在旧版本；另报完整墙钟 |
| `input_to_present` | 实际输入到显示器呈现 | 单独窗口验收；CPU 提交、GPU 完成和 present 返回均不冒充上屏 |

第一行是**同一次真实正式事务的计算分量**，不是完整修改完成的墙钟延迟。旧持久路径的整文档
编码、全量存储验证等开销单列为 `legacy_publication_cpu`，也必须计入完整事务，不能归为
“磁盘等待”藏起来。所有互斥阶段先按单次命令合计，再求分位数，不能相加各阶段 P99。

原报告最小文档事务 P50 仍为 7.8–10.2 ms，并保留约 8–9 次原子文件写与文件/目录同步。
所以在保持当前成功语义时，不能保证“含耐久确认的整个提交 < 1 ms”。若这也是硬性验收目标，
必须增加第 10 节的独立持久协议阶段并在指定硬件上证明；不达标就明确记为未达成，不能改名验收。

### 适用负载

首批热路径为 Blueprint 数值/布尔值/节点位置、UI 单控件属性（含字号）与单条 Slot 宽度、
Scene 叶子实体 TRS。参数值 ≤ 256 B、单文档、局部写集 ≤ 16 项、层级深度 ≤ 32，且不改变
资源引用或图拓扑。严格时延门禁覆盖 1/100/1,000/10,000 对象和实际 Workbench 三领域注册。
初始规模门禁使用原报告的 1/100/1,000 夹具，10,000 作为最终验收档位。

全局 CSS、批量/结构修改、父级变换影响大量后代、重新导入、更换高扇出资源、第一次解析及
迁移属于有明确影响面的慢路径。它们必须正确且可中断准备，不伪装为本次的单属性常数成本。
UI 字号/宽度仍可能使祖先和兄弟重新布局：< 1 ms 覆盖属性安装和准确失效标记，**不声称整个
布局或整帧永远 < 1 ms**。真实布局、文字整形、渲染和排队必须同时出报告。

## 2. 已测瓶颈与源码落点

| 基线现象 | 已测事实 | 直接改造点 |
| --- | --- | --- |
| 1,000 节点 Blueprint 改值 | 事务 P50 71.224 ms；Adapter P50 55.390 ms | `blueprint_editor` 中完整反序列化、快照和 Diff；节点/Pin 查找索引 |
| 1,000 控件 UI 字号 | 事务 P50 656.881 ms；两次 snapshot 详细样本合计约 408.634 ms | `ui_editor` 的 parent/Slot 全树扫描、完整语义投影和重复 build 校验 |
| 1,000 控件 UI Slot 宽度 | 事务 P50 779.756 ms；`ui.child_links` 携带全部兄弟数据 | 对稳定父子边做元素 Delta，不以两条 Diff 作为局部性证明 |
| 1,000 实体 Scene Helper | 事务 P50 168.678 ms；事务及回读中 decode 46 次 | 授权后的同版本类型化读取，Helper 不再往返 JSON |
| 活跃 Scene 只有一个实体，增加未改 1,000 实体文档 | 直接事务 P50 从 7.813 增至 35.096 ms | 全项目关系校验和全状态处理必须按真实影响面裁剪 |
| 修改后展示 | UI 1,000 控件字号回读总计 P50 784.712 ms | 消费已有 Semantic Diff，不整体 `set_document`/重建 Widget 树 |

上述数字分别来自不同测量边界；不能把 Adapter 中位数、事务中位数和详细样本均值相加。

已核对的入口：

- [领域协议](../../project/src/domain.rs)：`apply_action` 接收/返回整份 bytes，约束了现有热路径。
- [领域事务](../../project/src/transaction.rs)：复制工作副本和项目状态，再 `from_states` 生成操作。
- [项目历史](../../project/src/history.rs)：prepare/apply 对完整 state 序列化哈希；提交复制 state/history；
  持久成功后才安装权威状态。
- [关系门禁](../../project/src/relation_validation.rs)和[关系遍历](../../project/src/domain_relations.rs)：
  全候选、所有启用关系校验的根；同时验证保存基线和不同的作者正文。
- [UI 布局文档](../../editor/ui/src/layout_document.rs)：已有 NodeId 映射，但 `parent_of`/`layout`
  仍扫所有边。[布局 Adapter](../../editor/ui/src/layout_adapter.rs)逐节点调用，并投影完整 children。
- [应用控制器](../../app/cell_editor/src/project_controller.rs)、[UI 作者视图](../../frontend/ui/src/author_view.rs)：
  通用刷新使局部编辑重新读取/重建正文，busy/revision 变化可能取消正在编辑的输入。

## 3. 保持不变的合同

遵守[输入、命令与作品权威契约](editor-interaction-command-contract.md)：

1. 人机输入形成设备无关意图；GUI、Agent、CLI 最终调用同一 Project Command。
2. Draft Update 不改作品 revision、dirty 或 History；确认一次事务，取消不写作品。
3. `prepare` 只产生隔离候选，不发布权威状态。本文称其 `CandidateReady`，不叫 Applied。
4. `ProjectCommandStatus::Applied` 继续只在耐久发布完成后返回。此前的临时视觉覆盖标明未确认，
   不能作为其它正式命令的作者基线。
5. 版本冲突、权限降级、旧 SemanticRef、退休 ID 和丢失依赖仍拒绝。应用重验原 expected revision，
   不为了减少冲突偷偷换成最新 revision。
6. 迟到 Applied 必须更新原项目的历史与状态；未知写结果进入恢复/结果核对，不盲重试。
7. Native/Web/Remote 保持相同领域规则。平台只处理调度、字节存储、租约和耐久能力差异。

注意：[旧事务图](project-session-explorer.md#事务模型)将隔离候选执行阶段也命名为 Applied。
本次以源码的外部 `ProjectCommandStatus::Applied` 为准；实施时同步澄清旧图用词，不能借它
把耐久确认前移。

## 4. 会话托管类型化状态

以下类型和方法均为**建议接口**，不是声称仓库已有的 API；签名在第一批原型中定稿。

| 建议对象 | 所有者 | 职责 |
| --- | --- | --- |
| `DomainDocumentRoot` | 领域实现，ProjectSession 持有 | 不可变类型化作者根、稳定 ID 索引、schema 与已验证标记 |
| `DomainDelta` | 领域实现 | 受影响字段/元素的旧值新值、读取集合、正反操作、失效类别 |
| `PreparedDomainEdit` | Project 管理的候选 | 基线根、候选根、Delta、局部校验证据、完整语义结果 |
| `ProjectOverlay` | `cell_project` | Catalog/作者根/依赖/目录等 touched-key 覆盖，未触及部分共享 |
| `HistoryPlan` | 现有 `db::OperationHistory` | 预留容量、顶端操作、游标和裁剪计划；不复制整条历史 |
| `RelationCertificate` | `cell_project` | 已验证的根、依赖描述和覆盖范围，绑定权限/注册/内容版本 |

领域接口演进为 `decode_verified`、`prepare_delta`、`validate_delta`、`encode_exact_root`；
类型由 Blueprint/UI/Scene 自己拥有。Project 经对象安全的类型擦除句柄编排，不依赖具体编辑器，
也不将领域代码塞入 `cell_core`。旧 bytes Adapter 作为明确的 `LegacyBytes` 兼容路径。

同一会话中的已接受作者事实只有一份。迁移到 typed 路径后，JSON 是确切根的编码产物/缓存；
不能同时维护“可写 typed 文档”和“可写 Vec<u8> 文档”再靠互相同步。保存基线和未保存作者根
可以分别存在，但身份、dirty、各自 revision 和引用语义必须明确。

### 结构共享与索引

- 采用按记录/页共享的不可变映射，修改仅复制目标记录和索引路径。可先比较现有依赖下的
  分页实现与持久化容器，再确定实现；依赖变更另列清单并集中在 workspace。
- `Arc<整个文档>` 后 `make_mut`、`Arc<BTreeMap>` 后 clone、复制整份页指针数组都不能
  自动视为局部化；以复制字节和访问记录数验收。
- Blueprint 建 NodeId/PinId/所属节点/邻接边索引；校验单字段无需扫描 `all_nodes`。
  将作者根与 `BlueprintEditor` 中的 selection/view/run_state 分离；后者继续归视图/运行会话。
- UI 建 `child → parent/edge` 索引；Slot 归属键为稳定 `(parent_id, child_id)`，不使用易变数组下标。
  删除/换父会使旧归属证明失效；顺序另用带顺序语义的边集合保存。
  唯一名称、Grid cell、Dock region 等约束按需建立局部索引；不能因查找变快而省去冲突验证。
- Scene 复用 EntityId/ComponentId 索引，补组件所属实体、祖先/后代及引用索引。叶子 TRS 校验
  不重新检查整棵树；修改父级时按实际后代规模标脏。
- 索引只从已验证权威根建立，与内容在同一候选中更新，不能先改正文、异步补索引。

冷打开、外部替换、迁移和未知插件仍完整解析/验证。缓存丢失只影响速度，不能改变结果。

## 5. Delta、完整 Diff 和现有历史内核

### 领域修改直接生成可逆操作

首次覆盖明确的白名单操作；写路径执行如下步骤：

1. 由稳定 ID 定位目标，验证完整 SemanticRef、字段类型、值范围及原作者 revision。
2. 从基线取旧值；值相同则返回 NoOp，不产生历史或新版本。
3. 构造候选根与同一份可逆 Delta，例如 `SetNodeValue`、`SetWidgetProperty`、`SetChildSlot`、
   `SetTransform`。保存必要的旧值新值，不能通过回看当前文档推测 Undo。
4. 增量检查该字段依赖的不变量，直接发完整语义修改；不生成两个全量 snapshot 再相减。
5. 同一份 Delta 派生逆向 Diff，避免第二次遍历/编码。属性值之外的实际变化也必须描述。

仅改变一个 Slot 的新旧值，内部操作和对外语义都不得夹带整个 `ui.child_links` 数组。
当前 [SemanticChange](../../semantics/src/action.rs)没有集合元素 Patch，需在**既有 SemanticDiff**
中增加可协商版本的元素操作：集合所属完整 Ref、属性名、稳定成员 Ref、单元素前后值；插入/
删除/排序另带稳定邻接锚点。`ui.children` 未变时不报告顺序变化，`ui.slot` 的镜像变化须一致。
旧客户端不理解新变更时显式协商全量兼容查询，不能无声漏掉父集合变化。

全量 snapshot/Diff 仍作为加载/查询能力和测试 oracle。新 Delta 重放后的完整 snapshot 与旧
实现语义必须相等；这能发现“Diff 很短但漏报实际修改”的错误。

完整性对照至少包含：Blueprint title/enabled 对节点及 Pin 展示语义的影响；UI 属性不存在、
删除与显式默认值的区别；Scene 单轴修改保留其它轴，且 `scene.record` 与分解属性同时一致。
动态 Pin、名称、CSS 和绑定等操作不能仅凭“改了一个字段”进入标量白名单，须证明其完整影响面。

### 局部项目变更和历史计划

`ProjectChangeSet::from_states` 从普通标量热路径退出，保留作迁移、批量慢路径和对照工具。
直接构造被触及工作副本、依赖边、dirty 和 revision 的操作。Catalog 无实际修改时复用原根；
必须更新的时间戳和元数据仍通过局部写集体现。

`OperationHistory` 增加准备/提交计划的能力，而非替换该内核：

- 准备 execute/undo/redo 时检查预算、游标和合并规则，预留全部可能失败的容量。
- `prepare_execute`、`prepare_undo`、`prepare_redo` 只改变隔离候选；`commit_prepared`、
  `commit_undo`、`commit_redo` 在耐久发布后安装历史。这样失败不会提前清理 redo 或移动游标。
- 计划保存必要的合并结果，不复制整条 undo/redo 向量；单写者会话保证准备到提交之间历史不被
  另一条命令插入。若未来允许并行准备，必须增加历史代次 CAS，而不能复用当前计划。
- 持久化使用候选 state 与候选游标，成功前不修改当前权威栈。
- 发布成功后通过受单写者保护的根切换安装状态、History 和 revision；该步骤不得再次执行
  可失败的解析、分配或领域验证。
- Undo/Redo 应用逆/正 Delta 并产生新项目代次，重新授权、校验、耐久发布；不恢复旧 generation。
- 历史裁剪和大对象析构采用有界批次，计入总工作及内存预算；不能把无界释放移至下一帧后声称
  普通操作尾延迟消失。容量不足时显式拒绝或进入预算路径。

修正 [ProjectChangeSet::estimated_bytes](../../project/src/change_set.rs) 漏计 Semantic 正反 Diff
的问题。默认 1,000 条/64 MiB 历史语义保持；统计 retained entry、独占/共享页、Delta 和 Diff
实际持有字节，不能依靠更早丢弃历史提速。

## 6. Prepared 凭据与增量验证

### 替代整项目 JSON 哈希

不可伪造的 Session 私有准备凭据绑定：

- ProjectId、Session incarnation、expected ProjectRevision、作者 root/revision；
- 受信宿主绑定的 Principal、claims/作用域代次、权限策略代次、Adapter 注册及 schema/capability 代次；
- 关系索引覆盖代次、资源读取集合、确切 AssetRevisionId 与成员归属；
- 被写字段及旧值条件、存储 Head 和外部变更观察代次。

所有能改变这些事实的正式入口都必须推进对应代次，重新打开、策略替换、外改接收、恢复和
Adapter 变更都使旧凭据失效。不能仅用 adapter 数量，也不能只用一个 UI generation。
同进程句柄可以持有不可变根身份；远程凭据必须由服务端保存/验证，不接收客户端自报的 root。
这是替换重复全状态哈希的前提，不是取消原 project/document revision 和发布 Head 检查。
关系内容证明不能代替跨主体授权。实际根与间接读取集合所需的 `asset.view` 等能力，要由当前
Principal 重验，或复用绑定主体、作用域、策略及读集代次的授权证明；不能把另一个主体的
成功 prepare 当作通行证。权限撤销必须使该证明失效，而非等正文或 Adapter 改变才失效。

### 带覆盖证明的关系索引

不能直接把现有 Catalog.dependencies 当作完整关系证明。增量索引必须同时覆盖：

| 索引 | 内容 |
| --- | --- |
| 根集合 | 每个启用关系校验的资产；保存基线及不同作者正文分别登记 |
| 出边与入边 | 资源、确切/浮动 revision、期望 kind、领域成员完整身份 |
| 实际读取依赖 | 验证器分轮要求的 Definition → Model 等间接关系 |
| 覆盖凭据 | 已索引根清单、根版本、Head、Adapter/schema、策略代次及验证器版本 |

不改变引用、结构或成员身份的标量 Delta，可以携带领域的“不影响关系”证明；Project 只有
在主体/策略/适配器证书有效且完整索引前提仍有效时复用验证结果。保存资源、修改引用或移除
成员时，用反向索引计算受影响闭包，对该闭包重新验证；工作量允许随真正受影响数量增长。

每次本会话成功发布都会改变 Head。候选阶段同时准备覆盖证明的承接计划，在 Applied 的同一次
权威安装中切到确切 after Head，更新受影响根/读集并共享未变项。只有已验证的本次完整 Delta
和发布结果能完成承接；不能让合法本地编辑每次都废弃全部索引，也不能不分来源地改写证书 Head。

旧项目缺边、索引不完整、外改/恢复、策略/Adapter 变化、未知 Delta 类型、证明不一致都走完整
验证并重建索引，不能默许有效。由任意字符串属性携带的引用也不能自动进入标量白名单。
纯查询分页仍不能截断完整性判定。

复用逻辑关系证明不等于证明磁盘完整。现有 CAS 长度/摘要、revision 归属、保存基线与 dirty
作者双根规则、retained-object 守护继续在持久发布/重开边界生效。内存持有正确 bytes 不得
掩盖外部删除或损坏的不可变对象。

## 7. 持久发布与非阻塞界面

第一阶段保持 `.cell` 格式和恢复器：编码结果按确切不可变根复用，已知正文/对象不重复解析；
仍需全量物化的数据计入 `legacy_publication_cpu`。保留原子写、同步、Head、故障日志及
未知结果处理。该阶段可能大幅减少 600 ms 级领域工作，但不能消除当前格式的所有 O(N) 成本。
局部 HistoryPlan/逆操作首先是内存执行表示，落盘仍物化现有恢复器可读取的历史和状态格式；
包括旧语义变更表示的兼容转换，其 CPU、字节与峰值内存全部计费。不能在 R2/R4 中偷偷
持久化只有新版本才能读取的 Delta；一旦需要改变持久表示，转入第 10 节的协议评审。

单写者 Session 编排准备和发布，后台运行只能消除窗口阻塞，不算事务本身提速。事件循环不
同步等待文件系统；受版本约束的未确认视觉覆盖可以继续呈现，状态是待确认而非成功。
Applied 返回后使用其确切候选根安装权威投影，避免先发 Diff 再另行保存。

同一项目仍默认串行接受需耐久发布的命令。不为凑吞吐把一批离散作者操作压成一条事务。
发布等待期间可继续收集独立输入 Draft；队列有界并报告 Busy，不隐藏失败或无限积压。
后台检查点/GC 也应记录队列延迟和 I/O 竞争，不能只展示无后台任务时的漂亮样本。

## 8. 回执驱动的局部展示

现有 `ProjectCommandResult` 已有项目 revision，`ProjectChange::Semantic` 则缺少局部安装所需的
文档前后 revision。沿原合同补充文档身份、`before_author_revision/after_author_revision`
及兼容版本信息，或提供绑定该回执的授权增量读取；**不能把 ProjectRevision 当文档 revision**。

应用控制器根据变化类别分发，而不是任何 CommandCompleted 都重新读取所有编辑器：

| 修改 | 应更新 | 不应重新生成 |
| --- | --- | --- |
| Blueprint Float 值 | 节点值控件、Inspector、该节点的派生运行数据失效标记 | 整图文档、全部连线、整个 Browser |
| UI Label 字号 | 对应 Widget 的字号、文字测量与受影响布局标记 | 所有 XML/IR/CSS、未变 Widget、字体 atlas |
| UI Slot 宽度 | 对应父子边的 Slot、布局依赖的实际影响面 | 父 children 完整数组副本和整份作者树 |
| Scene 叶子 TRS | 目标 Transform、受影响世界矩阵/包围盒/Gizmo、渲染实例数据 | 模型/贴图重新读取和重新解码、整个 Scene 快照 |
| dirty/history 变化 | 当前文档标记与 Undo/Redo 可用状态 | 目录内容、其它文档正文 |

通过 `NodeId → WidgetId/SourceElementKey` 和 `EntityId/ComponentId → 渲染实例` 保持稳定映射。
EUI 只增加通用属性/Slot 应用和布局失效能力，不理解 Project/Scene/Blueprint 业务。
支持表之外的 Widget 或结构变化使用最小子树重建并报告 fallback，不能静默计作达标路径。

### 焦点、草稿和异步顺序

- Submitted 绑定 `command_id + project/document + draft_generation`。回执仅结束对应的旧
  Submitted，不取消后来输入的新 Draft，不因为通用 busy 标志重建当前输入控件。
- 对无冲突的新 Draft，先把 Applied 安装到作者投影，再保留其临时覆盖；若旧基线已失效，保留
  输入文本和焦点但使原 Draft 失效。用户明确重新发起时，从授权新基线建立新的 Draft；不得
  自动重基、重发旧命令，也不得由 Widget 偷换 expected revision。
- 切文档仍消费原项目 Applied，视图更新只命中原身份；关闭后到达的失败不能抹掉新文档输入。
- 重复回执不重复应用，缺号/基线不符请求确切快照；快照刷新仍保留可区分的 Draft 缓冲。
- 临时覆盖若调整视觉位置，回执安装时匹配确切坐标，避免几何/连线在最后一帧回弹。

## 9. 计算预算与算法门禁

下表是单次命令的**工程预算分配**，不是阶段 P99 的可加统计值：

| 互不重叠的计算 | 预算 μs |
| --- | ---: |
| 目标解析、授权及基线检查 | 100 |
| 领域局部修改与字段不变量 | 170 |
| 正反 Delta 和完整局部语义结果 | 80 |
| 项目覆盖与关系索引证明 | 150 |
| 应用前凭据/权限复核的计算部分 | 100 |
| 权威根与 History 安装 | 40 |
| 回执到局部展示属性/标脏 | 160 |
| 分配、派发及测量余量 | 100 |
| 合计目标 | 900 |

暖态标量快路径的结构门禁：完整文档 decode/encode 为 0、完整语义 snapshot/Diff 为 0、
全 state/history clone 为 0、无关文档读取为 0、Widget 树重建为 0。历史兼容持久物化不计
在这些快路径计数中，但必须出现在整链路的独立 CPU/字节计数里。

常规单改 Delta+逆向信息+Diff 总编码 ≤ 8 KiB，新增临时分配 ≤ 32 KiB；最终数值在固定夹具
试点确认。超过预算要定位原因，不能压缩/截断语义信息。算法应接近
`O(log N + log P + K + A)`：N 为文档对象，P 为项目索引，K 为实际变更/关系影响项，A 为实际
视图更新范围；不是对任意改动宣称 O(1)。

在历史长度 0/100/999/1000 和达到字节上限时分别采样。增加无关文档、同父兄弟和 Undo 历史
不应造成线性增长；正式数值门禁和对象访问上限见实施计划。

## 10. 若要求耐久提交本身也小于 1 ms

单独立项 **Delta Journal / Checkpoint 协议**，不夹入上述无持久格式变化的 PR。本文仅给出
协议约束和评审入口，具体记录格式、故障状态机、格式 epoch 与后端能力须另立 ADR。

候选方向是把单属性提交写成有界的可重放事务记录，减少多次全状态物化与同步；记录包含
项目/文档前后版本、确定 ID、类型化操作版本、参数/旧值条件、权限与关系前提、完整校验和及
提交边界。恢复重放已验证的持久 Delta，不能重新执行依赖当前时间、插件或外部资源的 Action。

只有记录及其提交边界在后端规定的耐久点落定后，才返回原含义的 Applied。旧 Head/Content/
Session 的一致性、存储中的 draft、资产保存版本以及可外部编辑的 Content 如何投影，必须
在协议中完整定义；不得只“加一个日志文件”再推迟原有约束。恢复先校验完整提交记录，拒绝
中间破损、代次分叉和未知 schema；尾部未提交记录按明确规则丢弃或恢复。

检查点后台建立确切持久 revision 的全量状态，经同步后原子切换根；旧日志只能在检查点、
历史、引用版本和所有保留根均安全后回收。Save/Close/Export 必须有明确的耐久栅栏。
Desktop、IndexedDB 和 OPFS 的耐久能力不同，不把 OPFS 镜像当第二权威或套用 Native fsync 结论。

Group commit 可以摊薄吞吐成本，却不能把等待时间从单次命令延迟中删掉；每个命令保留独立
顺序、错误、历史和回执。不引入未持久 `AcceptedMemory` 成功状态作为默认方案；如果将来确实
要求它，需另行变更强制合同、查询一致性、后续命令依赖、失败与关闭恢复语义。

即便缩减为一次耐久栅栏，也要先测同设备的同步下限。若栅栏 P99 已 ≥ 1 ms，则此设备上
完整耐久 P99 < 1 ms 目标不能成立；继续交付计算局部化成果，并报告完整时延实测值，不宣称
用户的耐久硬指标已经完成。

## 11. 迁移边界与风险

| 现状 | 迁移到 | 兼容与回退 |
| --- | --- | --- |
| `ProjectWorkingCopy.bytes` | Session 管理的 typed 根，bytes 为确切版本编码 | 按 Adapter capability 逐域启用；旧域显式慢路径 |
| `apply_action(bytes)` | 同一 Command 下的 typed prepare/validate Delta | differential oracle；禁止同一确认执行两次正式命令 |
| `from_states` 与整状态哈希 | touched-key ChangeSet + 受保护根凭据 | 导入/迁移等慢路径继续全量；失效凭据拒绝 |
| 全历史副本 | 原 OperationHistory 的 prepared plan 与局部逆操作 | 保留限制、游标和退休 ID；大内存释放有界 |
| 全项目关系扫描 | 完整索引 + 影响闭包 + 验证证明 | 无覆盖证明时全验，保存/重开保留原不变量 |
| 全 `ui.child_links` Diff | 版本化集合元素 Diff | 客户端能力协商，旧协议显式物化；不遗漏变化 |
| 收到回执后 `set_document` | 原 Diff/增量读取驱动原位安装 | 丢号或不支持操作才最小重建；保护输入状态 |
| 当前多对象耐久发布 | 首期沿用，二期另审 Journal/Checkpoint | 新持久格式启用前备份、旧写入者屏障和恢复证明 |

高风险是漏校验、漏 Diff、历史预算少算、旧回执清掉新输入，以及关系缓存掩盖损坏对象。
它们都用独立正确性用例和故障注入作为性能启用前置门禁。全量加载和 oracle 不从代码中删除，
但不在每次生产快路径后偷偷执行一遍。

本方案等待评审后按实施计划推进；本次只交付文档，不修改事务语义、依赖、项目文件或运行程序。
