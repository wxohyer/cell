# 共享定义与受控数据作者入口

本模块拥有定义格式、语义作者命令与编译。`blueprint` 拥有执行与值语义；编译和运行均不读取 Widget。所有作者操作仍由 Project Command 分配候选、校验授权和 Revision，发布完整 Diff，并管理保存与历史。

## 格式与代码来源

| 正文 | 正式入口 | 必填文件身份 |
| --- | --- | --- |
| Blueprint Program v1 | `BlueprintProjectAdapter::new/default` | `cell.blueprint_program` / 1 |
| Blueprint Library v1 | `BlueprintLibraryProjectAdapter::new/default`，`Custom("blueprint_library")` | `cell.blueprint_library` / 1 |

`BlueprintProgramDocument` 保存 `attachment` 和实际 `main_graph`。附件代码源严格互斥：
Inline 保存定义；Shared 只保存真实 Library 资源引用和 DefinitionId。Library 不保存宿主树或实例 Slot。
三个身份字段必须显式存在；只读写当前新基线，不探测旧文件或进行版本转换。

默认资产正文工厂按资产派生初始 SlotId，重复只读构造保持字节一致。普通 ensure、删除后重新创建
和跨源 rebind 使用新身份。新程序直接拥有一个事件主图和显式 ready 入口；事件处理器共用主图，
Function/Task/Command 保持独立作用域。无事件的 Definition 可使用 `main_event_graph=None`。
新参数化事件入口直接生成真实数据输出；不提供旧事件画布归并或输出格式转换命令。

所有图操作接收真实 `GraphTarget::Definition`；缺失上下文不猜名字、不生成替代图身份。

`behavior.extract_shared` 只由 Project 的 `ExtractDomainArtifact` 接收，原子创建 Library 并替换拥有者附件。提取保留现有 SlotId、Definition 和成员 ID；保存基线与当前作者镜像由 Project 分别处理。Shared 图必须在真实 Library 作者资源上编辑。

## SourceSet 一次确认

`behavior.source_set` 的 target 是完整 `behavior.owner` 或 `behavior.attachment` 引用。

| 参数 | 内容 |
| --- | --- |
| `behavior.resource` | 正式资源 Object，Library AssetId、可选确切 pin、expected kind |
| `behavior.definition` | 所选实际 Library 的完整 Definition SemanticRef |
| `behavior.rebind` | Bool；旧附件改为不同代码声明时必须明确为 true |
| `behavior.targets` | List：`behavior.binding` 完整 Library BindingRef + `behavior.target` 完整实际宿主对象 Ref |
| `behavior.resources` | List：完整 Library BindingRef + 正式 `behavior.resource` |
| `behavior.initial_values` | List：完整 Library VariableRef + `behavior.value` 作者值 |

同一资产与 Definition 的选择默认保留配置；不同源 rebind 创建新 Slot，从明确的行和 Library 资源默认值构造候选。总行数最多 4096；重复、未知字段、外来身份和类别不匹配均拒绝。所需局部对象和资源必须齐备。Project 先按同一授权/预算加载所选 Library、资源行与默认资源证明；没有无效中间附件或复制的代码正文。

## 类型、函数与局部变量

类型是单一 tagged `PinType`：标量、`NamedType(TypeId)`、`ImportedType { import, type_id }`。每个受控表最多 64 类型，无递归；Array 最大容量 4096，Struct/Enum 最多 256 成员。Enum 仅有稳定 VariantId 的标签。复合作者字面量必须指定类型，禁止嵌入 Binding；不能经 Any 绕过名义类型。

`behavior.type_create/set/delete` 编辑类型表；Struct 和 Enum 更新通过完整 Field/Variant Ref 保留身份。`behavior.function_create/task_create` 一次事务创建声明、图、入口与 Return。`behavior.interface_set` 端口行可用 `behavior.port` 的完整端口 Ref 保留 PortId，或用显式 `null` 分配新 PortId。省略 `behavior.port` 时按该方向的原名匹配。每组最多 256 端口。同步 Function 不得等待或发起异步跨实例调用。本地函数可通过 `Yield` 让出 CPU，恢复时保留调用帧和当前同步段。公开同步 Function 及其本地调用链禁止显式 `Yield`，仍可跨 CPU 时间片继续执行。

`GraphDefinition.locals` 是真实图词法声明，具有 `LocalVariableId`、名字、类型和纯字面量默认值。`behavior.local_create/set/delete` 接收完整图/局部变量身份；GetLocal/SetLocal 只访问当前图的调用帧。每次调用初始化独立局部表，不能通过局部默认值绑定宿主对象。

集合模板：ArrayMake/Get/Set、StructMake/Get/Set、EnumConst/Is、ForEach。ForEach 指向显式私有 Function/Task，输入为稳定 item/index 端口，输出为空；子帧和迭代共享调用预算，Task 等待保留迭代状态。引用、类型或签名未完成的作者图可保存，编译会明确拒绝无法运行的图。

## 编译与公开合同

`compile_definition`／`compile_definition_with_types` 只消费已授权冻结定义、Host 库存、抽象绑定合同与解析后的接口合同。代码 `SourceOwner` 和 SourceMap 始终指向真实 Library；合成默认常量也回指作者节点，并标记 GeneratedDefault。

公开签名的 `declaration_source` 是作者来源；运行时另使用完整冻结 `DefinitionSourceKey`。`required_types` 与 `required_import_types` 保留跨层类型来源。相同 TypeId 出现于不同声明源或多版本无法唯一解析时明确拒绝，不按 UUID 或形状猜品牌。私有对象、任务句柄与 Resource 不可藏在公开复合类型内。

App 按确切代码来源与 ABI 缓存同一 Program Arc；各端点的 `InstanceBindingPlan` 独立保存真正宿主资产/Slot、局部目标、资源、初值与公开端点。作者缓存只用于校验，不能代替受授权实际正文。

## 复制与发现

完整资源复制统一重映射 Definition、Graph、类型/成员、Local、变量、接口、端口和节点身份。Shared Slot 的外部复合字面量必须提供原始受授权 Library 定义；没有完整来源证据的入口明确拒绝，不猜外来 namespace。确切 pin 必须有完整 revision map，不能降为 latest。

领域 Query 发布真实端点的公开合同，以及一次源类型目录和抽象绑定类别。Query-only 元数据不进入持久 Diff；大字段显式省略并报告字节数，需要继续查询真实 Library。模板、参数和合法类型以正式 operation_schema 与 typed Inspector choices 为准。
