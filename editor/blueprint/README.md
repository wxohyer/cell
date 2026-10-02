# blueprint_editor

正式 JSON 作者编码使用两空格缩进，保留声明字段和数组顺序；schema 2、定义、程序与
蓝图库使用同一可读排版。旧紧凑 JSON 继续解析，正常新建或编辑后的写入不改变 schema、
节点、Pin、图或声明身份。输出按排版后的实际字节检查既有预算；未修改的旧正文不自动重写。

`blueprint_editor` 是平台无关的 Blueprint 可视编辑模型。它管理画布变换、节点模板、Pin、
选择、移动、类型化连接、运行状态，并把当前可视图编译成 `blueprint::Graph`。

## 职责

- `BlueprintEditor` 及其节点、连接和画布状态；
- `author_commands::BlueprintAuthorPlan` 对节点、Pin、批量移动与属性操作做无窗口
  的语义请求规划；Host 仍提供冻结基线、命令 ID、权限和唯一 Session 提交；
- Pin 方向、类型和连接校验；
- 编辑器节点属性；
- `compile_runtime_graph` 及编译错误；
- 覆盖全部现有节点模板的 `BlueprintNodeRegistry`，以及把图、节点、Pin、连接和当前
  Affordance 投影为 `cell_semantics` 快照的适配器；
- Revision 化、无内建 Undo 的 `BlueprintEditSession`，以及接入项目事务的
  `BlueprintProjectAdapter`；
- 平台无关的视图变换和命中计算所需数据。

## 非职责

- 不创建窗口或 wgpu surface；
- 不绘制 UE 风格节点和连线；
- 不直接运行固定示例图；
- 不持久化工程文件。

## 依赖

`blueprint_editor` 依赖 `blueprint_definition`、`blueprint`、`math`、`cell_id`、`cell_semantics`、`cell_project` 等共享契约；
准确依赖和 feature 以 Cargo.toml 为准。`blueprint` 不得反向依赖 `blueprint_editor`。

作者节点和 Pin 使用类型化 UUID，schema 2 的连线保存持久 Pin 引用；
运行图保留密集索引。语义路径绑定资产、节点与 Pin 完整身份。只读
`BlueprintSemanticAdapter` 负责快照/验证；`BlueprintEditSession` 可执行创建、移动、属性、连接
、断开 Pin 全部连接和删除 Action 并推进文档 Revision，但故意不保存独立 Undo 历史。应用写入通过
`BlueprintProjectAdapter` 编码工作副本，再由 `cell_project` 的同一 ChangeSet/History 发布、
撤销和保存。提交校验节点/Pin 身份、属性与连线等可持久化结构；即使运行图尚未
连通，也允许保存作者工作。`compile_runtime_graph` 只在执行/编译时检查可执行性。
发布写 Content 源文件、不可变 Blob 和 AssetRevision。
权威 Diff 使用完整内部快照；公开 Query 的 256 默认页和 4096 上限不影响事务比较。

旧数字身份通过[项目领域迁移](../../docs/architecture/project-domain-migration.md)显式升级；
普通加载和写引用不接受旧格式。复制同时重映射保存基线与草稿中的节点和 Pin。

## 验证

```bash
cargo test -p blueprint_editor
```

正式应用集成见 [`app/cell_editor`](../../app/cell_editor/README.md)。

授权查询和审阅后应用使用[项目领域发现端口](../../docs/architecture/project-domain-discovery.md)，
查询读取当前草稿，领域适配器不建立独立历史。

## Blueprint 属性与动态 Pin

`blueprint.pin_disconnect` 以完整持久 Pin SemanticRef 为 target，不带参数；输入/输出均可
断开全部关联边，并通过同一项目历史撤销/重做。不存在、已删除或跨文档 Pin 引用拒绝执行。

`blueprint.property_set` 沿用 `blueprint.property_name`（Text）和
`blueprint.property_value`。除 title/enabled/value 外，Print String 支持以下属性：

| property_name | value |
| --- | --- |
| `blueprint.text` 或 `blueprint.value` | PrintString 接收 Text，正文；保留其它设置 |
| `blueprint.value` | Color 接收四个 0–1 有限 Number 的 List；Vector 接收三个有限 Number 的 List。保持原 float4 / float3 正文和 Pin 身份 |
| `blueprint.print_to_screen` / `blueprint.print_to_log` | Bool |
| `blueprint.duration` | Number，使用运行时相同的时长校验 |
| `blueprint.text_color` | Text：`cyan`、`yellow`、`red`、`white` |
| `blueprint.key` | Text |
| `blueprint.arguments` | Format Text 专用；Number 整数或 Integer，范围 1–8 |

Format Text 参数数改变保留存续输入与输出 Pin 身份；减少参数会删除对应输入连线，增加时
分配新 Pin ID，不能复用已删除身份。语义快照包含完整高级属性和参数数量，使权威 Diff
覆盖实际持久变化。保存仍经原有编码、身份和连线校验；可执行性由运行图编译
单独报告，不另建历史或文件格式。

## 选区片段与批量编辑

`copy_blueprint_fragment(&BlueprintEditor, &[NodeId])` 提取当前选区的不可变 JSON 快照，
不修改作者状态。片段带 `cell.blueprint` 领域与独立 schema 1，包含完整节点属性、尺寸、
动态 Pin 身份和片段内部连线；外部连线不进入片段。项目/资产来源与系统剪贴板传输由调用方
封装，领域片段本身不依赖源文档在粘贴时仍然存在。

以下图级 Action 均以当前资产与图身份组成的 `blueprint.graph` 为完整 target，
经原有 Project Command / Adapter 一次生成候选、一次历史和完整 Diff：

| 操作 | 参数 |
| --- | --- |
| `blueprint.nodes_move` | `blueprint.nodes`：完整节点引用 List；`blueprint.positions`：按同一顺序的 `[x,y]` List。先验证整个集合及坐标，再原子更新；一次 Undo |
| `blueprint.nodes_delete` | `blueprint.nodes`：List，元素为当前文档的完整节点 SemanticRef |
| `blueprint.nodes_duplicate` | 同上，另有 `blueprint.offset_x` / `blueprint.offset_y`：Number |
| `blueprint.fragment_paste` | `blueprint.payload`：Text；另有同上两个坐标偏移 |

偏移使用蓝图作者坐标；片段与目标位置必须有限且绝对值不超过 10,000,000。片段最大
1 MiB、4,096 节点、16,384 连线，动态参数范围 1–8；空片段、失效/跨文档引用、重复身份、
错误模板属性、缺失/非法 Pin 和同输入重复连线均拒绝。批删先验证全部引用，再清理节点及
关联边；粘贴先验证整个片段与目标累计节点/连线预算，再分配全部新 Node/Pin ID 和重建
内部边，不部分插入。目标累计上限同为 4,096 节点和 16,384 连线。
复制和粘贴保留标题；旧 `blueprint.node_clone` 继续追加 ` Copy`，共享相同的动态 Pin 重映射。

无窗口回归见 `tests/fragment.rs` 与 `tests/project_session.rs`，覆盖全模板与动态 Pin、
复制后删除源节点、批量原子性、重复生成新身份、一次 Undo/Redo 以及保存重开。

## 纯定义与图身份

持久 Node/Pin/Connection、模板和属性 DTO 由 [blueprint_definition](../../blueprint_definition/README.md)
拥有，原导入路径继续 re-export，`bpnode`/`bppin` UUID 和 schema 2 编码保持兼容。
`BlueprintEditor::to_graph_data/from_graph_data` 是纯图与编辑投影的边界；
`compile_graph_data` / `compile_definition_graph` 保留本模块的编译职责。

`GraphTarget::LegacyMain` 只对应旧 `graph/main`；新定义用 DefinitionId + GraphId，
节点路径为 `behavior/<definition>/graphs/<graph>/nodes/<node>`。AuthorPlan、语义适配与
EditSession 均接受显式图目标，校验完整身份；不按路径末尾的节点 ID 猜测目标。
项目 Controller 与前端视图租约包含项目、所属资产和图目标，迟到回执仍由项目消费，
不能安装到已切换的图。资源内嵌持久格式在 M2 接入，M1 不将旧 schema 2 当新格式使用。

## 多入口程序编译（M3）

`program_compiler::compile_program(CompileProgramInput)` 接受纯 Definition、SourceOwner、
Slot 初值、已解析的 CompiledBinding、实际 HostOperationSpec 目录及模块种类，产出
`blueprint::CompiledProgram`。编译不读 Project、存储或 Widget；解释器与实例状态由
`blueprint` / `cell_runtime` 拥有。Handler、Function、Task 入口使用稳定身份，事件/接口
参数和返回值按 PortId 命名。变量绑定的运行类型按声明和绑定种类确定，不把 Object 字符串
转换成句柄。Handle/Resource 可以保留 None 空初值，实例创建时再以经过范围校验的运行覆盖或 Slot Binding 注入；宿主目标操作仍拒绝空引用。图/节点/Pin/Port 来源映射包括属性合成常量，供错误和调试定位。

所有已保存图都参与定义编译；未使用的未完成图也会阻止该定义运行。作者仍可保存未完成图，
编译会明确报告未选择符号、缺少数据输入、签名不一致、无入口、错误 Return 或预算超限。
同步 Function/Command 不允许 Delay、WaitEvent、HostTask、CallTask，递归函数闭环拒绝编译；
Yield 可让出计算片段，但不会获得等待语义。Task 可使用明确的等待节点。带输出接口的执行路径
必须到达同一接口的类型化 Return。

Blueprint 定义中任意图已有显式 `blueprint.ready` Handler 时，以这些入口启动。仅在没有显式
启动处理器且 main 未被 Handler/接口声明占用时，兼容 main 中唯一的 BeginPlay。UI/Scene/Prefab
按各自 mount/ready 生命周期启动。`compile_legacy_program` 为 schema 2 派生运行专用来源标签，
不写作者正文，不把它们当成迁移后的正式 Definition/Graph 身份。

同图的多个事件入口分别校验自己的参数合同：先沿该入口的执行边确定可执行节点，
再检查这些节点的完整数据依赖闭包。无参数 Click 不受另一入口的 ValueChanged 参数影响；
真正跨入口取值、执行分支交汇造成的非法参数读取仍拒绝，并定位到作者图与参数节点。
延迟后的执行边保留同一次调用的参数；编译与运行均不修改作者正文。

新程序模板要求显式 schema 3 与 Project epoch 9；schema 2 writer 拒绝存入新节点。
`definition_authoring()` 的项目能力门槛为 9，旧 17 模板和原 schema 3 正文的每文档门槛不变。
普通保存不迁移。旧图运行接口继续保留。

### 类型化属性与发现

GUI 和无窗口调用共用 `blueprint.property_set`，以下属性不是自由文本 UUID：

| property_name | value |
| --- | --- |
| `blueprint.symbol` | 当前 Definition 内声明或参数的完整 SemanticRef；Null 可清除 |
| `blueprint.host_signature` | Object：`blueprint.host_operation` 为目录 identifier，`blueprint.host_version` 为 Integer；Null 清除 |
| `blueprint.conversion_type` | `blueprint.conversion_choices` 给出的类型名 |
| `blueprint.comparison` | `blueprint.comparison_choices` 给出的比较名 |

`inspector_schema::{InspectorContext, choices, field_value, parse_typed_field}` 生成同一请求，
纯字符串 parser 拒绝符号输入；无声明上下文时只读。HostVersion 是所选规格的派生只读字段。
选择会同事务更新签名与节点尺寸，保持存续 Pin 身份；仍引用被移除 Pin 的连线会导致
`NeedsRebind`，必须先通过正式断开命令处理。

公开查询提供每个节点的 `blueprint.symbol_schema`（完整声明 scope、允许 kind、接口/入口图
约束）、声明/Port 的独立 SemanticNode 和 containment，模型可用现有 `domain.query` 分页取得
完整引用。事件处理器和导出接口公开 `blueprint.entry_graph`，处理器另公开 `blueprint.entry_event`。
`behavior.owner` 的 `behavior.host_operations` 一次公布类型化操作、版本、kind、输入/输出与
ObjectKind；Host 节点的 `blueprint.host_signature_schema` 指向该目录。运行实例注册再次检查
实际 Host 实现支持的完整规格。不会为每个节点展开整份变量目录，避免快照随节点×声明膨胀。

## M5 公开接口作者与编译边界

`BlueprintProjectAdapter::public_interface_authoring()` 显式启用 epoch 10 创建/迁移门槛；
`definition_authoring()` 仍为 9，普通旧正文保存不升级。UI/Scene/Prefab 的同名 opt-in 保持一致。

通过现有 Project Command 发现并调用 `behavior.import_create`、`behavior.import_refresh`、
`behavior.import_remove`。create 以 Definition 为 target，参数为 `behavior.name`、完整资源 Binding 引用
`behavior.binding`、类型化 `behavior.signature` Object；refresh/remove 使用 Import 的完整 SemanticRef。
签名对象包含 typed Project/Asset/Definition/Export ID、kind、inputs/outputs，每个端口带 typed PortId/name/type。
这只是候选投影：领域 Adapter 在 prepare/apply/save/reopen 使用同候选项目的关系检查验证真实来源。
浮动引用只读取 `RequireAuthor` 的确认作者正文，精确 pin 只读取该保存版本，不退回 latest。

Inspector 的 Symbol 选择来自当前定义 imports，接收事件选择仅允许参数一致的本地事件；
不接受文本 UUID。节点仍使用 `blueprint.property_set`，`blueprint.symbol` 选择导入，
`blueprint.receiver_event` 选择信号接收事件。连线受影响的签名刷新明确 `NeedsRebind`；
未连接的多节点签名在同一候选中重绑，最后一次完整结构校验。删除被引用 import/声明拒绝执行。

`compile_program_with_interfaces(input, &ResolvedPublicInterfaceCatalog)` 要求可信目录以
`(FrozenResourceRef, QualifiedInterface)` 为键，避免同一资产的历史 pin 与当前草稿互相覆盖。
编译器对照实际 Binding 冻结版本和完整签名，输出 `CompiledProgram.imports/public_interfaces`。
旧 `compile_program` 仅接受不含 import 的定义；不能把作者缓存签名直接当编译权威。
`SourceMap.public_ports` 记录外部完整接口和 Port 身份，节点/Pin 本身仍回源当前作者图。

整资产复制/包导入使用中央 `destination_project` 和精确 revision map，目标同时复制时重映射其
Definition/Export/Port；跨项目而目标不在闭包内明确拒绝。普通节点片段不能携带有绑定的公开符号。

验证包括 `tests/public_interface.rs` 和 `tests/project_session.rs` 的正式 dirty-author 导入、恶意签名拒绝、
完整历史与 SaveAll 重开；Runtime 的双实例调度与 EngineControl 实际运行由应用集成验收覆盖。

### 公共 Property 的规范端口与查询

新建 Property 已绑定类型化变量且完全省略 inputs/outputs 参数时，服务器默认 read_write，
一次事务分配两个不同的稳定 value PortId；`behavior.mode=read_only` 只生成输出。
显式端口（包括显式空 List）保留原样；已保存的不完整接口不会由加载、查询或普通改名自动补全。
`behavior.interface_set` 明确给出 mode 可修复空端口接口；已有显式端口需明确编辑，不被 mode 覆盖。

正式 Project 查询以真实 ProjectId 调用 `query_snapshot_with_project`，接口节点返回只读
`behavior.public_signature`（完整 qualified 身份和稳定 typed ports），或 `behavior.public_state=not_ready`
与 `behavior.public_reason`。客户端可直接把已审阅签名用作 import/refresh 候选，仍由关系校验验证来源。
Query decoration 不进入持久 Diff、不产生作品历史；旧无 Project 上下文的 adapter API 不伪造项目身份。

## M7 共享定义与受控数据

Blueprint4、Library4、SourceSet、受控类型、Function/Task 和图词法局部变量的正式入口见[受控数据作者说明](docs/controlled-runtime-authoring.md)。普通旧格式保持原保存行为；新事实需显式迁移。

## 执行连接的汇入

`blueprint.pin_connect` 的执行（Flow/Exec）输入允许多条入边。每条入边触发一次该节点，
不会隐式建立并行任务或等待所有分支的屏障；Branch 的两条路径可以汇入同一 Delay，
Delay 的回边也可与启动入口汇入同一执行输入。执行输出只有一个后继，重连仅替换该输出的旧边。
数据输入只有一个来源，重连仅替换该输入的旧边；数据输出允许连接多个输入。
重复连接同一条边不增加第二条边。GUI 临时连线与公开 Command 使用相同规则。

正文与片段加载严格拒绝重复边、执行输出分叉和数据输入多源，不会静默删边。
保存并不要求运行图完成；实际循环仍受 Program invocation 的总预算及每帧 slice 约束。
旧单入口编译门面保留原循环限制，正式多入口 Program 支持 Delay 续体回边。

## 主事件图与人工入口

App 使用 `event_output_authoring` Adapter；`main_event_authoring` 保留 epoch12 兼容模式。新建 UI/Scene/Blueprint 行为共用稳定主事件画布，多个入口按各自执行路径和数据闭包校验参数。旧行为保留原图，显式归并才能写入主图事实（epoch12）。规范化保留原事件/端口/节点身份；共享零端口 Task 可显式保留任务图并创建调用入口，其他混合作用域拒绝。GUI 与无窗口调用共用 `behavior.main_event_graph_normalize`、`event_handler_bind`、`handler_remove`、`host_node_create`。界面普通导航不写历史。

事件数据输出使用 epoch 13 作者模式。`behavior.event_outputs_enable` 对指定图进行
显式追加转换，保留执行 Pin 与连线；新事件可请求 `behavior.event_outputs=true`。
编译仍使用原 Invocation Input 运行语义，并校验所有入口的可达参数闭包。
`behavior.host_node_create` 的 owner-local Widget target 可生成引用与值／文本查询
连线；领域 Host 必须确认相应可读能力，整体是一条正式命令。

## 当前变量声明的作者事务

实例变量、图局部变量和函数参数沿用正式声明 Commands 与稳定声明 ID。
兼容类型变更同时重绑 Get/Set 端口并保留 Pin 和连线；不兼容默认值、已连接端口或
公共属性类型变更返回 NeedsRebind 影响，不静默删引用。函数参数随签名输入，
作者默认值不扩展成新参数格式。具体契约见[变量作者说明](../../docs/architecture/blueprint-variable-authoring.md)。

## 宿主控件引用复用

`behavior.local_reference_create` 通过完整宿主引用建立稳定本地 Binding 与 GetBinding 节点。
`behavior.host_node_create` 的 Widget Getter 可提供完整 `behavior.binding` 与同图 `behavior.source_node`，
复用原引用，只创建查询及连线；可选的成对 `blueprint.position_x/y` 使用有界作者图坐标。
未绑定 UI Handler / Shared 本地绑定可以保留为待重绑作者状态，实际目标仍检查完整身份和种类；
执行准备继续拒绝缺失绑定。旧读者可能拒绝这类未绑定状态，本阶段不增加正文 schema 字段。
