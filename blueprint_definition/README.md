# blueprint_definition

纯 Blueprint 作者定义、稳定身份、结构与接口合同。正式依赖仅 `cell_id` 和 `serde`，
不依赖 Editor、Runtime、Project、UI、math 或宿主实现。

- `BlueprintDefinition` 保存完整 Graph、Node、Pin、变量、事件、绑定、接口、导入与受控类型声明。
- `GraphTarget::Definition` 使用完整 Definition/Graph 身份；规范路径为
  `behavior/{definition}/graphs/{graph}`，节点与 Pin 路径继续携带各自稳定身份。
- `main_event_graph` 是唯一事件画布；有 Handler、宿主来源或保留入口时必须存在。
  `None` 表示当前没有事件绑定或保留入口。Function、Task、Command 保持独立图和词法局部作用域。
- `BehaviorAttachment` 保存稳定 SlotId、互斥 `BehaviorSource::Inline/Shared` 和实例 Slot。
  Shared 只保留资源指针及 DefinitionId，解析和权限由正式宿主负责。
- `EmbeddedBehavior` 是内部 Definition/Slot 组合及校验 helper，不是独立持久文件格式。
- `BlueprintLibraryDocument` 保存当前代码、受控类型和抽象绑定要求。必填
  `schema_id=cell.blueprint_library`、`schema_version=1`，不写入格式代际标记。
  缺失或未知身份/版本明确拒绝。

结构校验允许未完成的作者图。检查累计图/节点/连接/文本预算、跨图身份唯一、有限值、
动态 Pin 库存、稳定连接目标、类型和声明引用。默认上限 64 图、4096 节点、16384 连线、
16 MiB 字符串。运行可执行性由编译和正式宿主解析报告。

公开接口保存完整 Project/OwnerAsset/Definition/Export/Port 身份；来源签名必须由授权正文核对。
受控复合类型最多 64 类、Array 容量 4096、Struct/Enum 成员 256，无递归。
Handle/Resource 是独立类型；Object 字符串不会取得运行引用权限。
`ObjectKind::AudioSource` 是 Scene/Prefab 的私有组件类别，`ResourceKind::Audio` 表示精确音频资源引用。
类型化 `HostOperation` 发布九项声音操作，签名由 blueprint 的 canonical v1 ABI 定义。
Scene/Prefab Library 可声明 targeted `audio.ended`；抽象绑定必须要求 AudioSource，
事件参数固定为 `serial: Integer` 和 `reason: Text`。其他宿主家族不取得这项能力。


`BehaviorIdentityMap` 统一重写当前定义的图、节点、Pin、声明、类型、局部变量和内部引用。
正常新建使用新身份；确定性映射用于一次完整复制及其镜像。外部资源和精确版本由 owning Adapter 映射。
`NodeTemplate::BASIC_ALL` 保存当前 17 个基础模板；`ALL` 同时包含声明依赖与运行模板。

函数库调用使用单一 `LibraryCall` 模板。`BlueprintDefinition.library_imports` 保存受预算的
静态库合同与精确实现引用；缺少已安装实现仍能保留、复制和保存节点。节点端口只由
`NodeData.pins/dynamic_pins` 保存，数据 PortId 属于库的稳定命名空间，属性覆盖使用 FieldId。
`node_semantics` 按实际合同判断副作用与等待，未选择节点没有可执行语义；模板级检查保持保守。
Definition 校验引用身份、签名、覆盖值和总预算，实际摘要、平台与授权由冻结编译目录再次核验。
整定义复制重映射作者 ImportId/NodeId/PinId，保留外部函数 PortId/FieldId 和精确合同。

验证：`cargo test --locked -p blueprint_definition`。Native 与 wasm32 共用数据与纯验证规则。

## 公开同步调用声明

公开同步图可使用 `PublicCall` 调用实际导入签名为 Function 的端点；验证依据完整
`PublicInterfaceProperty.import` 与已登记签名，不按节点标题猜测同步种类。
Task、公开 setter、Signal 订阅及其他等待仍被拒绝，UI/Scene/Prefab 生命周期安装也不开放。
纯定义校验不解析存储或运行句柄；正式 Domain relation 与 Runtime 继续核验确切来源、
签名、冻结版本和实例代际。当前格式没有增加新节点模板或兼容迁移。
## 函数库静态契约

`function_library` 提供内置 Rust 与外部 WASM 函数共用的标量描述、精确实现引用、
稳定 PortId/FieldId 派生和预算校验。独立描述使用
`cell.blueprint_function_library` schema 1；沿用当前格式规则，不写入格式代际标记。
反序列化后必须调用 `LibrarySpec::validate`，调用者还须在解析前限制字节量。
验证精确引用的形状不等于验证内容摘要或授予执行权限。

M0 只提供静态合同，不代表节点面板、运行调用或外部包导入已接入。
细节见[统一设计](../docs/architecture/blueprint-function-library-design.md)。
可运行的静态检查入口：

```bash
cargo run --locked -p blueprint_definition --example function_library_contract -- blueprint_definition/fixtures/function_library/scalar-library.json
```

该命令从仓库根目录运行，打印已验证的函数信息与稳定端口身份，不执行业务函数或 WASM。
