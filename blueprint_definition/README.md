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
`AuthorValue` 只包含纯字面和 BindingId；None 仅可用于 Object/Any，不代表任意 nullable 类型。
事件处理器引用同一定义内的图与入口，接口和初值不得引用缺失声明。未完成图与未绑定参数仍可保存，
运行可执行性由后续编译/宿主解析报告。

声明数量默认累计最多 4096，参数端口最多 16384，每组输入/输出/事件参数最多 256；
图、变量初值和覆盖共享 16 MiB 文本预算。新数据结构拒绝未知字段，Slot 的三个 map
还拒绝重复 JSON 键，避免普通编辑时丢弃先前配置。

`BehaviorIdentityMap::for_namespace` 为整资源复制/包导入确定性派生 Definition、Graph、Node、Pin、
Variable、Event、Export、Port、Binding 和 Handler 身份，重写默认值/覆盖/处理器/接口中的内部引用。
资源版本与宿主局部对象由拥有者 Adapter 显式映射；纯包不猜测资产身份或降级精确版本。
普通 ensure/新增对象使用新 ID；确定性映射只用于新资产初始化、迁移和一次复制的双镜像。
