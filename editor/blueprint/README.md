# blueprint_editor

平台无关的 Blueprint 可视模型、类型化图编辑、作者命令规划与 Project 领域适配。
纯编译已下沉至 [blueprint_compiler](../blueprint_compiler/README.md)，本包保留兼容重导出。
生产模块不创建窗口、不拥有作品保存、Undo/Redo、权限或 Revision；这些职责归统一 ProjectSession。

独立 Blueprint 的主事件图通过 `blueprint.input_event_create` 创建键盘、鼠标或触控板手势
`InputEvent`。该节点有 `Pressed` 和 `Released` 执行输出，以及 `Name` 类型的
`Key` 输出。通过 `blueprint.key_event_set_input` 更换输入，通过
`blueprint.key_event_set_modifiers` 修改 Command、Control、Alt、Shift 的组合。
一次 Project Command 同时更新两个边沿的事件与处理器，保留节点、Pin、连线和自定义标题。
默认标题显示当前绑定。已有单边沿节点继续使用原来的声明和连线，
`blueprint.key_event_create` 兼容原来的命令调用。新建 `InputEvent` 默认宽 200、高 126，
普通 Event BeginPlay 默认宽 200、高 80（画布单位）。

## 当前文件格式

独立 Blueprint 只使用 `BlueprintProgramDocument`：必填
`schema_id=cell.blueprint_program`、`schema_version=1`，
正文包含当前完整 attachment 和真实 main_graph。Library 同样只接受初始格式 schema 1、
`schema_id=cell.blueprint_library`。领域 codec 不隐式解释旧正文或布局。这些 schema 与[工程容器](../../app/cell_editor/README.md#工程保存与历史)独立。
正式 JSON 写入使用两空格缩进，保留当前声明和数组次序，检查实际输出字节预算。

`BlueprintProjectAdapter::new/default` 直接创建一个 Inline attachment、共享事件主画布和
`blueprint.ready` 入口，以及本地命名结构 Vector2、Quaternion 和 Matrix4x4。三个结构各自使用当前 Definition 派生的类型和字段身份，矩阵按列排列。新建变量的四元数和矩阵预填单位值。旧作品按原有声明读取，同名自定义结构不会因此改变默认值。
`decode_program` / `encode_program` 是唯一 standalone codec。
`decode_graph(bytes, requested)` 的省略目标仅从已解析的实际正文选择 main_graph；
Shared 图在实际 Library 来源编辑。编辑器状态不能单独充当作者文档编码入口。

## 按文档打开的工程

按文档打开的 ProjectSession 将独立 Inline Program 拆为声明与 Attachment shell、按 GraphId
寻址的图拓扑以及按 NodeId 排序的节点组。节点组保留实际图归属、原图节点顺序与可选显示记录；
读取时校验每组的拥有者、角色、键和原拓扑。读取所选 Program 会完整验证该 Program，
相关精确资源继续由 ProjectSession 核对。其它资产正文随各自的选择打开。

该入口复用现有 typed reducer 接入普通节点创建、单／批删除和移动、节点属性、Pin 连接与
断开、函数库错误模式。Project 接受后按实际 Diff 回显，只持久化实际变化的声明 shell、
图拓扑组和节点组。删除保留其它节点的相对顺序，将关联连线、事件入口及处理器的变化
纳入同一个撤销步骤。局部自动排版和复制节点先比较选中引脚的入边与出边总数，沿较少的一侧取边。
复制按工作态顺序标记排列内部连线。反复向同一间隙恢复连线使标记重合时，回到原链核对顺序。
全图排版仍读取完整连线。

初次编码时，每张图的连线、走线、注释、折叠组和组引脚合计不超过 32 条时直接放入图头。超过时，
[拓扑页](src/document_pages/topology.rs)按图和记录的完整身份计算 128 位范围键，正文保留原身份。
连线记录另存前驱键以保持作者顺序。插入或移除一段连线只需修正后继的前驱，不给余下连线重新编号。
候选和原工作态比较持久树的变更路径，跳过共享子树。写入前核对命中页里的原记录，内容没变的页继续共享。
重开核对每张图的数量、范围、归属、前驱唯一性和链完整性。原有整图页可直接读取，首次改写图头时按需拆分。
首次拆分和整图移除需要枚举该图拓扑。缩回阈值以下时保留原有页范围，最后一条记录移除后恢复空图头。

独立 Program 与 Scene、Prefab、Effect 的内嵌图共用[节点页更新器](src/document_pages/graph_updates.rs)。
独立 Program 提供领域命令已确定的变更。已建索引的内嵌图通过[内联编辑](src/document_pages/inline.rs)
从同一候选根取得正反 Diff 与变更记录键，其他路径比较已验证的前后记录。按稳定身份归并
同页多个图的修改，保留原节点顺序号的空位，只拆分改动后的超限组。字段比较由
[作者定义](../../blueprint_definition/src/data/author_equality.rs)提供，包含浮点正负零和复合值。
页更新器不按节点模板或外部库身份选择算法。

独立 Program 通过 `blueprint.library_call_create` 创建内置和外部调用。外部来源由 Project
在同一作者版本上核对读取权限、不可变资源身份和保存版本，Adapter 再校验库声明与实现摘要。
创建时复用完整领域校验和双向 Diff，重建所选 Program 索引，只替换变化的声明和节点页组。
撤销移除该次新增的调用与依赖，保留独立导入的函数包。Shared Program 仍未接入此入口。

独立 Program 的 `blueprint.organize` 接受完整图引用和 `blueprint.organization` JSON。
当前支持没有折叠组的图。自动排版（`auto_arrange`）可指定节点或用空数组整理全图，
横纵间距各为 16–4096 个画布单位。对齐（`align`）至少选两个节点，
等距分布（`distribute`）至少选三个节点且须有足够空间。命令只写位置变化的节点，
保留缺省布局和现有连线。同值不推进版本或历史。批注、折叠组和路径的编辑尚未接入此入口。

`blueprint.node_clone` 接受完整节点引用和副本的绝对画布坐标。
`blueprint.nodes_duplicate` 以完整图引用和同图节点引用列表产生副本，
`blueprint.fragment_paste` 接受同一片段格式的剪贴板快照。后两项使用画布偏移。
一次确认按片段顺序追加节点并重映射本地节点、Pin 与内部连线，保留精确函数库契约及实现。
同图克隆和生成副本支持已绑定的变量及局部变量读写节点，保留原声明引用。
剪贴板片段不能携带绑定声明。图入口、返回或需要新增依赖的片段也会被拒绝。片段上限为 1 MiB，
确认身份还要求序列化后的完整请求不超过 256 KiB。节点、Pin、连线与正文受文档总预算约束。
批量副本的顺序、连线及其前后锚点随同一命令撤销、重做和保存。

独立 Program 的成员变量使用 `behavior.variable_create`、`behavior.variable_set` 和
`behavior.variable_delete`。确认通过同一个文档命令提交声明及受影响的图、节点、连线和
Slot 初值。已有节点或公开接口仍引用目标时，提交校验会拒绝删除。成员面板和无窗口调用
使用同一入口，撤销与重做以整条命令为单位。

独立 Program 在 `behavior.graph_actions` 下支持迁移连线和在线上插入节点。
以同图完整引用为目标，`behavior.actions` 的每项都提供 `behavior.operation`、
`behavior.target` 和 `behavior.arguments`，不使用别名。迁移先 `blueprint.pin_disconnect`
断开单条连线，再 `blueprint.pin_connect` 连接同一固定端到新引脚。插入先
`blueprint.nodes_move` 移动单个节点，再用两次 `blueprint.pin_connect` 分割原线，
先接替被占用的数据输入或执行输出。准备过程只更新候选，失败丢弃整组，确认后同一步撤销位置、路由和连线。

独立 Program 的 `blueprint.node_create` 可携带 `blueprint.connect_pin`，指定同图内现有引脚的完整引用。
可选参数 `blueprint.new_pin` 用新节点签名中的引脚键选择具体端口。未指定时按顺序连接首个兼容引脚。键不存在、方向或类型不符时整体拒绝。已有变量的 Get 可以替换占用的数据输入，旧连线及其路由与新节点、连线一次撤销。其它创建仍要求输入空闲。连接输入时可用
`blueprint.initial_value` 提供数字、布尔或字符串常量的文本初值。未提供变量引用的 GetVariable
或 SetVariable 可将输入或输出提升为新实例变量。声明、节点和连线在同一条历史记录中生效。
输出提升仅连接数据，Set 的执行路径由作者安排。

独立 Program 在 `blueprint.node_create` 中传入 `blueprint.interface` 完整引用，可创建绑定当前 Definition
内声明的调用节点。普通函数和纯函数使用 `CallFunction`，异步任务使用 `CallTask`。位置、绑定与签名引脚
在同一条命令中提交，引用不能与 `blueprint.variable` 同时使用。

独立 Program 的 `blueprint.node_create` 可以通过可选的 `blueprint.variable` 参数创建已经
绑定实例变量的读取或写入节点。参数为当前 Definition 的完整 `blueprint.variable` 成员引用，
节点类型为 `blueprint.program.get_variable` 或 `blueprint.program.set_variable`。命令从当前作者
声明解析 Pin 类型，并一次提交节点、绑定、Pin 和位置。位置使用与普通节点创建相同的画布坐标。

独立 Program 的图局部变量使用 `behavior.local_create`、`behavior.local_set` 和
`behavior.local_delete`。创建以完整图引用为目标，修改和删除以完整 `blueprint.local` 引用为
目标。局部变量只在所属图内可访问。类型变化在同一次文档命令中重绑该图的 GetLocal 和
SetLocal，引脚身份及兼容连线保留。删除仍在使用的局部变量或造成连线类型冲突的修改会被拒绝。
创建 `blueprint.program.get_local` 或 `blueprint.program.set_local` 时，向 `blueprint.node_create`
的 `blueprint.variable` 传入目标图内的完整 `blueprint.local` 引用可在一次命令中绑定声明。

独立 Program 使用 `behavior.function_create` 创建带类型化输入和输出的函数。命令同时创建
函数声明、专属实现图、函数入口、返回节点和起始执行连线。无窗口调用可显式传入
`behavior.visibility=private`，省略时沿用共享命令的公开可见性。`behavior.interface_set` 编辑
已有函数的名称、纯度和输入输出声明，并在同一次确认重绑实现图及当前文档的调用点。
输入输出行使用完整 `behavior.port` 引用保留端口身份，显式 `null` 分配新身份，省略时按原名
匹配。重绑保留同一逻辑端口上类型未变的现有 Pin。退休 Pin、关联连线、路径和组暴露引用一起更新。
现有公开函数支持修改名称和纯度。更改其端口或改为私有需要可验证的跨文档调用范围。
`behavior.interface_delete` 在
此入口删除私有函数及专属实现图，保留其它图和声明的顺序。当前文档仍有调用节点时，命令返回
所在图与节点的身份；公开函数因为缺少可验证的跨文档反向引用范围而拒绝删除。撤销和重做由
同一文档历史恢复原声明顺序、图、节点、Pin、连线与展示记录。

独立 Program 的 `behavior.task_create` 同时创建任务声明、专属图、BeginPlay、Return 和
起始执行连线。`behavior.interface_set` 可修改任务名称、可见性和输入输出，
任务不接受纯度参数，函数与任务不能互相转换。公开任务与公开函数沿用相同的跨文档保护，
未能核实外部调用时不能改动公开签名、转为私有或删除。私有任务使用 `behavior.interface_delete`
删除声明和专属实现图。

## 宿主行为的确认身份与图动作

共享领域内核提供 `behavior::author_identity::with_confirmed_behavior_ids`，由正式宿主
producer 在同一次同步 prepare／replay 中显式调用。命名空间绑定原 Project CID、源
cursor、项目、owner、作者 revision 与有界完整请求摘要；新声明、Slot、函数入口／返回、
动态 Pin 和局部变量按角色与序号派生身份。无确认 scope 的纯候选仍使用原创建行为；
`confirmed_fresh` 在缺少 Project 上下文时拒绝。scope 通过 RAII 在成功、错误与展开后
清除，禁止嵌套或跨异步/线程使用。此上下文不授予写权限，Core 仍需对照原实际来源重准备。

`behavior.graph_actions` 以一个完整当前 GraphRef 为目标，一次事务执行 1–1024 个已有
节点创建、属性、移动或 Pin 接断线动作。请求总计至多 256 KiB；`behavior.actions` 每项
包含 `behavior.operation`、原 `behavior.arguments`、可选 `behavior.target` 和创建别名
`behavior.alias`。`behavior.aliases` 可声明已有本图 NodeRef 的本地别名。别名引用采用
`{behavior.node_alias, behavior.pin_key?}` 或 `{behavior.node_alias, behavior.pin_index?}`；
不指定 Pin 时表示 NodeRef。别名仅在本次候选解析，不写入作者正文或伪造结果 Diff；
需要作者可见标签时显式执行原 title 属性动作。

对没有 comments／groups／groupPins／routes 的当前图，连续普通动作共用一份可丢弃
Editor 投影，签名／Host 边界才提交该段 GraphData。已有辅助展示记录的图沿原路径清理
连线与退役记录；不改变断线后重连的 route 退役语义。签名和 LibraryCall 构造复用同一
目标/计划内核并保留原完整 Definition 验证，省去重复的作者正文 clone。节点／连接定位
仍有有界扫描，费用须覆盖实际源声明和动作数量，不能仅按短请求字节假定成本。

每个子请求 ID 来自同一确认 scope 的稳定序号，继续使用原节点、签名、Host 和 wire
校验。子请求的精确函数包来源仍经原 dependency requirement／descriptor 验证；Host
多节点辅助构造的别名指向唯一目标 HostCall。前向/重复别名、跨图目标、嵌套 batch、
GraphData／NodeData／正文构造字段均拒绝，错误丢弃整个事务候选。静态 schema 中的
动作仅描述共享内核；各正式宿主仍须显式登记 producer、费用、局部可逆记录和冷恢复验证。

## 普通项目节点编辑

以下介绍早期 Reference 交付使用的领域 reducer／记录。它不说明当前文档工程的默认容器、等价操作或验收；当前入口见上节。历史命令名和边界用于定位共享实现。

Reference 阶段的独立 Inline Blueprint 接入 `blueprint.node_create`、
`blueprint.node_move` / `blueprint.nodes_move`、`blueprint.node_delete` /
`blueprint.nodes_delete`。节点库、GUI 和无窗口调用共用原作者规则及 Project Command。
新增节点保留真实 Node/Pin 身份，可继续移动、删除；函数入口／返回仍由声明管理。
删除同事务清理关联连线、展示引用、事件 Handler 与保留入口；Undo 恢复原身份和顺序。

普通独立 Program 的节点创建使用局部 NodeInsert（schema1），以原 Project CID 和
source cursor 绑定出生身份，只记录真实新增节点／Pin、presentation 与稳定末尾锚；
正反 Diff 不携带完整 graph/attachment 或全 node_order。当前成员根同时供字段、移动、
显式物化与保存使用。当前 standalone descriptor.delta_version 为1，只接受当前完整
codec；不提供旧 descriptor、内部候选格式或 topology node_create 的兼容 reader。
原 Reference 容器见[历史导入设计](../../docs/architecture/reference-resource-import-design.md)。
具体已验结果与600冷开、连线剩余首红见
[700节点实施记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/blueprint-storage-700-progress.md)；不是700节点完整交付。

G3当前根子片将节点业务顺序统一为同一持久槽表的NodeId前后链接，保留退休值，
删除重复ordinal／tail／previous来源。comments、groupPins、events、handlers的当前
持久根及Node／Pin／Group精确反向定位，与现NodeInsert、字段、移动、完整物化和
App显示读取同一Working。冷预算按实际object／struct-sequence位置预付附属集合，
不把普通Node／Pin数组计作附属。声明内容仍绑定不可变来源；G4的入口与Parameter来源
成员资格读取当前handler／interface，冷Undo恢复后也采用同一lookup。本轮没有局部改声明
的producer；后续变更须同步失效该来源。该子片当时格式为descriptor6；现仅读当前descriptor8。
Native／真实Chrome／Main双SDK及GUI保存新PID范围见
[G3证据](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-storage-g3-current-2026-11-02/README.md)；
该片不替代后续PinShape与局部删除的独立验收。

G4的单节点／原批量节点删除使用当前 `LocalNodeDelete1`，与PinShape1、NodeInsert2、
WireDelta1共同位于唯一standalone descriptor8。记录仅含原request、完整asset/graph、
被删NodeData/presentation、稳定Node/Handler run锚和实际wire/routes及辅助行闭包，
不带完整graph、attachment或order数组。comments可保留空成员，Group及GroupPin沿原
规则清理，合法空GroupPin行也完整计入删除／逆向恢复；事件声明和SDK imports保留。
节点／Pin／Handler退休身份、原顺序、parent/peer、参数来源及完整正反Diff同源校验。
正向来源覆盖在owning replan前拒绝遗漏行，逆向核当前＋incoming＋empty/children，
避免非法小payload借大来源分配。预算将DTO／codec／读取比较与候选各根I/R/D分开，
保留真实before全删／after全加和GroupPin四层引用更新；不提高Hot限额。
旧standalone topology nodes_delete与descriptor7历史明确拒绝，无兼容reader。
Main GUI、Saved／新进程和后续长历史范围以[实施记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/blueprint-storage-700-progress.md)为准。

S1b为Program建立当前边顺序、Pin邻接和route的持久根，借用
`connections_iter` / `connection_count` / `routes_iter` / `route`读取；显式完整物化出口
统一安装当前根，App显示DTO在消费处collect。连接/断开使用局部WireDelta1，按真实
邻接闭包记录删除段、稳定存活锚和route，反向恢复原顺序与浮点位，不带完整graph或
attachment。当前descriptor8继续拒绝旧standalone topology wire载荷，瞬态wire_noop不可
持久或回放。新费用缓存仅在Program已有payload map内；有限Float.value
在四个原局部门均获证明后免去不会执行的索引重建预留，其余情况保持保守。
只读connection/route作者记录Ref描述完整局部Diff，不因此新增Query节点或写能力。
预算预检借用Value和实际缓存，先预付再两次借用反序列化DTO；不克隆Value，不依赖
载荷自报闭包降低费用。具体本轮已验范围及尚未通过的整体目标以实施记录为准。

G1后，公共title/enabled/move使用同源领域规则和实际记录／签名／行schema费用，
覆盖内置节点和真实外部LibraryCall；不再按Float、固定Host目录或库名选择存储费用。
NodeDelta、Move和Diff2保持各自协议，预算预检只读已计量数据和实际请求形状，不为
取得费用先复制全文或分配临时JSON。原Float专项收据保留其历史范围，不能代表当前
通用算法或600/700长历史cold与Inspector回显已经通过。

增量预算的 B 树单节点开销、节点数和乘法溢出检查统一由
[通用计量函数](src/incremental_adapter/cost_math.rs) 计算。各调用方仍按实际布局区分
键值分列和元组对齐，并分别计入独立树根、空表保留的叶节点及操作所需的额外路径。

节点删除与 PinShape 变更共用[语义请求计量](src/incremental_adapter/node_budget/request_cost.rs)。
每个顶层参数从深度 0 开始，列表和对象每嵌套一层加 1，超过 64 层拒绝。
按借用的参数、键名和引用计算原生内存上界，序列化见证与稀疏移动仍按各自的实际布局计量。
创建、删除、PinShape 变更和图操作序列都通过[已准备的环境](src/incremental_adapter/node_budget/domain_environment.rs)
计算签名的 Pin 行开销，包含标签回退到 ID 所需的字节。已有连线、作者记录和 JSON 仍由各操作分别计入。

Program 中不含分组联动的单节点／批量移动，可使用独立的
[局部移动预算](src/incremental_adapter/node_budget/move_budget.rs)。该上界来自实际
请求和被移动节点的缓存计量，逐项覆盖稀疏规划、当前记录克隆与校验、持久树路径、
MoveBatch、双向 Diff 和临时 JSON；无变化批量请求的再次证明也包含在预留中。
它替代这条已具备局部实现的路径所使用的整份 Working 倍数预留。

资格检查只读当前完整 Ref、计量和持久集合。分组、计量缺失、可能比较未计量旧正文，
或局部保守证明不能保证优于原上界的情况保留原通用路径。Project 仍在当前 typed 上界
全部可用时才运行原因验证器；
失败计费、权限和新鲜材料检查继续沿原合同执行。该调整不改变 Move／Diff 协议，
也不按节点模板、库名称或项目规模选择预算。

PinShape 的 prepare 分别预留临时空间与返回物留存：局部候选 Working、规则选择与
持久树路径只属于本次准备过程，仍完整计入 work／stage；返回的 Delta JSON、双向
Diff 与独立 Core shell 计入 resident。各项原 DTO／codec 倍数保留，显式输出上界
不优于旧值时沿用旧值。返回 Working 的正反 transition 继续使用包含索引和 COW
路径的原三轴上界；两种返回值通过不同的 ResultOwner 明确区分。

Enabled采用显式`NodeEnabledChanged`与真实属性/作者记录，完整Ref、原值与基线均须
核对，不再通过缺关系的Pin `NodeUpdated`表达状态，也不复制未变的outgoing关系。
NodeUpdated保持完整行语义；G1的公共enabled费用消费实际目标记录与同源行schema，
不按degree预留全图重建，也不按模板名豁免费用。各操作的大图准入仍以实际闭包与
本轮收据为准。nestedDiff严格使用`cell.semantic_diff`
schema1，Snapshot仍1，无旧reader；见[ADR-0053](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0053-enabled-state-semantic-diff.md)。

其它结构修改仍使用带版本的可逆拓扑前后像，严格校验目标图、现有节点／边、
展示及事件附属变化；字段和移动 Delta 保持当前格式。单次拓扑 Delta 最多 4 MiB，
正反语义 Diff 合计最多 8 MiB，超限拒绝且不修改作者状态。结构操作复用完整领域校验并
重建有界 resident 索引，保证保存、重开和继续编辑一致；它不是大图结构编辑的稀疏性能优化。
已有字段／移动操作继续使用稀疏路径。Library、Shared 和 UI／Scene 内嵌行为不开放本拓扑变体。
普通独立图第二版已接入 `blueprint.pin_connect` / `blueprint.pin_disconnect`。数据连接
替换目标输入的旧边，执行连接替换源输出的旧边；一次确认进入一次原子事务。断开引脚
移除该引脚的全部关联边，相关 route 同时清理，Undo 恢复原边顺序、身份和 route。

连线增量冻结完整源／目标 Pin Ref，冷校验从当前真实邻接重算允许的边及route闭包，
禁止借连线修改节点、事件或其它展示字段；完整 owning codec 继续核验类型和来源。
重复连接和空断开先走正式验证，再以精确临时证明返回零历史、零作者版本变化；
该证明不能持久化或回放。节点增量格式保持当前NodeInsert2，连线仍受原结构预算和独立图范围限制。
当前S1b验证见[存储实施记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/blueprint-storage-700-progress.md)；
[连线编辑第二版](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/blueprint-wire-editing-v2.md)保留此前界面交付范围。
第四版将 `blueprint.property_set` 接入相同 Reference producer。普通独立蓝图可修改
名称、启用、节点宽度和高度、常量值、Print String 设置、Format Text 参数数量，以及转换、比较、集合、
宿主签名和既有声明的节点选择。现有 LibraryCall 的输入／参数覆盖及上下文绑定复用
原正式稀疏规则；不新增重绑定、声明写入、独立 Library、Shared 或
内嵌行为的持久 producer。界面与无窗口仍共用现有字段 schema、完整身份和 Command。

`blueprint.width` 和 `blueprint.height` 分别接受画布坐标单位下大于 0 且不超过
10 000 000 的有限数字。每次确认只改变所选维度，保留节点原位置和另一维度。
转换为 `f32` 后与原尺寸相等的请求保留原展示记录和历史。尺寸变更沿用可逆
节点展示记录，并生成对应的尺寸属性 Diff。

常量和 Print String 保持拓扑，复用原 NodeDelta。改变 Pin 清单的参数采用当前
PinShape1，冻结原语义请求、必填可空 birth 及目标NodeData/presentation的精确前后像，
并保存实际移除的wire/routes和GroupPin行。PropertyTopology1及原TopologyDelta.property
producer/reader已删除，不提供旧格式迁移。正式 transition 在同一当前Working根上重执行
目标作者规则，核精确闭包与存活／退休身份；Undo 恢复同一组Pin和原关系，
不接受借参数改写其它节点、声明、边或布局。
Print String 的 `blueprint.text_color` 使用四个 `0–1` 的 RGBA 分量，Alpha 随作者状态保存并传入运行时。
已有的 `cyan`、`yellow`、`red` 和 `white` 可继续读取和提交，并保留原保存表示。
普通 Program 的新增 Pin 绑定原 Project CID、source cursor、完整目标、原语义请求、
作者基线和最终槽位，并检查当前已知的退休身份；存活 Pin 保留身份。FormatText 和
动态签名共用同一派生规则，缩参仍遵循原连接与 route 规则，Undo 恢复原身份与次序。
正式请求实际需要新增 Pin 而缺少确认来源时拒绝；纯候选与 Draft 不获得项目写权限。
具体合同见[ADR-0054](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0054-confirmed-property-pin-birth.md)。本身份片仍在
验证范围见当前实施记录；PinShape的限定通过不代替600/700长历史恢复。

普通属性同值仍核对目标、类型、权限及基线，以不可持久化的临时 no-op proof 返回
零事务／零历史；普通 Float／Vector 的正负零按原持久字节区分，Library override 原有
归一规则独立保留。单次参数拓扑仍受 4 MiB delta／8 MiB 配对 Diff 预算，超限原子拒绝，
并非大图结构编辑的稀疏性能优化。验收见[节点属性第四版](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/blueprint-node-properties-v4.md)。

DomainFull 集成继续保留上述第四版 typed producer，不以早期四种常量的受限属性门槛
覆盖当前能力。精确同值仍执行完整字段 reducer、身份和基线校验，不要求分配下一个
作者 revision；因此 revision 已到上限时只允许经验证的同值，实际变化仍原子拒绝。
同值证明绑定请求和 revision，仅在当前会话内重算验证，持久校验与 transition 明确拒绝。

## 身份与编辑

`GraphTarget::Definition { definition, graph }` 是唯一目标。所有 Command 规划、语义查询、
EditSession 和确认回放显式接收真实图上下文：`BlueprintAuthorPlan::from_kind_for_graph`、
`BlueprintSemanticAdapter::new_for_graph`、`BlueprintEditSession::new_for_graph` 和
`replay_confirmed_property_for_graph`。规范路径携带 owning 文档和完整 Definition/Graph/Node/Pin 身份。
缺失上下文不分配替代身份，不按名字猜测图或 Pin。

所有已确认修改由 owning Adapter 经 Project Command 发布。连续交互仅改临时 Draft；
取消不改作品历史，确认一次事务。纯 reducer 原子校验引用、预算和候选，GUI/Agent/CLI 共用。
删除事件入口同时移除其 Handler 并清除事件保留入口，保留 Event/Port 身份和宿主来源；
默认 ready 节点也走同一路径。完整 Diff、Undo/Redo 与保存重开恢复真实作者状态。
保存时允许未完成图；编译/运行再报告未绑定声明、类型错误和不可执行控制流。
单次事件试跑由 `program_compiler::trial_definition` 选择零参数事件入口。
独立蓝图的“试跑当前图”和“调试当前图”通过 `graph_run_definition` 也可直接进入零参数函数或任务。
此时只保留主图身份，不触发主图事件。需要参数时，请在调用图连好参数并从调用方步入。
两种试跑共用临时编译闭包。
沿执行边与反向数据依赖保留节点，递归纳入实际调用的本地函数、任务和 ForEach 回调。
未调用的函数正文不参与试跑的可执行性检查；正式运行与完整定义编译仍检查全部图。
身份、结构、类型签名及预算检查保持不变，裁剪结果不写回作者文档。
运行诊断从同一冻结定义解析图／函数、节点及缺失数据引脚名称，并附上资源路径。

普通节点片段只复制闭包内节点/Pin/连线；依赖外部声明的节点拒绝不完整复制。
片段必填新基线身份 `cell.blueprint_fragment`、版本 1。整文档/资源包复制保持精确资源版本，
重映射所有内部稳定身份以及当前接口/类型/局部声明引用。

函数库节点由 `blueprint.library_call_create` 与定义的 `library_imports` 同事务创建；
G2将该原语接入Reference项目，精确来源与callable已保留时沿NodeInsert2局部创建；
新增import或同包新增callable时由原通用ResourceTopology事务同时安装正文与精确依赖，
保留该metadata变化的有界Full成本。两条路径共用领域CreationPlan、签名规则、原CID／
source cursor的出生身份和Project Command，不新增节点专属持久化算法或项目格式。
`blueprint.library_input`/`blueprint.library_parameter` 仅覆盖描述中已声明的稳定字段，
Null 清除覆盖。细粒度覆盖复用稀疏 NodeDelta 和借用库声明的确认投影，
不重新编码整个作品。输入／参数确认与当前已保留覆盖值完全相同时，仍核验完整目标、字段、
当前来源、权限与作者基线，经 Project 的临时 no-op proof 返回零历史、零作者版本变化；
proof 不能回放为历史 delta；Number 覆盖沿用原有有限值校验与负零归一为正零的规则。
编译按连线、节点覆盖、声明默认值的顺序取输入，连线要求精确类型。
函数库片段必填 `library_imports` 依赖闭包；复制、克隆、粘贴保留精确实现引用和库端口身份，
重新分配本地导入/节点/Pin 身份。相同发布身份的不同契约或实现原子拒绝，缺字段载荷不迁移。

`blueprint.library_error_mode` 以完整 Node SemanticRef 和
`blueprint.error_mode = propagate | capture_business` 设置业务错误模式；Inspector、Agent、CLI
共享这一个正式 Command。仅有已声明业务错误的 Compute Task 可设置捕获，默认传播省略持久字段。
捕获保留原有 Pin 身份，增加 `failed` 执行口和稳定 String `code`/`message`/`field` 输出口；
关闭捕获前须断开这些新增口的全部连线，拒绝不会丢失连线或已确认值。
模式切换复用稀疏 NodeDelta，确认一次事务，Undo/Redo 复用同一组 Pin 身份；技术错误、
权限、预算、取消与来源错误仍向上传播。界面选择先留在 Draft，取消不提交作者命令。
相同模式仍核对完整目标、实际签名与授权，成功受理不增加作者 Revision、历史或会话游标；
durable Command 返回 `Validated`，memory-first 返回同游标的 `AcceptedInSession`。
大节点仅为同模式生成不可回放的临时证明，真实切换仍保留完整字节回退路径。

外部函数包的 Project 描述由 `FunctionPackageProjectAdapter` 管理，schema 为
`cell.blueprint_function_package_document`、版本 1，内部资源扩展名 `.cellfunclib`。
`prepare_function_package_import` 静态验证原 `.cellfn` 后由 Project 将原归档和描述同事务导入；
领域聚合校验全部分块，Project Core 不执行 guest。来源由 Project/asset/revision 完整身份绑定。
正式 `query_domain` 返回严格验证后的单个只读包摘要，根身份包含真实 Project/Asset，
保留原文档 revision；查询不读 blob 或执行 guest，不产生作者历史或写操作。
`LibraryImportSourceKey` 同时包含库 namespace、版本、来源和实现发布，允许不同精确来源共存。
跨项目没有来源映射时保留函数节点为不可执行占位，不能静默换到当前同名库。
编译后的只读调用继续携带原完整来源，外部 Task 的 required set 与运行解析不按相同摘要
合并不同 Asset/Revision；细节与回归范围见[项目函数库](../../app/cell_editor/docs/function-libraries.md#task-编译与执行的完整来源)。

`blueprint.library_call_rebind` 在原作者基线上恢复精确来源或切换兼容实现，一次更新
整个所属导入。恢复保持完整 ExactCallableRef，兼容升级要求全部已用 CallableSpec 相同，
保留 Node/Pin/覆盖/连接/布局；接口变化原子拒绝。应用交互及授权边界见
[项目函数库](../../app/cell_editor/docs/function-libraries.md)。

## 库类型来源与编译（M4B）

库类型复用唯一 `LibrarySpec.types` 声明；`LibraryType` 的本地库导入和
`ImportedLibraryType` 的外层公开导入／实际库导入均须完整匹配。相同 `TypeId` 不代表相同来源。
`ResolvedTypeContext` 只借用已经冻结的输入；类型解析、作者 literal 与端口编译沿同一上下文，
不新增作者正文、Widget 来源或运行授权。

`resolve_library_type_source` 从组合根提供的可信目录核验实际完整库声明、callable 摘要、
publication 和精确包来源，并用 SDK 的静态 `library_type_contract_digest` 重算完整 types 摘要。
只有构造器、变量或局部槽而没有外部函数调用的图，也执行同样的来源校验。
程序仅将实际引用的有限类型闭包并入唯一 `CompiledProgram.types`，所有来源合计最多 64 声明；
未引用声明仍参与完整来源摘要，不能裁剪合同后冒充原库。保存作者引用不要求执行实现已安装，
编译时缺失或不匹配目录明确拒绝。

公开接口携带只读 `required_library_types` 完整来源。`reference_owner` 是 Project 核验的
真实声明资产，用于复制归属；Shared 端点必须提供实际 declaration source，不能按端点猜测。
公开属性的构造 literal 保留转发者实际端口上的外层 ImportId／库 ImportId 组合，
嵌套 Array、Struct 和 Enum 只从该完整合同及已验证的库来源编译；其它调用方地址
必须提供自己的冻结类型上下文，不能忽略外层导入。实际代码所属的浮动 owner 才规范化为
当前冻结 pin，foreign owner 与 foreign pin 保持来源并接受完整核验。
复制只重映射作者所属的库导入和外层导入，库内 Type／Field／Variant ID 保持不变。
旧 Definition 类型的唯一发现保留明确歧义错误；库类型始终按完整地址解析。
附件和 Library 只读查询增加 `behavior.library_types`；现有 `behavior.import_types` 的
`behavior.signature` 携带完整公开库合同。元数据在构造查询树前限制为 16 KiB，超出整字段为
Null，调用方须拒绝构造类型表；作品正文不会被截断。

Named 函数字段现支持 inputs／outputs，以及使用同一 AuthorValue 的复合默认和参数；
覆盖值按实际 owning LibraryImportId 验证。scalar／buffer profile 仍拒绝非空类型声明与
Named 字段，typed profile 的真实 guest 与双宿主执行已有独立证据。M4D 的 Command、
编译及保存编码回归与 Inspector、实际 Native/Web 窗口验收分别记录，不互相替代。

## 当前行为和编译

Inline/Shared attachment、Slot 初值/绑定、抽取 Library、来源重绑定、完整公开接口和受控类型
沿用统一 source resolver 与正式 Command。`EmbeddedBehavior` 仅作为内部 Definition/Slot 组合。
事件 Handler 共享唯一 main_event_graph，首次事件创建建立该画布，参数化事件入口直接提供真实数据输出。
Function/Task/Command 图保持独立作用域；没有事件的 Definition 可使用 `main_event_graph=None`。

编译通过共享 `blueprint_compiler` 的 `compile_definition` / `compile_definition_with_types`，
本包同名出口只重导出唯一实现；从当前 Definition、
必填的精确 `DefinitionSourceKey`、抽象绑定类别、类型化导入和宿主目录构建共享运行程序。
Slot 初值、实际对象与资源绑定由组合根生成独立 `InstanceBindingPlan`；编译器不接受具体实例初值/绑定。
已公开的接口同时登记类型化签名；无公开接口的程序与零端口接口均合法。
运行时不读 Widget 状态，不改作者文档；Shared code 来源与实例 Slot/Owner 状态分离。
公开 ABI 校验引用实际完整来源，支持当前多端口、Function/Task 与受控 nominal 类型。
声音控制复用 HostQuery/HostCommand 的动态签名、Inspector 操作选项和统一行为作者命令。
`audio.play/play_one_shot` 提供序号输出；`audio.is_playing` 提供布尔查询；音量、音高和 Fade 由宿主校验范围。
`audio.ended` 创建正式组件事件，参数直接出现在入口数据 pin；Inline/Shared 编译均核验
Scene/Prefab 模块、AudioSource 绑定和固定 serial/reason 签名。资源声明支持 expected_kind=audio。


当前数据和编译细节见 [受控数据作者说明](docs/controlled-runtime-authoring.md)。
历史分阶段记录仅用于追溯，旧格式门槛和转换方案不构成当前读取行为。

## 逻辑与表现分层

`NodeData` 保存功能、Pin 身份及逻辑参数，不保存画布坐标或尺寸。
`GraphData.presentation` 使用稳定 NodeId 关联 `NodePresentation`，并保存注释、
折叠分组和连线路径。路由只引用逻辑连接，不建立另一套输入、输出或调度关系。
整体移动注释框及其成员时，两端节点都属于注释的连线路由点跟随平移，即使转接点位于框外。
跨边界连线的路由点保持原位。仅移动框时，成员和所有路由点均不移动。
移动、对齐、尺寸和折叠状态不得改写节点功能、实际连接或函数调用关系。

类型化增量 Adapter 将逻辑与表现编辑表达为独立、可逆的 delta；连续交互仍先更新 Draft，
确认后一次 Project Command / Transaction，取消不产生作者历史。
Program、Library 以及 UI/Scene/Prefab 内嵌图复用拥有者文档的作者会话、保存和恢复，
不另建画布正文或编辑器 Undo。`memory-first-authoring` 的默认接入与应用层体验
另行验收；具备 Adapter 并不意味着所有生产调用方已经切换到增量路径。

函数声明区分 Pure/Impure 和 Public/Private。编译核验实际函数调用的副作用，
运行求值不读取表现数据或 Widget；隐藏执行 Pin 不能使带副作用的函数变成纯函数。
新建和抽取的函数统一由一个 `FunctionEntry` 和一个 `Return` 承载接口；入口输出输入参数，
返回节点输入返回值，两者引用同一函数声明与稳定 PortId，不建立独立参数列表。
入口／返回不能由普通节点操作新增、删除、复制或禁用，位置仍通过表现 Command 编辑。
不提供旧函数升级、参数节点迁移或旧事件入口的函数编译兼容。已有旧蓝图可废弃，
但不会自动删除磁盘文件；函数需按新结构重新创建。任务与主图事件入口不变。
函数签名编辑同步入口、返回及调用节点；删除端口或改变类型会在同一事务移除受影响的连接，
改名与重排保留稳定端口和连接，整体支持撤销。
图折叠、函数抽取、内联和排版通过相同作者命令路径执行，GUI 不拥有独占写入能力。
组移动的预览与组织 reducer 从有效节点布局计算位移，缺省布局使用领域默认值。
只有位置改变的成员新增展示覆盖，未参与移动的缺省节点保留隐式布局。

折叠区块内部显示唯一输入、输出边界节点，输出可为零到多个引脚；执行 Pin 与数据 Pin
保留原类型。`GraphPresentation.group_pins` 保存主动暴露的 `GroupPin { node, pin }`
稳定引用，已有跨区块连接自动纳入接口，两者去重。接口不复制逻辑节点或连接，也不参与
运行编译。`OrganizationOperation::SetGroupPin` 经原 `blueprint.organize` Command
添加／取消主动暴露；引用必须属于区块且指向现存真实 Pin，整条命令原子校验。
删除成员／引脚、展开和抽取清理或转移对应引用；整文档复制同步重映射节点、Pin 和区块身份。
取消主动暴露不会断开已有连接，仍有跨边界连接的引脚继续显示。

## 验证

```bash
cargo test --locked -p blueprint_definition -p blueprint_editor
cargo check --locked -p blueprint_editor --target wasm32-unknown-unknown
```

包内测试覆盖当前身份、原子编辑、图作用域、类型签名、Inline/Shared、复制、保存重开和
新基线严格拒绝旧信封。GUI/浏览器运行验收由 App/frontend 集成完成。

## 文件后缀

蓝图程序资源统一使用 `.bp`，新建默认为 `New Blueprint.bp`；按后缀导入也识别 `.bp`。
内部 `cell.blueprint` domain、Blueprint AssetKind 和作品 schema 不因文件后缀变化而改名。
蓝图库后缀不受此变更影响。既有工程的 Catalog 身份与路径不自动重命名，历史验收记录保留原文。

## P5 同步函数的跨实例编译

Function body 的 `PublicCall` 仅在实际导入签名是 Function 时通过同步可执行性校验；
Task、公开 setter、Signal 订阅与其他等待继续拒绝。Pure Function 的外部效果限制保持，
不能用公开调用伪装纯计算。编译仍输出原 `NodeKind::PublicCall` 和完整冻结 import，
Runtime 在 begin 前再次解析真实同步端点，不新增平行的调用节点或执行器。
真实作者参数依赖保留可见来源，只有已有合成参数绑定使用 `ParameterBinding`。
契约与分层验收见[跨实例调试](../../docs/architecture/blueprint-debug-calls.md)。

### M4D 库调用作者值编译

函数 input override 与 parameter override 由 owning Definition 中的真实库导入地址
验证及归一，再经同一个 `blueprint.property_set` Command 修改一个 node property。
primitive 的旧 SemanticValue 编码保留；复合值使用既有严格 behavior AuthorValue 对象。
完整与 incremental reducer 共用同一归一入口。仅借 imports 的 confirmed scalar replay
遇到复合值时返回缺少上下文，由正式作者 snapshot 刷新；不会构造临时 Definition 或绕过
Command 校验。Delta 校验也拒绝与该 owner 合同归一结果不同的值。

编译发现 inputs、outputs 和 parameters 中所有 Named 根，参数专用类型同样加载实际
完整库闭包及来源。库 default 是 LibrarySpec 内的本地 Named 地址；作者 override 必须
保留实际 LibraryImportId，完整验证后才转换为库内候选。Const 默认通过实际 Core binding
与 Program table 投影；连接仍优先于 override 和合同默认。作者复制仅映射本地 import
身份，外部库 TypeId、FieldId、VariantId 保持。Inspector 复合表单与产品窗口验收另行记录。

## 复合函数字段 Inspector

`inspector_schema` 以实际 Definition 与 LibrarySpec 校验 Record、List、Enum、Color 和
Vector 的默认值／override，只读摘要不在每帧复制复合正文。结构化编辑从完整当前合同
取得有界候选；库内默认值仅在校验和归一后限定到本地 LibraryImport，override 则使用
所属 Definition 的完整地址。确认前先借用校验整体预算，再生成同一 `SetProperty`；
临时验证只携带当前 import／function ID 与待改字段，不复制节点的其它复合 override。
Bytes 仍只接受运行时连线。前端表单、Command、编译及真实应用验收分别记录于
[阶段进展](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/blueprint-function-library-progress.md)。


## 函数库对象上下文（M6B2a）

`blueprint.library_context` 是原 `blueprint.property_set` 的窄字段，接受 Null 或唯一的
`library.binding` typed BindingId 文本。作者只保留 `LibraryCallProperty.context_target`；
运行对象、Owner、权限和代次不进入作品。Inspector、Agent、CLI 使用同一 reducer。
缺目标允许保存，编译要求真实 Local UiWidget binding 并原子创建 `CompiledLibraryCall::new_bound`；
原无上下文构造器和三种 WASM profile 不取得对象能力。

更换目标保留节点、Pin、连线和输入/参数覆盖；同目标经原 Project 无变化核验返回零交易。
临时 no-op proof 只可由当前 state/source/request/revision 重算接纳，不能作为历史 delta 回放。
Library 文档的 UiWidget requirements 同时用于完整和稀疏路径验证。嵌入 UI 的固定 shell
只允许经内层 Working 完整核准的 LibraryCall 属性变化，不能修改外层 Widget/slot/targets。
本层正式作者/编译回归、App 运行和双端窗口验收按阶段分别记录，不以编译替代产品出口。

## Scene Animator 函数对象上下文（B2b，待集成验收）

Editor 按 `HostContextSpec::bound_object_kind()` 返回的确切类别核验 BoundObject LibraryCall 绑定；Animator 只接受
Scene 编译端点，Prefab、UI、standalone/utility 不代替 Scene。Library 的抽象 Local requirement
同样必须是 Animator 且 host 为 Scene；具体 Scene slot 从完整 entity/component 引用核验真实组件类别。
完整 reducer 与稀疏 action/delta、同选 no-op 继续复用原 Project 路径，不建立新的写入或历史。

Inspector 的可选只读 `LibraryBindingContext` 跟随完整作者 EditContext，携带 owning host kind 和
经领域校验的 BindingId→ObjectKind。Animator 缺少该来源时仅显示未配置项；仅真实 Scene 的 Animator
类别可选择，不按名字、普通 Component 或 Entity 猜目标。原 UiWidget 无新投影时保留既有行为。
类别投影参与原 metadata epoch，换来源后旧 opaque key 失效；显示名消歧不改变真实 BindingId 或选项顺序。
本分支仅完成实现和静态检查，Cargo、正式 App/Native/Web 验收由集成测试中心执行。

## UI 公开 Number 函数上下文（M6B2c）

`HostContextSpec::UiPublicPropertyNumber` 没有 ObjectKind。作者节点先创建未配置占位，
仍可保存；正式编译明确拒绝缺少上下文。选定上下文复用 `blueprint.library_context`，值为
`Null` 或严格单字段 `{library.import: ImportId}`，指向当前 Definition 已声明的 UI Resource
公开 Property Number 导入。原 `{library.binding: BindingId}` 只服务真实 BoundObject 分支，
保留 UiWidget 与 Scene Animator 两道类别／来源校验；caller 不因调用 UI 属性而改变宿主类别。

Inspector 的“公开 Number 属性”选项从 owning Adapter 的只读 `public_ui_imports` 投影生成，
保留完整导入合同与原作者租约。写 Task 不列出只读属性；缺少可信来源时只允许清空，
不接受 UUID 文本。Project Command、无窗口调用与 GUI 使用同一 reducer、稀疏 delta、
无变化证明、Diff 和 Undo/Redo，目标切换不改节点 Pin、连线或业务参数。
UI／Scene embedded working state 在动作与 delta 回放时都检查 immutable shell 的真实 UI
资源类别；Standalone 和 Library 分别检查实例资源或抽象 ResourceKind::Ui 合同。

编译使用 Core 的 `new_public_property`，只保留准确的 public ImportId。
`public_target` 是 Definition 保留的 Handle 输入，经原 UiCreate 等接收者数据流连入，
资源 Binding 只证明公开合同来源，不充当运行实例。完整冻结签名继续走既有 import 归一化、
精确来源与公开合同核验；Shared UI 的代码来源可为 BlueprintLibrary，不把代码资产类型
误当实际 UI 端点类别。SDK 的标量输入／参数不会出现接收者 Handle。

作者回归位于 `library_context_tests`：覆盖公共 import 选择、Draft 准备后取消、稀疏 Diff、
同选零差异、Undo/Redo、新 working state 编解码重开、缺失可信元数据、只读拒写与未配置编译拒绝。
该代码切片的 Cargo、实际 ProjectSession 端到端与 Native/Web 验收由中心集成统一执行；
源码回归稿不代表实际应用验收通过。

M6D4 显式 Capture Business 仅对独立同步声明错误profile开放，普通Propagate保持纯数据；
稳定角色Pin、分支支配、成功数据退休、带线切换拒绝和原Project Command共用原作者边界。
正式说明见[同步业务错误](../../app/cell_editor/docs/sync-number-business-errors.md)，本阶段必要实际已完成，Web冷首软截止与作者核对范围见本版记录。

### 排版历史体积

`blueprint.organize` 中不涉及折叠组的自动排版、对齐和等距分布，在共享领域 Adapter
验证完整 presentation 后复用 `nodes_move` typed delta；GUI 和 CLI 保留同一个操作入口。
历史完整记录实际节点坐标和 presentation 的前后值，不再重复内嵌整张图或附件正文。
在 Program 资产会话中，涉及折叠组、注释或路由的组织操作，以及跨图的
`behavior.function_extract`，经过预算准入后以完整事务记录正文和双向语义差异。
抽取时按连接数预留边界参数与引脚的空间，并用 Project 分配的事务身份派生新图、
接口、节点和引脚的 ID，保证冷重放与首次确认一致。增量处理报错或预算不足时直接拒绝，
不绕过校验。撤销、重做和恢复由 ProjectSession 统一维护。此处不扩展分页文档的操作范围。

## 关闭项目 delta 准入与精确字段比较

`BlueprintProjectAdapter` 与 `BlueprintLibraryProjectAdapter` 实现正式
`validate_persisted_delta`，分别只接受 `cell.blueprint.program-working.v1` 与
`cell.blueprint.library-working.v1`。公开的 `validate_persisted_blueprint_delta` 复用
现有严格 `NodeDelta / MoveBatch / MemberDelta` codec，检查版本、完整 owner/scope、
未知字段、局部载荷与原预算。合法当前 Blueprint delta 完成结构准入，不返回格式协商 capability；
未知 variant、错误 schema/owner 或畸形载荷拒绝。UI、Scene、Prefab 的正式 Adapter 复用
同一 decoder；UI scalar wrapper 的完整身份与载荷由 UI Adapter 严格判别。

该 hook 只做关闭历史的 codec 准入，不重放历史、不读取完整 Definition，也不声称证明
exact-old、当前模板、来源或宿主关系。实际 transition 继续负责这些不变量。该领域 hook 不处理项目容器升级。

普通 Float 与 canonical JSON 保留 `-0.0 / +0.0` 的持久字节区别。typed overlay、精确旧值
与 `behavior.node_property` 等正文记录对触及的单 node/field 比较局部 JSON 字节，不能仅以
浮点 `PartialEq` 判定正文不变；Undo 恢复原符号，错误旧符号拒绝。Library override 原有
正零归一规则保持独立，不套用到普通 Float。局部比较不编码整份文档或克隆完整图/Definition。

typed prepare 的单节点投影已经自有，通过 consuming candidate 入口复用同一 scope validator
与 reducer，失败直接丢弃候选；公开可变 Editor API 仍保留原 clone/rollback 原子性。
Function graph Entry/Return 必须 enabled 的关系在冷基线形成完整 Ref 索引，所有正反
transition 共用局部守卫，不靠 Frontend 避开非法修改。

## P2.1a 稳定节点根

会话的当前 `NodeImage` 接入 `blueprint_definition::author_collections`：每图以稳定 NodeId
查找，独立 ordinal 表保留原业务数组顺序。完整 owning Ref 仍先核对 Asset/Definition/Graph/Node；
字段更新路径复制两张成员表及共享 graph root，旧租约继续读取原节点和 presentation。
原冷正文只保留校验 metadata、基线及显式 canonical materialize；Undo 回到原值时仍返回
原编码快路径。P1 `NodeDelta`/move/member wire、负零与精确旧值规则、正式容量不变。

P2.1a 建立了真实节点共享根与借用 iter/get/count 接缝；下面 P2.1b 候选进一步接入
声明和组表。两者均不是内存字节指标，也不表示结构 delta、全部 P2.1 或 P2 验收已完成。


## P2.1b 声明与组表候选

当前候选以 `OrderedAuthorMembers` 保存 variables/interfaces，保持原 Vec 的业务顺序与
稳定 ID；名称索引按 owning Definition 的变量、接口两个独立 namespace 保存原字符串。
`trim()` 仅用于判空，长度仍按 UTF-8 字节，大小写、空白和 Unicode 不作新归一。
完整 member Ref 必须核对 Asset、Definition、kind 和 typed ID，embedded 也从当前 owning
root 精确定位，不按名字或裸 ID 在其它文档寻找。名称与声明候选同一 transition 更新；
同 namespace 重名拒绝，原 root、lease、cursor/history 和已确认作者状态由正式 Session 保持。

P2.1b 基线的正式 Session 回归已经观察到原 P1 对 duplicate variable/interface rename
返回 AcceptedInSession，并改变 root/cursor/history/revision；合法 rename 与 Undo/Redo 的
canonical 对照通过。此候选用相同冷校验名称规则补局部准入，修复结果和实际 Native/Web
验收由独立 QA 单列，不以源码完成代替。

组表采用 GraphId/PresentationId 两级持久 map，更新复制受影响搜索路径，单个 group 的
members payload 仍随真实成员数增长。反向 move 验证使用的临时组路径也计入
`collection_edit_stats`，不以只统计最后安装的 root 隐去工作。`planned_group_moves` 仍扫描
组与成员选择闭包；本候选不声称完整 move 为 O(变化量)。

调用方已迁移到 `variable/interface`、`variables_iter/interfaces_iter`、`group/groups_iter`
等借用入口；旧 `variables()`、`interfaces()`、`groups()` 三个连续容器 getter 已移除，
没有第二份当前 Vec/map 或 getter 内的 collect/cache。connections/locals 的 backing Vec
本包不改。App `read_blueprint_graph_slice` 的完整展示 DTO 构建仍显式收集 group，
不把该路径误称必然 cold-only；其触发频率及切片调度归后续前端工作。

只有显式 encode/materialize/完整展示 DTO 边界构建完整集合；普通字段、历史反向和局部
receipt 从当前 root 借用。原 P1 MemberDelta/MoveBatch、codec、能力和容量保持，未启用
声明结构、Node/Edge 增删或 PreviewDocumentSync 优化。候选须通过单独源审、Native/Chrome
回归及正式应用验收后交付。
