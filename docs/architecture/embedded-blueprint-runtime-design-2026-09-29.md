# 资源内嵌蓝图与应用运行会话设计

> 状态：2026-09-29 用户已批准编码实施，按 M0–M7 每阶段一个中文提交推进。设计核对基线：`interractive / e36049ade3baf2b5cf7ee4579eed8eaed83903be`；实现接续文档提交 `210a2386`。本文的拟议类型、命令和目录只有在相应阶段记录完成后才是当前 API。

需求来源为[《审查蓝图入口设计》对话](https://chatgpt.com/c/6aba4f29-b718-83ea-9bfb-248ed936dd5e)中的用户需求及方案。原方案审查 `main / ef8f438c`；本次重新核对当前工作区，并纳入已经完成的[公开 Command 界面创作验收](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/four-stroke-ui-public-command-report-2026-09-28.md)。实施拆分见[实施计划](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/embedded-blueprint-implementation-plan-2026-09-29.md)。

## 1. 目标与范围

完整 UI、Scene、Prefab 可以各拥有一个可选主行为定义；可复用 UI 资源实例在后续阶段拥有同样能力。普通 Button、Label、Mesh 不默认产生独立蓝图。独立 Blueprint 继续存在，承担程序入口或共享逻辑。

项目用一个 `main` 入口选择 Blueprint、UI、Scene 之一。三者启动同一种应用运行会话；纯蓝图可以无窗口运行，也可以通过宿主创建 UI 或场景。Prefab 通过场景/运行实例化，不新增第四类主入口。

资源拥有可保存的定义与初始配置；实例拥有变量、任务、订阅和运行属性。GUI、Agent、CLI 通过同一公开作者命令创作；运行修改只影响指定实例，不产生项目 dirty、Revision 或 Undo。

本轮需求覆盖此前暂缓的 UI—Blueprint 行为绑定。登录认证、任意脚本执行、网络凭据等不因此自动进入范围。现有四冲程界面继续作为静态作者资源，后续样例通过正式迁移与绑定命令添加行为。

## 2. 当前事实与原方案的调整

本次为源码与文档静态核对，没有运行构建、测试或 GUI。历史验收报告只证明其记录的版本与用例。

| 当前事实 | 证据与设计影响 |
| --- | --- |
| 蓝图仍要求唯一启用的 BeginPlay；公开编辑模板为 17 类 | [model.rs](../../editor/blueprint/src/model.rs) 的 `compile_runtime_graph`、`NodeTemplate`。相关蓝图目录与原方案基线之间无差异；多事件入口仍需实现 |
| `event_inbox` 按名称覆盖；`Object` 是字符串；只读取首数据输出 | [execution.rs](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/blueprint/src/execution.rs)、[value.rs](../../blueprint/src/value.rs)。不能作为有序事件、实例引用和完整多返回值能力使用 |
| 当时的蓝图试跑随活动目标/作者版本变化而取消 | 本行保留 2026-09-29 设计基线；历史 `blueprint_runtime.rs` 已在 P6 收敛时删除。当前图试跑与项目运行均由 [ApplicationRun](../../app/cell_editor/src/application_run.rs) 持有冻结来源和独立生命周期，[ui/blueprint.rs](../../app/cell_editor/src/ui/blueprint.rs) 只转发正式运行命令与同步输出，现行执行归属见[执行内核说明](blueprint-execution-kernel.md) |
| 设计基线中的 Scene 已有独立 Preparing/Running/Paused/Stopped、RunId、冻结来源及取消 | [scene_execution.rs](https://github.com/wxohyer/cell/blob/e36049ade3baf2b5cf7ee4579eed8eaed83903be/frontend/scene/src/scene_execution.rs)。复用已有实现，逐步拆出状态与宿主操作；不能宣称场景运行从零开始 |
| 当时的 Scene 运行拒绝 Custom 组件、Animator controller，采样缺少每 Animator 独立播放相位 | 同上及 [scene_effects.rs](https://github.com/wxohyer/cell/blob/e36049ade3baf2b5cf7ee4579eed8eaed83903be/frontend/scene_view/src/scene_effects.rs)。新增资源行为不借用未实现的 controller 或任意 Custom 数据 |
| UI 有 CommandMap、binding adapter 和局部 Widget 映射，没有现成 Blueprint 业务桥 | [builder.rs](../../eui/src/declarative/builder.rs)、[runtime.rs](../../eui/src/declarative/runtime.rs)、[author_view.rs](../../frontend/ui/src/author_view.rs)。`collect_platform` 未转发业务 actions；旧设计稿中的桥名称不能当现有实现 |
| UI 来源映射可重建，SourceElementKey 不是稳定作者 ID | [layout_document.rs](../../editor/ui/src/layout_document.rs) 的 `to_ir`、[author_preview.rs](../../frontend/ui/src/author_preview.rs)。持久引用用 UiNodeId，运行时再映射 WidgetId |
| Prefab 展开已区分实例和定义局部对象，`local_to_entity` 仅存根映射 | [projection.rs](../../three_d/src/projection.rs)。内部目标通过派生投影身份解析，不要求把全部内部实体写回作者 Scene |
| entrypoints 与 SetEntrypoint 已存在，但无完整运行入口接入 | [project_layout.rs](../../db/src/project_layout.rs)、[command.rs](../../project/src/command.rs)、[transaction.rs](../../project/src/transaction.rs)。命令只验证资产存在，Bridge 当前未开放该命令 |
| `manifest()` 是打开时缓存，不能作为修改入口后的当前事实 | open.rs（`../../project/src/open.rs`）、[snapshot.rs](../../project/src/snapshot.rs)。需要从当前资源状态读取入口的版本绑定窄查询 |
| 静态 UI 已能通过公开命令完整创作，但长流程会耗尽回执 | [验收报告](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/four-stroke-ui-public-command-report-2026-09-28.md)。128 条回执包含 query/prepare/apply，需消费确认能力与完整参数发现 |

原方案的总体归属可采用，但作四项调整：复用 Scene 运行基础；补入口权威查询；把最小公开 Event/Command 接口纳入场景联动的必需范围；把公开 Command 对等验收放进每个阶段。

## 3. 作者数据与身份

### 3.1 定义、配置、实例与调用

| 对象 | 内容 | 所有者 |
| --- | --- | --- |
| `BlueprintDefinition` | 稳定 DefinitionId、变量/接口声明、事件/函数/任务图、作者节点和 Pin | 资源正文 |
| `BehaviorSlot` | 初始变量覆盖、局部目标绑定、资源参数与宿主能力声明 | 同一资源正文；实例创建时可接受经过校验的覆盖 |
| `BehaviorInstance` | 当前变量、Owner、订阅、实例状态和任务集合 | RunSession |
| `Invocation` / `Task` | 本次事件参数、局部变量、执行位置、等待与取消状态 | 指定 BehaviorInstance 或应用任务作用域 |

第一版宿主有 `behavior: Option<EmbeddedBehavior>`。无交互需求的资源无需生成空蓝图。一个定义可以包含多张图和多个事件入口；一个资源的“主行为”不限制其内部函数数量。

内嵌定义与所属资源共用一个 Asset、WorkingCopy、作者 revision、项目历史和保存边界。打开逻辑编辑面板不创建隐藏 Blueprint 资产。

未来 `DefinitionSource::Shared` 引用独立 Blueprint 资源。共享定义和编译产物，每次实例化仍创建独立状态。提取为共享定义作为后续显式作者命令，包含完整引用重映射与一次可审阅事务。

### 3.2 纯定义抽取与 ID 所有权

新增纯包 `blueprint_definition`（目录建议 `blueprint_definition/`），从当前私有 `BlueprintDocument`、`StoredBlueprintNode/Connection`、NodeTemplate 和节点/Pin ID 抽取规范数据。它不包含 BlueprintEditor、Widget、选择、正在执行的上下文或 ProjectSession。

基础依赖优先限定为 `cell_id + serde`，坐标等纯数据使用数组；值与端口类型契约统一抽取，避免出现两套不一致的类型规则。节点/Pin 原类型从旧位置 re-export，保留 `bpnode`/`bppin` 文本前缀与原 UUID。

`cell_id` 按[现有所有权规则](id-system.md)只提供机制，不为本次把所有领域 ID 集中进去。AssetId/AssetRevisionId 继续使用 db 的原类型。纯定义内部只声明 BindingId/资源参数；实际资源与局部对象绑定由宿主提供类型参数，例如 `BehaviorSlot<ResourceRef, LocalTarget>`。UI 实例化为 UiNodeId 目标，Scene/Prefab 实例化为实体/组件/定义局部目标。宿主编译适配负责归一化；不新造第二个 AssetId，也不让纯定义依赖整个 db。

### 3.3 图地址与视图状态

完整作者地址为 `ProjectId + OwnerAssetId + DefinitionId + GraphId`。其中项目/资产属于作者请求上下文，不重复写入每个内嵌节点；纯 Definition 只拥有内部 ID。公开 SemanticRef 示例：

```text
document = OwnerAssetId
kind = blueprint.node
path = behavior/<DefinitionId>/graphs/<GraphId>/nodes/<NodeId>
```

Graph、Node、Pin、Variable、Event、Export 都有稳定身份；名称只供展示。旧独立蓝图 `graph/main` 在旧格式适配路径中显式映射，不能将它作为任意内嵌图的别名。迁移后旧引用应返回可识别的迁移/陈旧目标诊断，不静默命中新对象。

节点位置、尺寸和注释属于可保存的作者呈现元数据。缩放、平移、选择、焦点与运行状态属于每个 GraphAddress 的视图偏好。旧 schema 2 的 view_origin/view_zoom 在迁移记录或首开偏好种子中保留，新导航变化走项目用户状态，不再推进作品历史。

### 3.4 Prefab 只创建一个行为 Owner

Prefab 当前包含 `scene: SceneDocument`。第一版将 behavior 存在这份内部结构上，由外层资产种类确定 Owner：Scene 加载创建 SceneInstance；Prefab 加载创建 PrefabInstance 行为。Prefab 内部结构不再额外启动一个 Scene 行为实例。

本期保持现有非嵌套 Prefab 限制。局部目标解析复用 `(PrefabInstanceId, definition-local entity/component ID)` 投影；运行时再加 SceneInstanceId/RunId，避免两次加载同一场景时冲突。

## 4. 作品命令、迁移与发布

UI/Scene/Prefab Adapter 委托共享的蓝图纯编辑、校验与投影函数，再编码整个宿主文档。共用既有 ProjectCommand::ApplySemanticAction；不再调用一个独立 BlueprintProjectAdapter 发布第二个资产事务。

| 拟议能力 | 原子边界 |
| --- | --- |
| `behavior.ensure` / `behavior.remove` | 创建或删除所属资源的行为定义及关联配置，删除有完整 Diff |
| `behavior.event_handler_ensure` | 确保行为存在、创建事件入口、绑定稳定宿主目标，一次事务 |
| graph/variable/interface 的类型化编辑 | 完整 GraphAddress、冻结作者 revision，明确参数 schema |
| 现有节点/Pin/连线操作 | 将固定 graph/main 目标推广为明确图地址，继续复用 reducer |
| `SetEntrypoint` | 复用正式项目命令，补 GUI/公开 Bridge 与最新入口查询 |

事件或操作只向支持该能力的目标发布 affordance。能力发现提供完整嵌套参数、枚举、ID 前缀、布局/绑定对象、预算与错误；不能要求模型查看 Rust 源码才能构造请求。

处理器创建的一次事务以资源已具备行为格式为前提。旧格式返回 NeedsMigration，先执行独立、带备份的显式迁移，再添加处理器；迁移的历史屏障与普通 Undo 不混称为同一次编辑，也不藏在 ensure 命令内自动发生。

当前 Bridge 对 bind/on/command 属性和外部 fragment 的限制保持到类型化行为命令及领域校验接通。开放具体行为操作时逐项声明权限与目标，不整体解除属性过滤。用户和 Agent 可保存尚未完成、尚未可执行的图；只有结构、身份和持久不变量必须立即成立，编译/启动另行报告可执行性。

### 4.1 格式迁移建议

| 格式 | 当前事实 | 拟议迁移 |
| --- | --- | --- |
| 独立 Blueprint | schema 2，单图与视图导航字段 | schema 3：Definition、GraphId 与分离的呈现/偏好迁移信息 |
| UI | schema 3 LayoutDocument；旧 schema 2 路径仍存在 | schema 4：原布局与可选行为；旧 2 先复用现有布局迁移再升到 4 |
| Scene | 存在 v1–v5，v5 是 Gaussian 扩展 | 在当前最高版本后新增 v6 行为扩展，保留现有材质/运行/特效/Gaussian 链 |
| Prefab | 外层独立版本，内含 Scene 及既有升级方法 | 内部 Scene 升到行为格式，外层提升兼容门槛；具体版本号由 M0 格式清单核定 |

这些编号是当前基线上的提议，实施前重新核对，不能覆盖中途已发布的新版本。普通打开/保存不自动升级。Project 现有迁移同时处理 saved baseline 和 WorkingCopy，并保留备份、identity_map 与 dirty 状态；新增身份按所属资产和旧身份确定性派生，两份镜像必须一致。

每个旧操作都要验证不丢 behavior：UI 字体/布局局部提交、Scene Transform/材质/Effect 编辑、Prefab 更新、保存、撤销、导出与恢复。显式版本门槛必须使旧 writer 拒绝新格式，不能解析后丢字段再保存。

### 4.2 复制、删除与依赖

复制先分配整批资产映射，再统一派生宿主局部 ID、Definition/Graph/Node/Pin/Variable/Export ID，随后重写内部绑定及已选资产之间的引用；未选外部资产引用保持。saved/WorkingCopy 使用同一映射。

现有 UI 与 Blueprint `duplicate_document` 忽略资产映射，必须补齐。精确 revision 引用不能把新 AssetId 与旧 revision 拼在一起；M2 检查现有复制端口是否足以提供版本映射，不足时补资源无关的复制 identity map。现有资源包已有完整 ImportAssetIdentity 可复用。超出包当前支持的历史 pin 场景继续明确拒绝，不能悄悄改成 latest。

内嵌图的资源引用并入所属 Adapter 的 `referenced_assets`，包导出才能递归包含 UI、Prefab、动画等实际依赖。删除目标必须给出所有悬空绑定的诊断；可选择显式“删除并解除绑定”原子命令。重命名不影响稳定绑定。

对象子树的复制/剪贴板也须有明确策略。P0 遇到关联行为时，普通复制不能静默丢绑定或把新对象错误接回原对象；先提供显式“仅复制布局/结构”策略与诊断，整资源复制则完整重映射。带跨子树逻辑的复制在完成闭包与引用策略前明确拒绝；M7 再扩展“连同逻辑复制”，不让旧片段格式默默吞掉新增字段。

## 5. 运行系统

```mermaid
flowchart LR
    Editor["GUI / Agent 作者意图"] --> PC["Project Command"]
    PC --> PS["ProjectSession / 所属资源"]
    PS --> Resolver["授权读取与版本冻结"]
    Resolver --> Compiler["定义编译 / 来源映射"]
    Compiler --> Run["RunSession"]
    Input["语义输入 / 宿主事件"] --> Queue["有界事件队列"]
    Queue --> Run
    Run --> BP["Blueprint 执行内核"]
    BP --> Ports["类型化 Host Query / Command / Task"]
    Ports --> UI["UI 运行状态与显示投影"]
    Ports --> Scene["Scene / Prefab 运行状态与采样"]
    UI --> Queue
    Scene --> Queue
```

### 5.1 模块职责

| 模块 | 变化与依赖方向 |
| --- | --- |
| `blueprint_definition`，新增 | 纯定义、共享类型/ID、预算与结构校验；无 UI、Project、运行状态 |
| `blueprint` | 消费定义层公共类型，扩展多入口执行、多输出、调用帧和挂起状态；不依赖 editor/frontend/core |
| `editor/blueprint` | 保留可视编辑与编译所有权；编译入口接受纯 Definition 和解析结果，旧 BlueprintEditor 入口作兼容门面 |
| `editor/ui`、`editor/scene` | 复用 Blueprint 作者/编译辅助接口，提交宿主资产；必要的 adapter→blueprint_editor 边逐项登记理由 |
| `cell_3d`、UI 作者文档 | 只引用纯定义及宿主类型化绑定，不包含 BlueprintEditor |
| `cell_runtime`，新增，建议目录 `runtime/` | RunSession、实例/任务/队列、句柄注册和宿主派发实现；不拥有编辑器、Project writer、窗口或 GPU |
| UI/Scene runtime host 模块 | 管理各自运行状态并映射到现有 EUI/Scene 投影、动画和渲染；先作为现有 frontend 内窄模块装配，不让 runtime 反向依赖 frontend |
| `app/cell_editor` | 提供授权 RunInputResolver、编译适配和宿主装配，接项目设置/运行面板；不承载运行语义 |

P0 先建立两个新包；可部署运行程序的宿主拆包放到需要独立 Player 时，避免当前就拆分大量包。`cell_core::control` 继续提供运行控制的通用注册机制，不扩充为领域运行内核。所有新增依赖须同步 workspace policy、理由与生成图。

依赖必须单向：Executor 所需的 Host trait、调用/结果、运行句柄协议和 CompiledProgram 类型定义在 `blueprint`，共享作者类型/稳定符号 ID 在 `blueprint_definition`；`cell_runtime → blueprint → blueprint_definition`。cell_runtime 实现句柄存活检查、队列和 Host 分发。编译函数仍在 editor/blueprint，返回 blueprint 的派生产物；不能让运行内核反向引用 editor 的 CompiledBlueprint，也不能让 blueprint 为调用宿主依赖 cell_runtime。

### 5.2 运行输入与入口

新增版本绑定的 `query_entrypoints`/`resolve_run_entry`，从当前 ProjectResourceState 读取，返回角色、资产、授权类型和 ProjectRevision。不要读取旧缓存 `manifest().entrypoints`。通用 Project 层不依赖具体 UI/Scene：可运行类型由注册的领域/运行入口描述器声明；`main` 角色的类型策略由组合层正式注册并在设置与启动时核验。

该策略必须经资源无关的注册端口进入 ProjectCommand prepare/apply 的共同校验路径，不能只由 GUI 选择器过滤。缺少 main 策略时拒绝该角色的设置；其他 role 按已注册策略执行。策略变更使旧 prepared 失效，启动仍复核当前授权和类型。

编辑器“运行项目”默认冻结**已确认的当前作者状态**，不包含未确认 Draft，也不隐式保存。发布/独立运行使用明确保存的版本。两种策略由 RunInputResolver 显式选择并显示来源状态。

Resolver 使用现有 `read_author_document`、精确 Blob 读取与 adapter 引用扫描，在一个 ProjectRevision 下装配有界依赖闭包；任何读取冲突都丢弃整个准备候选。pin 按声明的精确版本加载。最终编译/运行输入包含资源身份、作者/保存版本或内容摘要、接口版本和编译器版本，缓存键覆盖传递依赖；不能只按 AssetId 缓存。

运行会话独立于活动作者 Tab。切项目、显式 Stop、宿主关闭或授权失效按规则终止；改动作者数据只标记运行来源已过期，P0 用停止重启生效。不存在入口、类型不支持或依赖失败时明确失败，不退回当前标签页。

动态创建的资源也必须来自冻结清单：P0 在启动时冻结全部声明可达的作者定义、引用和版本，重型不可变 Blob 可以按清单中的确切版本延迟加载并重新检查权限。运行中不重新读取已变化的作者草稿，也不把未声明资产按最新版本偷偷加入；此类请求明确失败。Resolver 必须验证现有精确读取端口能满足这个合同，不能用固定旧 ProjectRevision 导致无关作者编辑后所有延迟读取必然失败。

### 5.3 状态、队列与句柄

`RunSession` 默认一次承载一个项目应用，可包含多个 UI/Prefab 行为实例和一个活动主场景；场景替换期间另有一份待提交候选。图试跑与资源预览使用同一执行设施的不同明确启动目标；P0 不要求多个活动主场景或多个独立应用同时运行。

运行引用包含 RunId、实例、对象类别与 generation。所有操作验证会话、Owner 作用域、类型及存活状态。资源引用、作者局部引用、运行对象句柄与公开接口引用是不同类型。旧 Object(String) 可以保留为旧图展示值，不能自动当成有效实例句柄。

UI 映射使用 `(UiInstanceId, UiNodeId) → 当前 WidgetId`。主题/DPI 重建只重建显示映射，运行变量保留；旧 UI 输入携带的视图 generation 失效。Prefab 使用场景运行实例加既有 ProjectedEntityId/ComponentId，停止后旧引用不得命中新实例。

每份自定义子 UI 资源也分配独立 UiInstanceId/Owner，父 UI 的资源实例节点映射到它；同一父级的两个相同子资源不会仅凭内部 UiNodeId 混淆。跨资源访问通过子实例公开接口，不能把父级拥有关系解释为可任意访问所有私有节点。

每次事件进入有界 FIFO，包含目标实例、稳定事件 ID、不可变参数与顺序号。同帧连续点击逐条保留；跨实例调用排队，不同步递归派发。P0 对离散事件不合并，滑块等连续事件仅能按明确声明的规则合并，不能覆盖整个同名事件队列。原始输入值保存在事件参数中，不让后来输入覆盖前一事件的参数。

每个事件建立 Invocation；同一实例的同步执行段按序推进。时间片耗尽返回可恢复的 Yielded，保留 cursor/调用帧并让其他实例获得调度机会；该实例尚未完成的同步段继续占有事件顺序，下一事件不能插进 Get/Add/Set 中间。显式等待计时器、事件或宿主任务才释放该实例的同步段，随后事件可以处理。等待任务的恢复也作为排队项；同一处理器默认允许有界并存的等待任务，后续可声明串行/替换策略。

WaitEvent 在 P0 采用广播订阅：一次事件正常触发匹配处理器，并唤醒派发时已存在的所有匹配一次性 waiter，不抢走处理器的事件。waiter 只接收注册时当前序号之后的事件，注册前事件不重放；命中时先移除 waiter 再排恢复项。相同事件的普通处理器按稳定绑定顺序入队，waiter 按注册顺序入队；取消/Owner 销毁移除订阅，generation 不符不唤醒。扇出也受预算，不能悄悄只投递前几个订阅者。消费型 channel 另行设计。

多输出以输出端口身份求值。纯计算缓存绑定 invocation/evaluation epoch；变量与宿主状态写入使相关读缓存失效。只有执行流触发副作用节点，结果按调用帧、该节点本次执行序号和输出端口保存；读取第二个输出复用同一次结果，未执行的副作用输出明确报错。循环或再次调用同一节点产生新的执行序号并重新执行，不能把整个 Invocation 按 NodeId 缓存成只执行一次。

### 5.4 生命周期、异步与预算

启动顺序：分配实例 → 建立结构/初始状态 → 解析参数与局部引用 → 安装订阅 → Ready。场景/Prefab 的必要对象准备完成后才派发 Ready，不能由资源加载完成先后偶然决定引用可用性。

销毁先禁止新业务输入，执行有预算且不得挂起的清理入口，再取消子任务/订阅、使句柄失效、释放显示与资源。对外 Closed 通知中的已关闭目标只能作身份信息，不能继续读写。迟到异步结果按 RunId/Owner generation/TaskId 丢弃并记录，不能复活对象。

函数同步返回，不能 Delay；任务允许 Delay、等待事件及宿主异步结果，具有成功/失败/取消出口。导航任务显式归 ApplicationScope；Scene HUD 默认归 Scene，Prefab 内任务归自身。创建者与生命周期 Owner 分开建模。

保留现有单调用 100,000 步、深度 64、累计数据预算等保护，并增加每帧公平调度、实例变量内存、任务、事件队列、实例数量及装配深度上限。Delay 跨帧不重置该调用预算；每个新事件获得独立调用预算，会话不共享一个永远耗尽的总步数余额。所有上限由可发现 RunLimits 声明，M3 用负载证据确定默认值。

宿主失败走显式失败出口；未处理的调用错误终止该调用并定位 Owner/Graph/Node。反复故障或队列超限使对应行为进入 Faulted，其他实例按明确策略继续；入口准备失败整体回滚并进入 Failed。P0 不做持久任务恢复或热重载。

默认无窗口 Blueprint 入口在没有未完成任务、计时器和外部事件源时结束，单纯的定义/事件处理器注册不会使它永久存活。持续服务需显式 keep-alive 策略；等待中的宿主加载任务计入未完成工作，不能在 UI 尚未挂载时提前退出。

应用暂停冻结行为调度和运行时钟，业务输入不继续无限积压；编辑器的 Stop/Resume 仍在控制层响应。Animator 的 Pause 仅冻结该 Animator 相位，不暂停 UI 行为。M7 调试暂停同样必须让出 GUI 线程，不能用同步轮询等待调试命令。

## 6. 宿主能力与交互组织

### 6.1 UI

先支持 Clicked、ValueChanged、TextSubmitted、Ready、Closed，以及 Get/Set Text、Get/Set Value、Visible、Enabled、Focus、Create/Mount/Close。每个控件声明实际支持的事件和属性；不能把所有 Widget 都宣称为可设置值。

`RuntimeUiState` 保存业务可观察状态，UI 输入语义先更新它再发事件，显示层据此更新 Widget。蓝图 GetText 等读取运行模型，经 Host Port 获取结果；执行器不轮询 Widget。程序写值默认不再发一轮用户 ValueChanged，避免双向回写循环。IME 中间组合不当成 TextSubmitted。

复用 LayoutPreview 的构建与来源映射能力，但运行宿主独立持有 UiScene、RuntimeUiState 和订阅，不能把 UiAuthorViews 记录当运行实例。关闭作者 Tab 或销毁其 preview 不得销毁项目运行中的 UI。

“设计/逻辑”是同一资源的两个作者表面；预览是另一个运行状态维度。TitleBar 保持现有 35px 和工具分组约束，使用紧凑模式入口与明确的运行目标菜单。左侧逻辑面板显示变量、事件、函数、任务和引用；中间复用 Blueprint 画布；右侧保留同一资源 Inspector。

M4 即提供最小 UI 创建/挂载/关闭与 Owner 注入。挂载目标是明确的应用 UI 区域/层及布局参数，双计数器可放在两个并列区域；不能依赖编辑器创建两个作者 Tab 冒充两个运行实例。Scene 后续复用该能力挂载 HUD。自定义控件资源提供的公开插槽再由 M7 扩展。

切换表面先取消未确认 Draft、恢复编辑缓冲并抑制这次 blur 提交，再转移焦点或卸载控件。已发出的 Pending/Unknown 不属于可丢弃 Draft，迟到 Applied 继续由 ProjectController 消费。启动运行/预览若仍有 Draft，先返回可识别的 DraftActive 并提示 Enter 确认或 Esc 取消，不隐式提交，也不因按钮抢焦点意外提交。键盘、IME、画布焦点、缩放与属性提交必须沿既有输入契约回归。

### 6.2 Scene 与 Prefab

Scene 行为负责场景流程和资源组合；Prefab 行为负责自身对象。UI 通过公开事件表达意图，Scene 把事件连接到 EngineControl 接口，避免依赖内部曲轴名称。

新增 RuntimeSceneState 的 Transform/Active 覆盖和每个 Animator 的播放状态：clip、phase/time、speed、loop、playing。暂停保存当前相位，恢复从该相位继续；不能以 speed=0 代替暂停。运行采样复用现有内核，定义运行 Transform 与动画通道的优先级，不每帧写 SceneDocument。

| Animator 操作 | P0 语义 |
| --- | --- |
| Play(clip, start_time=0) | 选择明确片段、校验起点、重建本次播放基准并开始；同片段也按起点重新播放 |
| Pause / Resume | 冻结当前相位；恢复时重设时间基准，不计入暂停经过的时间 |
| SetSpeed | 有限非负值、范围由能力 schema 声明；保持调用时相位，再以新速度推进，零速度保持相位，反向播放后置 |
| Seek | 秒为单位，要求有限且在片段时长范围内；越界返回错误，保持原状态；端点采样与下一步循环规则需有边界用例 |
| Stop | 停止并回到 0，相同 clip/speed/loop 配置保留 |
| SetLoop | 改后续边界推进规则，不跳变当前相位；记录循环次数供需要连续周期的效果使用 |

Effect 遵守作者声明的时钟来源。绑定 Animator 的效果使用对应实例的相位与循环次数；声明场景时钟的效果仍使用场景时钟，不能因任意 Animator 变速而偷偷改变来源。内燃机样例若需要同步气流/燃烧，应通过正式作者绑定选择正确实例时钟，并验证暂停、Seek 与循环边界。

P0 操作包含 Get/Set Transform、SetActive、Play/Pause/Resume/Stop/Seek/SetSpeed、Instantiate/Destroy Prefab。模型内部节点控制仅在存在稳定授权映射与相应接口时开放；不把 Scene 实体、Prefab 局部实体与 Model node 混为一类。

Prefab 当前主要是资源预览；需补其所属 Asset 的逻辑作者表面及 EditorRegistry/Command 路由，不能打开内部 Scene 的另一个作者资产。实例化两份 Prefab 应各触发一次 Ready、各清理一次，无额外内部 Scene 生命周期。

### 6.3 最小公开接口与导航

P0 声明稳定的 Property、Command、Event ID 与类型；完整函数/任务作者体验可分后续阶段，但最小接口不能全部推迟到 P1。

内燃机样例：Engine.prefab 公开 EngineControl；EnginePanel.eui 发出 StartRequested/PauseRequested/SpeedRequested；EngineLesson.scene 连接指定两份 Engine 实例和对应面板。更换内部控件或模型不改变接口身份。

场景替换采用 prepare → validate/compile → mount/bind → commit → retire old。失败或取消清理新候选，旧场景继续可用。应用导航任务可跨越发起 UI 的关闭，Scene 所有的 HUD 则随场景退出。

## 7. 验收与明确后置项

最低验收覆盖：两份 UI/Prefab 独立状态；同帧多事件不丢；Delay 时销毁 Owner；过期句柄和迟到结果；运行期间项目字节/dirty/revision/history 不变；切换作者 Tab 不停应用；重命名保持绑定；复制/包导入重映射；无效入口和加载失败不留半实例；Stop 后重跑恢复初始状态；无窗口运行核心测试；公开 Command 独立创作并保存重开。

嵌套 Prefab、完整类继承、全面 Timeline、JIT、任意脚本、任意热重载、物理碰撞和网络同步后置。自定义 UI 资源实例属于原始需求，M7a 完成后才算覆盖完整的资源归属诉求；共享蓝图提取、完整调用编辑器与实例调试继续分阶段增强，不将“复制控件树”算作组件实例化完成。
