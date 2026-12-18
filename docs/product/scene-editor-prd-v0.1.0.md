# Cell 3D Scene Editor 产品需求文档（PRD）

版本号：V0.1.0  
产品范围：V1.0  
文档状态：评审草案  
日期：2026-09-02

| 版本 | 时间 | 修订人 | 备注 |
| --- | --- | --- | --- |
| V0.1.0 | 2026-09-02 | 产品负责人 / Codex | 根据 Unity 参考方向、用户口述和现有 Scene/Prefab 文档系统整理 |

上位文档：[CellEditor 总 PRD](cell-editor-prd-v0.1.0.md)  
待确认项：[统一清单](cell-editor-prd-open-questions-v0.1.0.md)

标记含义：**[用户确认]** 为本轮明确要求；**[现状]** 为仓库当前基线；**[目标]** 为 V1
产品要求；**[假设]** 与 **[待确认]** 为评审默认建议。

## 一、概述（为什么做）

### 1.1 产品概述及目标

#### 1.1.1 背景介绍

内燃机内部运动、电动机的电磁作用、磁场方向等知识具有空间性、动态性或不可见性。静态图片和
视频不允许学生改变参数、切换视角或验证猜想；专业 3D 引擎又包含大量与教学无关的复杂能力，
老师难以快速制作和维护可交互课件。

**[用户确认]** Scene Editor 参考 Unity 的 Scene、Hierarchy、Prefab、Component 和 Gizmo 心智，
但必须保持轻量、通用和容易上手，优先满足教学可视化，而不是复制完整游戏引擎。

#### 1.1.2 产品概述

Cell 3D Scene Editor 是 CellEditor 中创建 Scene/Prefab、组织物件和组件、直接操作 Transform、
编辑简单路径、加载 UI 并由 Blueprint 驱动行为的领域编辑器。

老师在 Edit 模式中搭建课件，在 Play/Preview 中验证；学生在 Learning Mode 中漫游、操作 UI、
观察动态现象、暂停和复位。Scene 文档是权威数据，渲染、GPU、Gizmo、选中轮廓和运行状态都是
可重建投影。

#### 1.1.3 产品目标

除用户已确认的轻量 3D 编辑、漫游、Gizmo、路径和课件方向外，下表比例、时长、规模和帧率均为
**[假设]** 的 V1 建议值。

| 目标 | 指标 | V1 目标 |
| --- | --- | --- |
| 降低 3D 编辑门槛 | 创建物件、Gizmo 调整、保存重开 | 90% 老师在 10 分钟内完成 |
| 支持空间观察 | 学生完成轨道/第一人称观察任务 | 95% 成功 |
| 支持课件闭环 | UI→Blueprint→Scene 可见变化和 Reset | 三个 3D 案例通过 |
| 保证编辑可靠 | 层级、Transform、Prefab、路径保存重开一致 | 100% |
| 支持复用 | Prefab Definition 创建多个独立 Instance | 核心验收 100% |
| 保证流畅 | 教学中等场景直接操作 | 目标 Mac 60 FPS，最低 30 FPS |

#### 1.1.4 目标用户

| 角色 | 特征 | 核心诉求 |
| --- | --- | --- |
| 教师作者 | 有学科知识但不熟悉专业引擎 | 快速搭建、控制、预览、保存 |
| 学生体验者 | 通过观察和操作理解现象 | 自由视角、即时反馈、暂停和复位 |
| 学生创作者 | 在案例副本中改变对象与逻辑 | 简单 Gizmo、路径和 Blueprint |
| 资源作者 | 提供模型、材质、Prefab 与通用可视组件 | 稳定导入和复用 |

### 1.2 名词说明

| 名词 | 说明 |
| --- | --- |
| Scene | 可持久化场景定义，包含 Entity、层级和 Component |
| Entity/物件 | 场景中的稳定对象 |
| Component | Transform、Renderer、Camera、Light、Animator 等能力数据 |
| Prefab | 可复用物件 Definition；放入 Scene 后形成可追踪 Instance |
| Scene View | 老师的编辑视口 |
| Game/Learning View | 课件实际运行和学生体验视口 |
| Gizmo | 对位置、旋转、缩放进行直接操作的轴向控件 |
| Path | 由稳定控制点组成的三维路径曲线 |
| Visualization Primitive | 箭头、轨迹、曲线、场线、标注等通用教学表现 |
| UI Overlay | 加载在课件视口上的 UI Instance |
| Blueprint Behavior | 通过稳定 Contract 控制 Scene/Entity 的行为实例 |
| Play Session | 从 Scene Working Copy 创建的临时运行投影，默认不回写作者文档 |

### 1.3 角色及权限

| 角色 | 权限范围 | 数据范围 |
| --- | --- | --- |
| 教师作者 | Scene/Prefab/Path/组件/绑定编辑、Play、Checkpoint | 可写项目 |
| 学生体验者 | 漫游、操作 UI、暂停、复位；默认不可持久编辑 | 课件运行实例 |
| 学生创作者 | 编辑自己的项目副本 | 项目副本 |
| Agent | 观察和提交 Scene Semantic Action，不绕过事务 | 获授权资源/选择 |

### 1.4 文档阅读对象

| 对象 | 关注内容 |
| --- | --- |
| 产品/教学设计 | 教学现象、Learning Mode、案例与范围 |
| 3D/视觉设计 | 视口、Gizmo、选择、路径和表现语言 |
| 研发 | Scene 文档、投影、Prefab、Blueprint/UI 桥接 |
| 测试 | 输入、保存、运行恢复、性能和异常 |

## 二、产品描述（做什么）

### 2.1 产品需求描述

#### V1 范围

- Scene/Game 双视图模式；
- 轨道视角与第一人称自由漫游；
- 创建 Empty 和基础物件、拖入 Model/Prefab、Hierarchy/Viewport 选择；
- 重命名、重组、排序、复制、删除和项目级 Undo/Redo；
- Transform Inspector 与移动、旋转、缩放 Gizmo；
- Local/World、基础吸附、聚焦选择；
- Model/Material、Camera、Light、Animator、Prefab 和受控 Custom Component；
- 简单三维 Bézier Path 创建、控制点编辑和运动预览；
- 箭头、轨迹、曲线/场线和标注等教学可视 Primitive；
- 加载 Screen-space UI Overlay；
- Blueprint 在 Play 中响应事件并控制 Scene/Entity；
- Play、Pause、Stop、Reset；
- 内燃机、电动机、磁场三个最小示例课件；
- Checkpoint、保存重开、冲突和缺失资源处理。

#### V1 非目标

- 不完整复刻 Unity，也不兼容 Unity 工程或序列化格式；
- 不提供科学级电磁/机械仿真；案例默认是教学示意；
- 不提供完整物理、流体、地形、光照烘焙、粒子和高级资产管线；
- 不提供完整 Timeline、动画状态机或复杂曲线编辑器；
- 不提供嵌套 Prefab、Variant、Unpack 或复杂合并；
- **[待确认]** World-space UI、多选/框选和群组 Gizmo 默认后续；
- 不自动把 Play 中的运行时变化写回 Scene；
- 不提供多人实时协作、VR/AR 或任意第三方代码插件。

### 2.2 产品整体流程

#### 2.2.1 主流程

```mermaid
flowchart TD
    A[新建/打开 Scene] --> B[创建物件或拖入 Model/Prefab]
    B --> C[Hierarchy 组织]
    C --> D[Viewport 选择与 Gizmo 放置]
    D --> E[Inspector 编辑 Transform/Component]
    E --> F[创建 Path/教学可视 Primitive]
    F --> G[加载 UI Overlay]
    G --> H[连接 Blueprint Behavior]
    H --> I[Play 预览]
    I --> J{符合教学目标?}
    J -->|否| D
    J -->|是| K[创建 Checkpoint]
    K --> L[学生进入 Learning View]
    L --> M[漫游、操作、观察、暂停或复位]
```

#### 2.2.2 状态转换

```mermaid
stateDiagram-v2
    [*] --> NoProject
    NoProject --> Loading : 打开项目
    Loading --> EditClean : 成功
    Loading --> Error : 失败
    EditClean --> EditDirty : 编辑
    EditDirty --> Saving : Checkpoint
    Saving --> EditClean : 成功
    Saving --> Conflict : Revision/外部变化
    Conflict --> EditDirty : 保留本地并解决
    Conflict --> EditClean : Reload
    EditClean --> PlayingClean : Play
    EditDirty --> PlayingDirty : 以 Dirty Working Copy Play
    PlayingClean --> PausedClean : Pause
    PausedClean --> PlayingClean : Resume/Reset
    PlayingClean --> PlayingClean : Reset
    PlayingClean --> EditClean : Stop
    PausedClean --> EditClean : Stop
    PlayingDirty --> PausedDirty : Pause
    PausedDirty --> PlayingDirty : Resume/Reset
    PlayingDirty --> PlayingDirty : Reset
    PlayingDirty --> EditDirty : Stop
    PausedDirty --> EditDirty : Stop
```

#### 2.2.3 数据流

```mermaid
flowchart LR
    Doc[Scene Working Copy] --> Projection[Scene Projection]
    Projection --> Render[Render / GPU]
    Input[Pointer/Keyboard] --> Tools[Selection/Gizmo/Path Tools]
    Tools --> Action[Scene Semantic Action]
    Action --> Doc
    UI[UI 操作] --> Bridge[待定组合/桥接方案]
    Bridge --> BP[Blueprint Runtime]
    BP --> Bridge
    Bridge --> Play[受控 Scene 操作]
    Play --> Bridge
    Bridge --> UIState[UI 可视更新]
```

### 2.3 全局说明

| 场景 | V1 规则 |
| --- | --- |
| 主工具 | Navigate/Select/Translate/Rotate/Scale/PathEdit 同时只激活一个 |
| 指针捕获 | 拖动开始后由当前工具持续持有，直到释放、Esc 或 Cancel |
| 连续操作 | Gizmo/Path 连续拖动合并为一个项目历史项 |
| Play | 运行时变化只进入 Play Session；Stop 恢复作者状态 |
| 坐标 | Transform 使用米制、Y-up；Quaternion 必须规范化 |
| 错误 | 局部占位和稳定诊断，不因资源缺失破坏 Scene 文档 |
| 视觉 | 选择/Gizmo/运行状态不只靠颜色，Reduce Motion 有等价反馈 |

### 2.4 产品版本规划

| 版本 | 范围 | 状态 |
| --- | --- | --- |
| V1.0 | 视口、漫游、Hierarchy、Gizmo、基础组件、Path、UI/BP、三个案例 | 规划中 |
| V1.1 | World UI、多选、更多可视 Primitive、资产与动画增强 | 候选 |
| V2.0 | 高级 Prefab、Timeline、物理/仿真插件和发布 | 远期 |

### 2.5 产品框架

```mermaid
flowchart TB
    SceneEditor[Scene Editor]
    SceneEditor --> Explorer[Project Assets]
    SceneEditor --> Hierarchy
    SceneEditor --> SceneView[Scene View]
    SceneEditor --> GameView[Game/Learning View]
    SceneEditor --> Inspector
    SceneEditor --> Console[Console/Problems/History]
    Hierarchy --> SceneDoc[Scene/Prefab Document]
    Inspector --> SceneDoc
    SceneView --> Projection[Render Projection]
    SceneDoc --> Projection
    UI[UI Overlay] --> GameView
    Blueprint[Blueprint Behavior] --> GameView
```

### 2.6 功能清单

| 模块 | 功能 | 优先级 | 版本 |
| --- | --- | --- | --- |
| Scene/Hierarchy | Entity 创建、组织、选择、复制、删除 | P0 | V1 |
| Viewport | Orbit、First Person、Focus、Scene/Game | P0 | V1 |
| Gizmo | Translate/Rotate/Scale、Local/World、Snap | P0 | V1 |
| Components | Transform、Renderer、Camera、Light、Animator | P0 | V1 |
| Prefab | Definition/Instance、来源和基础 Override | P0 | V1 |
| Path | Bézier 路径、控制点、方向与运动预览 | P0 | V1 |
| Teaching Visuals | 箭头、轨迹、曲线/场线、标注 | P0 | V1 |
| UI/Blueprint | Overlay、Event、Command、Observation | P0 | V1 |
| Learning | Play/Pause/Stop/Reset、学生视图 | P0 | V1 |

## 三、功能需求（怎么做）

### 3.1 Scene、Entity 与 Hierarchy

#### 3.1.1 描述与用户故事

老师创建并组织场景物件，把教学对象拆成可理解、可复用的层级结构。

- 作为老师，我希望从基础物件、模型和 Prefab 快速搭建场景。
- 作为学生，我希望选中画面对象时知道它在知识结构中的位置。

#### 3.1.2 前置/后置条件

Scene 可写且资源可读取；创建后产生稳定 SceneEntityId、Transform 和项目事务。Hierarchy 与
Viewport 使用同一选择，重命名和重组不改变 Entity 身份。

#### 3.1.3 界面及交互

- 创建 Empty、Cube、Sphere、Cylinder、Plane、Camera、Light；
- 从 Project 拖入 Model/Prefab；
- Hierarchy 与 Viewport 双向同步选择；
- 重命名、拖动重组、同级排序、复制、删除；
- Active 控制是否进入运行投影；
- 删除父节点显示子树和跨资源引用影响；
- 同名 Entity 允许存在，身份由稳定 ID 区分。

#### 3.1.4 业务流程

选择创建来源 → 生成 Entity/Component → Hierarchy 选择 →
Reparent/Reorder/SetActive 等 Scene Action → ProjectDiff 更新投影。

#### 3.1.5 异常/分支流程

层级循环拒绝；缺失 Model/Material 保留 Entity 并用占位渲染；删除被 Blueprint/UI 引用的目标先
显示影响；只读项目不允许结构修改；失败操作不产生部分 Revision。

#### 3.1.6 数据字典

| 字段 | 类型 | 必填 | 说明 | 示例 |
| --- | --- | --- | --- | --- |
| scene_id | AssetId | 是 | Scene 资源 | scene_engine |
| entity_id | SceneEntityId | 是 | 稳定物件身份 | ent_piston |
| name | String | 是 | 显示名 | 活塞 |
| parent | SceneEntityId? | 否 | 父物件 | ent_engine |
| children | SceneEntityId[] | 是 | 有序子物件 | [ent_rod] |
| active | Boolean | 是 | 是否激活 | true |
| component_ids | SceneComponentId[] | 是 | 组件集合 | [transform,renderer] |

### 3.2 Viewport 导航

#### 3.2.1 描述与用户故事

老师和学生从不同角度自由观察模型，并能快速回到目标物件或默认教学视角。

#### 3.2.2 交互要求

| 模式 | 默认操作 |
| --- | --- |
| Orbit | Alt+左键旋转；中键平移；滚轮缩放；F 聚焦；Home 显示全部 |
| First Person | 右键观察；WASD 移动；Q/E 升降；Shift 加速；滚轮调速度 |
| Learning | 模板可锁定一种模式、限制速度或提供预设 Camera |

第一人称 V1 不默认启用碰撞或重力。弹窗、视口失焦或模式切换必须立即释放鼠标捕获。

#### 3.2.3 前置/后置、流程与异常

Projection 和 Camera 有效时进入导航；输入经平台语义 Action 更新编辑器 Camera，不进入 Scene
历史。相机进入模型内部时允许继续移动，并提供 F/Reset Camera；GPU/Surface 丢失时暂停视口并
提供重试，不影响 Working Copy。

#### 3.2.4 数据字典

| 字段 | 类型 | 必填 | 说明 | 示例 |
| --- | --- | --- | --- | --- |
| navigation_mode | Enum | 是 | orbit/first_person | orbit |
| camera_transform | Runtime Transform | 是 | 编辑器相机 | - |
| focus_entity | SceneEntityId? | 否 | 当前聚焦对象 | ent_motor |
| move_speed | Float | 是 | 第一人称速度 | 3.0 |
| view_preset | String? | 否 | 模板预设视角 | cross_section |

### 3.3 选择、Transform 与 Gizmo

#### 3.3.1 描述与用户故事

用户通过选择和轴向手柄直接调整位置、旋转与缩放，同时获得可撤销、可数值校正的结果。

#### 3.3.2 界面及交互

- 单击 Entity 选择，空白取消；Hierarchy 同步；
- W/E/R 切换移动、旋转、缩放；
- X/Y/Z 使用主题可识别轴色，并附形状/文字等非颜色反馈；
- Local/World 切换；
- Inspector 数值与 Gizmo 实时同步；
- **[假设]** 位移 0.1 m、旋转 15°、缩放 0.1 的默认 Snap；
- Pointer Down 到 Up 合并一个 Undo；Esc/Cancel 回滚；
- Scale 不得为 0，数值必须有限，Quaternion 必须规范化。

#### 3.3.3 业务流程

选择 Entity → 激活 Tool → 命中 Gizmo Handle → 捕获指针 →
更新预览 Transform → Pointer Up 最终校验 → 提交一个 Transform Action。

#### 3.3.4 异常/分支流程

目标在拖动中删除或 Revision 变化则回滚；非法数值拒绝；点击被 UI Overlay 消费时不穿透选择；
低帧率下仍必须保留最终输入位置和撤销起点。

#### 3.3.5 数据字典

| 字段 | 类型 | 必填 | 说明 | 示例 |
| --- | --- | --- | --- | --- |
| translation | Vec3 | 是 | 米制位置 | [0,1,0] |
| rotation | Quaternion | 是 | 规范化旋转 | [0,0,0,1] |
| scale | Vec3 | 是 | 非零缩放 | [1,1,1] |
| gizmo_tool | Enum | 是 | translate/rotate/scale | translate |
| coordinate_space | Enum | 是 | local/world | world |
| snapping | Object | 是 | Snap 开关和步长 | move=0.1 |

### 3.4 Path 与教学可视 Primitive

#### 3.4.1 描述与用户故事

用简单路径、方向箭头和轨迹表达运动过程、场线与不可见关系，而不为每个课程硬编码功能。

- 作为老师，我希望画出活塞/曲柄运动路径或磁场线。
- 作为学生，我希望看到方向、起终点和参数改变后的轨迹。

#### 3.4.2 V1 要求

- 开放/闭合三维 Bézier 链；
- 控制点新增、选择、移动、删除；
- Auto/Free 切线；
- 曲线、控制点、方向箭头、起终点显示；
- 一个 Entity 沿 Path 的运动预览；
- 速度、循环和朝向跟随由 Blueprint 或 Preview 参数控制；
- 通用 DirectionArrow、MotionTrail、FieldLine/VectorGlyph 和 Label/Highlight Primitive；
- 少于两个有效点时不播放，并显示诊断。

#### 3.4.3 V1 固定教学 Primitive

| Primitive | 最小能力 | 主要案例 |
| --- | --- | --- |
| PathLine | 开放/闭合曲线、方向和样式 | 机械轨迹、磁场线 |
| DirectionArrow | 位置、方向、长度、标签 | 电流、磁场、运动方向 |
| MotionTrail | 有界时长/点数、颜色和清除 | 活塞、转子、参数轨迹 |
| VectorGlyphGrid | 采样位置、方向、强度分级 | 磁场分布 |
| Label/Callout | 锚定 Entity/世界位置、文字和高亮 | 部件名称、阶段说明 |
| PhaseHighlight | 指定 Entity 集合与阶段状态 | 内燃机四冲程、电动机换向 |

这些是通用可视表达，不把学科公式硬编码进 Scene Editor。

#### 3.4.4 三个 3D 案例最低内容

| 案例 | 必须可观察 | 必须可操作 |
| --- | --- | --- |
| 内燃机 | 进气、压缩、做功、排气四阶段；活塞与曲轴联动；当前阶段/流向高亮 | Play/Pause、阶段步进、速度、剖面视角、Reset |
| 电动机 | 定子/转子关系、电流方向、磁极/作用方向、转子运动 | 电流方向切换、速度、视角、Pause、Reset |
| 磁场 | 场线或 VectorGlyph 的方向和疏密、磁极与空间关系 | 反转磁极、调节显示密度/距离、漫游、Reset |

V1 只承诺教学示意；每个案例必须在 Manifest 中声明精度等级和简化假设。

#### 3.4.5 业务流程

添加 Path Component → 增加控制点 → Gizmo/Edit Point → 选择切线模式 →
Preview Sampling → Blueprint Start/StopPath → 保存。

#### 3.4.6 异常/分支流程

非有限点、重复 ID、无效切线或采样失败拒绝本次事务；Path 缺失只停止相关运动；长路径采用增量
采样和 LOD；科学案例必须标明示意或经过验证的计算来源。

#### 3.4.7 数据字典

| 字段 | 类型 | 必填 | 说明 | 示例 |
| --- | --- | --- | --- | --- |
| path_id | PathId | 是 | 稳定路径 | path_piston |
| closed | Boolean | 是 | 开放/闭合 | false |
| points | PathPoint[] | 是 | 至少 2 点 | 4 points |
| point_id | PathPointId | 是 | 稳定控制点 | pp_01 |
| position | Vec3 | 是 | 控制点位置 | [0,0,1] |
| in/out_tangent | Vec3? | 否 | Bézier 切线 | [0.2,0,0] |
| tangent_mode | Enum | 是 | auto/free | auto |
| visual_kind | Enum | 否 | line/arrow/field/trail | field |

### 3.5 Component、Prefab 与资源

#### 3.5.1 描述与用户故事

通过轻量 Component 和 Prefab Definition/Instance 复用教学物件。

#### 3.5.2 界面及交互

Inspector Header 显示名称、Active 和 Prefab 来源；分组编辑 Transform、Renderer、Material、
Animator、Camera、Light 和 Custom Component；Add Component 只列当前宿主支持项。Transform
必有且不可删除。Prefab Instance 显示来源和 Override，V1 不提供 Unpack/Variant。

#### 3.5.3 流程、异常与数据

拖入 Prefab → 创建 Instance → Inspector 修改允许 Override → Definition 更新 →
兼容同步或显示 Conflict。资源缺失时保留 AssetId、使用占位并给修复入口。

| 字段 | 类型 | 必填 | 说明 | 示例 |
| --- | --- | --- | --- | --- |
| prefab_asset | AssetId | 否 | Prefab Definition | prefab_piston |
| prefab_instance | InstanceId | 否 | Scene Instance | inst_piston_1 |
| local_key | StableId | 否 | Prefab 内对象身份 | rod |
| overrides | TypedMap | 否 | 显式覆盖 | material=red |
| renderer_asset | AssetId? | 否 | Model/Mesh | model_engine |
| material_assets | AssetId[] | 否 | 材质引用 | [mat_steel] |

### 3.6 UI Overlay、Blueprint 与 Learning Mode

#### 3.6.1 描述与用户故事

老师把 UI 参数面板叠加到 Scene，并用 Blueprint 控制 Entity；学生在低干扰界面中观察和复位。

#### 3.6.2 产品要求

- Scene/lesson Composition 通过 UI Definition 创建一个持久 UI Instance Slot，并将其挂载为
  Screen-space Overlay；
- Scene View 可隐藏 Overlay，Game/Learning View 默认显示；
- UI 操作能够触发 Blueprint 行为，但具体事件/命令方向由技术方案决定；
- Blueprint 候选能力通过稳定 SceneEntityId 和公开 Contract 执行 SetTransform、SetActive、
  SetComponentProperty、Start/StopPath、PlayAnimation、ResetScene；
- 最小事件：OnStart、OnUiAction、OnPathComplete、OnReset；
- 删除目标显示 Broken Binding；
- Blueprint 失败只停止相关行为，不破坏 Scene 文档；
- Reset 在 Play Session 内重建运行时 Transform、UI 临时值和 Path 状态，并保持 Playing/Paused
  工作流；Stop 退出 Play 并返回进入前的 EditClean 或 EditDirty；
- 学生模式可按模板限制导航模式、速度、可操作参数和编辑权限。

**[待确认]** Scene–Blueprint 的持有和桥接机制由技术方案决定；产品只锁定上述可见行为、稳定
引用、诊断、生命周期和保存一致性。文中的 Event/Command 箭头是用户行为流示意，不代表资源
所有权或最终传输协议。

#### 3.6.3 业务流程

从 Definition 创建 UI/Blueprint Instance Slot → 加载 Overlay → UI 操作 →
待定桥接调用 Blueprint → 受控 Scene 变化 → UI 可视更新 →
Reset 重建 Play Session 或 Stop 返回进入前编辑状态。

#### 3.6.4 异常/分支流程

UI 控件缺失显示占位；目标 Entity 缺失显示 Broken Binding；Blueprint 编译/运行错误保留 Scene；
Play 中作者编辑默认拒绝；学生持久保存默认拒绝；GPU 恢复不丢 Working Copy。

#### 3.6.5 数据字典

| 字段 | 类型 | 必填 | 说明 | 示例 |
| --- | --- | --- | --- | --- |
| ui_instance_slot_id | InstanceSlotId | 否 | 持久 UI 实例槽 | slot_motor_controls |
| ui_definition_ref | AssetRef | 否 | UI Definition 与版本策略 | ui_motor_controls@current |
| ui_revision_policy | Enum | 否 | follow_current/fixed | follow_current |
| ui_initial_values | TypedMap | 否 | UI 实例初始值 | speed=1 |
| ui_overrides | TypedMap | 否 | UI 公开参数覆盖 | title="电动机" |
| blueprint_instance_slot_id | InstanceSlotId | 否 | 持久行为实例槽 | slot_motor_behavior |
| blueprint_definition_ref | AssetRef | 否 | Blueprint Definition 与版本策略 | bp_motor@current |
| blueprint_revision_policy | Enum | 否 | follow_current/fixed | follow_current |
| blueprint_initial_values | TypedMap | 否 | 行为实例初始值 | current_direction=1 |
| blueprint_overrides | TypedMap | 否 | 允许的实例覆盖 | max_speed=2 |
| target_entity | SceneEntityId? | 否 | Scene/Entity 级目标 | ent_rotor |
| courseware_title | String | 是 | 课件标题 | 电动机探索 |
| learning_objectives | String[] | 是 | 学习目标 | 理解换向作用 |
| start_camera | CameraRef | 是 | 默认教学视角 | cam_overview |
| reset_revision | RevisionId | 是 | Reset 基线 | rev_48 |
| pre_play_edit_state | Enum | 是 | Stop 返回的 clean/dirty 状态 | dirty |

## 四、非功能需求（注意事项）

### 4.1 安全与合规

| 需求 | V1 要求 |
| --- | --- |
| 项目写入 | 全部经 ProjectSession 权限、Revision 和事务 |
| 资源引用 | 使用 AssetId，不信任路径或显示名 |
| 导入 | 校验格式、大小、解压预算和资源数量 |
| 自定义组件 | 仅内置或宿主预注册，不动态执行任意下载代码 |
| Blueprint | 只能调用允许的 Scene Semantic Action |
| 学生模式 | 默认只读；Reset 不覆盖老师源项目 |
| 教学准确性 | 课件标明“教学示意”或经学科审核的精度等级 |
| 隐私 | 遥测不含 Entity 名、课件正文、学生身份或原生路径 |

### 4.2 统计需求（埋点）

| 事件名 | 目的 | 触发时机 | 建议参数 |
| --- | --- | --- | --- |
| scene_editor_open | 进入成功 | Scene View 可用 | platform, size_bucket, result |
| scene_load_result | 加载性能/错误 | Projection 完成 | duration_bucket, entity_count_bucket, error_code |
| viewport_navigation_used | 观察漫游使用 | 一次导航结束 | mode, duration_bucket |
| scene_entity_created | 资源使用 | 创建成功 | source, entity_kind |
| scene_entity_selected | 选择体验 | 选择变化 | source=viewport/hierarchy |
| scene_gizmo_completed | 操作体验 | Gizmo 提交 | tool, space, snapping, result |
| scene_path_edited | 路径能力 | Path 事务完成 | operation, point_count_bucket, result |
| scene_ui_overlay_loaded | UI 集成 | 加载完成 | widget_count_bucket, result |
| scene_blueprint_attached | 行为集成 | 绑定完成 | scope, result |
| scene_play_state_changed | 运行闭环 | Play/Pause/Stop/Reset | from, to, error_code |
| lesson_3d_completed | 学生完成案例 | 模板目标完成 | template_kind, elapsed_bucket, reset_count |
| scene_error | 稳定性 | 发生错误 | stable_error_code, stage, recoverable |

不采集 Scene/Entity 名、模型内容、UI 文本、Blueprint 值或学生身份。

### 4.3 性能需求

以下为 **[待确认]** 建议基线：

| 指标 | 建议值 |
| --- | --- |
| 参考设备 | Mac 笔记本、1920×1080；具体机型待定 |
| 常规编辑 | 目标 60 FPS，P95 不低于 30 FPS |
| 固定场景 | 1,000 Entity 可打开、选择、保存和重开 |
| 点击选择 | P95 < 100 ms |
| Gizmo 可见反馈 | P95 < 50 ms |
| 1,000 Entity 加载 | P95 < 3 秒 |
| Scene 保存 | P95 < 2 秒，不含首次大资产导入 |
| 稳定运行 | 30 分钟 Play 无持续内存增长或资源泄漏 |

超预算时优先降低阴影、辅助线和预览质量，不丢弃权威数据。

### 4.4 数据设计

权威对象为 SceneDocument、SceneEntity、SceneComponent、Transform、PrefabSource、Path、
UI/Blueprint Instance Slot 引用、显式 Override 和 CoursewareManifest。PlaySession、Runtime
Instance State、运行时 Transform、GPU Handle、空间索引、选中和 Gizmo 都不进入持久 Scene 文档。

### 4.5 系统集成

| 系统 | 产品职责 |
| --- | --- |
| cell_3d | Scene/Prefab 权威文档、稳定 ID、组件和纯校验 |
| scene_editor | Scene/Prefab 项目 Adapter、语义发现和编辑 Action |
| cell_project/db | Revision、Diff、History、Checkpoint、资源依赖 |
| render | SceneDocument 投影、相机、拾取、轮廓、Gizmo、曲线绘制 |
| EUI/ui_editor | Game/Learning Overlay、UI Event 与缺失控件诊断 |
| blueprint/editor | Scene Target、Event、Command、Observation 和 Play 生命周期 |
| math | Bézier/向量等通用算法 |
| animation | 时间推进和缓动；V1 不依赖完整序列编辑器 |
| CellEditor | 真实 Scene/Game View、Hierarchy、Inspector 和统一 Workbench |

## 五、附录

### 5.1 验收标准与测试要点

| ID | 验收条件 | 优先级 |
| --- | --- | --- |
| SC-A01 | 创建 Scene 和基础物件/Model/Prefab，Hierarchy 与 Viewport 同步选择 | P0 |
| SC-A02 | Translate/Rotate/Scale Gizmo 与 Inspector 一致，Esc 回滚，一次拖动一个 Undo | P0 |
| SC-A03 | 保存重开后 ID、层级、Transform、Component、Prefab 和 Asset 引用一致 | P0 |
| SC-A04 | Orbit 和 First Person 均可用，失焦后不继续移动或锁指针 | P0 |
| SC-A05 | 创建四控制点 Path，编辑/预览/Undo/重开正确 | P0 |
| SC-A06 | Screen-space UI Instance Slot 可加载并处理预注册自定义控件 | P0 |
| SC-A06b | UI/Blueprint Definition 更新、删除和恢复产生同步、Broken Slot 和修复入口，保存重开稳定 | P0 |
| SC-A07 | UI 操作通过待定桥接触发 Blueprint，使指定 Entity 发生可见变化 | P0 |
| SC-A08 | Reset 保持 Play 并重建运行基线；Stop 返回进入前 Clean/Dirty；运行帧不进入项目历史 | P0 |
| SC-A09 | Blueprint/资源/Entity 缺失和运行错误均有稳定诊断，Scene 不损坏 | P0 |
| SC-A10 | 学生模式不可持久修改，可漫游、操作、暂停和复位 | P0 |
| SC-A11 | 内燃机四阶段、电动机方向/转子、磁场方向/反转/密度满足 3.4.4 最低内容并完成交互复位 | P0 |
| SC-A12 | 1,000 Entity Fixture 满足最终性能阈值 | P0 |
| SC-A13 | 外部变化、Revision 冲突、GPU 恢复和保存失败都有明确恢复路径 | P0 |

### 5.2 当前基线与 V1 目标

| 范围 | 当前基线 | V1 目标 |
| --- | --- | --- |
| 文档 | 已有 Scene/Prefab、稳定 Entity/Component ID、Transform 与 Adapter | Path/UI/Behavior/课件扩展 |
| Viewport | render 有相机控制器，未形成完整 Scene Editor | Scene/Game、Orbit/FPS、拾取和 Gizmo |
| Prefab | 已有 Definition/Instance 基础 | Inspector 来源、Override 和同步体验 |
| Path | 有数学采样基础，无权威 Path 编辑 | 持久 Path 和控制点工具 |
| UI/BP | 无正式 Scene 桥接 | UI→Blueprint→Scene 闭环 |
| 案例 | 无统一 Scene 课件 | 内燃机、电动机、磁场 |

### 5.3 关联依据

- [CellEditor 总 PRD](cell-editor-prd-v0.1.0.md)
- [Scene Editor 当前模块](../../editor/scene/README.md)
- [轻量 Scene、Prefab 与 3D 资源文档系统](../architecture/scene-document-system.md)
- [Scene Editor 视觉方向](../../design/products/cell-editor-family/README.md)
- [UI Editor PRD](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/product/ui-editor-prd-v0.1.0.md)
- [Blueprint Editor PRD](blueprint-editor-prd-v0.1.0.md)

### 5.4 待确认项

本 PRD 的 **[待确认]** 与 **[假设]** 已汇总到
[统一待确认项清单](cell-editor-prd-open-questions-v0.1.0.md)。
