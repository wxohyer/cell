# 600～700 节点蓝图的编辑与存储设计

> **Reference 代专项设计与验收历史。** 文中的阶段号、旧 wire 基线及长历史指标只适用于
> 当时的授权与样本。正式文档工程的历史与打开规则见[文档分区设计](document-scoped-project-storage.md)；
> [存储与具体类型解耦](storage-type-independence-contract.md)和[内存权威与恢复](project-memory-persistence-contract.md)继续适用。

日期：2026-10-30。审查基线：`d7d6913c1adc282e33a6751f6aba15fa600bf365`，
工作区分支 `file-storage`。2026-10-30用户授权实施，2026-11-01批准按两条强制契约
修订规划；当前S1进行通用化及Pin身份收口。既有有限交付见实施记录，新增协议和
数值目标不能据本设计认定已验收；后续格式仍按阶段冻结。

用户补充“文档格式归一，不做旧文档格式兼容”。本设计采用项目及各领域作者文档的
单一当前格式；不开发旧格式 reader、迁移器或双写。首个交付是新建的 600～700 节点
普通独立 Inline Blueprint，解决确认后等待、小操作写入放大、长期空间增长及可靠重开。
实施顺序、指标和里程碑以[实施计划](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/blueprint-storage-700-implementation-plan.md)
为唯一入口；本页定义机制和代码所有权。

2026-11-01用户明确要求所有存储工作遵守[存储与具体类型解耦契约](storage-type-independence-contract.md)。
外部函数库和用户节点扩展是已有能力；增量、预算、历史、恢复和回收不得依赖具体
节点或函数名单。专项样本只作回归，最终设计与验收必须覆盖未预置的扩展节点；
本约束优先于历史计划中的专项实现安排，不表示已有实现已完成通用化。

同日用户批准[项目内存权威、异步持久化与可靠恢复契约](project-memory-persistence-contract.md)。
运行期间以Session已接受内存状态驱动编辑和绘制，后台持久化冻结版本；正常写入不默认
完整回读，回执不能覆盖更新作者状态。Draft、Accepted、RecoverySynced、Saved分开表达；
正常关闭、Unknown、异常恢复和有界队列须按契约验收。复用现有memory-first及发布能力，
不把本次文档批准当作删除回读或解除输入等待已实现。

## 1. 范围与替代关系

保留唯一 ProjectSession、Project Command、领域 reducer、共享不可变历史、CAS、单 writer
原子发布、精确 Saved、原 CID 和 Unknown 恢复。Storage 仍只处理路径和字节，不换存储引擎，
不增加 GUI 私有保存、历史或作者状态。遵守[输入与作品权威契约](editor-interaction-command-contract.md)。

本设计替代[原总体设计](large-document-authoring-and-storage-design.md)及
[原 P2–P6 排程](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/large-document-authoring-implementation-plan.md)中该目标的后续执行顺序：
基线 → 通用作者/增量基础 → 公共字段回显与结构局部化按接口接续 → 持久页与恢复
→ 有限保留与回收 → 最终验收。持久化执行协议可基于现格式提前审查和独立验证。
已完成阶段和历史首红保留；[P4–P6 进展](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/large-document-p4-p6-progress.md)
作为既有成果账本，不再作为当前 NEXT 列表。

本轮纳入必要的 Blueprint 属性回显与可再编辑验收，替代此前这一部分 GUI 后置的安排。
不同时开展通用 Inspector 改版、UI PreviewDocumentSync 或渲染优化。UI/Scene 全面分页、
5k/10k 节点、100 MiB 单正文、OPFS/pack/压缩不是首个交付前置。已有合法能力不得在重构中静默退化；
未覆盖领域保留当前单一 codec，不能因 Blueprint 切片而伪称全领域完成。

### 当前阶段接口与实施拆分

S1沿[通用作者费用与公共字段设计](blueprint-storage-generic-mutations-design.md)先完成
G1通用计量/字段/签名及真实SDK闭环，再接G2创建、G3顺序/附属根/PinShape和G4删除。
保留CID/Pin身份、Diff及现Session；专项费用和固定目录假设不能成为最终通用机制。

S2与G1共用领域字段和实际变更描述，不从Widget反向建立语义。G1b输入接口稳定后
即可验证公共操作的内存回显、Draft及迟到回执，不等待所有结构和长cold完成。

S3-P拥有现发布lane、冻结版本、队列/回执、读取分类、失败/Unknown及关闭协议整改，
可先在当前格式验证。S3-D拥有通用页格式、精确Saved、全部消费者与有界冷恢复，
在S1记录/身份/顺序接口和P提交合同稳定后切换。两部分均完成才算S3完成；去回读
不代替页化，页化不代替真实耐久保证。D完成后回验S1/S2及原600/700长历史门。

S4所需accepted/pending、冻结flight、Unknown与reader保护来源在P设计时确定，
D形成实际对象闭包后接入回收；生产删除仍须完整保护和隔离验收。S5联合矩阵逐片
建设，最终同候选重验内置/外部节点、慢盘、失败、关闭恢复与空间稳态。
具体开发输入门、退出门和所有权以实施计划第2节为准。

## 2. 已核实的代码现状与问题

| 源码事实 | 对设计的约束 |
| --- | --- |
| 默认 Editor 启用 memory-first-authoring；会话属性入口先 accept receipt，再交接投影 | 不能把所有等待归因于先保存全文再磁盘读回；需分解接受前维护与接受后刷新 |
| 普通标量、标题等已有 NodeDelta 和局部展示 patch | 扩展正式入口，复用已有快路，不另建 delta/前端作者模型 |
| TopologyDelta 保存完整 GraphData 的 before/after，附 events/handlers | 建删节点、连线与部分复杂属性仍是 O(图大小) 载荷，需局部可逆表示 |
| snapshot 中 graph_record/attachment_record 包含完整 JSON | 只改 delta 或正文分页仍可能让正反 Diff 重复全图，必须同时闭合消费者 |
| Save 写 canonical Full；自然 coverage checkpoint 已不 Full 重锚 | Save 与 checkpoint 分别测量，不能按旧描述优化一个已不存在的重写路径 |
| P4 A0 是 Full reader 接口，未自动带来生产分页；P5 尚无完整删除链 | API/工具通过不等于低写入或空间受控 |
| D1 已合入但长历史冷开存在累计 resident 失败 | 性能优化必须同时通过保存重开；不把 R57 备份当作已完成修复 |

代码入口：[TopologyDelta](../../editor/blueprint/src/incremental_adapter/topology.rs)、
[属性路由](../../editor/blueprint/src/incremental_adapter.rs)、
[完整 snapshot Diff](../../editor/blueprint/src/program_adapter.rs)、
[graph record](../../editor/blueprint/src/behavior.rs)、
[attachment record](../../editor/blueprint/src/attachment_authoring.rs)、
[GUI 作者控制器](../../app/cell_editor/src/project_controller/blueprint_author.rs)、
[Inspector 门禁](../../frontend/blueprint/src/blueprint_surface.rs)、
[Save](../../project/src/reference_save.rs)、
[coverage checkpoint](../../project/src/reference_format/flush.rs)。

本次没有运行新的 700 节点性能测试；旧项目约 2 GB 的具体构成未知，用户已明确不再追查。
预算中的累计 stage/resident、Storage 请求字节、新增文件字节和文件系统分配空间分别记录，不能互相代替。

## 3. 局部可逆变更与完整 Diff

### 3.1 作者变更模型

沿原领域 Adapter 增加严格的局部拓扑变体，替换当前整图前后像 producer。建议逻辑字段如下，
名称为设计字段而非已发布 Rust API；精确 serde 字段、版本、限额和反例在 S1 格式冻结时定稿。

| 字段组 | 内容与验证 |
| --- | --- |
| 身份与源 | 完整 owner/Definition/Graph Ref、原请求身份及作者 revision；沿原 envelope 绑定来源 |
| 节点修改 | 新增/删除节点的完整局部记录；更新字段精确前后值；存活 Node/Pin ID 不变 |
| 引脚与连接 | 受影响 Pin、边、route；删除节点/缩参时包含全部实际受影响边，禁止漏掉隐式清理 |
| 次序 | 显式前后位置或稳定邻接锚，保证数组顺序与 Undo 精确恢复；不能只用无序集合 |
| 附属变化 | 受影响事件、handler、展示引用及已有合法声明变化，按稳定身份表达 |
| 验证材料 | 原操作允许的变更范围、精确前值、确定性新 ID 规则；不是磁盘自报“已验证”标记 |

单一 reducer 计算候选、完整正反变化和费用。热路径从原不可变根执行局部规则，结构依赖通过
可失效的索引定位；索引不是作者权威。冷恢复仍验证源绑定、前值、引用完整性和允许的实际后像。
独立 oracle 用完整前后正文验证 reducer 和 Diff 等价；生产路径不为生成 oracle 重建整张图。
需要全图验证的未知来源在导入/首次冷开执行，不能把校验简单删掉。

不支持的操作显式保持其现有能力边界；支持操作不能因预算错误静默回退为不受控 Full。
大型批量删除可以按真实触及集合收费，不能承诺所有结构命令固定 O(1)。本目标是成本随变化量
及必要索引路径增长，而不是随无关节点总数或全部历史重复增长。

### 3.2 完整语义变化的表达

当前 graph_record/attachment_record 同时承担查询及部分投影约束。不能只从 Diff 删除这两个
字段而保持原消费者不变。S1 要逐一登记查询、Applied 投影、Undo/Redo、结果详情、CLI/Agent、
历史/恢复对它们的用途，以局部变更或精确根引用替代持久冗余大字符串。

完整记录查询仍可按明确接口物化；普通命令结果返回完整实际变化集合，不必反复嵌套整个文档。
若现有 SemanticValue/ProjectChange 无法表达有界精确根引用，应在 S1 明确扩展 DTO 与版本映射，
同步所有消费者，不能用摘要代替消费者仍需的实际字段，也不能截断分页后的权威比较。
请求、正反 Diff、actual diff 的实际 CAS 去重以 hash 和写入统计验证，不机械计算为三份。

## 4. 接受与交互回显

数据流保持 Draft → 正式 Command → 原子接受 → 权威回执 → 局部展示 patch。
AcceptedInSession、RecoverySynced、Saved 三种事实不混用。确认前分配预留、当前权限、
原基线和领域校验仍必要；维护背压给出可执行的原作业状态，不能通过先回成功隐藏故障。

接受后，非结构属性优先通过现有 typed root/field lease 安装相同 cursor 的局部展示。
分别记录 command pending、author projection pending 和非关键预览 pending；只有拿到可用的新
作者基线，才允许下一次写命令。不能简单删除 busy 门禁或把乐观显示作为已接受事实。

回退原因须可观测：来源过期、Arc 共享限制、字段类型、结构变化、权限、任务竞争等。
必要时给展示 DTO 增加可丢弃 ID 索引，避免逐边线性查节点；不得把索引变成第二份作品正文。
原 CID 回执先消费；UI 已切换或关闭后到达的成功结果不能丢失。Draft 更新和取消不新增历史。

## 5. 文档格式归一与持久页

### 5.1 单一格式政策

G1 当前源码候选采用唯一 Reference v4，具体扩展与验收范围见
[通用资源导入设计](reference-resource-import-design.md)及[格式登记](format-baseline.md)。
各领域仍采用各自当前 codec。每个可运行候选只接受一套明确的项目和领域格式组合：旧/未知 schema、
version、缺字段和未知字段按严格 codec 拒绝，不自动猜格式、不迁移、不双写。

“归一”指一套作者事实和每种文档唯一当前 codec，不要求 UI、Blueprint、图片和运行包采用
相同字段结构或相同数字版本。作者正文、增量日志、Saved 表示和运行 DTO 各有职责，必须共享
身份及语义映射，不能成为两套可写作者格式。旧二进制原件、旧项目均不自动改写或删除。

S1 变更拓扑/语义 DTO，S3 变更持久表示，分别冻结受影响的版本/Role/必填字段表及 registry；
后续具体数字由当时唯一候选核对后分配，不预占未经实现的版本。允许分阶段替换基线，
但不允许为前一阶段 QA 项目增加兼容 decoder。QA 项目由配方重建；回退源码必须使用匹配的
QA 项目，不用旧程序打开新写数据。

### 5.2 建议的 Blueprint 页面结构

沿领域稳定 ID 分区，避免按完整 JSON 字节偏移切片。页面上限是编码前准入及分裂依据，
S0/S3 比较 32/64/128 KiB 候选后冻结单一参数；这些是实验参数，不是已达成容量。

| 逻辑对象 | 内容与所有者 |
| --- | --- |
| Blueprint manifest/root | 文档/Definition 身份、图清单及精确子根；领域 codec 定义，Project 只编排引用 |
| 节点/连接页 | 稳定键的有界记录，独立次序结构保留语义数组顺序；一次新增不重排所有页 |
| 声明与展示页 | 事件/handler、必要声明、位置/分组/route 等按稳定身份组织 |
| 大值对象 | 超页目标的大文本/结构值显式独立存放，引用、长度和预算可验证；不拆坏作者值语义 |
| COW 索引 | 定位页及对象；只复制变更路径，分裂/合并有界，不能每次重写扁平全页 manifest |

内存作者根、局部 delta 和持久页同属一个领域模型。Save 冻结 revision N 的精确页根；
后台发布期间接受的 M>N 仍保留原 tail。Save 不再默认物化整文档作为另一份权威副本。
正常 coverage checkpoint 继续只覆盖恢复前缀，不偷偷裁剪作者历史或改写 Saved 解释。
若恢复上界需要新锚点，使用单独定义的显式维护动作/模式，纳入 S3 格式、触发和失败恢复
合同；候选锚点完整验证并原子发布后才可解除旧 replay 依赖。它不改变普通 coverage CP
的含义，也不以清空承诺历史缩短恢复链。

### 5.3 当前表示到目标表示的代码映射

此表是代码/契约替换映射，不是旧用户文件迁移器。

| 当前表示 | 目标及同片消费者 |
| --- | --- |
| TopologyDelta 双整图 | 局部可逆拓扑载荷；reducer、cold replay、Diff、GUI/CLI/Agent 同片 |
| graph/attachment 全文持久 Diff | 局部完整变更/精确根材料；完整查询按需物化，结果详情和投影同步 |
| Saved revision.content 指向完整 RawBody | 新基线中显式的表示根；AssetRevision、SavedOwner、Image、save witness/proof 一致校验 |
| Blueprint Full-only canonical 保存 | 唯一 paged canonical 作者表示；完整 JSON 若仍供导出，是由同一根派生的交换输出，不是并行作者仓库 |
| 全文物化后查询分页 | 在精确 Author/Saved 根上局部查询，完整 Run/导出明确走有预算 materializer |
| 无法闭合的保守 retention | typed 对象边和全部 holder 的保护根并集；陌生/未知依赖使回收阻断 |

不能把 manifest hash 冒充完整 JSON 的字节 hash。若 revision.content 从“正文摘要”变为
“表示根摘要”，需显式调整 db 版本内容模型、资源读取/包导出/发布的合同及字面量 oracle。
另一种映射只可在冻结前比较，正式实现不能同时保留两个含义不明的 content 字段。
所有持久对象角色、强/浅/弱/验证依赖、闭包费用和 schema 反例随格式同片更新。

## 6. 冷恢复与预算

现有长门计划两轮共 520 步，失败样本实际仅完成首轮 260 步；不要把它当作已完成 520 步。
当前 resident 是累计配额，typed decode、metadata、临时 future 均会收费；不等于实际 RSS。
R57 是未编译验收的历史节点共享备份，可作为设计输入，不直接恢复为已验证实现。

优先消除确切相同来源的重复解码/构造；缓存命中仍遵守当前所需物理鲜读、hash、权限、
领域验证与双栈拓扑检查。读取优化不以“本地可信”跳过材料缺失/损坏和身份校验。
若要降低重复物理读取，另行定义同作业存储一致性与来源租约，不将解码缓存扩大为存在证明。

若计费需要改变，先定义累计 work/allocation、临时峰值、真正 retained 三个量。
临时额度只有严格作用域释放或所有权转移证明才可归还；失败工作不退款，保留对象转账一次，
不能统一给 decode 退款或扩大总池消除失败。预算合同的变化单独审查并保留旧失败对照。

作者接受和维护要能兑现受支持范围的冷恢复上界。WAL 条数/逻辑字节触发不能单独证明
完整历史可重开；新增修改可能使上界超限时，先在原会话维护或拒绝该新增操作，保留已接受状态。
测试覆盖短尾大历史、Save 证明、Undo/Redo 两栈、跨自然 CP 和新进程继续编辑。

## 7. 空间保留与回收

局部写入减少新增数据；GC 只删除已无保留用途的数据。两者均需要完成。
历史裁剪、结果详情过期、checkpoint 覆盖不等于物理删除，也不意味着此前对象自动可回收。

第一版保留策略沿用现有历史/结果上限，不为了空间测试清空历史；新增保存版本保留窗口与
用户 pin 策略须在 S4 明确列出，不用 parent 链隐式承诺永久保留正文。QA 固定窗口必须与
产品承诺一致。保护根包含 Author/Published/SelectedSaved、Undo/Redo、显式保留版本、
依赖/用户 pins、WAL/CP、SaveFlight/Unknown、导入 staging、读者和运行/导出。

S4 先完成 typed dry-run 和独立 oracle，然后采用可证明排他的维护首版。writer fence
必须覆盖读者注册、根变更/对象复活与逐批删除确认，不能只复核一次 HEAD 或靠 TTL 猜测读者死亡。
Native 与 IDB 分别实现可恢复批次状态；失败/未知完成保存原计划与保护材料，不能盲重试。
QA 才进行删除故障演练，用户原项目的清理需有具体可审阅的保留/删除计划。

空间报表区分当前有效内容、承诺历史/版本、pin、恢复/Unknown、结果材料和可回收集合。
固定 live set 与保留窗口经过多轮维护后检验占用稳定；增长来自合法新内容/显式 pin 时如实解释，
不承诺任意项目低于某个绝对 MB 数。

## 8. 代码边界与依赖

| 所有者 | 正式落点 | 不得越界 |
| --- | --- | --- |
| Blueprint Adapter | `editor/blueprint/src/incremental_adapter*`、`program_adapter.rs`、`behavior.rs`、`attachment_authoring.rs` | 拥有领域 delta/页/语义规则；不另建 writer、历史、权限服务 |
| Project Core | `project/src/reference_*`、`reference_format/*`、root readers、retention | 拥有来源/接受/发布/保存/恢复/预算/根；不导入具体编辑器类型 |
| db | AssetRevision 与 `operation_history` 的中立结构 | 不承担 GUI 投影或复制 ProjectSession 权威 |
| Host/controller | `app/cell_editor/src/project_controller/*`、`editor_documents.rs` | 调度/消费回执、lease、取消和 busy；不越过 Command 写作品 |
| 前端 | `frontend/blueprint/src/*` | Draft/局部显示/可丢弃索引；不持久化正文或作者 revision |
| 消费者 | CLI/Agent、Run/发布、资源读取/交换 | 同一来源协议；按实际需求局部读或显式全量物化 |
| Storage/平台 | 原 Native/IDB byte ports | 不引入 Blueprint 页语义；不为理论收益同时重写后端 |

每阶段共享 Core 仅一个写入负责人；独立分析/测试设计可并行。新增跨 crate 边须给出必要性并
更新检查，不能为分页建立反向依赖。正式执行前按实施计划复核具体文件和当时 HEAD。

## 9. 已有成果复用与验收边界

| 成果 | 复用方式 | 必须补的证据 |
| --- | --- | --- |
| NodeDelta、移动快路、确定性身份、完整命令历史 | 延伸既有 producer 与 reducer | 新拓扑载荷和独立前后状态 oracle，真实局部 CPU/字节成本 |
| 内存接受、待持久队列、单发布 lane | 继续使用，检查维护等待归属 | 当前负载确认到回显/可再编辑；故障不丢已接受状态 |
| P4 A0 作者/精确 Saved reader | 来源、权限、取消及累计预算合同 | 页表示与生产查询/Run/导出接线，不把 Full API 当分页收益 |
| P5 inventory、显式图 oracle | 维护新角色登记和独立预期 | 真实全根覆盖、reader 屏障、删除后重开与故障恢复 |
| P6 账本、已有诊断 | 直接采集新候选原始回执 | 当前产品速度/字节/空间；不重复扩建通用工具 |
| D1 已验证局部修复、R57 备份 | 前者按来源复核复用，后者仅作设计参考 | 新格式新建 700 节点及完整长链，不继承失败为通过 |

各阶段状态、数值指标、未验证项和原始收据由[实施计划](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/blueprint-storage-700-implementation-plan.md)
统一管理。编译、功能测试、Native/IDB 实际运行、GUI 回显、磁盘空间分别记录；不拼接不同候选
的通过项声称同一产品通过。本轮只交付文档，所有新增能力保持 NOT RUN。
