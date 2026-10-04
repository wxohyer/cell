# 蓝图当前概念与实现状态盘点

盘点日期：2026-10-02。分支：`blueprint`。源码基线：`84df3c7716fa2a604cb95afd384874af568d5f2a`。

本文为下一轮蓝图产品规划建立事实基线：目前有什么、普通用户通过哪里使用、哪些仅是底层能力，
以及哪些概念尚未接入。它不是下一版设计方案，也不是本轮运行验收报告。

本轮规划的用户定位是没有编程背景的普通用户，包括中学生、高中生。期望是直观、简洁、容易扩展，
由高级创作者封装复杂逻辑，让使用者能够修改关键参数、节点和流程。下文先盘点事实，不把这一愿景
描述成现有产品已达到的效果。

当前已经具备多图程序、变量、函数、任务、共享蓝图库、独立运行实例、UI/Scene 宿主操作与调试。
因此，后续规划不需要从“如何让一张连线图执行”重新开始。需要重点评估的是：这些能力如何被包装为
普通用户能理解、能完成任务的操作，以及当前缺少的封装与引导入口。

## 统计口径与证据边界

- **编辑器已接入**：找到真实控件、生产命令处理链及相应定义/运行实现；不代表本轮逐项点选验收。
- **底层已实现**：存在作者协议、编译或执行代码，但缺少完整的普通用户操作入口，或入口有明确限制。
- **本次未发现**：在当前作者模型、正式操作、前端和运行代码中没有找到对应实现；不以计划中的描述计数。
- 本轮进行了静态源码审查和交叉核对，没有启动应用，没有重新执行 Cargo、原生交互或浏览器测试。
- 节点模板、运行指令、宿主操作、声明类型是不同统计对象，不能相加后称为“节点总数”。

| 统计对象 | 当前数量 | 口径 |
| --- | ---: | --- |
| 作者节点模板 | **52** | `NodeTemplate::ALL` 中唯一模板；旧格式兼容模板 17 个，需要 Definition 上下文的新模板 35 个 |
| 源码节点分类 | **5** | 事件 5、流程控制 10、数据 23、数学 7、工具 7；节点库的“常用”会重复展示部分模板 |
| 宿主操作 | **29** | UI 12、Scene 8、Animator 8、日志 1；按执行方式分为查询 7、命令 18、异步任务 4 |
| 声明面板类别 | **7** | 变量、函数、异步任务、图局部变量、数组类型、结构体类型、枚举类型 |
| 公开接口种类 | **5** | Property、Command、Event、Function、Task |
| 自定义复合类型 | **3** | Array、Struct、Enum；不是任意 JSON 或任意递归对象 |
| 程序入口用途 | **3** | 事件处理器、函数、任务；不代表作者图有一个三项 GraphKind 枚举 |
| 相关资源形态 | **5** | 独立 Blueprint、UI、Scene、Prefab、BlueprintLibrary；Library 是代码来源，不是可直接运行的项目入口 |

主要计数来源：[节点与 Pin](../../blueprint_definition/src/types.rs)、
[Host 操作库存](../../blueprint_definition/src/host_operation.rs)、
[声明表单](../../frontend/blueprint/src/author_members.rs)、
[接口声明](../../blueprint_definition/src/behavior.rs)。

## 一份蓝图现在包含什么

### 作者定义与运行实例

“蓝图资源”“一张图”“一个运行实例”已经是不同概念。一份定义可以包含多个图；多个实例可以执行
同一份定义，但各自拥有状态。

```text
所属资源：Blueprint / UI / Scene / Prefab
└── 行为附件 BehaviorAttachment
    ├── 来源 Source
    │   ├── Inline：直接保存 BlueprintDefinition
    │   └── Shared：引用 BlueprintLibrary 中的 Definition
    └── 实例配置 Slot
        ├── 变量初值覆盖
        ├── 资源绑定
        └── 本宿主的控件、实体、Animator 等局部对象绑定

BlueprintDefinition
├── Graphs：主事件画布、函数图、任务图等
│   └── 图局部变量、节点、Pin、连线
├── Variables：实例变量
├── Events + Handlers：事件声明及处理入口
├── Interfaces：对外属性、命令、事件、函数、任务
├── Types：数组、结构体、枚举声明
├── Bindings：需要由实例提供的资源或局部目标
└── Imports：对其他定义公开接口的引用

运行时
RunSession → Owner → BehaviorInstance → Invocation → 调用帧与局部变量
```

这里的 Owner 是“这段行为属于哪个运行对象”，目前包括 Application、UI、Scene、Prefab。
Invocation 是调度器管理的一次执行，内部可以包含多个本地函数/任务调用帧；跨 Owner Task 创建
独立的目标执行。它们都不是新的作者资源。

源码：[BlueprintDefinition / GraphDefinition / BehaviorSlot](../../blueprint_definition/src/data.rs)、
[BehaviorAttachment](../../blueprint_definition/src/attachment.rs)、
[BehaviorInstance](../../runtime/src/instance.rs)、[程序入口](../../blueprint/src/program.rs)。

### 资源与界面的实际关系

| 概念 | 当前状态和含义 |
| --- | --- |
| 独立 Blueprint 程序 | 已有独立资源，可作为项目 main；新的程序文档保存 attachment 与 main_graph |
| UI 行为 | 一份 UI 资源有一个可选的宿主级行为附件；多个控件事件可以进入同一定义。不是每个 Widget 自带一份行为 |
| Scene 行为 | 一份 Scene 有一个可选行为附件，绑定该 Scene 自有实体、组件等局部目标 |
| Prefab 行为 | 行为随 Prefab 定义保存；放置出的每个实例有自己的 Owner 与运行状态 |
| BlueprintLibrary | 已有共享蓝图库资产；保存定义与抽象宿主要求，不保存某个 UI 的真实控件树或宿主 Slot |
| Inline / Shared | 已支持内嵌定义和引用共享库两种来源；共享来源不会再复制一份定义到宿主 |
| Layout / Logic | UI、Scene、Prefab 已有布局/逻辑作者表面；编辑逻辑仍修改所属资产，不创建隐藏 Blueprint 资产 |

Library 的宿主类别有 Utility、Blueprint、UI、Scene、Prefab。不同类别的宿主操作、生命周期和
绑定要求受校验；一个库不能无条件挂到任何资源。Utility 库限制宿主操作与 Self/Owner 依赖。

源码：[UI 文档](../../editor/ui/src/layout_document.rs)、[Scene 文档](../../three_d/src/document/scene.rs)、
[Prefab 文档](../../three_d/src/document/prefab.rs)、[Blueprint 程序文档](../../editor/blueprint/src/program_document.rs)、
[蓝图库 Adapter](../../editor/blueprint/src/library_project_adapter.rs)、
[共享来源与提取 GUI](../../app/cell_editor/src/ui/behavior_reuse.rs)。

## 基本图编辑概念

| 概念 | 已实现内容 | 用户可达性与限制 |
| --- | --- | --- |
| 节点 | 标题、启用状态、位置、尺寸、模板、属性、稳定 NodeId | 节点库添加/拖入，Inspector 编辑；未配置完整的节点可以保存，但可能阻止运行 |
| 执行 Pin 与数据 Pin | 执行线描述先后，数据线传递值；方向和类型独立校验 | 有拖连、断线及类型化显示 |
| 稳定连接 | 通过 NodeId/PinId 连接，动态参数关联 PortId | 不靠节点排列下标或显示名定位 |
| 动态签名 | 函数、变量、Host 操作、集合等配置决定真实 Pin | 改签名可能返回 NeedsRebind；不会静默删除不兼容连线 |
| 多事件主画布 | 多个事件入口可以处于同一个 main_event_graph | 每个入口按自己的执行路径和数据依赖编译；旧多图正文需显式归并 |
| 多图与图目录 | 一个定义可持多图，图目录可搜索和切换 | 函数、Task 有独立图；图用途由 Handler / Interface 引用决定 |
| 画布操作 | 平移、缩放、适应、框选、多选、主选择、批量移动 | 视图变化不进入作品历史；批量作者移动是一次编辑 |
| 基本编辑 | 删除、复制、剪切、粘贴、副本、重命名、全选 | 与正式 Project Command 共用历史；跨声明节点的复制有闭包完整性限制 |
| 高级属性 | 普通常用字段和高级字段分层显示 | 已开始减少默认属性量，例如位置、签名等不必始终展开 |
| 持久分组和注释 | **本次未发现**分组框、Comment 节点或正式 Group/Comment 编辑命令 | “多选一起移动”不能统计成持久分组或注释功能 |

源码：[作者数据](../../blueprint_definition/src/data.rs)、[签名派生](../../blueprint_definition/src/signature.rs)、
[签名变更校验](../../editor/blueprint/src/author_signature.rs)、
`editor/blueprint/src/main_event_graph.rs`（历史提交 `501b7a09`，当前已删除）、
[画布](../../frontend/blueprint/src/blueprint_surface.rs)、
[图导航](../../app/cell_editor/src/ui/graph_navigation.rs)、
[基本编辑分派](../../app/cell_editor/src/ui/basic_edit.rs)。

## 全部 52 个作者节点模板

以下沿用源码 `category()` 的分类，不按教学难度重新归组。界面“常用”分类含重复推荐项，
因此不能用节点库卡片总数代替 52 个唯一模板。

| 分类 | 数量 | 完整模板清单 |
| --- | ---: | --- |
| 事件 | 5 | `BeginPlay`、`EventParameter`、`EmitEvent`、`WaitEvent`、`SubscribePublicSignal` |
| 流程控制 | 10 | `ForEach`、`Branch`、`SetVariable`、`SetLocal`、`Yield`、`CallFunction`、`CallTask`、`Return`、`PublicCall`、`SetPublicProperty` |
| 数据 | 23 | `ArrayMake`、`ArrayGet`、`ArraySet`、`StructMake`、`StructGet`、`StructSet`、`EnumConst`、`EnumIs`、`Boolean`、`Integer`、`Float`、`String`、`Text`、`Name`、`Color`、`Vector`、`Object`、`GetVariable`、`GetLocal`、`SelfValue`、`OwnerValue`、`GetBinding`、`GetPublicProperty` |
| 数学 | 7 | `Add`、`Multiply`、`Subtract`、`Divide`、`Not`、`Compare`、`Convert` |
| 工具 | 7 | `PrintString`、`Delay`、`FormatText`、`Append`、`HostQuery`、`HostCommand`、`HostTask` |

从使用含义看，它们已经覆盖：常量、四则计算、条件分支、数组遍历、文字拼接与格式化、
输出消息、实例变量/局部变量读写、参数读取、事件发送/等待、函数/任务调用、返回、
对象与资源绑定、宿主操作以及跨实例公开接口。

需要避免几种误读：

- `BeginPlay` 模板同时服务事件入口和函数/任务入口的编译结构；多个宿主事件不等于多个新增 NodeTemplate。
- `EventParameter` 虽然名字叫“事件参数”，也用于读取函数/任务的声明输入。
- `Object` 是兼容的旧标识值，不能把任意字符串当成可操作的运行对象；实际对象使用 Handle。
- 当前公开的数组循环节点是 `ForEach`。运行代码中的旧 `Loop`、`SubGraph` 等不能自动算作节点库可添加模板。
- HostQuery、HostCommand、HostTask 是三个模板；下文 29 个 HostOperation 是它们可选择的具体操作，不再加到 52 中。

源码：[NodeTemplate::ALL / title / category](../../blueprint_definition/src/types.rs)、
[节点库分组与检索](../../frontend/blueprint/src/blueprint_palette.rs)、
[运行 NodeKind](../../blueprint/src/graph.rs)。运行 NodeKind 恰好也有 52 个变体，但集合与作者模板不同，
含兼容旧节点和编译生成节点，不能一一等同。

## 数据 变量 参数与状态

| 概念 | 当前实现 | 当前作者入口与边界 |
| --- | --- | --- |
| 基础值 | 布尔、整数、数值、字符串、文本、名称、颜色、向量，以及兼容 Object | 有常量节点和属性编辑；String/Text/Name 在产品上仍是不同可见概念 |
| 实例变量 | 稳定变量声明、类型、默认值；GetVariable / SetVariable | 有变量表单；默认值普通输入目前主要支持布尔、整数、数值、字符串 |
| 图局部变量 | 属于一个图，每次真实调用帧独立初始化 | 有声明表单、GetLocal / SetLocal；不是所有调用共享的实例变量 |
| 输入输出参数 | 稳定 PortId、名称和类型，多输入多输出 | 函数/任务表单可编辑参数行；参数改名可保留身份 |
| 事件载荷 | 每次事件带来的数据快照 | 新 ValueChanged 入口直接输出 Value；Delay 后仍保留此次值 |
| 当前对象状态 | 执行当时从 UI/Scene 宿主读取的值 | 与事件发生时的载荷不同；已有“获取控件/添加读取”等辅助入口 |
| Slot 初值覆盖 | 同一份定义在不同实例使用不同初值与绑定 | 有实例参数面板；支持受约束的标量与复合值路径编辑 |
| Array / Struct / Enum | 三种受控自定义类型；数组有容量，结构体有字段，枚举有标签项 | 七类声明表单中的三类；Enum 当前是标签枚举，不带变体 payload |
| 名义类型 | 类型有自己的稳定身份，跨资源使用来源限定 | 类型名字相同不等于同一种类型；不接受任意递归类型或 JSON 绕过 |
| Handle / Resource | 活对象句柄与冻结资源引用分别表达 | Handle 校验 Run/Owner/generation；Resource 表达确切资源来源，不用字符串冒充 |

技术计数上 `PinType` 有 15 个枚举变体，包括 Flow、Any、NamedType、ImportedType；
这不是“学生需要学习 15 种基础数据类型”。运行 `ValueType` 有 14 个变体，采用不同层次的表示。
数组、结构体等运行值受类型与容量约束；实例参数的复合编辑能力不能外推为所有默认值都有完整复合编辑器。

源码：[变量/端口声明](../../blueprint_definition/src/behavior.rs)、
[受控类型](../../blueprint_definition/src/controlled_types.rs)、
[局部变量作者操作](../../editor/blueprint/src/local_authoring.rs)、
[声明表单](../../frontend/blueprint/src/author_members.rs)、
[实例参数 Inspector](../../frontend/blueprint/src/slot_inspector.rs)、
[运行复合值](../../blueprint/src/controlled_value.rs)。

## 函数 任务与复杂逻辑封装

这是与本次愿景最直接相关的一组能力。

| 希望进行的封装 | 当前状态 |
| --- | --- |
| 创建自定义函数 | **编辑器已接入**。创建接口声明、独立图、入口和 Return 骨架；可以编辑输入输出 |
| 将函数作为一个节点调用 | **已实现**。CallFunction 按声明派生 Pin，用参数/返回值隐藏内部流程 |
| 创建可等待的异步任务 | **编辑器已接入**。Task 图与 CallTask，能够通过 Delay、等待事件、宿主任务等挂起恢复 |
| 图内私有局部变量 | **编辑器已接入**。服务函数/任务内部计算，生命周期与调用帧一致 |
| 对外只暴露属性和接口 | **底层及引用接线已实现**。五种公开接口有类型与身份校验；通用公开声明/导入的完整 GUI 表单未覆盖所有类别 |
| 多处共享同一份逻辑 | **编辑器已接入**。BlueprintLibrary + Shared attachment；不同实例分别配置参数与目标 |
| 从内嵌定义提取共享库 | **编辑器已接入**。一个正式事务创建 Library 并更换宿主来源 |
| 框选节点一键封装函数/折叠子图 | **本次未发现**正式编辑命令与 GUI 入口 |
| 宏、持久流程区域、注释分组 | **本次未发现**对应作者结构与正式编辑入口 |
| 普通用户制作全新的原生节点类型或安装节点插件 | **本次未发现**通用产品入口。当前新宿主原语由开发者扩展代码合同与宿主实现 |

函数和任务的区别是执行合同：同步 Function 不能等待 Delay、事件或异步任务；Task 可以挂起。
同步函数不应被简单理解为“一定无副作用的纯数学函数”。当前本地同步函数允许计算分片 Yield，
公开同步函数限制更严格，还禁止 Yield 和部分结构性宿主操作。同步递归调用闭环被拒绝。

函数/任务图需要一个有效入口，声明输出必须有相应返回值。创建出图骨架，不代表有输出的函数
已经补完计算而能立即运行。

共享提取的单位是整个 Definition，不是把框选的几个节点自动折叠。共享代码与实例端点分离，
也不等同于已经做出面向学生的“专用节点制作器”。

源码：[函数/任务创建和接口编辑](../../editor/blueprint/src/behavior.rs)、
[程序编译限制](../../editor/blueprint/src/program_compiler.rs)、
[公开接口规则](../../blueprint_definition/src/public_interface.rs)、
[共享附件作者操作](../../editor/blueprint/src/attachment_authoring.rs)、
[提取和来源选择 GUI](../../app/cell_editor/src/ui/behavior_reuse.rs)。

## 事件 控件和场景接入

### 已经支持的宿主事件

| 来源 | 当前事件 | 限制 |
| --- | --- | --- |
| UI | mount、unmount、activate、value_changed、submitted | 控件事件绑定本 UI 的具体控件，并核对控件实际能力 |
| Scene | ready、closed | 当前是宿主生命周期；没有通用实体点击、碰撞、逐帧 Update 事件能力 |
| Prefab | ready、closed | 同上，不等于 Prefab 内每个实体都有事件面板 |
| 独立 Blueprint | ready、closed | 独立程序生命周期 |
| 蓝图自定义事件 | 声明事件、EmitEvent、WaitEvent、公开信号订阅 | 需要声明和作用域；不是任意字符串驱动全局事件总线 |

UI 的激活事件无数据参数；值事件按控件能力提供字符串、数值或布尔。
例如 Slider/InputNumber 的 Value 是数值，Checkbox/Switch 是布尔，TextInput 是字符串。
password TextInput 的值桥当前明确不支持，不能把敏感文本读取算作通用能力。

UI Inspector 已有“创建并进入逻辑”“定位已有入口”“绑定兼容现有事件”“解绑”的接线。
解绑保留逻辑正文。新事件集中到主事件画布，函数和任务保持独立图。

Scene/Prefab Logic 已有“就绪逻辑”和局部目标选择。实体/Animator 引用只能选本资源合法目标，
部分常用动作提供预设。Scene 的点击模型、物理碰撞事件不能因为有实体 Handle 就统计为已实现。

源码：[UI 行为与事件能力](../../editor/ui/src/behavior.rs)、
[Scene 行为合同](../../editor/scene/src/behavior.rs)、
[UI 事件作者接线](../../app/cell_editor/src/project_controller/ui_author.rs)、
[Scene Logic](../../app/cell_editor/src/ui/scene_logic.rs)、
[运行事件路由](../../runtime/src/host_events.rs)。

### 已接入真实宿主的 29 项操作

| 范围 | 数量 | 操作 |
| --- | ---: | --- |
| UI | 12 | create、mount、close、get_text、set_text、get_value、set_value、get_resource_instance、get_slot、set_visible、set_enabled、focus |
| Scene | 8 | load、replace、get_transform、get_prefab_instance、set_transform、set_active、instantiate_prefab、destroy_prefab |
| Animator | 8 | play、get_phase、pause、resume、stop、seek、set_speed、set_loop |
| Runtime | 1 | log |

当前 [Runtime UI Host](../../app/cell_editor/src/runtime_ui_host.rs) 和
[Runtime Scene Host](../../app/cell_editor/src/runtime_scene_host.rs) 已实现这些库存操作。
但具体目标必须满足控件/对象类型、Owner、权限、生命周期和运行模式限制；不是任意控件都支持任意 setter。
例如 UI 文本修改与数值修改有明确的控件支持范围，场景预览不允许全局 SceneLoad/SceneReplace。

目前库存中没有材质/灯光参数、音视频播放、网络请求等 Host 操作；相关资源类型存在不等于这些
动作已能由蓝图驱动。增加新系统操作仍需扩展 `HostOperation`、版本化签名、宿主实现以及作者/编译接线。

## 复用 实例隔离与跨对象通信

| 概念 | 当前能力 |
| --- | --- |
| 同一蓝图多个实例 | 共享已编译代码，变量、绑定、任务、故障状态分实例保存 |
| 宿主私有对象 | Widget、Entity、Animator 的 Handle 带所属 Owner；不允许跨实例借私有句柄绕过接口 |
| 公开属性 | Property Get/Set，variable-backed；只读或读写由声明决定 |
| 公开函数与命令 | 按完整来源、Export 和 Port 身份调用；同步能力受限制 |
| 公开异步任务 | 已有跨 Owner Task；目标进入自身调度队列，结果通过任务票据返回 |
| 公开事件 | 可订阅对方公开事件，接收端有自己的事件声明与稳定参数端口 |
| UI 资源组合 | UI 可以实例化另一个 UI 资源，传公开构造属性并挂接内容槽；与蓝图共享来源是不同复用机制 |
| 关闭与取消 | 关闭 Owner 子树时取消输入、等待和任务，执行关闭生命周期并退休对象；迟到结果不能复活旧实例 |

这些能力已经支持“同一份控制面板代码，两个面板实例分别控制两个对象”的技术结构。
跨实例联动必须通过公开接口，不允许读取另一个实例的私有变量或内部节点。
当前新格式公开签名已支持多端口和受控复合值；旧阶段的“最多一入一出”不是最新总体限制。

源码：[运行实例](../../runtime/src/instance.rs)、[绑定计划](../../runtime/src/binding_plan.rs)、
[公开调用/属性/订阅](../../runtime/src/public.rs)、[关闭生命周期](../../runtime/src/close.rs)、
[UI 资源组合作者入口](../../app/cell_editor/src/ui/ui_resource_author.rs)。

## 运行 编译与调试

| 概念 | 当前实现与限制 |
| --- | --- |
| 正式项目运行 | Blueprint、UI、Scene 可作为项目 main；Prefab 有明确试跑目标，Library 不能直接作为项目 main |
| 当前图试跑 | 零参数事件入口可选中运行；有参数事件通过真实控件输入/预览触发，函数不能当事件入口直接试跑 |
| 编译后的程序 | CompiledProgram 包含多图、入口、变量、事件签名、源映射、Host 规格及公开接口 |
| 运行会话 | RunSession 管理 Owner、行为实例、事件 FIFO、等待、任务、资源与对象句柄 |
| 单次调用 | ProgramInvocation 保存真实调用栈、输入输出、局部变量及恢复位置；不再只有旧的一次性 ExecutionContext |
| 等待与调度 | Delay、WaitEvent、HostTask、Task 恢复与 Owner 轮转；暂停不推进活动时间，停止取消待办 |
| 调试面板 | 真实 Run/Owner/Invocation 选择、暂停、继续、步入、步过、步出、调用栈与变量读取 |
| 断点 | 内核有断点策略；现有 GUI“切换断点”针对当前暂停游标；未发现画布任意节点点设、条件断点或完整断点列表 |
| 输出 | PrintString/ConsoleLog 通过宿主发布屏幕/Console 消息，携带源位置和调用作用域 |
| 错误与预算 | 类型、缺失绑定、失效句柄、来源变化等有明确错误；存在执行步数、深度、队列、内存、帧预算和实例故障隔离 |

旧 `Executor / FlowExecution / ExecutionContext` 兼容路径仍存在。旧 `Event / AsyncWait` inbox 读取
缺值会报错，不等同新 VM 的 WaitEvent/HostTask 挂起协议，也不应重复算成两套完整异步功能。

源码：[CompiledProgram](../../blueprint/src/program.rs)、[ProgramInvocation](../../blueprint/src/invocation.rs)、
[RunSession](../../runtime/src/session.rs)、[调度器](../../runtime/src/scheduler.rs)、
[预算](../../runtime/src/limits.rs)、[调试内核](../../runtime/src/debug.rs)、
[调试面板](../../frontend/blueprint/src/debugger.rs)、[调试生产分派](../../app/cell_editor/src/ui/debugger.rs)。

## 保存 编辑状态与运行状态

- 节点、连线、声明、附件和绑定编辑进入所属资源的 Project Command，具有 Revision、Diff、Undo/Redo 和保存语义。
- 可以保存尚未完成的结构合法图；运行编译要求符号、输入、入口和返回值完整。当前定义内未使用但不完整的图，
  也可能使整个定义无法运行；不能把“没有执行线连接”理解为自动忽略。
- 运行输入可选当前已确认作者状态或已发布版本。已确认但未保存的修改可以进入冻结输入，尚未确认的输入 Draft 不进入。
- Run 冻结资源、作者游标与依赖闭包；运行中不随资源 latest 静默变化，作者更新可以标记来源过期。
- 运行时修改 UI 文本、Scene Transform、Animator 等只改变实例。停止运行不把模拟值自动保存为作者设置。
- 旧项目需要显式格式迁移。当前事件参数输出有新的格式门槛；普通打开、保存不自动升级或归并事件图。

源码：[运行输入冻结](../../app/cell_editor/src/run_input.rs)、
[运行编译与目标](../../app/cell_editor/src/run_compile.rs)、
[应用运行宿主](../../app/cell_editor/src/application_runtime_host.rs)、
[Blueprint Project Adapter](../../editor/blueprint/src/project_adapter.rs)。

## 面向普通用户的当前基础与缺口

本节是基于上述事实的产品判断，不是学生用户测试结果，也不直接规定下一版方案。

| 用户需要 | 当前可复用的基础 | 尚不能认定已经完成的部分 |
| --- | --- | --- |
| 看懂一段简单流程 | 事件入口、分支、数据/执行线、中文属性、节点搜索 | 完整的新手信息分层、教学用流程表达和可理解性验收 |
| 修改关键数值而不理解内部逻辑 | 函数输入输出、公开属性、Slot 覆盖、普通/高级属性分层 | 面向某个封装定义自由指定“学生可编辑哪些项”的完整专用制作界面 |
| 封装复杂流程 | Function、Task、共享库、局部变量、公开接口 | 框选自动提取函数、折叠子图、宏、持久注释/分组 |
| 直接使用业务动作 | 已有实体/Animator 操作预设、UI 获取控件/获取值快捷创建 | 覆盖课程领域的高层动作库；当前通用 Host/绑定/句柄概念仍会暴露 |
| 把可用逻辑重复使用 | Library、Shared、独立实例配置、UI 资源组合 | 第三方节点包安装、面向学生的模块浏览/说明/示例等完整产品流程 |
| 从界面直接进入对应逻辑 | UI Events 创建/定位/解绑；Scene/Prefab 就绪逻辑 | 任意 3D 实体点击/碰撞等事件及所有声明类型的一致 GUI |
| 出错后知道怎么改 | 编译错误、类型约束、调试面板、变量和栈 | 普通用户是否能理解错误与修复步骤；任意节点设置断点和完整可视调试体验 |

当前“声明面板有函数/任务/变量”与“所有公开声明都有图形表单”需要区分：7 类 MemberCategory 中没有
单独的完整 Event、Handler、Binding、Export、Import 作者表单。已有特定事件和局部引用快捷入口，
节点属性也能选择已有声明，但这些不等同通用的公开接口设计器。

复杂值也存在入口差异：实例参数能编辑数组/结构体路径，不代表变量默认值编辑已经同等完整。
界面仍可见“异步任务、图局部变量、Host、句柄、公开接口、签名”等术语，后续要明确哪些面向高级
创作者、哪些应该由封装消化。这里不把“有很多节点”当作“普通学生容易使用”的证据。

## 代码阅读地图

| 层 | 路径 | 负责内容 |
| --- | --- | --- |
| 纯作者定义 | [blueprint_definition](../../blueprint_definition/README.md) | 图、节点、Pin、类型、声明、附件、稳定身份与结构预算 |
| 编辑模型与编译 | [editor/blueprint](../../editor/blueprint/README.md) | 正式作者操作、签名派生、Project Adapter、Library、程序编译 |
| 蓝图前端 | [frontend/blueprint](../../frontend/blueprint/README.md) | 节点库、画布、Inspector、声明/Slot 表单、调试面板投影 |
| 图和程序执行 | [blueprint](../../blueprint/README.md) | NodeKind、值、程序、调用帧、函数/任务、等待与 VM 调试 |
| 应用运行内核 | [runtime](../../runtime/README.md) | Run、Owner、实例隔离、事件队列、公开接口、生命周期与预算 |
| 正式应用组合 | [app/cell_editor](../../app/cell_editor/README.md) | UI/Scene/Prefab 宿主、资源冻结、运行/预览/调试与正式编辑器接线 |

建议下一轮讨论沿“事件触发 → 读取数据 → 作出判断 → 执行动作 → 更新可视结果 → 封装复用”梳理
用户真正要完成的任务，再决定哪些底层概念需要用户看见。此次盘点只确定已有积木与缺口。

## 文档差异和验收限制

本次发现部分 README 保留了分阶段描述，应以相应源码为准：

- `blueprint_definition` 的旧段仍写 37 模板，`frontend/blueprint` 旧段仍写 41；当前 `ALL` 是 52。
- `runtime` 的旧公开接口段说跨 Owner Task 属于后续能力；当前 `runtime/src/public.rs` 已有独立目标调用。
- 早期公开 ABI 的“一入一出、不含复合值/跨 Task”是旧格式门槛，不能覆盖后续已实现的新格式。
- 当前实现不能沿用此前“没有函数”“只有一次性 ExecutionContext”“UI 与蓝图尚未接通”的旧结论。

已有[内嵌蓝图实施记录](embedded-blueprint-implementation-progress-2026-09-29.md)记录过双 UI/双模型、
实例隔离、保存冷重开及公开调试；[走查修正记录](blueprint-correction-implementation-progress-2026-09-30.md)
记录主事件画布、原生预演、实际操作及剩余限制。这些是过去的验收记录，本轮没有重跑。

记录中实际 Web 运行、部分原生指针/辅助功能与调试面板显示仍有验收限制；不能从 Rust 实现或控件
存在推导所有平台、所有学生操作已经顺畅。常用作者步骤见[人工修改流程](blueprint-correction-human-workflows-2026-10-01.md)。
