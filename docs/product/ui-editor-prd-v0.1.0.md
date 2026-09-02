# Cell UI Editor 产品需求文档（PRD）

版本号：V0.1.0  
产品范围：V1.0  
文档状态：评审草案  
日期：2026-09-02

| 版本 | 时间 | 修订人 | 备注 |
| --- | --- | --- | --- |
| V0.1.0 | 2026-09-02 | 产品负责人 / Codex | 根据 UMG 参考方向、用户口述与现有 UI 文档模型整理 |

上位文档：[CellEditor 总 PRD](cell-editor-prd-v0.1.0.md)  
待确认项：[统一清单](cell-editor-prd-open-questions-v0.1.0.md)

标记含义：**[用户确认]** 为本轮明确要求；**[现状]** 为仓库当前基线；**[目标]** 为 V1
产品要求；**[假设]** 与 **[待确认]** 为评审默认建议。

## 一、概述（为什么做）

### 1.1 产品概述及目标

#### 1.1.1 背景介绍

互动课件需要按钮、滑块、文本、图像、参数面板和操作手柄等界面，但老师和学生不应为了制作
这些内容先学习完整前端技术。一次创建的界面组合还应能在不同课件和场景中复用，而不是复制后
形成彼此无关的控件树。

**[用户确认]** UI Editor 参考 Unreal UMG 的可视化组合心智，但不复制其引擎结构。用户在画布
中组合 Cell EUI 组件，形成自己的可复用 UI；该 UI 可以是普通交互界面、课件参数面板、游戏式
操作手柄或虚拟摇杆，并可加载到 2D/3D 内容中。

#### 1.1.2 产品概述

Cell UI Editor 是 CellEditor 中用于创建 UI Definition、放置 UI Instance、编辑布局/样式、
声明公开 Contract、预览交互并连接 Blueprint 的领域编辑器。

Definition 保存可复用结构和默认值；Instance 只保存定义引用、宿主位置和允许的覆盖。用户在
任何时刻都能识别自己正在编辑 Definition 还是 Instance。

#### 1.1.3 产品目标

除“可复用 UI、场景加载和课件闭环”外，下表比例与时长均为 **[假设]** 的 V1 建议值。

| 目标 | 指标 | V1 目标 |
| --- | --- | --- |
| 降低 UI 创作门槛 | 首次用户完成“添加控件→排版→预览” | 80% 在 15 分钟内完成 |
| 证明可复用 | 创建一个自定义控件并生成两个不同实例 | 80% 在 30 分钟内完成 |
| 保证实例正确性 | Definition 更新后兼容实例同步且覆盖保留 | 核心验收 100% |
| 支持课件交互 | UI 参数改变能驱动 Blueprint，结果返回 UI/Scene | 二次函数案例闭环通过 |
| 支持场景加载 | 同一 UI Definition 可作为课件页或 Scene Overlay 使用 | Screen-space V1 通过 |
| 保证数据可靠 | 保存、关闭、重开后结构、实例和覆盖一致 | 100% |

#### 1.1.4 目标用户

| 角色 | 特征 | 核心诉求 |
| --- | --- | --- |
| 教师作者 | 懂教学内容，不一定熟悉 UI 编程 | 快速组合、复用、预览和绑定 |
| 学生创作者 | 初次使用视觉编辑工具 | 直接操作、即时反馈、低犯错成本 |
| 学生体验者 | 只运行或修改允许参数 | 清楚、好玩、可复位的交互界面 |
| 自定义控件提供者 | 为课件提供受控复合组件 | 稳定 Descriptor、属性和 Action 契约 |

### 1.2 名词说明

| 名词 | 说明 |
| --- | --- |
| EUI Component | Cell 提供的基础布局、显示或输入组件 |
| UI Definition | 独立、可版本化的可复用 UI 资源 |
| UI Instance | 某个 UI Definition 在 Host 中的一次使用 |
| Public Parameter | Definition 允许 Instance 覆盖的类型化属性 |
| UI Event | UI 对外发布的稳定语义事件，如 Activated、ValueChanged |
| Content Slot | Definition 允许宿主插入子内容的位置 |
| Host | 承载 UI Instance 的课件页、2D/3D Overlay 或场景表面 |
| Override | Instance 对公开参数的局部覆盖，不修改 Definition 默认值 |
| Missing/Conflict | Definition 不可用，或公开参数变更导致覆盖无法应用 |

### 1.3 角色及权限

| 角色 | 权限范围 | 数据范围 |
| --- | --- | --- |
| 教师作者 | 创建/编辑 Definition、Instance、Contract、绑定与 Checkpoint | 当前可写项目 |
| 学生创作者 | 编辑自己的项目副本和教师允许的参数 | 项目副本 |
| 学生体验者 | 运行、操作、复位；默认不能编辑 Definition | 课件运行实例 |
| Agent | 在授权范围观察和提交 UI ChangeSet | 当前选择或获授权资源 |

### 1.4 文档阅读对象

| 对象 | 关注内容 |
| --- | --- |
| 产品/教学设计 | 自定义控件、课件 UI 和学生体验 |
| UI/UX | Palette、Hierarchy、Canvas、Inspector、动效与状态 |
| 研发 | 文档模型、Definition/Instance、Host 与 Blueprint 契约 |
| 测试 | 循环引用、更新冲突、预览、保存与跨平台 |

## 二、产品描述（做什么）

### 2.1 产品需求描述

#### V1 范围

- 新建、打开、保存 UI Definition；
- 从 EUI Palette 添加布局、显示、输入和 User Controls；
- Canvas、Hierarchy、Inspector 三处选择同步；
- 创建、删除、复制、排序、重组、属性、布局和基础样式编辑；
- Definition 声明公开参数、事件和 **[假设]** 一个默认 Content Slot；
- 在其它 UI、课件或 Scene Overlay 中创建 UI Instance；
- Instance 属性覆盖、跳转 Definition、更新状态与重置覆盖；
- Design / Preview 两种模式；
- Screen-space 2D/3D Scene Overlay；
- UI Contract 与 Blueprint 绑定的产品交互和诊断；
- 至少制作一个包含说明、参数操作、可视反馈、复位和探索提示的简单课件 UI；
- 项目级 Undo/Redo、Checkpoint、关闭重开和冲突恢复；
- 受控自定义控件 Descriptor，不执行任意第三方代码。

#### V1 非目标

- 不完整复刻 UMG、Web 前端 IDE 或动画制作工具；
- 不在 UI 文档中保存 Blueprint 私有节点或 Scene 私有对象；
- 不允许 UI Definition 携带任意脚本、Shell 或动态原生插件；
- 不支持多重继承、Definition Variant 或 Unpack；
- **[待确认]** World-space 3D UI 和正式多点触控摇杆默认进入 V1.1；
- 不实现云发布、多人协作、高级响应式断点、完整国际化或时间轴动画。

### 2.2 产品整体流程

#### 2.2.1 主流程

```mermaid
flowchart TD
    A[新建 UI Definition] --> B[从 Palette 添加 EUI 组件]
    B --> C[在 Canvas/Hierarchy 编排]
    C --> D[Inspector 编辑默认属性/布局/样式]
    D --> E[声明公开参数、事件和 Slot]
    E --> F{校验通过?}
    F -->|否| G[Problems 定位并修复]
    G --> B
    F -->|是| H[保存 Definition]
    H --> I[拖入 Host 创建 Instance]
    I --> J[设置实例覆盖]
    J --> K[连接 Blueprint 公开端点]
    K --> L[Preview / Learning Mode]
    L --> M[创建 Checkpoint 并重开验证]
```

#### 2.2.2 数据流

```mermaid
flowchart LR
    Palette[EUI Descriptor/Palette] --> Definition[UI Definition]
    Definition --> Instance[UI Instance + Overrides]
    Instance --> Host[Courseware/Scene Host]
    UIOperation[UI 用户操作] --> Bridge[待定组合/桥接方案]
    Bridge --> BPBehavior[Blueprint 行为]
    BPResult[Blueprint 计算结果] --> Bridge
    Bridge --> UIState[UI 可视状态]
    Definition --> Project[(Project Revision)]
    Instance --> Project
```

#### 2.2.3 Definition/Instance 状态

```mermaid
stateDiagram-v2
    [*] --> Current
    Current --> UpdateAvailable : Definition 新 Revision
    UpdateAvailable --> Current : 兼容更新并保留 Override
    UpdateAvailable --> OverrideConflict : 参数删除/类型变化
    OverrideConflict --> Current : 移除或重新映射 Override
    Current --> MissingDefinition : Definition 删除/不可访问
    MissingDefinition --> Current : 恢复或重新指定 Definition
```

### 2.3 全局说明

| 场景 | 规则 |
| --- | --- |
| 选择 | Palette、Hierarchy、Canvas、Inspector 使用同一稳定 UiNodeId |
| Definition 模式 | 可编辑内部结构和默认值 |
| Instance 模式 | 只显示公开参数、Host 属性和 Override；内部结构只读 |
| 预览 | 使用真实 EUI 渲染；运行状态退出后不写回默认值 |
| 拖放失败 | Drop Target 置灰并解释 child policy 或循环引用原因 |
| 删除公开端点 | 提交前显示依赖数量和受影响 Instance/Binding |
| 保存 | 工作副本持续安全持久化，用户显式创建 Checkpoint |
| 动效 | 选择、吸附、状态变化可使用游戏感反馈；Reduce Motion 提供无位移等价态 |

### 2.4 产品版本规划

| 版本 | 范围 | 状态 |
| --- | --- | --- |
| V1.0 | Definition/Instance、基础 Designer、Contract、Screen Overlay、Blueprint 绑定闭环 | 规划中 |
| V1.1 | World-space UI、正式虚拟摇杆、多设备预览、更多输入组件 | 候选 |
| V2.0 | 动画、主题 Variant、发布组件库与协作 | 远期 |

### 2.5 产品框架

```mermaid
flowchart TB
    Explorer[Project Explorer] --> Editor[UI Editor]
    Editor --> Palette
    Editor --> Hierarchy
    Editor --> Canvas
    Editor --> Inspector
    Editor --> Contract[Contract / Binding]
    Editor --> Preview
    Definition --> Instance
    Instance --> Courseware[Courseware Page]
    Instance --> SceneOverlay[2D/3D Screen Overlay]
    Contract --> Blueprint[Blueprint Contract]
```

### 2.6 功能清单

| 模块 | 功能 | 优先级 | 版本 |
| --- | --- | --- | --- |
| Definition | 文档、层级、属性、样式、公开 Contract | P0 | V1 |
| Designer | Palette、Canvas、Hierarchy、Inspector、Problems | P0 | V1 |
| Instance | 创建、覆盖、同步、冲突、跳转定义 | P0 | V1 |
| Host | 课件页、Screen Overlay | P0 | V1 |
| Binding | UI Event / Blueprint Command / Observation / Property | P0 | V1 |
| Preview | 真实渲染、状态预览、Learning Mode | P0 | V1 |
| Courseware UI | 单页课件壳层、说明、参数、可视 Host、复位与探索提示 | P0 | V1 |
| User Controls | Definition 嵌套与受控注册控件 | P0 | V1 |
| World UI / Joystick | 3D 表面、多点触控与输入映射 | P1 | V1.1 |

## 三、功能需求（怎么做）

### 3.1 UI Definition 与可视化创作

#### 3.1.1 描述与用户故事

用户用现有 EUI 组件或其它 UI Definition 组合一个新的可复用控件。

- 作为老师，我希望拖放组件就能制作参数面板。
- 作为学生，我希望错误放置在提交前就被阻止并解释原因。

#### 3.1.2 前置/后置条件

| 类型 | 条件 |
| --- | --- |
| 前置 | 已打开可写项目；EUI Descriptor 可查询 |
| 后置 | 创建带稳定 AssetId、UiNodeId 和 schema version 的 Definition |
| 后置 | 所有结构和属性修改形成项目 ChangeSet |

#### 3.1.3 界面及交互

| 元素 | 类型 | 默认值 | 校验与反馈 |
| --- | --- | --- | --- |
| Palette 搜索 | 文本输入 | 空 | 按名称、用途、标签过滤 |
| Palette 分类 | 列表 | Layout/Display/Input/User Controls | 不兼容 Host 的项置灰并说明 |
| Canvas | 可缩放画布 | 100% | 选中描边、对齐线、Drop Preview |
| Hierarchy | 树 | Definition 根节点 | 拖动前校验 child policy 和循环 |
| Inspector | 属性面板 | 当前选择 | 类型化编辑、默认值、恢复默认 |
| Problems | 诊断列表 | 无问题 | 点击定位节点/属性 |

V1 Palette 建议包含 Canvas、Panel、VBox、HBox、Label/Text、Image、Button、Checkbox/Switch、
TextInput、Slider、Progress、Plot2D 与 User Controls；未实现组件在开发清单中不得伪装为现状。

#### 3.1.4 业务流程

选择组件 → Canvas/Hierarchy 预览落点 → 校验容器规则 → 提交 Create/Reparent Action →
ProjectDiff 更新三处选择 → Inspector 修改属性 → 实时预览。

#### 3.1.5 异常/分支流程

| 场景 | 处理 |
| --- | --- |
| 控件不允许子节点 | 拒绝 Drop，显示容器规则 |
| 重组到自身后代 | 拒绝且不产生 Revision/History |
| 未知控件或属性 | 错误占位 + Problems，不崩溃 |
| XML/CSS 无效 | 保留 Dirty Working Copy，不发布部分 Revision |
| 图片/字体缺失 | 显示占位、资源引用与修复入口 |

#### 3.1.6 数据字典

| 字段 | 类型 | 必填 | 说明 | 示例 |
| --- | --- | --- | --- | --- |
| asset_id | AssetId | 是 | Definition 资源身份 | asset_question_card |
| schema_version | UInt32 | 是 | 文档格式 | 1 |
| root_node_id | UiNodeId | 是 | 根节点 | ui_root |
| node_id | UiNodeId | 是 | 稳定节点身份 | ui_slider_a |
| node_source | WidgetTag/AssetRef | 是 | EUI 组件或另一 Definition | Slider |
| children | UiNodeId[] | 是 | 有序子节点 | [ui_label, ui_slider] |
| properties | TypedMap | 是 | 默认属性 | min=-5,max=5 |
| style_classes | String[] | 否 | 语义样式类 | [parameter-control] |

### 3.2 UI Instance、复用与 Host

#### 3.2.1 描述与用户故事

Definition 放入课件、其它 UI 或 Scene 时形成独立 Instance，不复制 Definition 内部树。

- 作为老师，我希望一个参数卡复用多次，并为每个实例设置不同标题。
- 作为作者，我希望修改 Definition 后实例自动更新，同时保留有效覆盖。

#### 3.2.2 前置/后置条件

Definition 必须保存且无循环依赖；Host 必须声明支持的尺寸、输入和渲染能力。创建后生成新的
UiInstanceId，并保存 Definition AssetId、Revision policy、Host placement 和 Overrides。

#### 3.2.3 界面及交互

Instance 选中时顶部持续显示“Editing Instance”；Hierarchy 把内部结构显示为只读子树；
Inspector 只展示公开参数、Host Placement、同步状态和“编辑 Definition”。复制 Instance 生成新
InstanceId，但仍引用同一个 Definition。

#### 3.2.4 业务流程

拖入 Definition → 选择 Host 落点 → 创建 Instance → 设置公开参数 Override → Preview →
Definition 更新 → 兼容同步或进入 OverrideConflict。

#### 3.2.5 异常/分支流程

Definition 丢失时保留 Instance 占位与引用；参数删除/类型变化时保留失效 Override 并要求重新
映射；循环嵌套在提交前拒绝；Scene Host 不支持的输入能力在挂载前阻断。

#### 3.2.6 数据字典

| 字段 | 类型 | 必填 | 说明 | 示例 |
| --- | --- | --- | --- | --- |
| instance_id | UiInstanceId | 是 | 实例稳定身份 | ui_inst_controls |
| definition_asset_id | AssetId | 是 | 来源 Definition | asset_parameter_card |
| revision_policy | Enum | 是 | follow_current/fixed | follow_current |
| overrides | Map<UiPortId,Value> | 否 | 公开参数覆盖 | title="系数 a" |
| sync_state | Enum | 是 | current/conflict/missing | current |
| host_kind | Enum | 是 | page/screen_overlay/world_surface | screen_overlay |
| host_placement | Object | 是 | 锚点、尺寸、层级 | anchor=bottom |

### 3.3 UI Contract 与 Blueprint 结合

#### 3.3.1 描述与用户故事

UI 只通过稳定的公开参数、事件和命令参与课件逻辑，不直接引用 Blueprint 私有节点。

- 作为老师，我希望 Slider 改变后触发模型命令，并把计算结果显示回来。
- 作为开发者，我希望 UI 或 Blueprint 重命名后绑定仍然有效。

#### 3.3.2 前置/后置条件

公开端点必须有稳定 UiPortId、方向、值类型、默认值和说明；连接前校验类型、基数、能力、
Revision 与依赖环。成功连接进入项目事务并可 Undo。

#### 3.3.3 界面及交互

Contract 面板管理 Parameter、Event、Command 和默认 Content Slot；Binding 编辑器只列出可兼容
端点。连接成功显示方向和类型；不兼容端点置灰并说明。删除在用端点前展示依赖数量。

**技术方案边界：** PRD 只要求“UI 操作能够触发 Blueprint 行为，Blueprint 结果能够更新 UI/Scene”。
`UI Event → Blueprint Command`、`Blueprint Observation → UI Property` 仅是待评审的候选语义，
不代表已经决定由 UI 引用 Blueprint、由 Blueprint 持有 UI，或由哪一层传输。技术方案必须另行
确认所有权、桥接方向和运行时协议，并保证稳定端点、生命周期和保存重开一致。

#### 3.3.4 业务流程

声明公开端点 → 在 Composition 选择 UI Instance → 选择 Blueprint Instance →
筛选兼容端点 → dry-run → 提交 ConnectionSpec → Preview 验证。

#### 3.3.5 异常/分支流程

| 场景 | 处理 |
| --- | --- |
| 类型不匹配 | 禁止连接，显示实际/期望类型 |
| 端点删除 | Binding 进入 Orphaned，保留重新映射入口 |
| 双向循环 | 默认拒绝，要求拆成 Event/Command 与 Observation/Property |
| Blueprint 不存在/未运行 | UI 保持默认状态并显示绑定诊断 |
| 事件风暴 | 合并连续值变化或限流，不阻塞 UI |

#### 3.3.6 数据字典

| 字段 | 类型 | 必填 | 说明 | 示例 |
| --- | --- | --- | --- | --- |
| port_id | UiPortId | 是 | 稳定公开端点 | ui_port_coefficient |
| port_kind | Enum | 是 | parameter/event/command/slot | event |
| value_type | SemanticType | 是 | 类型 | Float64 |
| display_name | String | 是 | 作者可见名称 | 系数变化 |
| source_node_id | UiNodeId | 是 | 内部来源节点 | ui_slider_a |
| connection_id | StableId | 是 | Composition 连接 | conn_a_change |
| target_port | PortRef | 是 | Blueprint 稳定端点 | cmd.set_a |

### 3.4 Preview、Learning Mode 与保存

#### 3.4.1 描述与用户故事

作者用真实 EUI 渲染验证 Definition 和 Instance；学生在 Learning Mode 中只看到课件 UI 和允许
操作，不受编辑器面板干扰。

#### 3.4.2 前置/后置条件

进入 Preview 前完成文档、资源、Host 与 Binding 校验；退出后丢弃临时交互状态。保存成功发布
UI AssetRevision，并由项目 Checkpoint 固定跨资源一致版本。

#### 3.4.3 界面及交互

Design/Preview 共用标签和空间记忆；Preview 提供重载、退出、状态切换和 Problems。课件 UI 可
使用游戏化的动效、光效和触感反馈，但必须服务于状态与因果表达，并支持 Reduce Motion。

#### 3.4.4 业务流程

Validate → Render Preview → 操作 UI → 观察绑定日志/结果 → 退出恢复设计状态 →
Checkpoint → 关闭重开验证。

#### 3.4.5 异常/分支流程

渲染或绑定失败时显示局部错误占位；只读项目仍可 Preview；Revision 冲突禁止覆盖；Web 存储失败
不显示保存成功；预览状态不得污染 Definition 默认值。

#### 3.4.6 数据字典

| 字段 | 类型 | 必填 | 说明 | 示例 |
| --- | --- | --- | --- | --- |
| preview_id | SessionId | 是 | 单次预览 | preview_01 |
| host_kind | Enum | 是 | 预览宿主 | courseware |
| runtime_state | TypedMap | 否 | 临时控件状态，不持久 | slider=2.0 |
| binding_status | Enum | 是 | connected/degraded/error | connected |
| document_revision | RevisionId | 是 | 预览固定版本 | rev_18 |

### 3.5 简单课件 UI

#### 3.5.1 描述与用户故事

UI Editor 必须能独立承担一个简单课件的界面组织，而不要求老师先建立复杂发布系统。

- 作为老师，我希望组合标题、说明、参数区、可视区、复位和探索提示，快速形成可演示课件。
- 作为学生，我希望进入后马上知道能操作什么、看到什么，以及如何恢复初始状态。

#### 3.5.2 前置/后置条件

至少存在一个 UI Definition 和一个可运行入口；可视结果可以由 Plot2D 或 Scene Host 提供。完成后
生成 Courseware UI 配置，引用稳定 Definition/Instance 和 Reset 基线，不复制底层资源。

#### 3.5.3 界面及交互

V1 允许单页课件；多页不是上线阻塞项。单页至少包含标题/学习目标、操作说明、参数控件、可视结果、
复位和一个探索问题。作者可切换 Design/Preview；学生 Preview 隐藏编辑器控件。若启用多页，仅提供
有序页面、上一页、下一页和跳转，不引入幻灯片时间轴。

#### 3.5.4 业务流程

从课件 UI 模板创建 → 替换说明和控件 → 放置 Plot2D/Scene Host →
连接公开行为 → Preview 操作与 Reset → Checkpoint → 学生 Learning Mode。

#### 3.5.5 异常/分支流程

缺少入口、Reset 基线、可视 Host 或必需绑定时禁止标记为“可演示”；模板升级不覆盖教师修改；
学生自由文本不写入遥测；退出 Preview 丢弃临时输入。

#### 3.5.6 数据字典

| 字段 | 类型 | 必填 | 说明 | 示例 |
| --- | --- | --- | --- | --- |
| courseware_ui_id | AssetId | 是 | 课件 UI 配置 | ui_lesson_quadratic |
| title | String | 是 | 课件标题 | 二次函数探索 |
| learning_objectives | String[] | 是 | 学习目标 | 理解 a/b/c 作用 |
| entry_definition | AssetId | 是 | 起始 UI Definition | ui_quadratic_shell |
| pages | AssetId[] | 否 | 可选有序页面 | [ui_page_1] |
| visual_host | ControlledRef | 是 | Plot2D 或 Scene Host | plot_quadratic |
| reset_revision | RevisionId | 是 | 学生复位基线 | rev_18 |
| exploration_prompts | String[] | 否 | 探索提示 | 改变 a 后观察什么 |

## 四、非功能需求（注意事项）

### 4.1 安全与合规

| 需求 | V1 要求 |
| --- | --- |
| 声明式安全 | Definition 只允许 EUI 组件和登记的自定义 Definition，不运行任意代码 |
| 项目权限 | 所有写入经过 ProjectSession、Revision 和权限校验 |
| 学生模式 | 默认只读；创作通过复制模板获得独立项目 |
| 资源导入 | 校验类型、大小、路径与解压预算 |
| 未成年人隐私 | 不采集 UI 文本、学生输入、图片内容或文件路径 |
| 无障碍 | 键盘可完成核心任务；状态不只依赖颜色；支持高 DPI 和 Reduce Motion |

### 4.2 统计需求（埋点）

| 事件名 | 目的 | 触发时机 | 属性与实施 |
| --- | --- | --- | --- |
| ui_editor_opened | 测量进入成功 | Definition 可编辑 | platform, source, node_count_bucket |
| ui_definition_created | 测量创作启动 | 创建成功 | template, definition_kind |
| ui_widget_added | 识别组件发现问题 | 控件提交成功 | widget_kind, source_builtin/custom |
| ui_definition_saved | 衡量闭环 | 保存成功/失败 | node_count_bucket, duration_bucket, error_code |
| ui_instance_created | 衡量复用 | Instance 创建成功 | host_kind, definition_kind |
| ui_override_changed | 观察实例定制 | Override 提交 | value_type；不传实际值 |
| ui_binding_created | 发现组合阻塞 | 成功/失败 | port_kind, target_kind, error_code |
| ui_preview_started | 测量预览转化 | 进入 Preview | host_kind, platform |
| ui_first_reuse_completed | 测量首次成功 | 同一定义创建第二个实例 | elapsed_bucket |
| ui_validation_failed | 稳定性分析 | 校验失败 | stable_error_code, stage |

事件不上报课件正文、学生输入、AssetId、项目名、路径、图片或 Blueprint 数据。

### 4.3 性能需求

以下为 **[待确认]** 建议基线：

| 指标 | 建议值 |
| --- | --- |
| 单 Definition 容量 | 1,000 节点；嵌套深度 64 |
| Canvas 输入反馈 | P95 < 50 ms，目标 60 FPS |
| 属性到预览更新 | P95 < 100 ms |
| 小型课件首次 Preview | P95 < 2 秒 |
| UI 资源保存 | P95 < 1 秒 |
| 100 个 Instance 兼容同步 | P95 < 200 ms |

### 4.4 数据设计

权威数据为 UI Definition、UiNode、UiPort、UiInstance、Override、Host Placement 与 Courseware UI
配置；运行 Widget、GPU Mesh、焦点和临时输入状态均为可重建投影，不进入项目 Revision。

### 4.5 系统集成

| 系统 | 产品侧职责 |
| --- | --- |
| EUI | Widget、Descriptor、Property、Action、child policy 与真实预览 |
| ui_editor | UI 文档、Definition/Instance、Contract、Override 与领域校验 |
| cell_project/db | Asset、Revision、依赖、项目事务、Undo/Redo、Checkpoint |
| CellEditor | UI Asset 路由、Workbench、Host 与跨编辑器导航 |
| scene_editor/render | Screen/World Host 投影；不复制 Definition |
| blueprint | 消费 UI 公开 Event/Property/Command；具体桥接由技术方案确认 |
| input | 后续为虚拟摇杆和连续输入提供语义 Action |
| semantics/permission | Agent Snapshot、Affordance、Action、Diff 与权限 |

## 五、附录

### 5.1 验收标准与测试要点

| ID | 验收条件 | 优先级 |
| --- | --- | --- |
| UI-A01 | 创建 ParameterCard Definition，由 Label、Slider、TextInput 和布局组件组成 | P0 |
| UI-A02 | 在两个 Host 中创建实例并设置不同标题/初始值覆盖 | P0 |
| UI-A03 | 修改 Definition 样式后两个实例同步，仍保留有效覆盖 | P0 |
| UI-A04 | Instance 模式不能删除内部控件，并提供“编辑 Definition” | P0 |
| UI-A05 | A 引用 B、B 引用 A 时保存被拒绝并显示完整循环路径 | P0 |
| UI-A06 | Slider 操作经待定桥接驱动 Blueprint，计算结果更新 Label/Plot2D | P0 |
| UI-A07 | 同一 UI 可作为课件页和 3D Scene Screen Overlay 预览 | P0 |
| UI-A08 | 老师完成单页简单课件 UI，学生可读说明、调参、观察并 Reset | P0 |
| UI-A09 | 保存、关闭、重开后结构、InstanceId、绑定和 Override 一致 | P0 |
| UI-A10 | Explorer 与 UI 修改进入同一 History，Undo/Redo 顺序正确 | P0 |
| UI-A11 | 未知控件、非法属性、资源缺失和 Revision 冲突均不产生部分 Revision | P0 |
| UI-A12 | 只读/Learning Mode 可运行交互但不能持久修改 Definition | P0 |
| UI-A13 | 固定性能 Fixture 达到最终确认阈值，并完成 Desktop 真实视觉验收 | P0 |

### 5.2 当前基线与目标

| 范围 | 当前基线 | V1 目标 |
| --- | --- | --- |
| 文档 | 稳定 NodeId、层级、属性、布局、绑定、XML/CSS | UI Definition、Public Contract、UiInstance 与 Override |
| 事务 | Create/Delete/Reparent/Reorder/Property/Binding 已接项目事务 | 所有 Designer/Instance/Contract 操作进入统一历史 |
| 编辑器 | Arena 主要验证事务，完整工作面未组合 | Palette/Hierarchy/Canvas/Inspector/Preview |
| Host | 无正式 Scene UI Host | Courseware 与 Screen Overlay |
| Blueprint | 无正式跨资源绑定 | 稳定端点和可诊断组合闭环 |

### 5.3 关联依据

- [CellEditor 总 PRD](cell-editor-prd-v0.1.0.md)
- [UI 设计系统](ui/design-system.md)
- [UI 交互规范](ui/interaction-guidelines.md)
- [UI Editor 当前模块](../../ui_editor/README.md)
- [UI Editor 视觉方向](../../design/products/cell-ui-editor/README.md)
- [轻量 Scene 文档系统](../architecture/scene-document-system.md)

### 5.4 待确认项

本 PRD 的 **[待确认]** 与 **[假设]** 已汇总到
[统一待确认项清单](cell-editor-prd-open-questions-v0.1.0.md)。
