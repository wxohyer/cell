# Blueprint 600–700 节点存储与编辑实施计划

> 状态：用户已授权持续按顺序实施；S0基线、S1a创建、S1b连线和Float.title有限交付已有证据；2026-11-01 Enabled联合代码/自动化候选通过，GUI因Mac锁屏待验，继续Pin身份/删除/PinShape。600/700长历史cold及整体S1未通过，S2–S5生产实现尚未开始。
> 源码观察基线：`d7d6913c1adc282e33a6751f6aba15fa600bf365`，2026-10-30。
> 先完成 S0 再进入后续阶段；具体 wire 按阶段冻结，用户原项目清理不在本轮授权内。

本计划将首个交付目标限定为当前普通独立 Inline Program 的 600–700 节点 Blueprint：
常用属性和结构编辑可连续进行，保存、冷恢复、有限历史与安全回收共同闭合。
设计边界见[Blueprint 存储与编辑设计](../architecture/blueprint-storage-700-design.md)。
本文替代旧大文档计划在此限定目标上的实施次序；旧记录保留历史事实，不自动继承其
完成状态，也不将 UI/Scene、5k/10k 节点或 100 MiB 单正文并入本次交付。
实际运行与首红见[实施记录](blueprint-storage-700-progress.md)，阶段状态以原始收据为准。

用户要求**文档格式归一，不做旧文档格式兼容**。项目和领域作者持久文档采用一个当前
格式基线：不保留旧 reader、迁移器、双写或按版本回退分支。各领域仍由 owning codec
解释自身语义，不为归一强造一个万能正文。具体新 wire、role、版本及字段映射须在对应
阶段审查后冻结；本页的概念命名不是已经批准或实现的序列化协议。

## 1. 已有成果、剩余问题与复用决定

| 当前证据与限制 | 本计划如何复用 | 不能由此声称通过 |
| --- | --- | --- |
| ProjectSession、统一 Command、memory-first 接受、publication lane、原 CID/Unknown 协议已存在 | 保留唯一作者权威和发布路径；优化 Adapter、投影及持久表示 | 接受后仍可能因刷新处于 busy；已有默认值不证明连续输入无阻塞 |
| 普通字段和移动已有稀疏 NodeDelta 路径 | 保留 reducer、完整身份、同值验证和 Draft 契约，补 700 节点测量 | 不重写已有能力，也不把字段快路推论成结构快路 |
| `TopologyDelta` 仍带整图前后像，结构 Diff 可重复带 `graph_record` / `attachment_record` | S1 用真实局部拓扑变更替换，完整表达实际影响闭包 | 现有 4 MiB delta / 8 MiB 配对 Diff 门不等于大图容量 |
| 自然 checkpoint 形成 coverage；普通 Save 仍形成 Full | 复用一致前缀、Save N/tail M、Saved 锚点和恢复验证 | checkpoint 不自动是 Full 重锚，更不自动消除旧链恢复成本 |
| P4 A0 已有 ConfirmedAuthor / 精确 Saved Full 读取接口 | 接续 source、权限、作业累计预算、取消和 root lease 合同 | 接口片未接生产分页，不算 S3 完成 |
| P5 有 role/holder inventory、只读探针与独立 oracle 准备 | 更新为新格式实际 typed closure，再接完整根集和维护屏障 | 当前准备不授权删除，也不证明跨进程/Tab 读者已受保护 |
| D1 长会话冷恢复存在累计 resident 预算失败；R57 尚未验证 | S0 保存失败输入和原始日志，S3 用相同工作负载验恢复闭包 | 不把待验改动当修复，不通过提高配额或只换统计名称关单 |

依据：[P4–P6 记录](large-document-p4-p6-progress.md)、
[D1 集成记录](domain-full-d1-main-integration.md)、
[原设计](../architecture/large-document-authoring-and-storage-design.md)、
[原实施计划](large-document-authoring-implementation-plan.md)。
本计划改变当前工作的优先级，不改写这些文档中的既有验收结论。

## 2. 顺序、所有权与阶段提交

主实现顺序为 **S0 基线 → S1 局部拓扑 delta / 完整局部 Diff → S2 属性回显 →
S3 Blueprint 语义页、Saved 与恢复 → S4 有限保留与安全 GC → S5 同候选最终验收**。
S0 可以准备后续 oracle 和证据工具；S4 的只读根审计可以提前准备，但生产删除不能提前。
任何阶段未通过，不借后续阶段扩大规模掩盖当前问题。

开发输入门与阶段整体验收门分别记录：S1 的局部语义、完整 Diff、原预算预付和小规模
冷回放子门通过后，可供 S2/S3 实现使用；并不把 S1 整体标为通过。r13 的600原历史
cold容量失败继续阻断S1整体及最终交付，由S3恢复片完成后回验；不能因此永远阻塞
负责解决该依赖的S3，也不能在S1暗中新增未审的恢复锚点、提高额度或降低验收阈值。
S3完成后必须在同一当前格式候选上回验S1/S2、600/700和1000编辑联合门。
S1b局部连线的限定子门已完成。2026-11-01继续实施时，先补齐独立的Float.title
费用证明片：复用现有NodeDelta与完整Diff，消除已证不会发生的整图重建预留；不改变
原Hot/Cold或局部Delta/Diff门，不增加旧格式reader。该片已完成限定验收；Enabled另以
严格Diff2/NodeEnabledChanged修复，已过自动化及正式100冷开，GUI锁屏待验，不随标题
片混记。用户现要求持续推进，不为每个代码片停等确认；环境受限的GUI保留待验，
继续可执行的独立工作，不把限制转述成通过。下一顺序为Pin出生身份→稳定NodeId顺序/
附属根→节点删除→PinShape局部化；S2/S3已有只读设计准备，生产仍遵守开发输入门。

| 阶段 | 主责文件/目录；文件归属按职责拆分，不是新增实现承诺 | 依赖与独立提交边界 |
| --- | --- | --- |
| S0 | `perf/`、相关既有测试入口、`docs/development/`；证据工具放 `scripts/` 的现有体系 | 冻结输入、统计合同与门槛；先提交基线/测量，不混入优化 |
| S1 | `editor/blueprint/src/incremental_adapter.rs`、`incremental_adapter/topology.rs`、`wire.rs` 及对应测试；必要的 `semantics/`、`project/` 消费者由各 owner 接线 | S0 后；先审新 delta / Diff 合同，再实现、同片闭合 replay / inverse / 冷恢复并提交 |
| S2 | `frontend/blueprint/src/blueprint_surface.rs`、`blueprint_field_feedback.rs`、`form_projection.rs`、`inspector_rows.rs`；`app/cell_editor/src/project_controller/blueprint_author.rs`、`read_tasks.rs`、`automation_port.rs`、`editor_documents.rs` 及对应测试 | S1 后；项目结果消费和前端投影分别分片，联合真实窗口门后提交 |
| S3 | Blueprint Adapter/codec；`project/src/document_root_reader.rs`、`saved_document_root_reader.rs`、`reference_save.rs`、`reference_format/`；正式消费方按清单分配 | S2 后；格式合同先审，生产 writer/readers/Save/recovery/闭包登记在可运行候选中一起闭合 |
| S4 | `project/src/retention.rs`、`reference_format/closure.rs`、历史/结果/root holder 相关模块；`storage/` 仅实现字节删除与后端边界 | S3 后；typed dry-run → lease/屏障 → 隔离 QA 删除，各片独立提交 |
| S5 | 阶段证据、能力矩阵、格式登记、模块 README；仅修实际验收发现的问题 | S1–S4 通过后冻结同一候选；修复后补受影响门，再独立交付提交 |

实现前重新核对实际调用链和文件位置。不得将 Blueprint 领域规则放进 `storage`，
不得让 `cell_project` 依赖具体 Editor，也不得在 frontend 保存另一份权威作品或历史。
共享 Core 同一时间只有一个写 owner；独立审计/验证可并行，合并前由主代理复核证据。

建议执行分工遵循用户指定模型：Astra high 做设计/格式与阶段退出审查，Sol high 做代码，
Sol low 做确定性 QA 和证据核对，Terra high 做真实 Native/浏览器 Computer Use 验收。
模型名称不是通过证明；环境不具备指定执行方式时记录缺口，不用其它测试冒替。

每片提交用中文说明问题、行为和实际验证。每个提交对应可解释、可撤回的边界；格式
合同可以先提交，不能把只有 writer 或只有 reader 的半成品声明为可运行版本。
新增格式字段必须同步格式登记、严格拒绝测试和消费者映射。

## 3. S0：冻结工作负载、成本边界和复现

**目标：**把“700 节点能用”变成固定样本、可测门槛和可重复失败，而不是先修改后选样本。

1. 记录 checkout、HEAD、脏文件、`rust-toolchain.toml`、`Cargo.lock`、构建 profile、OS、
   CPU/内存、GPU、浏览器/后端及 runner；运行环境检查，确认 LFS 已实体化。
2. 使用当前 codec 和正式 Command 创建合法普通 Inline Program。100 节点作对照，
   600、700 节点作主门；记录实际 Node/Pin/Edge/route 数、类型组合、canonical 字节数、
   布局、随机种子和内容摘要。节点数量不包含虚构占位和被禁用的外部来源能力。
3. 分开固定字段组与结构组。字段组包含名称、启用、常量、Print String、位置；结构组
   包含节点增删、批量移动、连接/替换/断开、改变 Pin 数量的合法参数操作、关联 route
   清理。普通常量和受影响 Pin/边密集样本分别统计，不以单一移动样本代表全部能力。
4. 固定每个 600/700 主样本的 **1,000 次确认编辑**脚本，操作组独立计数。脚本覆盖自然
   checkpoint 边界、显式 Save、Save N 后接受 tail M、Undo/Redo、UndoSave/RedoSave、
   Preserve、停止进程后冷开。若当前自然阈值不足以触发两次 checkpoint，应追加明确
   维护路径样本，不能调低测试阈值后称自然触发通过。
5. 固定类型与负载：小值组使用现有合法标量/Print String/Format Text 等类型，字段载荷
   不超过 4 KiB；单节点增删/连线组固定受影响节点、Pin、边和 route 数。另设高连接度删除、
   大文本及复杂属性样本，单独按真实闭包统计，不能拿低连接度样本替代。造图操作和初始
   历史也记入配方；不得只在优化候选中清空造图历史。各候选使用相同正式构造/保存流程。
6. 先测当前候选，保留所有拒绝、慢样本、崩溃和冷恢复首红；1000 指编辑次数，
   不是本次承诺支持 1,000 节点。此前 D1 失败输入另列对照，不混入 700 成功率分母。

成本仪表至少拆开：Command prepare/accept、受影响 reducer、delta/Diff 编码、post-accept
投影、输入 busy 时段、后台 flush、Save、checkpoint、冷恢复、GC。同步记录被访问的
节点/边、被编码的完整 graph/attachment 次数、delta/正反 Diff 字节、页读写、索引路径、
逻辑/物理 IO、resident/temporary 峰值与累计 work。累计 work 与当前驻留内存不得混为一项。

以下是**建议设计目标，全部未测**。S0 必须先固定设备/profile、测量边界、重复次数和
精确阈值，再开始优化；不能在结果不佳后下调门槛或排除慢样本并报告通过。若目标需要
修订，保留原门失败，以新的范围决策重新建基线。

| 指标 | S0 待冻结的建议目标 | 验证口径 |
| --- | --- | --- |
| 固定大小局部修改的热路径成本与载荷 | 700 对 100 节点的 p95 比值 ≤ 2，delta 与配对 Diff 字节比分别 ≤ 2；无整图/attachment 编码 | 使用相同受影响闭包；依赖数量不同的样本独立报告；不推导总项目绝对体积保证 |
| 普通局部确认的新增持久字节 | 相同影响闭包下 700/100 节点的新增唯一 CAS 字节比值 ≤ 2；不得携带完整 graph/attachment | 每命令单独 flush 的归因实验与正常合批实验分开；包含 Delta、Diff、Entry、结果、索引和 WAL，不只量 payload；零分母单列 |
| S3 局部修改后的保存 | 原页未变则 hash/引用不变，只新增脏页及必要 COW 路径；不生成并行 Full 作者副本 | 列实际页数、分裂/合并和新增字节；同值 Save 无新正文页，允许必要的控制/结果成本 |
| 普通标量/标题确认到权威回显且可再编辑 | p95 ≤ 100 ms，p99 ≤ 200 ms | Native Release 固定环境；包括 accept 后刷新，不只量 reducer |
| 局部结构确认到权威回显且可再编辑 | p95 ≤ 200 ms，p99 ≤ 400 ms | 实际影响闭包固定；节点增删、连线和 Pin 变化分组 |
| 可连续输入 | 无丢失、重复提交或旧 ACK 覆盖；后台 flush 不全局禁用属性输入 | 同字段连续编辑、切换字段和后台同步中输入，核作品/历史/焦点 |
| 前台主线程长任务 | 普通局部确认不产生 > 50 ms 同步长任务 | 包含编码、查询、刷新；Save/冷开单列，不能移出计时窗隐藏 |
| 700 节点 Save / 冷开至可编辑 | 建议各 ≤ 2 s / ≤ 3 s 的 p95 | 原始样本完整报告；壳出现、作者可读、可编辑分开计时 |
| 1,000 次编辑后恢复与内存 | 无预算拒绝；已完成作业的临时保留释放；保留窗口稳态无随总编辑数线性增长 | 既有硬配额继续有效；阶段池口径变化须列旧新对照与原失败 |
| 回收后的空间稳态 | 固定 live set 与保留窗口，连续 3 轮等量编辑/回收后，后两轮 retained+live 字节增幅各 ≤ 10% | 仅在实际语义与保留根规模等价时比较；仍承诺保留的历史增长合法，不将其当垃圾 |
| 正确性与耐久结果 | 所有必需断言 100% 通过 | 不用平均值覆盖一次丢写、错误 Saved、错误身份或删除活根 |

S0 交付：不可变 fixture/生成配方、baseline 原始日志、计数器定义、性能门槛、失败清单、
阶段 evidence 索引。没有这些资料，S1 不开始。
S0 完成表示采集合同与基线证据完整，不要求旧候选先通过最终性能/容量门。正式造图或
重开失败保留为基线首红，可进入对应修复阶段；不得将补充 seeded 样本当作逐节点成功。

上述延迟数字以固定 Native Release 环境为建议起点。Web 必须在 S0 冻结独立的真实浏览器
门槛并实际运行，不能沿用 Native 通过状态；任何平台数字都不是已获验证的产品保证。

每类延迟至少 5 组独立 run、每组至少 200 个确认样本；不足时只报告原始值，不伪报稳定
p99。计时从真实确认输入开始，到同 CID/cursor 的权威值已显示且下一编辑可提交结束，
另记接受回执和首个更新帧；没有 GPU/present 仪器时只称 UI 更新帧，不能冒称屏幕扫描输出。
普通编辑、自然维护触发、显式 Save 和冷开分组报告，并保留完整会话长尾，不能剔除慢的维护
样本后宣称所有交互达标。Storage 成功写入、唯一对象净增、目录逻辑大小与实际分配块单列。

## 4. S1：真正局部拓扑 delta 与完整局部 Diff

**目标：**消除结构命令中与总图大小绑定的前后像及冗余 Diff，同时保持原子性与冷校验。

S1a 先列出每个 producer 的确切影响闭包：节点/Pin、连接、route、presentation、事件
handler/保留入口、分组引用和顺序锚点；删除类必须包含所有被清理对象。设计显式
insert/remove/update、精确前值和稳定身份的有界 patch，禁止将全图 JSON 换一个字段名。
普通字段与移动继续走已有稀疏路径。需要新 wire 时按单一当前格式切换，不兼容旧 delta。

S1b 实现正式 reducer、prepare/apply、正反向及 replay。准入绑定完整 owner、Definition、
Graph、Node/Pin 和原基线；先验证实际邻接/依赖闭包，再原子安装。局部优化不能通过
只核请求宣称的边而漏掉图中真实关联，也不能缓存一个永久全图验证标记后跳过验证。
新 ID 只在正式确认中按既有规则生成；撤销恢复原身份和次序。越限/冲突/权限失败零变更。

S1c 输出语义上完整、体积随实际修改闭包增长的 Diff。去掉普通局部操作的完整
`graph_record` / `attachment_record` 重复数据前，查清所有读者并同步接线。查询分页
不承担权威比较；大影响操作可以明确预算拒绝，不能静默截断 Diff 或退到无界整图路径。

退出门：所有结构组 GUI 与无窗口 Command 产生等价作者结果、完整正反 Diff、一次事务；
节点/Pin/边/route/事件附属的删除和恢复精确一致；伪造前值、缺失关联和越权拒绝；
100/600/700 相同局部操作没有整图编码，字节量跟随实际修改闭包；冷恢复、Undo/Redo
通过。保留独立全图 oracle 对比语义结果，但 oracle 不进入生产确认热路径。

回退边界：回退本阶段源码和匹配的隔离 QA 项目；新 delta 已写项目不降级到旧 reader。
未通过不开放新的生产格式候选，既有失败与测量资料保持可追溯。

### 4.1 按实测首红拆分的实现片

上面的 S1a/S1b/S1c 是闭包、reducer、Diff 三个设计维度。实际交付进一步按操作闭合，
不得先提交只能写入却不能回放的 producer：

- **节点创建片（实施记录中的 S1a）**：`NodeInsert`、当前有序成员根、原 CID/cursor
  出生身份、完整局部正反 Diff、字段/移动/显式物化接缝，以及 Core 原预算预付。
  `07a75a87` 是已验基础 checkpoint；不是整个 S1 或 600/700 冷开完成。
- **连线片（实施记录中的 S1b）**：先接 Program-only 当前连线根与全部读出口，
  再实现局部 connect/disconnect、完整逆操作、route 清理及 Diff，最后在同一可运行
  候选切换唯一当前 decoder。节点删除和改变 Pin 清单的参数仍随后逐闭包局部化。
- **Float标题费用片**：原600节点/3,585 Pin/2,985边负载已复现小NodeDelta被92.8MB
  stage预留拒绝；只在四个原局部门均可证明时豁免无关整图重建费用。证明不得扫描旧
  标题或正文、分配临时JSON，新增冷profile及预检工作须在执行前付费。缺缓存、形状
  不支持、溢出和任一局部门超限均保持保守路径。验收包含独立完整Diff oracle、原600
  反例及100/700同闭包对照、正式Command历史/保存/新进程重开和真实小图GUI。不会把
  seeded Adapter费用样本当作正式逐节点构造，也不关闭大图长历史cold首红。
- **Enabled语义片**：按[ADR-0053](../adr/0053-enabled-state-semantic-diff.md)明确状态
  变化，避免重复未变关系；strict Diff2/Snapshot1/BPdescriptor5与全部消费者/费用同片
  切换，不新增大receipt或提高NodeDelta门。Float.enabled已过100/600/700费用及正式
  小图/100冷开，GUI环境限制单列；通用状态协议不代表其它模板预算已全获证明。

连线片内部采用三个可编译步骤，完整连线片验收后再形成正式阶段提交：

1. **B1 当前索引与读取**：新增 `incremental_adapter/wire_state.rs` 及测试；
   `incremental_adapter.rs` 统一 current-definition 安装，覆盖 encode、materialize、
   topology/organization 候选与属性 replay。以完整端点 tuple 为 EdgeKey，持久 map 保存
   存活边及 previous/next 链、head/tail/count；每 Pin 的邻接同样用持久 map，route
   维持实际边反查。构建只发生在完整 canonical 校验成功之后，且预算包含这些新索引。
   B1 不切 producer/descriptor，不改变 Library/embedded 的既有内存与能力边界。
   `connections_iter/count`、`routes_iter` 读取当前根，显式全量消费处 collect；
   不在借用 accessor 内暗中复制整图或返回 base 的旧数据。
2. **B2 局部闭包与逆操作**：删除集合用稳定存活左右锚和原序连续 runs 表达，连接在
   清理替换边后追加；相同 tuple 断开后可重新连接，不保永久 retired EdgeKey。
   原子更新 links、两端邻接、route 与 `NodeIndexes.references`，保证新节点的逆操作
   和 `LibraryErrorMode` 检查读取当前真实连接。精确记录连接、顺序、route 和计数 Diff，
   不带完整 graph/attachment/全边数组；独立 oracle 必须能双向重建整个 canonical。
3. **B3 当前 codec 与正式入口**：冻结 WireDelta schema1、standalone descriptor4；
   NodeInsert2、canonical program1、working2、Project Reference3 不联动。旧 topology
   wire 变体明确拒绝，不保新 patch 失败后的全图 fallback。正式 prepare、transition、
   no-op、持久校验与当前 decoder 同片切换。Library/embedded 不因此新增写能力。

`wire.rs` 的正式类型/来源准入须先提取共享局部规则，不能用较宽松的 PinType 检查替代
完整 owning Definition 的类型合同。必填可空字段使用 strict required-option decoder，
缺字段、unknown、重复、伪造锚、漏报关联边/route和错误顺序均拒绝。普通连接按真实
影响闭包计价，高度和 payload 费用使用 owning 容器接口与缓存聚合，不按微小 request
大小猜测高 degree disconnect 的成本。Core 原预算/context/cause/shell 接口继续复用。

700 的 wire、节点删除和 Pin 变化仍须各自通过相同正式构造/编辑配方，不能从 B1 的
只读索引测试推论结构命令已完成。600 长历史 cold 首红另保留，属于 S1 总退出门的
未完成项；若依赖 S3 恢复表示，必须明确阻塞关系，不能将 S1 提前标记完成。
descriptor4切换后，旧内部QA项目使用冻结的r13 binary保留首红复现；新候选按完全
相同构造/保存/编辑配方重建当前格式样本，不为读取旧QA项目增加descriptor3兼容。

## 5. S2：属性回显、局部刷新与连续输入

**目标：**将 S1/已有字段路径带来的收益传到真实编辑体验，解除接受后不必要的全局 busy。

S2a 分离作者结果消费、Values、Structure、Context。原 Session 必须先消费完整结果；
Values 仅更新受影响字段及明确依赖，确认值与当前 Draft 相同只 ACK；不能先构建全部
fields 后再过滤。Structure 对实际字段集合变化做 keyed reconcile，保存存活控件、滚动
和有效 Draft；Context 的保存/恢复/错误提示不自动把所有输入设为 read_only。
范围限本目标的 Blueprint 实际热点；不要求先重构 EUI 或其它领域的通用 Inspector。

S2b ACK 绑定原 CID、完整 owner、view generation 和 draft generation。旧结果不得覆盖
新输入；Undo/Redo、外部写入、目标删除、权限撤销和真实冲突各有明确行为。后台 flush
排队与 Project 的真实背压分别呈现，不能为了“无 busy”绕过唯一 writer 或丢弃迟到结果。

S2c 真实 Native 与浏览器输入验收：连续键入/确认、IME、取消、切换目标、多字段编辑、
后台 flush 中编辑、结构变化导致属性行增删、错误后继续编辑。活动 Draft 不改变作者
revision；取消零历史；确认一次事务。捕获逐次 Command/结果/作品值与必要截图或视频。

退出门：满足 S0 回显/长任务门，保留焦点和未冲突 Draft；无整表重建的计数证据；
GUI 和无窗口结果等价。编译、无窗口输入测试、视觉截图不能分别替代真实输入链验收。
PreviewDocumentSync、GPU 预览优化及 UI/Scene Inspector 全面改造仍不在本阶段范围。

## 6. S3：Blueprint 语义页、精确 Saved 与冷恢复闭合

**目标：**局部作者修改只触达脏页及必要索引路径；Save、checkpoint 与冷恢复不再累积
整图重复表示的成本，且所有正式消费者从同一当前格式读取。

S3a 先审格式映射：Blueprint canonical 语义身份、节点/边/表现页和索引、不可变根、
精确 Saved revision/content、WAL/history effect、role/version 和严格拒绝策略。
32–128 KiB 只作页大小实验起点；稳定 ID 与有界索引决定页定位，不能每次排序全部
节点再按数组位置切页。小对象合页、大值和高连接度节点按实际预算单独处理。
不预设每次修改必然只写一页，必须包括分裂/合并与必要索引路径的上界。

S3b 复用 A0 reader 作业合同，接入 ConfirmedAuthor 和精确 Saved 的真实页读取、
生产 writer、预算预留、closure/history ledger。Saved 必须绑定被保存的不可变表示，
不能从最新 author root 反推旧字节。Save 冻结 N、随后接受 M、发布/确认/安装保持原
协议；两者不能混在同一 revision。UndoSave/RedoSave、Preserve 和旧 Saved 读者均验证。

S3c 明确 checkpoint 的职责：普通 coverage checkpoint 保持原覆盖语义，不作为重锚证据。
若冻结的恢复上界要求重锚，单独定义显式维护动作/模式：在无需追加作者编辑时维护已接受
前缀，以受预算作业生成并验证恢复锚点，原子发布后才切断不再需要的 replay 链。该动作的
格式、触发、预算、失败/Unknown 和恢复必须在 S3a 同包冻结；普通 CP 不能暗中承担它。
历史、Saved、原 CID、Unknown 和验证依赖仍按各自强根保留。
冷恢复共享精确引用的已解码对象，分别计唯一驻留、临时峰值与累计 work；不得用少记
实际存活内存修复 D1 失败。至少两次真实 checkpoint 后执行 kill/冷开与持续编辑。

S3d 按[消费者清单](p4-document-reader-checklist.md)逐项接线：Editor/Inspector/CLI/Agent
按 scope 局部读；Run/Publish/全源导出允许明确、有预算、可取消的完整物化；资源包、
导入、外改、缩略图及长任务携带确切 source/pin/lease。每条标明局部 reader、显式
materializer、已证明不可达或 Unsupported；现有合法能力不能因新格式无声降级。
媒体原件仍保留原字节，不混入 Blueprint 语义分页。
该清单仅复用消费者 inventory 与来源合同；其中旧 GUI 后置、全领域顺序及 5k/10k
容量前置由本计划的限定 S0–S5 取代，不据此扩大首个交付。

退出门：正式新建/导入/保存/冷开使用唯一当前格式；旧版本、旧字段布局及损坏闭包
严格拒绝且原子无副作用；生产局部命令页读写随实际影响闭包增长；陌生根完整验证，
已核根局部读不跳过授权；Save N/tail M、Unknown reconcile、迟到结果、损坏/缺块、
取消/撤权、Native 文件和真实 Chrome IDB 全部按冻结用例通过。1,000 次编辑后冷恢复
在原硬预算内完成；D1 已知失败保留原始证据，并在新格式中重建同语义长历史用例。
若格式已切换，不为运行旧 fixture 增加 reader/转换器；旧失败记录保持历史事实，当前修复
结论绑定新配方和明确差异，不能宣称旧物理项目已可打开。

Web 使用实际独立页 key；当前 IDB range 先读完整 value 的路径不能记作物理局部 IO。
`spawn_local` 不等于 Worker：逐页 CPU、让出点和主线程长任务必须实测，必要工作通过
窄只读作业协议迁出主线程；不得另开可写 Session。OPFS 和物理 pack 不作为首目标前置。

回退只允许源码与匹配格式 QA 数据成套回退。新格式项目不向旧格式迁移，也不启动旧
reader 解释新根。可运行候选之间允许格式向前重建，但每个候选只有一个当前格式，
阶段切换重新生成 fixture 并保留原语义工作负载，不能维护多代兼容分支。

## 7. S4：有限保留与安全 GC

**目标：**给出可理解的有限保留政策和真实空间回收；保留政策不破坏当前作者、历史承诺、
精确 Saved、运行/导出和恢复所需对象。

S4a 根据 S3 实际 role/边更新 typed walker 与独立 oracle，完整 union 当前 Published、
accepted author、Undo/Redo、选定及政策保留 Saved、精确 pins、WAL/checkpoint、SaveFlight、
Unknown 原/候选根、Archive Restore、导入 staging 和活跃读者。声明字符串扫描不能授权
删除；缺 role、缺块、未覆盖 holder 或验证依赖不明时 `root_coverage=BLOCKED`。

S4b 冻结历史条目/字节、Saved 版本、结果详情窗口与 compact CID fact 上限；具体数字
以现有历史/结果合同为默认，不在本计划虚报新增数字为已批准政策。任何窗口/上限调整
须单列理由与保留承诺影响，不能借 GC 默改；此前未明确的 Saved 版本保留政策在本片冻结。
详情退役返回明确过期，
原 CID 不变成新命令；Unknown、选定 Saved、pin 和活跃读者不能因时间或窗口淘汰。
达到不可回收强根上限时明确背压，不能擅自缩短用户已经得到的保留承诺。

S4c reader 注册、根发布、对象复活、逐批删除共享维护 fence/epoch。每批重新核对
root/lease/source generation 并保护至确认；变化则停止或重算。首版可采用安全排他
维护，不能仅执行前查一次，也不能凭 TTL/窗口关闭推断进程或 Tab 不再读取。

S4d 先 dry-run，再在隔离 QA 项目执行 quarantine/sweep、故障注入和恢复。分别核 Native
删除后目录确认失败、IDB 实际事务中断、进程中止与重启；处理未知副作用，不盲重试。
真实用户原项目删除只在明确的具体保留计划授权范围内执行，本文件不提供该项授权。

退出门：独立 oracle 完全一致、所有 holder 覆盖；正在 Run/Export/CLI/浏览器 Tab 读取的
对象受保护；GC 后当前作者、可撤销历史、保留 Saved、精确 pins、包导出和冷开正确。
报告 live/retained/reclaimable/quarantine/实际释放字节及后端空间；不能以逻辑退役冒称
磁盘已释放。重复长会话与回收后稳态达到 S0 门，所有强根对象零误删。

回退：删除尚未执行可撤销维护代码与计划；删除已确认后不得承诺恢复已删垃圾，也不能
依靠回退代码救活误删对象。进入 sweep 前必须已证明被删对象不再属于任何承诺根。

## 8. S5：同候选最终验收与交付

最终冻结 source HEAD、lock/toolchain、build profile、可执行文件/应用包摘要、fixture、
运行命令和证据索引。同一候选完成 100 对照及 600/700 主门的全部字段/结构组、
1,000 次编辑、两次 checkpoint、Save/tail、Undo/Redo/UndoSave/Preserve、故障与 GC 后
冷恢复，再以实际应用完成连续编辑、保存关闭、独立进程重开和继续编辑。

验证入口按[验证矩阵](validation-matrix.md)采用 `--locked`；受影响包至少包含
`blueprint_definition`、`blueprint_editor`、`cell_project`，S2 加实际 frontend/app 包，
新增跨 crate 影响测试对应调用方。Rust 修改执行 fmt、包测试、依赖/格式登记门与
wasm 检查；最终按跨 crate 风险运行 workspace/all-targets 门。先读取当前 manifest 与
环境，不借执行计划升级依赖或工具链。必要测试通过后不无理由重复扩大范围。

| 证据层 | 最终报告必须独立列出 |
| --- | --- |
| 静态/编译 | 文档、格式登记、依赖边界、fmt、Native/wasm 构建及候选身份 |
| 自动测试 | reducer/完整 Diff、身份、预算、历史、Save、恢复、损坏与 GC oracle |
| 实际存储运行 | Native 文件、Chrome IDB、kill/独立进程或 Tab 冷开；不得用 fresh Provider 冒替 |
| GUI 与输入 | 真实窗口/浏览器输入、Draft/确认/取消、焦点、回显、busy 和迟到结果 |
| 视觉 | 选中、属性和连线/节点布局是否正确；截图不替代语义核对 |
| 性能与空间 | 固定 profile 的各 run p50/p95/p99、峰值、IO、页/编码计数、实际释放及失败样本 |

性能运行交错对照、固定冷热条件，停止竞争性构建；各平台分别统计。环境限制或工具
缺失时保存原命令和错误，状态为 NOT RUN/BLOCKED，不能算通过。主目标必需门缺失时
只交付阶段候选，不宣布“700 节点完成”或默认开放未验能力。

所有本机生成物存于 `/Volumes/App/codex/cell-blueprint-storage-700-20261030/`，按
`baseline/`、`s1/` 至 `s5/`、`fixtures/`、`build/`、`logs/`、`screenshots/` 分目录。
源码、正式测试及需要版本控制的证据遵循仓库位置；项目文件与日志记录完整相互引用。
交付同步本设计/计划、相关 README、格式登记和能力矩阵，准确区分实现、提交、测试、
真实运行和平台限制；不自动合并、发布或清理用户原项目。

## 9. 启动前检查与当前状态

| 工作项 | 当前状态 | 下一退出证据 |
| --- | --- | --- |
| 设计和实施计划 | 已审查，用户授权实施 | 审查边界、阶段门和具体格式待审项 |
| S0 | NATIVE BASELINE CAPTURED | 原始 Native 数据/首红已留证；GUI/Web/充分分布与未覆盖操作仍待对应阶段补齐，不称产品门通过 |
| S1 | IN PROGRESS（Enabled自动化候选通过、GUI待验） | 创建/连线/标题已有交付；Enabled联合候选过自动化/100冷开，继续Pin出生/删除/PinShape；600/700长cold未过 |
| S2 | NOT STARTED | 真实连续输入、局部回显和结果消费通过 |
| S3 | NOT STARTED | 唯一新格式的生产页、Saved、消费者与恢复同片闭合 |
| S4 | NOT STARTED | 完整根证明、隔离真实删除与回收后能力通过 |
| S5 | NOT STARTED | 同候选全部必需门通过与最终证据复核 |

本页不将历史 A0/P5 准备、D1 局部绿灯或已有 memory-first 默认值折算为任何 S 阶段完成。
现已从 S0 开始实施；对未审具体 wire、保留政策或原项目删除范围保持明确边界。
