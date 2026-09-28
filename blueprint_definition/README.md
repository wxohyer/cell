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
