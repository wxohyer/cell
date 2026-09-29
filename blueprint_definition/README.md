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
