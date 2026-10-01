# blueprint_definition

纯 Blueprint 作者定义与身份协议。正式依赖仅为 `cell_id`、`serde`，不依赖编辑器、
运行器、math、db、Project、UI 或宿主。

- `types`：原模板、属性、静态/动态 Pin schema，尺寸使用数组；旧序列化值保持。
- `data`：稳定 ID 的 NodeData/ConnectionData/GraphData，Definition/Graph 身份及有界结构校验。
- `address`：显式 LegacyMain 与 Definition/Graph 路径，完整规范路径解析，泛型 GraphAddress。
- `BehaviorSlot<ResourceRef, LocalTarget>`：宿主保留自身资源/局部对象类型的配置骨架，
  不读取资源、不验证宿主存活、不保存运行变量或任务。

结构校验允许未完成且不可执行的作者图；检查累计图/节点/连接/文字预算、全正文身份唯一、
有限坐标/属性、动态 Pin 库存、方向/类型及稳定连接目标。默认上限为 64 图、4096 节点、
16384 连线、16 MiB 字符串。不同图不得复用同一持久 Node/Pin UUID。
创建图、事件入口、可执行控制流与编译仍由 [`blueprint_editor`](../editor/blueprint/README.md) 负责；
此包不发布项目事务、不定义新的资产文件 schema，也不把旧 Object 字符串解释成运行句柄。

验证：`cargo test --locked -p blueprint_definition`。旧 Blueprint schema 2、片段格式和
Project 历史兼容回归由 editor 包维护。Native 与 wasm32 使用相同纯数据定义。

## 内嵌行为作者声明

`EmbeddedBehavior<ResourceRef, LocalTarget>` 同时保存 Definition 与 Slot。Definition 包含
变量、事件、接口、参数端口、绑定与处理器的稳定 ID；Slot 保存初值覆盖和宿主提供的资源/局部对象。
`AuthorValue` 只包含纯字面和 BindingId；None 仅可用于 Object/Any 与 epoch 9 的 Handle/Resource；引用的空初值不会创建活句柄，不代表任意 nullable 类型。
事件处理器引用同一定义内的图与入口，接口和初值不得引用缺失声明。未完成图与未绑定参数仍可保存，
运行可执行性由后续编译/宿主解析报告。

声明数量默认累计最多 4096，参数端口最多 16384，每组输入/输出/事件参数最多 256；
图、变量初值和覆盖共享 16 MiB 文本预算。新数据结构拒绝未知字段，Slot 的三个 map
还拒绝重复 JSON 键，避免普通编辑时丢弃先前配置。

`BehaviorIdentityMap::for_namespace` 为整资源复制/包导入确定性派生 Definition、Graph、Node、Pin、
Variable、Event、Export、Port、Binding 和 Handler 身份，重写默认值/覆盖/处理器/接口中的内部引用。
资源版本与宿主局部对象由拥有者 Adapter 显式映射；纯包不猜测资产身份或降级精确版本。
普通 ensure/新增对象使用新 ID；确定性映射只用于新资产初始化、迁移和一次复制的双镜像。

## 运行程序作者签名（M3）

原 17 模板由 `NodeTemplate::LEGACY_ALL` 保留，旧字段值与空 `dynamic_pins` 的编码不变。
`ALL` 增加变量、Self/Owner、参数、绑定、转换/比较/算术、事件等待/发送、Yield、
宿主 Query/Command/Task、Function/Task 调用与 Return，共 37 模板。
`Handle` 和 `Resource` 是独立 Pin 类型；旧 Object 字符串不会取得运行引用权限。

`node_signature` 从同一定义的声明和传入的 `HostSignature` 推导实际引脚。持久签名是经校验的
投影，不是第二套声明事实。非宿主签名由纯定义直接校验；宿主签名由 editor 使用实际 Host
目录完成校验。新增、替换的 Pin 使用新身份，声明变更若影响现有签名或连线则明确报告
`NeedsRebind`，不会静默删除连线。整资源重映射同时覆盖 NodeProperty 的符号与动态 Pin 的 PortId。
绑定了外部声明的片段必须走整定义闭包复制；M3 的普通节点片段明确拒绝这种不完整复制。

`uses_program_features` / `required_behavior_epoch` 按正文判定新程序能力：新节点、动态签名、
Function/Task、Handle/Resource 要求 Project epoch 9；原 schema 3 正文仍为 epoch 8。
宿主操作是 `HostOperation` 类型化库存；声明目录与实际运行实现的支持检查是不同边界。

## 跨实例公开接口（M5）

`ImportId` 与 `QualifiedInterface { project, owner_asset, definition, export }` 保存完整目标身份。
`InterfaceImport` 引用资源 Binding，并缓存 `PublicInterfaceSignature`；候选签名必须由领域关系校验
对照受授权的来源正文，不能作为作者或运行权威。外部 PortId 是引用，不是当前定义拥有的新对象。

M5 支持 Property、Command、Function、Event，最多一个输入和一个输出；Property 必须绑定变量并有一个输出，
可选一个同类型输入表示可写；Command 无数据输出；Event 无输出，未显式指定 inputs 时引用其关联事件端口。
公开端口只接受标量、Color/Vector 和 Handle；Handle 的实际值只允许 Owner/Instance（或空引用），
私有 Widget/Animator、任务句柄、旧 Object 字符串与 Resource 不通过公开 ABI。
同步公开 Function/Command 不能等待、Yield 或发起跨实例调用；跨 Task 与复合值留到后续阶段。

新增 PublicCall/GetPublicProperty/SetPublicProperty/SubscribePublicSignal 四模板；签名派生与持久 Pin 校验
沿用 `node_signature`。订阅接收端引用自己的 EventId，参数名称/类型严格匹配，端口身份保持各自所属定义。
`required_behavior_epoch` 对 imports、新模板、SceneGetPrefabInstance/AnimatorGetPhase 操作返回 10；
旧正文的 8/9 门槛和原 17 模板保持。复制映射包含 ImportId，外部 Definition/Export/Port 由目标资产复制闭包
使用同一确定性角色映射，不猜当前版本、不复用删除对象身份。


## M7 attachment 基础合同

`BehaviorAttachment<R, L>` 具有显式 `BehaviorSlotId` 与互斥 `BehaviorSource::Inline/Shared`。
Shared 仅保存宿主提供的资源引用和 DefinitionId，不携带第二份 Definition。
`validate_resolved` 检查所解析 Definition 与 Slot 的符号和预算；资源身份、确切版本、权限、
Widget 能力及保护输入须由正式宿主解析器检查，纯校验不会授予访问权。

旧 `EmbeddedBehavior` 继续读取并保存原形状。只有调用者选择明确的格式迁移并提供 SlotId 时，
`from_inline` 才转换；解码不自动分配持久身份。`BehaviorContent` 没有 untagged 反序列化回退。
`LibraryRequirements` 描述抽象绑定类别，并拒重复键、外来 BindingId 和不匹配的宿主类别。
静态 `ObjectKind`／`ResourceKind` 由本包拥有，运行层保留原路径 re-export。

完整目标见[复用合同](../docs/architecture/embedded-blueprint-reuse-contract-2026-09-29.md)。
UI5、Scene7、Prefab7、BP4 和 Library4 已经通过正式 Adapter、Project Command 和共享运行装配接入；平台验收及限制见对应实施记录。

## M7 受控类型与词法局部声明

`PinType::NamedType/ImportedType` 保持 Copy；TypeId、FieldId、VariantId、LocalVariableId 是稳定类型化身份。类型表最多64，Array容量4096，Struct/Enum成员256、无递归；复合 AuthorValue 严格匹配声明，禁止 Any 后门与内部 Binding。

`GraphDefinition.locals` 是图作用域的纯字面量声明，空字段不改变旧 wire；GetLocal/SetLocal 与9种集合模板使库存当前为52。`required_import_types` 保留多层公开类型的实际声明来源，不能展平成 callee 自有类型；同 TypeId 多源拒绝。编译器用精确冻结来源建立 runtime TypeKey。

完整作者入口和格式屏障见[editor 的受控数据说明](../editor/blueprint/docs/controlled-runtime-authoring.md)。


## 主事件画布（epoch 12）

`BlueprintDefinition.main_event_graph` 保存稳定主图身份。所有宿主 Handler 属于该画布；Function/Task/Command 图保留独立作用域。`EventDeclaration.host_event/entry` 保留宿主合同与入口，解除绑定保留正文及 PortId，重新绑定不能按名称猜测身份。这三项为空时省略旧 wire；存在时要求 epoch12。Entry 随复制映射重写，当前格式打开和保存不自动归并旧图。

新行为创建同一主画布，已有行为通过显式 `behavior.main_event_graph_normalize` 一次作者命令转换。一般转换保留节点、Pin、声明和连线身份；可显式保留共享零端口 Task 图，仅把原事件入口搬到主图并增加 CallTask，任务图分配新入口。图级映射与该特殊节点映射分别报告，其他混合作用域拒绝。见[本版计划](../docs/development/blueprint-correction-implementation-plan-2026-09-30.md)。

## 事件数据输出（epoch 13）

带参数的 BeginPlay 入口可使用动态签名：原 `then` 执行输出加上所属事件的参数
输出。参数的稳定身份是 PortId，`value` 的显示名为 `Value`。空动态签名继续采用
旧静态节点编码；旧事件不会因打开或保存自动转换。显式转换必须保留原执行 PinId。
这种真实数据输出要求 epoch 13，并属于新格式事实；旧 codec 拒绝降级编码。
