# Cell Blueprint Editor 产品需求文档（PRD）

版本号：V0.1.0  
产品范围：V1.0  
文档状态：评审草案  
日期：2026-09-02

| 版本 | 时间 | 修订人 | 备注 |
| --- | --- | --- | --- |
| V0.1.0 | 2026-09-02 | 产品负责人 / Codex | 根据用户需求、既有 Blueprint Demo、运行时与视觉设计整理 |

上位文档：[CellEditor 总 PRD](cell-editor-prd-v0.1.0.md)  
待确认项：[统一清单](cell-editor-prd-open-questions-v0.1.0.md)

标记含义：**[用户确认]** 为本轮明确要求；**[现状]** 为仓库当前基线；**[目标]** 为 V1
产品要求；**[假设]** 与 **[待确认]** 为评审默认建议。

## 一、概述（为什么做）

### 1.1 产品概述及目标

#### 1.1.1 背景介绍

传统代码对初学者隐藏了执行过程，类型、调用栈、状态变化和错误经常只通过文字报错呈现。学生
需要先掌握语法和工具，才能把注意力放到知识模型本身；老师也难以快速构建可解释、可调试的互动
课件。

**[用户确认]** Blueprint 是 Cell 的视觉化编程语言。它要简单、直观、尽量让错误在编辑阶段就
无法形成，并通过运行路径、变量和调用栈把程序“正在做什么”直接展示给用户。

#### 1.1.2 产品概述

Cell Blueprint Editor 让学生和老师通过节点、类型化 Pin 和连线表达数据流与控制流。每个
Blueprint Definition 是一个边界清楚的小逻辑单元，可以声明变量、函数、命令、事件和公开
Contract，创建独立 Instance，并与其它 Blueprint、UI 和 Scene 组合成更大系统。

产品既保留专业编辑器所需的图浏览、编译和调试能力，也形成 Cell 自己的视觉语言：合法连接具有
吸附和融合感，非法连接具有可理解的排斥反馈，执行过程以节点高亮、方向流动和数据观察呈现。

#### 1.1.3 产品目标

除用户已确认的低门槛、连接防错、可视调试、复用和 Agent 框架方向外，下表比例、时长和规模均为
**[假设]** 的 V1 建议值。

| 目标 | 指标 | V1 目标 |
| --- | --- | --- |
| 降低首次编程门槛 | 添加节点、连接、运行并看到结果 | 80% 首次学生在 10 分钟内完成 |
| 阻止非法图进入运行 | 类型/方向/语义非法连接 | 100% 在提交前阻止且零副作用 |
| 让错误可理解 | 用户识别连接失败原因 | 90% 在 5 秒内说出原因 |
| 支持大图浏览 | 在 1,000 节点图中定位目标 | **[假设]** 10 秒内完成 |
| 支持可视调试 | 从断点暂停到查看目标变量 | 不超过 3 次操作 |
| 支持模块复用 | Blueprint A 通过 Contract 调用 B，保存重开稳定 | 核心验收 100% |
| 支持课件闭环 | UI 输入→模型计算→UI/Scene 可视结果 | 二次函数案例通过 |
| 建立 Agent 框架 | 语义 schema、验证、Diff、Undo 与 Trace | P0 框架测试通过；固定任务端到端为非阻塞增强 |

#### 1.1.4 目标用户

| 角色 | 特征 | 核心诉求 |
| --- | --- | --- |
| 学生 | 初次或早期编程学习者 | 看得懂、连不错、能观察和自由尝试 |
| 教师作者 | 用程序表达学科模型 | 快速建模、复用、调试和讲解 |
| 高级创作者 | 构建复杂课件与通用模块 | Contract、组合、导航和性能 |
| AI Agent | 读取和编辑结构化视觉程序 | 稳定语义、验证、Diff、权限和 Trace |

### 1.2 名词说明

| 名词 | 说明 |
| --- | --- |
| Blueprint Definition | 可复用逻辑定义，包含 Contract、私有状态与多个 Graph |
| Instance Slot | 持久 Composition 数据，保存 Definition 引用、owner、初始值、覆盖和版本策略 |
| Runtime Instance State | 运行时从 Instance Slot 创建的临时实例状态，包含 locals、stack 和 continuation |
| Graph | Function、Query、Task/Command 或 Event Handler 的节点实现 |
| Node | 图中的一个语义操作或值 |
| Pin | 节点的类型化数据、执行、事件或能力端点 |
| Data Connection | 传递值的数据连线 |
| Execution Connection | 表达执行顺序的控制流连线 |
| Contract | Definition 对外公开的 Function、Query、Command、Event、Property 和 Observation |
| Host Capability | UI、Scene、平台或原生能力提供的受控调用上下文 |
| Flow Trace | 一次运行中节点和执行边的有序轨迹 |
| Continuation | Delay/异步任务暂停后可恢复的执行状态 |
| Agent Proposal | 尚未应用的结构化图变更提案 |

### 1.3 角色及权限

| 角色 | 权限范围 | 数据范围 |
| --- | --- | --- |
| 教师作者 | 执行、调试、编辑结构/参数、创建 Contract、保存 | 可写项目 |
| 学生探索者 | 运行、暂停、单步、观察、修改教师暴露参数、复位 | 课件实例/个人副本 |
| 学生创作者 | 在个人副本中编辑允许的结构 | 项目副本 |
| Agent | 继承当前用户能力；只提交提案，不能绕过确认 | 获授权语义范围 |

### 1.4 文档阅读对象

| 对象 | 关注内容 |
| --- | --- |
| 产品/教学设计 | 初学体验、课件、复用和成功指标 |
| UI/视觉 | 画布、连接动效、大图浏览与调试表现 |
| 研发 | Definition/Instance、编译、运行、调试和 Contract |
| 测试 | 非法连接、调用、运行状态、项目事务和 Agent |

## 二、产品描述（做什么）

### 2.1 产品需求描述

#### V1 范围

- 节点发现、创建、选择、移动、属性编辑、删除、连接、断开、编译与运行；
- 数据 Pin 与执行 Pin 的类型、方向、基数、语义和平台能力校验；
- 合法连接吸附/融合、非法连接排斥和自然语言原因；
- 画布平移/缩放、适应全部/选择、小地图、搜索、面包屑和返回栈；
- 断点、暂停/继续、Step Into/Over/Out、停止、重启；
- 当前节点、活动执行线、调用栈、变量、Pin Live Value、日志与 Problems；
- Blueprint Definition、Instance、公开 Contract 和跨资源调用；
- UI/Scene 公开端点的受控调用与观察；
- 课件模式、暴露参数、运行与复位；
- Agent 语义 Snapshot、Affordance、Action、dry-run、Diff、Undo 和 Trace 框架。

#### V1 非目标

- 不完整复刻 Unreal Blueprint；
- 不允许访问其它 Definition 的私有节点或变量；
- 不支持跨资源递归调用、任意热重载、无限制循环或动态脚本；
- 不把 UI、2D、3D 或 Native 能力拆成不同 Blueprint 语言/执行器；
- 不允许任意 Rust 引用、Widget/Scene 内部对象、文件系统或 Shell 进入 Value；
- Agent 真实模型服务和完整聊天体验不作为 V1 上线阻塞项；
- 不实现多人实时协作、在线课堂、作业评分或插件市场。

### 2.2 产品整体流程

#### 2.2.1 课件制作主流程

```mermaid
flowchart TD
    A[创建/复用 Blueprint Definition] --> B[定义公开 Contract]
    B --> C[添加节点并编辑属性]
    C --> D[拖动 Pin 建立连接]
    D --> E{连接与编译校验}
    E -->|失败| F[排斥/诊断/聚焦修复]
    F --> C
    E -->|通过| G[组合 UI / Scene / 其它 Blueprint]
    G --> H[运行或调试]
    H --> I{结果符合教学目标?}
    I -->|否| J[断点、单步、栈、变量、日志]
    J --> C
    I -->|是| K[保存 Checkpoint]
    K --> L[学生运行、调参、观察和复位]
```

#### 2.2.2 编辑/运行状态

```mermaid
stateDiagram-v2
    [*] --> Editing
    Editing --> Compiling : Run/Debug
    Compiling --> CompileFailed : 校验失败
    CompileFailed --> Editing : 修复
    Compiling --> Running : 编译成功
    Running --> Waiting : Delay/异步等待
    Waiting --> Running : 恢复
    Running --> Paused : 断点/暂停
    Paused --> Running : 继续/单步
    Running --> Completed : 正常结束
    Running --> Failed : 运行错误
    Running --> Stopped : 用户停止
    Paused --> Stopped : 用户停止
    Completed --> Editing
    Failed --> Editing
    Stopped --> Editing
```

#### 2.2.3 连线状态

```mermaid
stateDiagram-v2
    [*] --> Idle
    Idle --> Dragging : 从 Pin 开始
    Dragging --> ExactCandidate : 精确兼容
    Dragging --> ConvertibleCandidate : 可显式转换
    Dragging --> RejectedCandidate : 类型/方向/语义不兼容
    ExactCandidate --> Snapping : 进入吸附半径
    ConvertibleCandidate --> Snapping : 显示转换
    Snapping --> Committed : 释放
    RejectedCandidate --> Cancelled : 释放
    Dragging --> Cancelled : Esc/空白释放
    Committed --> Idle
    Cancelled --> Idle
```

#### 2.2.4 数据流

```mermaid
flowchart LR
    EditorGraph[Editor Graph] --> Compiler[Validation / Compile]
    Compiler --> RuntimeGraph[Runtime Graph / Program IR]
    RuntimeGraph --> Executor[Executor + Debugger]
    Executor --> Trace[Flow Trace / Live Values]
    Trace --> Canvas[Canvas / Debug Panels]
    Contract[Cell Contract] --> Compiler
    Host[UI/Scene/Native Host] --> Contract
    Actions[Semantic Actions] --> EditorGraph
    EditorGraph --> Diff[Project Diff / Undo]
```

### 2.3 全局说明

| 场景 | V1 规则 |
| --- | --- |
| 连接预览 | 后端校验为权威；视觉候选不能绕过规则 |
| 安全转换 | 必须显示转换胶囊或插入 Convert Node，不静默转换 |
| 非法连接 | 不修改图、不推进 Revision、不写 History |
| Running/Paused | **[假设]** 结构锁定，可导航和观察；停止后编辑 |
| 编译失败 | 不运行旧编译结果；点击 Problems 聚焦对象 |
| 调试动效 | 只动画活动路径，暂停时冻结现场 |
| Reduce Motion | 用轮廓、图标、粗细和文字替代位移动效 |
| Undo/Redo | 与 Explorer、UI、Scene 共用项目级历史 |

### 2.4 产品版本规划

| 版本 | 范围 | 状态 |
| --- | --- | --- |
| V1.0 | 基础编辑、连接语言、大图导航、调试、复用 Contract、课件与 Agent 框架 | 规划中 |
| V1.1 | 更多 Graph 类型、Watch 表达式、断点条件、性能与内容模板 | 候选 |
| V1.5 | Agent 提案工作台与真实模型链路 | 候选 |
| V2.0 | 更强模块生态、发布与协作 | 远期 |

### 2.5 产品框架

```mermaid
flowchart TB
    Workbench[Blueprint Workbench]
    Workbench --> Library[Node Library]
    Workbench --> Canvas[Graph Canvas]
    Workbench --> Details[Details]
    Workbench --> Debug[Call Stack / Variables / Output]
    Canvas --> Definition[Blueprint Definition]
    Definition --> Contract[Cell Contract]
    Definition --> Graphs[Function / Query / Task / Event Graphs]
    Contract --> Slot[Persistent Instance Slot]
    Slot --> Instance[Runtime Instance State]
    Instance --> UI[UI Host]
    Instance --> Scene[Scene Host]
    Instance --> Native[Native Capabilities]
    Agent[Agent Proposal] --> Semantic[Semantic Action / Diff]
    Semantic --> Definition
```

### 2.6 功能清单

| 模块 | 功能 | 优先级 | 版本 |
| --- | --- | --- | --- |
| 图编辑 | Node/Pin/连接/属性/编译/运行 | P0 | V1 |
| 连接视觉 | 吸附、融合、排斥、转换、错误说明 | P0 | V1 |
| 图导航 | 搜索、小地图、语义缩放、跳转与返回 | P0 | V1 |
| 调试 | Breakpoint、Step、Stack、Variables、Trace | P0 | V1 |
| 复用 | Definition/Instance、Contract、跨蓝图调用 | P0 | V1 |
| Host | UI/Scene Event、Command、Observation、Property | P0 | V1 |
| 课件 | 模板、暴露参数、学生运行与复位 | P0 | V1 |
| Agent | Snapshot、Proposal、dry-run、Diff、Undo | 框架 P0 | V1 |

## 三、功能需求（怎么做）

### 3.1 节点发现与基础图编辑

#### 3.1.1 描述与用户故事

初学者按照“发生什么、判断、计算、等待、显示”等意图找到节点，并在画布上建立可运行图。

- 作为学生，我希望按自然语言用途找到节点，而不先记专业名称。
- 作为老师，我希望连续移动和属性修改可以一次撤销。

#### 3.1.2 前置/后置条件

项目可写、Blueprint Definition 已打开、Node Registry 可查询。成功操作产生类型化 Semantic Action、
新 Revision、ProjectDiff 和一个可撤销历史项。

#### 3.1.3 界面及交互

| 元素 | 行为 |
| --- | --- |
| Node Library | 分类、搜索、别名、最近使用；初学模式显示用途和示例 |
| Canvas | 无限画布、触控板/鼠标平移缩放、选择、拖动、框选 |
| Node | 标题、类别、Pin、状态、简要值；Details 编辑完整属性 |
| Empty State | 提供“从示例开始”和节点库入口，不自动写入 |
| Details | 使用稳定属性 key，显示默认值、说明、只读和恢复默认 |

#### 3.1.4 业务流程

搜索/选择节点 → 预览放置 → Create Action → 选择节点 → Move/Set Property →
ProjectSession 提交 → 画布和 Details 同步。

#### 3.1.5 异常/分支流程

无权限、Revision 陈旧、节点模板不可用或属性非法时零副作用；运行中默认禁止结构编辑；删除节点
前显示将移除的连线数量；连续拖动合并为一个历史项。

#### 3.1.6 数据字典

| 字段 | 类型 | 必填 | 说明 | 示例 |
| --- | --- | --- | --- | --- |
| definition_id | AssetId | 是 | Blueprint Definition | bp_quadratic |
| graph_id | GraphId | 是 | 当前 Graph | graph_calculate |
| node_id | NodeId | 是 | 稳定节点身份 | node_multiply |
| node_kind | SemanticName | 是 | Registry 稳定类型 | math.multiply |
| position | Vec2 | 是 | 画布位置 | [420,80] |
| properties | TypedMap | 否 | 节点属性 | factor=2 |
| enabled | Boolean | 是 | 是否参与编译 | true |

### 3.2 智能连接与 Cell 视觉语言

#### 3.2.1 描述与用户故事

拖线时立即说明能否连接，让“可以”具有吸附融合感，让“不可以”具有明确但不过度惊扰的排斥感。

- 作为学生，我希望连不上时在释放前就知道原因。
- 作为作者，我希望合法连接快速吸附，但不会误连到错误目标。

#### 3.2.2 前置/后置条件

拖动从有效 Pin 开始；候选目标实时进行方向、类型、基数、语义、调用环、Capability 和平台校验。
只有最终权威校验通过才提交一个 Connection 事务。

#### 3.2.3 界面及交互

- 精确兼容：候选 Pin、线端和光晕随距离接近而融合；
- **[假设]** 进入 24 logical px 吸附区后自动对齐；
- 安全转换：显示可见转换胶囊或 Convert Node；
- 不兼容：目标出现排斥轮廓，预览线向外偏离，并显示稳定原因码和自然语言说明；
- 输入已连接：显示“释放以替换”，用一个事务替换并可 Undo；
- **[假设]** 动效 140–180 ms；Reduce Motion 时只保留轮廓/图标/文字；
- 视觉效果可以使用距离场式融合，但 PRD 不强制具体 GPU 实现。

#### 3.2.4 业务流程

Pointer Down Pin → 扫描候选 → 实时兼容校验 → 吸附/转换/排斥反馈 →
Pointer Up → 最终校验 → Commit 或 Cancel。

#### 3.2.5 异常/分支流程

目标删除、Revision 变化、超出吸附区、同节点、方向错误、类型错误、调用环或平台不支持均取消
提交，不推进 Revision 或 History。错误反馈不得只靠红色。

#### 3.2.6 数据字典

| 字段 | 类型 | 必填 | 说明 | 示例 |
| --- | --- | --- | --- | --- |
| connection_id | ConnectionId | 是 | 稳定连线 | conn_01 |
| source_pin | PinRef | 是 | 来源端点 | node_a.out |
| target_pin | PinRef | 是 | 目标端点 | node_b.in |
| value_type | SemanticType | 是 | 连接类型 | Float64 |
| compatibility | Enum | 是 | exact/convertible/rejected | exact |
| rejection_code | ErrorCode? | 否 | 拒绝原因 | type_mismatch |
| conversion | CallableRef? | 否 | 显式转换 | number_to_text |

### 3.3 大图浏览与理解

#### 3.3.1 描述与用户故事

让用户在复杂图中定位节点、理解结构、进入复用定义，并能返回原位置。

#### 3.3.2 交互要求

- 适应全部、适应选择、返回上次位置；
- 小地图显示视口、节点类别、错误、断点和当前执行路径；
- 搜索名称、别名、意图、类型、错误、断点和运行命中；
- 搜索结果逐项跳转并保留导航栈；
- 语义缩放：近景完整节点，中景标题/关键 Pin，远景轮廓/分组/执行方向；
- 跨 Definition 跳转提供面包屑、Peek Definition、查找引用和前进/后退；
- 屏幕外节点/连线裁剪或 LOD，调试时只动画当前路径。

#### 3.3.3 前置/后置、流程与异常

索引基于当前 Revision；搜索选择结果后只改变视图状态，不进入项目历史。资源更新使结果陈旧时
重新查询；目标删除时跳过并提示；返回后恢复视口。1,000 节点固定样本必须完成定位任务。

#### 3.3.4 数据字典

| 字段 | 类型 | 必填 | 说明 | 示例 |
| --- | --- | --- | --- | --- |
| view_transform | Transform2D | 是 | 平移与缩放 | zoom=0.75 |
| search_query | String | 否 | 当前查询 | type:branch |
| navigation_stack | Location[] | 否 | 跳转返回栈 | 4 entries |
| semantic_zoom | Enum | 是 | detail/compact/overview | compact |
| minimap_visible | Boolean | 是 | 小地图状态 | true |

### 3.4 编译、运行与调试

#### 3.4.1 描述与用户故事

用户在保持图上下文的情况下运行、暂停、单步并检查调用栈、变量和执行路径。

- 作为学生，我希望看到程序运行到哪里以及变量为何变化。
- 作为老师，我希望在课上暂停并逐步讲解一个过程。

#### 3.4.2 前置/后置条件

运行前校验节点、连接、入口、依赖、Contract 版本、调用环、Capability 和平台支持；每次运行固定
一个 Definition Revision。停止时清理 Continuation 和运行时状态，作者文档不被运行值污染。

#### 3.4.3 界面及交互

| 元素 | V1 行为 |
| --- | --- |
| Debug Toolbar | Continue、Pause、Step Into/Over/Out、Stop、Restart |
| Breakpoint | 节点标记，使用图形+颜色 |
| Current Node | 绿色或主题执行轮廓 |
| Active Wire | 辉光和方向点/蚂蚁线；暂停时冻结 |
| Call Stack | Instance、Definition、Graph、Node、深度，可点击跳转 |
| Variables | Inputs、Locals、Outputs、Instance State，变化值短暂高亮 |
| Live Value | Pin 值摘要，敏感值脱敏 |
| Bottom Panel | Output、Problems、Debug Console，日志可跳转来源 |

#### 3.4.4 业务流程

Compile → Start Run → 产生 Trace → 命中断点/手动暂停 → 检查 Stack/Variables →
Step/Continue → Complete/Fail/Stop → 回到 Editing。

#### 3.4.5 异常/分支流程

编译失败不运行旧图；运行错误保留现场；Delay 显示等待原因和剩余时间；无 Debug 信息显示真实
空态；长任务可取消；调试事件批处理，不能阻塞 UI/Web 主线程。

#### 3.4.6 数据字典

| 字段 | 类型 | 必填 | 说明 | 示例 |
| --- | --- | --- | --- | --- |
| run_id | RunId | 是 | 一次运行 | run_42 |
| definition_revision | RevisionId | 是 | 固定运行版本 | rev_128 |
| editor_state | Enum | 是 | editing/structure_locked | structure_locked |
| compile_state | Enum | 是 | idle/compiling/succeeded/failed | succeeded |
| run_state | Enum | 是 | not_started/running/waiting/paused/completed/failed/stopped | paused |
| runtime_instance_id | RuntimeInstanceId | 是 | 本次运行实例，不持久 | runtime_model_01 |
| active_node | NodeId? | 否 | 当前节点 | node_branch |
| debug_frame | Frame[] | 否 | 调用帧 | 3 frames |
| live_value | ValueSummary? | 否 | 脱敏摘要 | Float64 |
| pause_reason | Enum? | 否 | breakpoint/manual/error | breakpoint |

### 3.5 Blueprint Definition、Contract 与组合

#### 3.5.1 描述与用户故事

每个 Blueprint 是类似类/程序模块的小 Cell，拥有私有状态与多个 Graph，通过公开 Contract 创建
实例、互相调用并递归组合。

- 作为作者，我希望 Blueprint A 调用 B，而不读取 B 的内部节点。
- 作为老师，我希望同一个模型 Definition 创建多个独立实验实例。

#### 3.5.2 V1 产品模型

- `BlueprintDefinition = Contract + private state schema + graphs + required capabilities + tests`；
- `InstanceSlot = definition reference + owner + initial values + overrides + revision policy`，作为持久
  Composition 数据；
- `RuntimeInstanceState = slot reference + run id + local state + call stack + continuation`，只存在于运行期；
- Graph 默认建议支持 Public Function、Query、Task/Command、Event Handler；
- 调用和连接只使用稳定 Asset/Definition/Export/Port ID；
- 每个 Runtime Instance 状态独立；调用者只能访问公开 Contract；
- 复制 Instance Slot 生成新的 Slot ID；Definition 更新按 revision policy 同步，删除时保留 Broken Slot；
- Stop 清理 Runtime Instance State；Reset 依据 Slot 初始值和课件基线重建，不修改持久 Slot；
- 同一 Definition 中普通函数支持直接递归和相互递归，每层独立持有参数、局部变量和返回值；
- 默认单次调用链最多 64 帧，共享 100,000 步执行预算。超过限制时终止当前调用，编辑器保留故障现场；
- 编译期仍检测跨资源调用环，禁止含 Command 或 ForEach 回调的同步调用环；
- Contract 破坏性变更保留 Broken Call 占位并产生可定位诊断，不静默删线。

#### 3.5.3 界面、流程与异常

Contract 面板创建端点 → 保存 Definition → 在 Composition 创建 Instance →
添加 Call/Command/Event 节点 → 类型/版本/环校验 → 运行并显示跨 Definition 调用栈。
Definition 缺失、端点移除、版本失配或违规调用环均阻止编译并给出迁移入口。

#### 3.5.4 数据字典

| 字段 | 类型 | 必填 | 说明 | 示例 |
| --- | --- | --- | --- | --- |
| definition_id | AssetId | 是 | 稳定定义 | bp_quadratic_model |
| contract_version | UInt32 | 是 | Contract 版本 | 3 |
| graphs | GraphId[] | 是 | Graph 集合 | [calculate,on_change] |
| required_capabilities | SemanticName[] | 否 | 宿主能力 | scene.transform.write |
| instance_slot_id | InstanceSlotId | 是 | 持久实例槽 | slot_model_01 |
| definition_ref | AssetRef | 是 | Definition 与版本策略 | bp_quadratic@current |
| owner | InstanceSlotId? | 否 | 生命周期所有者 | slot_lesson_root |
| initial_values | TypedMap | 否 | 实例初始值 | a=1,b=0,c=0 |
| overrides | TypedMap | 否 | 允许的实例覆盖 | label="模型A" |
| revision_policy | Enum | 是 | follow_current/fixed | follow_current |
| export_id | ExportId | 是 | 公开调用身份 | cmd.set_a |
| state_schema | Field[] | 否 | 私有状态 | a,b,c |

### 3.6 UI/Scene Host 与课件

#### 3.6.1 描述与用户故事

Blueprint 通过受控 Host Contract 响应 UI 事件、更新 UI 属性并控制 Scene 对象，不拥有 UI/Scene
私有状态。

#### 3.6.2 产品要求

- 产品要求 UI 操作可以触发 Blueprint 行为，Blueprint 结果可以更新 UI/Scene；
- `UI Event→Blueprint Event Handler/Command` 与 `Blueprint Observation→UI Property`
  仅是候选语义，所有权、桥接方向和传输协议由技术方案确认；
- Scene/UI Observation→Blueprint；Blueprint Command→Scene/UI；
- 最小 UI 能力建议：Activated、ValueChanged、SetText、SetValue、SetVisible；
- 最小 Scene 能力建议：SetActive、SetTransform、Start/StopPath、PlayAnimation；
- 引用使用受控 UiInstanceRef、SceneInstanceRef、EntityRef；
- 调用前检查 Effect、Capability、目标生命周期和平台；
- Host 缺失或能力不可用返回稳定错误，不使项目损坏。

**[待确认]** 具体由哪个资源持有连接交给技术方案；产品要求连接可发现、可验证、可导航、可保存、
可重开和可 Undo，PRD 不以候选箭头方向代替技术决策。

#### 3.6.3 二次函数验收流

UI Slider 操作 → 待定组合/桥接方案更新 QuadraticModel 的 a/b/c →
Blueprint 计算曲线/顶点/性质 → 待定桥接更新 Label 和 Plot2D →
学生暂停或单步查看变量 → Reset 恢复模板基线。

#### 3.6.4 数据字典

| 字段 | 类型 | 必填 | 说明 | 示例 |
| --- | --- | --- | --- | --- |
| host_ref | ControlledRef | 是 | UI/Scene 受控引用 | ui:controls |
| capability | SemanticName | 是 | 调用能力 | ui.value.write |
| command_port | PortRef | 否 | 命令端点 | cmd.set_a |
| observation_port | PortRef | 否 | 观察端点 | obs.curve |
| lesson_entry | AssetId | 是 | 课件入口 | bp_lesson_root |
| exposed_parameter | PortRef[] | 否 | 学生允许修改 | param.a |

### 3.7 Agent-ready 语义框架

#### 3.7.1 V1 门槛

- Snapshot 包含 Graph、Node、Pin、Connection、Contract、当前诊断和允许操作；
- Action 至少覆盖 Create/Move/Set/Delete Node、Connect/Disconnect Pin、Contract 和 Call；
- dry-run 返回权限、Revision、类型、编译诊断和预期 Diff；
- Agent 修改进入 Proposal Layer，新增/修改/删除/连线可逐项审阅；
- 应用后进入项目历史，可 Undo，并返回新 Revision；
- V1 可使用固定任务 Harness 或 Stub，不要求生产模型和网络聊天。

#### 3.7.2 流程与边界

Observe → Affordances → Proposal → dry-run → 用户审阅 → Apply → Diff/Trace → Undo。
Agent 不得直接修改当前图，不得绕过权限或错误检查，不得读取未授权变量和课件内容。

#### 3.7.3 数据字典

| 字段 | 类型 | 必填 | 说明 | 示例 |
| --- | --- | --- | --- | --- |
| proposal_id | StableId | 是 | 提案身份 | prop_01 |
| base_revision | RevisionId | 是 | 提案基线 | rev_128 |
| actions | SemanticAction[] | 是 | 类型化变更 | add/connect |
| diagnostics | Diagnostic[] | 是 | 验证结果 | [] |
| approval_state | Enum | 是 | draft/partial/approved/rejected | draft |

## 四、非功能需求（注意事项）

### 4.1 安全与合规

| 需求 | V1 要求 |
| --- | --- |
| 权限 | Teacher/Student/Agent 是能力预设；每次 Action 重新授权 |
| 学生保护 | 只能修改教师暴露参数；锁定结构不可编辑 |
| Agent | 权限过滤后生成 Snapshot；删除/覆盖需确认 |
| 数据 | Live Value 和 Trace 支持敏感标记与脱敏 |
| 宿主边界 | 不暴露任意文件、Shell、原始指针或完整 Widget/Scene |
| 运行 | Native/Host 调用声明 Effect、Capability、错误与取消 |

### 4.2 统计需求（埋点）

| 事件名 | 目的 | 触发时机 | 关键属性 |
| --- | --- | --- | --- |
| blueprint_editor_open | 进入成功率 | 资源可编辑 | platform, node_count_bucket |
| blueprint_node_create | 节点发现 | 创建成功 | node_kind, source, graph_depth |
| blueprint_connection_commit | 测量成功连接 | 提交成功 | source_type, target_type, snap_used |
| blueprint_connection_reject | 识别理解阻塞 | 释放失败 | reason_code, distance_bucket |
| blueprint_navigation_use | 评估大图工具 | 搜索/小地图/适应视图 | method, node_count_bucket |
| blueprint_compile_result | 稳定性与速度 | 编译结束 | success, error_code, duration_bucket |
| blueprint_run_result | 运行闭环 | 启动/完成/失败/停止 | result, duration_bucket |
| blueprint_debug_pause | 调试使用 | 暂停 | reason, stack_depth |
| blueprint_debug_step | 单步使用 | Step | step_kind, stack_depth |
| blueprint_value_inspect | 可观察性 | 展开变量/Pin 值 | value_type；不传实际值 |
| blueprint_call_create | 复用 | 创建跨 Definition 调用 | call_kind, contract_version |
| semantic_action_result | Agent 框架 | dry-run/apply/undo | operation, stage, result_code |

默认不采集节点标题、课件正文、变量原值、学生输入、模型对话或项目路径。

### 4.3 性能需求

以下为 **[待确认]** 建议基线：

| 指标 | 建议值 |
| --- | --- |
| 固定大图 | 1,000 节点、2,000 连线、20 个跨资源调用 |
| 连接兼容反馈 | 下一帧出现，指针反馈 P95 < 50 ms |
| Desktop 平移/缩放 | 目标 60 FPS |
| Web 平移/缩放 | P95 < 33.3 ms |
| 搜索/适应视图 | P95 < 100 ms |
| 简单课件编译 | P95 < 500 ms |
| 调试 Trace | 增量批处理，只更新可见路径和值 |
| 语义 Snapshot | 分页、增量 Diff，不一次传输完整大图 |

### 4.4 数据设计

权威数据包含 Blueprint Definition、Graph、Node、Pin、Connection、Contract、持久 Instance Slot
与项目 Revision。Runtime Instance State、locals、stack、continuation、Shape、执行辉光、视口和
悬停均为运行/展示投影，不写入 Definition 或 Instance Slot。持久对象使用类型化稳定 ID，运行期
密集对象可使用紧凑 Handle。

### 4.5 系统集成

| 系统 | 产品职责 |
| --- | --- |
| editor | 可视图、连接校验、语义 Action 和编译输入 |
| blueprint | 运行图、Executor、Continuation、Debugger、Live Value 和 Trace |
| cell_project/db/storage | Revision、History、Checkpoint 与跨平台持久化 |
| semantics/permission | Snapshot、Affordance、Action、Diff、权限与审计 |
| ui_editor | UI 操作、可视状态与 UiInstanceRef 的候选 Contract |
| scene_editor | Scene/Entity Command、Observation 与受控引用 |
| EUI/render/input | Workbench、Shape、动效和跨平台输入 |
| CellEditor | 在一个项目会话中组合三编辑器、课件和 Agent |

## 五、附录

### 5.1 验收标准与测试要点

| ID | 验收条件 | 优先级 |
| --- | --- | --- |
| BP-A01 | 新用户创建 BeginPlay→PrintString，编译并看到输出 | P0 |
| BP-A02 | Number 拖向 Boolean 时出现排斥；释放后图、Revision、History 不变 | P0 |
| BP-A03 | 兼容 Pin 进入吸附区后融合；释放只产生一条连接和一个事务 | P0 |
| BP-A04 | 安全转换必须可见，禁止无提示隐式转换 | P0 |
| BP-A05 | 1,000 节点样本用搜索/小地图/适应选择定位目标 | P0 |
| BP-A06 | 断点命中后显示当前节点、Stack、Inputs/Locals/Outputs，Step 正确 | P0 |
| BP-A07 | 执行节点和路径有非纯颜色反馈，暂停现场保持，日志可跳转 | P0 |
| BP-A08 | Blueprint A 通过稳定 Contract 调用 B，保存重开和 Undo 后引用有效 | P0 |
| BP-A09 | Contract 破坏变更产生诊断，不静默丢失调用方连线 | P0 |
| BP-A09b | 同一 Definition 的两个 Instance Slot 运行状态独立；Stop/Reset 不修改持久初始值 | P0 |
| BP-A09c | Definition 更新、删除和恢复分别产生兼容同步、Broken Slot 和可修复状态 | P0 |
| BP-A10 | UI 操作经待定桥接驱动 Blueprint 并更新 UI/Scene 的教学闭环可运行 | P0 |
| BP-A11 | 学生可运行、改暴露参数、调试并 Reset 到老师基线 | P0 |
| BP-A12 | Stub Agent 完成 observe→dry-run→apply→diff→undo，陈旧 Revision 零副作用 | P1（不阻塞 V1） |
| BP-A13 | macOS 实机完成触控板、连线、调试和课件流程；Web 单独验收 | P0 |

### 5.2 当前基线与 V1 目标

| 范围 | 当前基线 | V1 目标 |
| --- | --- | --- |
| 编辑 | 已有画布、节点库、移动、类型化 Pin、Details 与编译 | 完整初学/专业创作闭环 |
| 连接 | 后端已拒绝方向/类型错误 | 拖动过程吸附/融合/排斥和原因 |
| 运行 | 已有基础控制流、Delay、调试接口 | 完整调试工作台与执行视觉 |
| 复用 | 有早期 SubGraph 原型 | 正式 Definition/Instance/Contract/Call |
| Host | 无正式 UI/Scene 调用节点 | 稳定受控端点和案例闭环 |
| Agent | 已有语义 Snapshot/Action 基础 | Proposal、dry-run、Diff、Undo 全链路 |

### 5.3 关联依据

- [CellEditor 总 PRD](cell-editor-prd-v0.1.0.md)
- [Blueprint 编辑器 UI 规范](ui/blueprint-editor.md)
- [Blueprint 当前运行时](../../blueprint/README.md)
- [Blueprint 编辑模型](../../editor/blueprint/README.md)
- [Blueprint 视觉方向](../../design/products/cell-blueprint/README.md)
- [Cell 语义系统](../architecture/semantic-system.md)

### 5.4 待确认项

本 PRD 的 **[待确认]** 与 **[假设]** 已汇总到
[统一待确认项清单](cell-editor-prd-open-questions-v0.1.0.md)。
