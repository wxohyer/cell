# CellEditor 产品需求文档（PRD）

版本号：V0.1.0  
产品范围：V1.0  
文档状态：评审草案  
日期：2026-09-02

| 版本 | 时间 | 修订人 | 备注 |
| --- | --- | --- | --- |
| V0.1.0 | 2026-09-02 | 产品负责人 / Codex | 根据产品口述、既有愿景、现有实现与历史设计整理首版评审稿 |

关联文档：

- [Cell UI Editor PRD](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/product/ui-editor-prd-v0.1.0.md)
- [Cell Blueprint Editor PRD](blueprint-editor-prd-v0.1.0.md)
- [Cell 3D Scene Editor PRD](scene-editor-prd-v0.1.0.md)
- [PRD 待确认项清单](cell-editor-prd-open-questions-v0.1.0.md)

本文使用以下标记区分证据边界：

- **[用户确认]**：本轮已明确提出或接受的产品要求；
- **[现状]**：仓库文档或源码已经描述的能力，不等于本轮重新完成运行验收；
- **[目标]**：V1 需要达到、但不代表当前已经实现的能力；
- **[假设]**：为使 PRD 可评审而采用的默认建议；
- **[待确认]**：需要产品或技术评审拍板的事项。

## 一、概述（为什么做）

### 1.1 产品概述及目标

#### 1.1.1 背景介绍

传统课堂经常以讲授、阅读和记忆为主，学生难以亲手改变模型、观察结果并把规律内化为自己的
知识。已有可视化或教学软件往往只覆盖单一学科场景，或者具备较强表达能力但学习成本较高，
教师和学生仍需要在编程、界面、二维/三维表现与调试工具之间切换。

**[用户确认]** CellEditor 的首要用户是学生和老师。产品希望把学习过程变成可参与、可体验、
可操作的探索：用户能够搭建模型、改变参数、立即看到图形或场景反馈、观察程序执行，再总结规律。

**[高风险假设]** “现有工具针对性不足、表达能力弱或上手困难”的判断来自产品观察，尚未由正式
用户访谈、可用性测试或对照数据验证。V1 开发可以继续，但该假设必须在首轮教师与学生测试中验证。

#### 1.1.2 产品概述

CellEditor 是面向教育场景的通用图形化编程与互动课件创作系统。它在一个统一项目工作台中提供：

1. 用 Blueprint 表达模型、状态、规则和行为；
2. 用 UI Editor 组合可复用交互控件；
3. 用 Scene Editor 组织二维/三维可视内容；
4. 通过稳定契约把三者组合为可运行、可观察、可调试的课件。

产品不是缩小版游戏引擎，而是一门具有语义层、契约层和可验证工具链的视觉化编程语言及其教育
创作环境。它从设计之初允许人类和 AI Agent 读取同一语义、提交同一类型化操作并获得验证反馈。

#### 1.1.3 产品目标

**产品验证目标**

用户已经确认“初中生首次接触后 30 分钟内做出感兴趣案例并愿意继续探索”是成功方向；下表中的
完成率、评分比例、教师时长和性能数值均为 **[假设]** 的可测试默认值，需通过试点校准。

| 目标 | 指标 | V1 目标值 | 达成时间 |
| --- | --- | --- | --- |
| 验证课件创作闭环 | 可独立保存、重开并演示的参考课件 | 5 个候选案例，最终交付 4 或 5 个待确认 | V1 验收 |
| 降低首次上手门槛 | 初次接触工具的初中生完成首个兴趣案例 | 80% 在 30 分钟内完成，无外部培训 | V1 可用性测试 |
| 尽快获得可见反馈 | 从进入案例到首次成功改变可视结果 | 中位数不超过 5 分钟 | V1 可用性测试 |
| 激发持续探索 | 完成案例后“愿意继续尝试”评分 | 70% 用户给出 4/5 或 5/5 | V1 可用性测试 |
| 支持教师创作 | 教师基于模板完成二次函数互动课件 | **[假设]** 120 分钟内完成 | V1 教师测试 |
| 保证项目可靠性 | 核心验收流程中的静默覆盖或数据丢失 | 0 次 | V1 验收 |
| 建立 Agent 基础 | 三个编辑器的核心修改可被语义描述、验证、Diff 和 Undo | P0 操作 schema 与验证测试覆盖率 100%；端到端流程不阻塞 V1 | V1 验收 |

**用户目标**

| 目标用户 | 用户目标 | 衡量方式 |
| --- | --- | --- |
| 学生 | 不先学习复杂工具，也能通过动手修改看到知识规律 | 30 分钟任务完成率、首次反馈时间 |
| 学生 | 能看到 Blueprint 当前执行路径、变量和错误原因 | 调试任务完成率 |
| 老师 | 通过组合模板、UI、Blueprint 和 Scene 制作可复用课件 | 教师创作时长、模板复用率 |
| 老师 | 能从一个课件复制并改造出同类新案例 | Definition 复用率、重复制作时间 |
| Agent | 能读取稳定语义、提出合法变更并获得确定性反馈 | dry-run 通过率、Diff 可审阅率 |

#### 1.1.4 目标用户

| 角色 | 特征 | 核心诉求 | V1 优先级 |
| --- | --- | --- | --- |
| 初中及以上学生 | 缺少专业编程与 3D 工具经验，偏好即时反馈 | 快速上手、敢于试错、看见执行过程 | P0 |
| 教师 / 课件作者 | 理解学科内容，但不一定熟悉传统游戏引擎 | 快速建模、复用组件、稳定演示 | P0 |
| 高年级学生 / 创作者 | 愿意深入修改逻辑与视觉效果 | 更强表达力、调试与组合能力 | P1 |
| AI Agent | 通过语义与契约操作项目的受控参与者 | 可发现、可验证、可撤销的操作接口 | V1 框架 P0；体验 P1 |

### 1.2 名词说明

| 名词 | 说明 |
| --- | --- |
| CellEditor | 统一项目工作台及三个领域编辑器的正式产品入口 |
| 课件项目 | 包含 Blueprint、UI、Scene 和其它资源的可编辑 `.cell` 项目 |
| Blueprint | Cell 的可视化编程定义，用节点、Pin 和连线表达数据流与控制流 |
| Definition | 具有稳定身份和版本的可复用权威定义；内部结构、状态与行为由 UI、Blueprint、Scene 各领域定义 |
| Instance | 由 Definition 创建的运行或场景实例，拥有独立状态与允许的属性覆盖 |
| Contract | Definition 对外公开的类型化能力包络；可包含 Parameter、Property、Observation、Command、Event、Function、Query 或 Content Slot，具体集合由领域定义 |
| Composition | 在不暴露内部实现的情况下创建实例并连接稳定端点的组合关系 |
| UI Definition | 由 EUI 基础组件或其它 UI Definition 组合而成的可复用自定义控件 |
| Scene | 组织实体、组件、Transform、Prefab 实例与可视资源的场景定义 |
| Prefab | 可复用场景对象定义；放入 Scene 后形成可追踪实例 |
| Learning Mode | 面向学生的运行与探索界面，弱化专业面板，保留参数、运行和必要解释 |
| Project Checkpoint | 用户显式保存的一组一致项目版本 |
| Semantic Action | 带目标、参数、前置条件和 Revision 的类型化操作请求 |
| Agent ChangeSet | Agent 提出的结构化变更集，必须经过验证和用户应用后才进入项目历史 |

### 1.3 角色及权限

V1 采用本地优先、单用户项目，不要求账号系统。下表中的角色首先表现为工作模式和能力范围，
而不是云端身份角色。

| 角色 | 权限范围 | 数据范围 |
| --- | --- | --- |
| 学生探索者 | 运行、暂停、调参、查看执行、在教师允许范围内修改和另存副本 | 当前课件项目 |
| 教师作者 | 创建、编辑、组合、调试、保存、导入和管理全部项目资源 | 本地或浏览器项目 |
| 只读演示者 | 运行和交互，不允许改动权威项目 | 发布或锁定的课件副本 |
| AI Agent | 观察获授权语义、dry-run、提交提案；不能绕过验证、权限和确认 | 显式授予的项目/资源/选择范围 |

### 1.4 文档阅读对象

| 对象 | 关注内容 |
| --- | --- |
| 产品与教学设计 | 用户目标、案例、范围、指标、待确认项 |
| UI/UX 与视觉设计 | 工作模式、交互反馈、动效和无障碍 |
| 研发与架构 | Definition/Instance、契约、项目事务和系统集成 |
| 测试 | 异常流程、跨编辑器闭环、数据可靠性和验收标准 |
| 内容作者 | 模板、示例课件和复用边界 |

## 二、产品描述（做什么）

### 2.1 产品需求描述

#### V1 范围

- 一个统一 CellEditor 工作台、一个 Project Explorer、一个项目级 Undo/Redo 历史；
- **[历史偏好，待确认]** macOS 本地版优先，Web 随后验证，同时保持 Windows 可支持；
- Blueprint、UI、Scene 三个编辑器均达到制作简单课件所需的最小闭环；
- UI/Blueprint/Scene Definition 与 Instance 的创建、复用、稳定引用和属性覆盖；
- 课件的编辑、验证、运行、暂停、调试、保存 Checkpoint、关闭和重开；
- 二次函数、抛物线、内燃机、电动机、磁场构成 5 个候选案例，最终交付 4–5 个；
- 具有游戏感、动感和知识反馈意义的 Cell 视觉语言；
- 核心编辑行为接入语义 Action、验证、Diff 和 Undo，为 Agent 提供完整框架；
- 隐私保护的产品埋点和可用性测量。

#### V1 非目标

- 不完整复刻 Unreal Engine、Unity 或专业 DCC 工具；
- 不追求大型游戏所需的完整物理、动画、地形、光照烘焙和资产管线；
- 不在 V1 提供多人实时协作、插件市场或云端账号体系；
- **[待确认]** V1 默认只要求编辑器内运行和项目分享，不要求导出独立应用；
- Agent 端到端模型服务和自动生成体验不作为 V1 上线阻塞项，但框架代码必须完整；
- 不为每个学科案例硬编码专用编辑器，案例能力应由可复用组件和 Contract 组合得到。

### 2.2 产品整体流程

#### 2.2.1 主流程

```mermaid
flowchart TD
    A[启动 CellEditor] --> B{新建或打开项目}
    B --> C[选择模板或空项目]
    C --> D[创建/复用 Blueprint Definition]
    D --> E[创建/复用 UI Definition]
    E --> F[创建/复用 Scene/Prefab]
    F --> G[通过 Composition 连接公开契约]
    G --> H[验证类型、引用与平台能力]
    H -->|失败| I[定位到资源/节点/属性并修复]
    I --> G
    H -->|通过| J[运行或进入 Learning Mode]
    J --> K[操作参数并观察 UI/Scene/执行路径]
    K --> L{需要调整?}
    L -->|是| D
    L -->|否| M[创建 Project Checkpoint]
    M --> N[关闭并重新打开验证]
```

#### 2.2.2 二次函数首个课件子流程

```mermaid
flowchart LR
    T[教师选择二次函数模板] --> M[QuadraticModel Blueprint<br/>保存 a、b、c]
    M --> U[QuadraticControls UI<br/>滑块与数值输入]
    M --> P[Plot2D 可视投影<br/>曲线、顶点、对称轴]
    U -->|用户改变参数| C[待定组合/桥接方案]
    C --> M
    M -->|计算结果| C
    C --> U
    C --> P
    P --> R[运行/调试/保存]
```

**[待确认]** `Plot2D` 在 V1 中默认建议作为可复用原生可视组件或 Scene 投影，而不是新增第四个
编辑器。该选择不改变 Blueprint 作为参数和规则真相来源的产品要求。

#### 2.2.3 数据流图

```mermaid
flowchart TD
    Human[学生 / 教师] --> Workbench[CellEditor Workbench]
    Agent[AI Agent] --> Semantic[语义快照与 Affordance]
    Semantic --> Validate[验证 / dry-run]
    Workbench --> Actions[Semantic Actions]
    Validate --> Actions
    Actions --> Session[ProjectSession / 项目事务]
    Session --> Store[(Project / Revision / Checkpoint)]
    Session --> Editors[Blueprint / UI / Scene 工作副本]
    Editors --> Compose[Definition / Instance / Composition]
    Compose --> Runtime[运行、预览与调试]
    Runtime --> Workbench
    Runtime --> Metrics[匿名流程与错误事件]
```

#### 2.2.4 项目状态转换

```mermaid
stateDiagram-v2
    [*] --> 未打开
    未打开 --> 加载中 : 新建/打开
    加载中 --> 可编辑 : 加载成功
    加载中 --> 错误 : 加载失败
    可编辑 --> 校验中 : 运行/预览
    校验中 --> 可编辑 : 校验失败
    校验中 --> 运行中 : 校验通过
    运行中 --> 已暂停 : 暂停/断点
    已暂停 --> 运行中 : 继续/单步
    运行中 --> 运行失败 : 运行错误
    运行失败 --> 可编辑 : 停止并定位
    运行中 --> 可编辑 : 停止
    可编辑 --> 保存中 : 创建 Checkpoint
    保存中 --> 可编辑 : 保存成功
    保存中 --> 冲突 : 外部变化/陈旧 Revision
    冲突 --> 只读 : 无法安全合并
    冲突 --> 可编辑 : Reload/保留本地后解决
```

### 2.3 全局说明

#### 2.3.1 全局异常处理

| 异常场景 | 处理方式 | 用户反馈 |
| --- | --- | --- |
| 项目加载失败 | 保留启动页，显示稳定错误码、诊断与重试 | “项目无法打开，可重试或复制诊断信息” |
| 资源缺失或损坏 | 在 Explorer 和引用位置显示错误，不伪造空内容 | “资源缺失或版本不可读取” |
| 类型/契约不兼容 | 提交前阻止连接并说明期望与实际类型 | 在端点附近显示原因和修复建议 |
| 权限或只读 | 禁用写操作，同时提供可查看路径 | “当前项目为只读” |
| 外部修改/陈旧版本 | 禁止静默覆盖，提供 Compare、Reload、Keep Local | 冲突横幅和受影响资源列表 |
| 运行错误 | 暂停运行，定位 Blueprint 节点或资源端点 | 错误节点、调用栈、变量与日志 |
| GPU/渲染能力不足 | 使用兼容路径或降级预览，不影响项目数据 | 明确说明降级能力 |
| Agent 提案非法 | 保留提案但禁止应用，返回逐项验证结果 | “提案未应用：N 项需要修复” |
| 埋点不可用 | 静默排队或丢弃，不阻塞编辑和运行 | 仅诊断设置页可见 |

#### 2.3.2 全局资源与列表规则

| 规则项 | 说明 |
| --- | --- |
| Explorer | 单一项目只显示一个权威资源树 |
| 打开 | 单击 Preview，双击或 Enter 固定 Tab |
| 搜索 | V1 支持资源名和类型过滤；全内容搜索可后续补充 |
| 创建 | 先选资源类型，再生成合法默认名并进入重命名 |
| 删除 | 事务化、可 Undo；文件夹和多选必须二次确认 |
| 引用 | 资源移动或重命名不破坏稳定引用 |
| 空状态 | 解释下一步并提供“新建/从模板开始”，不生成虚假数据 |
| 大项目 | 元数据优先、子树延迟加载、只渲染可见项 |

#### 2.3.3 全局交互

| 场景 | 交互要求 |
| --- | --- |
| 保存 | 工作副本持续安全持久化；用户显式创建 Checkpoint |
| 关闭脏项目 | 提供创建 Checkpoint、放弃未建版本的更改、取消 |
| 长任务 | 显示真实阶段、可取消时提供取消，禁止重复提交 |
| Undo/Redo | Explorer、Blueprint、UI、Scene 共用项目级时间线 |
| 模式切换 | 编辑、学习、调试共享同一文档和空间记忆 |
| 动效 | 用于表达吸附、排斥、执行、因果和状态变化，不只装饰 |
| 减少动态 | 遵循 Reduce Motion，使用轮廓、图标和文字提供等价反馈 |
| 键盘/触控 | 关键任务有键盘路径；macOS 优先触控板平移和捏合缩放 |

#### 2.3.4 Cell 视觉语言

- 空间组织借鉴专业编辑器，但不复制 VS Code、UE 或 Unity 的皮肤；
- 引入游戏界面的层次、能量感、即时反馈和更大胆的状态动效，让学生愿意探索；
- 可以借鉴短剧/动态内容中清楚、快速、具有节奏的转场和强调方式，但不得影响长期编辑可读性；
- 动效必须表达语义：连接吸附/排斥、参数因果、执行方向、成功、错误和知识重点；
- 同一语义在 Blueprint、UI、Scene 中使用一致的颜色、形状、速度和音效策略；
- 所有强动效提供 Reduce Motion，并保证错误、选择和执行状态不只依赖颜色。

### 2.4 产品版本规划

| 版本 | 范围 | 计划时间 | 状态 |
| --- | --- | --- | --- |
| V1.0 | 三编辑器最小闭环、4–5 个候选案例、保存恢复、Agent 语义框架 | **[待确认]** | 规划中 |
| V1.1 | 独立进阶抛物线 Stretch、高质量模板/资源库、可用性修正、更多教育可视组件 | V1 后 | 规划中 |
| V1.5 | Agent 提案工作台与至少一条真实模型链路、案例辅助生成 | V1.1 后 | 候选 |
| V2.0 | 独立发布、远程项目、多人协作与生态能力 | 后续评审 | 远期 |

### 2.5 产品框架

```mermaid
flowchart TB
    Shell[统一 CellEditor Workbench]
    Shell --> Project[项目 / Explorer / History / Checkpoint]
    Shell --> BP[Blueprint Editor]
    Shell --> UI[UI Editor]
    Shell --> Scene[Scene Editor]
    BP --> Contract[Cell Contract 与 Composition]
    UI --> Contract
    Scene --> Contract
    Contract --> Runtime[统一运行、预览、调试]
    Runtime --> Learn[Learning Mode]
    Semantic[语义层 / Affordance / Action / Diff] --> BP
    Semantic --> UI
    Semantic --> Scene
    Agent[AI Agent 适配器] --> Semantic
```

### 2.6 功能清单

| 模块 | 功能 | 优先级 | 版本 | 说明 |
| --- | --- | --- | --- | --- |
| 项目 | 新建、打开、工作副本、Checkpoint、重开与冲突 | P0 | V1 | Desktop/Web 使用各自平台项目语义 |
| Workbench | 单一 Explorer、标签、布局、命令、状态和项目级 Undo | P0 | V1 | 三编辑器共享系统层，不共享业务页面布局 |
| Blueprint | 图编辑、强类型连接、运行、单步、变量和复用 | P0 | V1 | 详见子 PRD |
| UI | 基础组件、自定义控件 Definition/Instance、预览与绑定 | P0 | V1 | 详见子 PRD |
| Scene | 层级、视口、Gizmo、Prefab、路径和 Blueprint 控制 | P0 | V1 | 详见子 PRD |
| Composition | 稳定端点、实例槽、事件/命令/观察/属性连接 | P0 | V1 | 具体所有权由技术方案确认 |
| 运行 | 编辑器内 Preview、Play/Pause/Step/Stop、错误定位 | P0 | V1 | 学习模式复用同一运行实例 |
| 内容 | 二次函数、内燃机、电动机、磁场为发布 P0；独立抛物线案例为 Stretch | P0/P1 | V1 | 最终交付 4 或 5 个待确认 |
| 学习 | 低干扰探索界面、参数操作、现象说明、继续尝试反馈 | P0 | V1 | 不用外部培训即可上手 |
| Agent | 语义观察、dry-run、ChangeSet、验证、应用与 Undo | P0/P1 | V1 | 框架 P0，真实模型链路 P1 |
| 埋点 | 首次成功、案例完成、运行失败、复用、兴趣反馈 | P0 | V1 | 默认不采集项目内容 |
| 发布 | 独立应用/课件包导出 | P2 | V2 | V1 是否需要项目分享待确认 |

## 三、功能需求（怎么做）

### 3.1 课件项目生命周期

#### 3.1.1 描述与用户故事

让教师或学生从模板/空项目开始，安全地创建、编辑、运行、保存并重开课件。

- 作为老师，我希望从学科模板创建课件，以便快速进入内容设计。
- 作为学生，我希望复制一个案例后自由修改，以免破坏老师提供的原始版本。
- 作为作者，我希望项目在异常退出后仍能恢复最近已提交操作。

#### 3.1.2 前置条件与后置条件

| 类型 | 条件 |
| --- | --- |
| 前置 | 平台项目服务可用；模板资源可读取 |
| 前置 | 写操作拥有当前项目写租约或本地写权限 |
| 后置 | 创建稳定 ProjectId、默认目录和首个项目 Revision |
| 后置 | 成功保存时产生带说明的 Project Checkpoint |

#### 3.1.3 界面及交互

| 元素 | 类型 | 必填 | 默认值 | 校验规则 | 操作反馈 |
| --- | --- | --- | --- | --- | --- |
| 项目名称 | 文本输入 | 是 | Untitled | 1–80 字符；平台非法字符与同名冲突前置校验 | 就地显示原因 |
| 起始方式 | 模板/空项目选择 | 是 | 推荐模板 | 模板必须与当前版本兼容 | 显示案例目标与预计时长 |
| 保存 Checkpoint | 命令 | 否 | 手动触发 | 同时只允许一个保存任务 | 显示进度、成功版本或错误 |
| 关闭项目 | 命令 | 否 | - | 脏状态必须确认 | 保存/放弃/取消 |

#### 3.1.4 业务流程

新建/打开 → 校验项目与版本 → 建立工作副本 → 编辑事务持续记录 → 显式 Checkpoint →
关闭 → 重开并恢复 Explorer、资源与布局状态。

#### 3.1.5 异常/分支流程

| 场景 | 处理方式 |
| --- | --- |
| 同名项目 | 保留输入，建议可用名称，不自动覆盖 |
| 保存中重复触发 | 禁用命令并显示当前任务 |
| 外部变化 | 进入 Conflict，不静默覆盖 |
| 模板版本过旧 | 先复制备份，再迁移或只读打开 |
| Web 存储空间不足 | 保留工作副本并给出诊断，不显示虚假保存成功 |

#### 3.1.6 数据字典

| 字段名 | 类型 | 必填 | 说明 | 示例值 |
| --- | --- | --- | --- | --- |
| project_id | ProjectId | 是 | 稳定项目身份 | prj_quadratic_01 |
| display_name | String(80) | 是 | 作者可见名称 | 二次函数探索 |
| template_id | AssetId? | 否 | 来源模板 | tpl_math_quadratic |
| working_revision | RevisionId | 是 | 当前工作副本基线 | rev_104 |
| checkpoint_id | CheckpointId? | 否 | 最近显式保存版本 | cp_12 |
| dirty | Boolean | 是 | 是否存在未建 Checkpoint 的事务 | true |

### 3.2 统一 Workbench 与资源管理

#### 3.2.1 描述与用户故事

在不复制项目树和历史的前提下，让用户在 Blueprint、UI、Scene 与学习/调试视图之间连续工作。

- 作为作者，我希望点击资源就进入正确编辑器，同时保留其它资源的上下文。
- 作为学生，我希望撤销一次跨 UI、Blueprint 或 Scene 的操作，结果与操作顺序一致。

#### 3.2.2 前置/后置条件

| 类型 | 条件 |
| --- | --- |
| 前置 | 项目已打开，资源拥有稳定 AssetId 和可打开类型 |
| 后置 | 资源进入 Preview 或固定 Tab；当前编辑器与 Inspector 同步 |
| 后置 | 所有修改由同一 ProjectSession 事务发布 |

#### 3.2.3 界面及交互

| 区域 | V1 行为 |
| --- | --- |
| Primary Side Bar | Project Explorer、资源搜索、节点/控件/资产库 |
| Editor Area | 多资源标签、当前领域工作面、编辑/学习/调试模式 |
| Secondary Side Bar | 选择驱动 Inspector、变量或属性 |
| Bottom Panel | Output、Problems、Debug Console、History |
| Status Bar | 项目状态、运行状态、诊断、缩放、平台能力 |

#### 3.2.4 业务流程

Explorer 选择资源 → EditorRegistry 路由 → 打开 Preview → 双击固定 → 编辑产生 Semantic Action →
ProjectSession 提交 → ProjectDiff 更新 Explorer、编辑器和 History。

#### 3.2.5 异常/分支流程

不支持的资源进入通用 Inspector；已删除的 Preview Tab 显示恢复/关闭；跨编辑器切换不得重开项目
或重置 Undo；无有效上下文的命令必须禁用并解释原因。

#### 3.2.6 数据字典

| 字段名 | 类型 | 必填 | 说明 | 示例值 |
| --- | --- | --- | --- | --- |
| asset_id | AssetId | 是 | 打开资源身份 | asset_plot_ui |
| asset_kind | Enum | 是 | Blueprint/UI/Scene/Prefab/Asset | UI |
| tab_mode | Enum | 是 | Preview/Pinned | Pinned |
| editor_id | String | 是 | 路由后的编辑器 | cell.ui |
| selection_ref | SemanticRef? | 否 | 当前稳定选择 | ui-node:slider-a |
| history_cursor | Integer | 是 | 项目级历史位置 | 42 |

### 3.3 Definition、Instance 与跨编辑器组合

#### 3.3.1 描述与用户故事

每个 Blueprint、UI 自定义控件和 Prefab 都是可复用定义，通过实例和公开 Contract 组合为课件。
小单元可以递归组合成复杂系统，但任何资源都不能直接读取另一个资源的私有节点或状态。

**技术方案边界：** 本 PRD 只锁定“UI 操作能够触发逻辑、逻辑结果能够更新 UI/Scene、连接可发现、
可验证、可导航、可保存、可诊断和可撤销”。文中 Event、Command、Observation、Property 与
ConnectionSpec 是候选语义，不代表已经决定由哪个资源持有引用、桥接方向或运行时传输协议。

- 作为老师，我希望同一个参数控制面板复用在不同课件中。
- 作为作者，我希望一个 Blueprint 调用另一个 Blueprint，而不复制其内部节点。
- 作为学生，我希望连接错误在运行前被发现并给出直观解释。

#### 3.3.2 前置/后置条件

| 类型 | 条件 |
| --- | --- |
| 前置 | Definition 已声明稳定公开端点和兼容版本 |
| 前置 | 实例目标与连接端点在当前项目中可解析 |
| 后置 | Composition 保存 Definition 引用、实例槽、连接和覆盖 |
| 后置 | 重命名、移动、保存与重开后连接仍有效 |

#### 3.3.3 界面及交互

| 元素 | 行为 |
| --- | --- |
| Contract 面板 | 显示公开 Property、Observation、Command、Event、类型与说明 |
| Instance Inspector | 显示来源 Definition、版本、允许覆盖项与重置 |
| Binding 编辑器 | 从公开端点选择，不允许绑定内部节点序号或显示名称 |
| 诊断 | 显示缺失端点、类型冲突、循环依赖和版本不兼容 |

#### 3.3.4 业务流程

```mermaid
flowchart LR
    D[选择 Definition] --> I[创建 Instance Slot]
    I --> S[选择来源公开端点]
    S --> T[选择目标公开端点]
    T --> V{类型/方向/能力校验}
    V -->|失败| X[解释原因并保持未提交]
    V -->|通过| C[提交 ConnectionSpec]
    C --> P[预览/运行验证]
```

#### 3.3.5 异常/分支流程

| 场景 | 处理方式 |
| --- | --- |
| Definition 删除 | 实例进入 Missing Definition，保留引用和修复入口 |
| 公开端点改名 | 稳定 ID 不变；显示名更新不破坏连接 |
| 端点被移除 | 标记 Orphaned Binding，禁止运行并支持重新映射 |
| 组合循环 | dry-run 阻止提交并展示依赖路径 |
| 绑定循环 | 候选方案应在 dry-run 中识别并阻止无明确收敛规则的循环；最终规则由技术方案确认 |

#### 3.3.6 数据字典

| 字段名 | 类型 | 必填 | 说明 | 示例值 |
| --- | --- | --- | --- | --- |
| definition_id | AssetId | 是 | 定义资源 | bp_quadratic_model |
| instance_id | InstanceId | 是 | 运行/组合实例 | inst_model_01 |
| slot_id | StableId | 是 | Composition 中的实例槽 | slot_model |
| source_port | PortId | 是 | 来源公开端点 | obs.coefficients |
| target_port | PortId | 是 | 目标公开端点 | ui.coefficients |
| connection_kind | Candidate Enum | 是 | 候选连接语义；最终由技术方案确认 | ObservationToProperty |
| overrides | Map | 否 | 实例允许的属性覆盖 | theme=midnight |

### 3.4 运行、学习与调试

#### 3.4.1 描述与用户故事

同一课件可以在编辑模式、Learning Mode 和调试状态间切换，不复制业务状态或打开另一份项目。

- 作为学生，我希望改变参数后立即看到图形变化并理解原因。
- 作为老师，我希望暂停并单步讲解某个节点或场景行为。
- 作为作者，我希望停止运行后恢复到运行前的编辑状态。

#### 3.4.2 前置/后置条件

运行前必须完成资源、Contract、类型和平台能力校验；停止后默认丢弃运行时临时状态，只有显式
“应用运行时更改”才可形成项目事务，且该能力不进入 V1 默认路径。

#### 3.4.3 界面及交互

| 模式 | 主要内容 | 默认可用操作 |
| --- | --- | --- |
| Edit | 三编辑器完整作者界面 | 创建、编辑、连接、保存 |
| Learning | 课件主体、参数和必要提示 | 操作、复位、查看解释、进入调试 |
| Running | 运行画面与状态 | 暂停、停止、重启 |
| Paused/Debug | 当前节点/对象、调用栈、变量和日志 | 继续、单步、查看来源 |

#### 3.4.4 业务流程

校验入口和依赖 → 创建固定 Revision 的运行实例 → 学生/教师交互 → 产生运行 Trace →
暂停/单步或继续 → 完成/停止 → 恢复运行前作者状态。

#### 3.4.5 异常/分支流程

运行错误必须保留现场并定位；无限循环或长任务支持停止；运行时缺失能力需在启动前诊断；学生
点击“复位”恢复案例初始参数而不删除自己的项目副本。

#### 3.4.6 数据字典

| 字段名 | 类型 | 必填 | 说明 | 示例值 |
| --- | --- | --- | --- | --- |
| run_id | RunId | 是 | 单次运行身份 | run_20260902_01 |
| mode | Enum | 是 | Edit/Learning/Running/Paused/Failed | Paused |
| entrypoint | AssetId | 是 | 课件入口 Definition | bp_lesson_root |
| active_node | NodeId? | 否 | 当前执行节点 | node_update_curve |
| call_stack | Frame[] | 否 | 调用栈摘要 | 3 frames |
| reset_snapshot | RevisionId | 是 | 运行前可恢复版本 | rev_104 |

### 3.5 模板与高质量课件

#### 3.5.1 描述与用户故事

V1 以真实课件证明编辑器能力，并让用户从可修改模板开始，而不是面对空白工具。

- 作为学生，我希望从一个能立即运行的案例开始，再逐步修改。
- 作为老师，我希望复用学科模板，而不是重复搭建相同基础结构。

#### 3.5.2 V1 案例

| 案例 | 学习目标 | 主要能力 | 状态 |
| --- | --- | --- | --- |
| 二次函数一般式/顶点式 | 参数与图形性质的对应关系 | UI 参数、Blueprint 模型、2D Plot、轨迹 | P0 |
| 抛物线探索 | 焦点、准线或运动轨迹 | 2D 可视化、路径、变量观察 | P1 Stretch |
| 内燃机运行 | 四冲程与部件配合 | 3D Scene、Prefab、时间/状态机 | P0 |
| 电动机运行 | 电磁作用与转动关系 | 3D Scene、Blueprint、矢量/动画 | P0 |
| 磁场可视化 | 不可见场的方向与分布 | 3D 曲线/箭头、Blueprint 参数与 Scene | P0 候选 |

#### 3.5.3 二次函数首个验收脚本

二次函数案例同时提供一般式 `y = ax² + bx + c` 与顶点式 `y = a(x - h)² + k`：

1. UI 提供 a/b/c 与 a/h/k 的滑块和数值输入，并支持切换表达式；
2. Blueprint 以同一个模型实例保存规范化参数并计算顶点、对称轴、开口方向和采样点；
3. Plot2D 实时显示曲线、坐标轴、顶点、对称轴和关键性质；
4. 改变 a 时直观展示开口方向与宽窄变化；
5. 改变 b 时保留顶点/曲线运动轨迹，供学生观察后总结规律，不在产品中提前硬编码结论；
6. 改变 c 时展示整体竖直平移；
7. 顶点式直接展示 a、h、k 对开口和顶点平移的影响；
8. 调试模式允许逐步查看参数进入计算、生成采样点并刷新投影的过程；
9. “复位”恢复模板参数，“挑战”要求学生改变一个参数并写下观察结论。

#### 3.5.4 界面、流程与边界

模板卡片说明学习目标、预计时长、可修改对象和预览；创建后生成用户自己的项目身份，不在原模板
上直接修改。案例内置“复位”“观察提示”“尝试挑战”和总结问题。模板依赖缺失时禁止创建半成品；
模板升级不得覆盖用户修改；案例专用表现必须抽象为可复用组件，不得硬编码进 CellEditor 核心。

#### 3.5.5 数据字典

| 字段名 | 类型 | 必填 | 说明 | 示例值 |
| --- | --- | --- | --- | --- |
| template_id | AssetId | 是 | 模板稳定身份 | tpl_quadratic |
| subject | String | 是 | 学科 | 数学 |
| learning_objectives | String[] | 是 | 学习目标 | 理解 a/b/c 作用 |
| estimated_minutes | Integer | 是 | 预计完成时长 | 30 |
| challenge_steps | Step[] | 否 | 探索挑战 | 改变 a 并总结 |
| required_capabilities | Capability[] | 是 | 所需平台能力 | Plot2D |

### 3.6 Agent-ready 语义框架

#### 3.6.1 描述与用户故事

V1 不以完整 AI 体验为上线阻塞项，但必须让三个编辑器的核心对象和操作具备机器可读语义、
确定性验证、可审阅 Diff、权限与 Undo。

- 作为老师，我希望未来可以让 Agent 帮我搭建课件，但应用前能看懂改了什么。
- 作为系统，我希望 Agent 和人类使用同一操作契约，以便验证结果一致。

#### 3.6.2 V1 框架门槛

1. 可读取项目、资源、选择和公开 Contract 的结构化快照；
2. 可查询当前状态下允许的 Affordance；
3. 核心 Create/Set/Connect/Delete/Move 操作具有类型化参数；
4. dry-run 返回预期 Diff、诊断、权限和 Revision 冲突；
5. 应用后进入同一项目历史并可 Undo；
6. 返回稳定结果码与最新 Revision。

**P0 门槛**是 schema、权限、验证、Diff、Undo 与 Trace 的代码和测试完整。**P1 增强**是用离线
脚本或 Stub Agent 跑通“观察 → 提案 → dry-run → 应用 → Undo”；该端到端链路和生产大模型服务
均不阻塞 V1。

#### 3.6.3 业务流程、异常与数据

Agent 获取授权快照 → 查询可操作项 → 形成提案 → dry-run → 用户审阅 → 应用 →
ProjectDiff/Trace → Undo 或继续。Agent 不得直接点击坐标作为首选操作，不得读取未授权内容，
不得绕过类型或权限校验；删除、批量覆盖和外部副作用进入高风险确认路径。

| 字段名 | 类型 | 必填 | 说明 | 示例值 |
| --- | --- | --- | --- | --- |
| action_id | ActionId | 是 | 操作身份 | act_001 |
| actor | Enum | 是 | Human/Agent/System | Agent |
| target | SemanticRef | 是 | 稳定目标 | bp-node:42 |
| expected_revision | RevisionId | 是 | 并发前置条件 | rev_104 |
| parameters | TypedMap | 是 | 类型化参数 | position=(20,40) |
| risk | Enum | 是 | ReadOnly/Reversible/Project/External/High | Reversible |
| validation | Diagnostic[] | 是 | dry-run 结果 | [] |
| diff | SemanticDiff | 否 | 预期或实际变更 | add 2 nodes |

## 四、非功能需求（注意事项）

### 4.1 安全与合规需求

| 需求 | V1 要求 |
| --- | --- |
| 未成年人隐私 | 默认不要求真实姓名、学校、手机号或账号 |
| 项目内容 | 埋点不得上传项目名、节点文本、变量值、课件正文或资源文件 |
| 诊断上传 | 明确展示范围并由用户、监护人或学校策略授权 |
| AI 数据 | Agent 默认关闭；发送前展示上下文范围，敏感内容可排除 |
| 权限 | 所有编辑与 Agent 操作通过统一权限和 Revision 校验 |
| 审计 | Agent、删除、批量覆盖和外部副作用记录操作结果 |
| 本地安全 | Desktop 与 Web 存储后端不暴露给领域编辑逻辑 |
| 合规 | **[待确认]** 正式面向学校发布前完成未成年人、隐私与遥测合规评审 |

### 4.2 统计需求（埋点）

埋点用于验证“30 分钟上手、获得反馈并愿意继续探索”，不得变成课件内容采集。

| 事件名 | 目的 | 触发时机 | 关键属性 | 实施与隐私 |
| --- | --- | --- | --- | --- |
| app_workspace_ready | 测量启动体验 | 首个可交互工作区出现 | platform, duration_bucket, result | 本地计时，时长分桶 |
| onboarding_started | 计算首次任务漏斗 | 首次选择案例 | template_kind, entry_mode | 匿名安装/会话 ID |
| project_created | 发现创建阻塞 | 项目创建成功/失败 | platform, from_template, error_code | 不传项目名或路径 |
| first_visible_change | 测量首次反馈时间 | 首次 UI/Scene 可视结果变化 | editor_kind, elapsed_bucket | 不传参数值 |
| resource_created | 观察三编辑器使用 | 创建资源成功 | asset_kind, source | 不传资源名 |
| definition_instantiated | 测量复用 | 创建 Definition 实例 | definition_kind, instance_count_bucket | 仅类型与计数 |
| binding_created | 发现组合难点 | 连接验证成功/失败 | source_kind, target_kind, connection_kind, error_code | 不传端点名 |
| run_started | 计算运行转化 | 用户启动课件 | template_kind, validation_result | 不传内容 |
| run_finished | 衡量闭环 | 正常停止/完成/失败 | duration_bucket, result, error_code | 不传运行数据 |
| debug_action_used | 评估可观察性 | pause/step/watch/stack 操作 | action, editor_kind | 不传变量值 |
| checkpoint_created | 衡量可靠闭环 | 保存成功/失败 | asset_count_bucket, duration_bucket, error_code | 不传内容 |
| project_reopened | 验证重开 | 同一匿名项目重开 | reopen_result, recovery_used | ProjectId 本地哈希 |
| lesson_completed | 计算 30 分钟成功率 | 完成案例目标 | template_kind, elapsed_bucket, hints_used | 模板定义完成标准 |
| continue_intent_submitted | 衡量探索意愿 | 课后 1–5 分反馈 | score, template_kind | 可跳过，不采集自由文本 |
| agent_change_proposed | 验证 Agent 框架 | 提案/dry-run/应用/Undo | stage, action_count_bucket, result | 不传对话和 Diff 内容 |
| error_occurred | 稳定性分析 | 稳定错误码产生 | area, error_code, recoverable | 不上传错误文案 |

实施要求：默认本地队列；网络不可用不阻塞产品；启用前说明用途、字段和关闭方法；事件 schema
版本化；学校部署可由策略完全禁用遥测。

### 4.3 性能与体验需求

以下数值是 **[待确认]** 的 V1 建议基线，需要在目标 Mac 机型和 Web 浏览器上建立实测基准。

| 指标 | 建议要求 |
| --- | --- |
| Desktop 首个可交互工作区 | 热启动 P95 < 3 秒 |
| Web 首个可交互工作区 | 宽带环境 P95 < 10 秒，并显示真实启动阶段 |
| 指针/键盘即时反馈 | P95 < 50 ms |
| UI/Blueprint 画布交互 | 目标 Mac 上稳定 60 FPS |
| Scene 视口 | 教学中等场景（1,000 Entity）目标 60 FPS，降级不低于 30 FPS |
| Blueprint 简单课件编译 | P95 < 500 ms |
| 属性修改到可视反馈 | P95 < 100 ms，不含明确长任务 |
| 中等项目 Checkpoint | P95 < 2 秒，期间保持 UI 响应 |
| 恢复 | 已成功提交的项目事务不得因崩溃静默丢失 |
| 无障碍 | 不只依赖颜色；支持键盘、焦点、Reduce Motion 和高 DPI |

### 4.4 数据设计

CellEditor 不新增独立 SQL 业务数据库；权威数据进入现有项目、资源、Revision、Checkpoint 和
ProjectSession 模型。

| 对象 | 稳定身份 | 生命周期 | 说明 |
| --- | --- | --- | --- |
| CoursewareProject | ProjectId | 项目 | 课件项目及入口 |
| AssetDefinition | AssetId + RevisionId | 资源版本 | Blueprint/UI/Scene/Prefab 定义 |
| InstanceSlot | StableId | Composition | Definition 的实例位置与初始属性 |
| ConnectionSpec | StableId | Composition | 稳定公开端点之间的连接 |
| WorkingCopy | Session + Revision | 编辑会话 | 当前未建 Checkpoint 的项目状态 |
| ProjectCheckpoint | CheckpointId | 持久 | 一组一致资源版本 |
| LearningTemplate | AssetId | 内容库 | 案例、目标、步骤和依赖 |
| TelemetryEvent | EventId | 短期队列 | 无课件内容的匿名产品事件 |

### 4.5 系统集成

| 系统/模块 | 方向 | 契约 | 产品要求 |
| --- | --- | --- | --- |
| ProjectSession / db / storage | 编辑器调用 | Action、Revision、Diff、Checkpoint | 三编辑器不得绕过项目事务 |
| EUI / UI Editor | 双向 | UI 文档、事件、属性、预览 | UI 定义与实例可复用 |
| Blueprint Runtime | 编辑器→运行时 | 编译图、Run、Trace、Debugger | 执行可观察、可暂停和定位 |
| Scene Editor / Render | 文档→投影 | Scene Working Copy、Entity/Component 引用 | GPU 状态可重建 |
| Contract / Composition | 三编辑器共享 | Event、Command、Observation、Property | 稳定 ID、类型化、可验证 |
| Console | 运行时→UI | Output、Problems、Variables、Commands | 不成为第二套业务状态 |
| Agent Adapter | Agent↔Semantic System | Snapshot、Affordance、Action、Diff | 默认关闭、受权限约束 |
| Telemetry Sink | 产品→本地/远程 | 版本化匿名事件 | 可关闭，不上传项目内容 |

## 五、附录

### 5.1 验收标准与测试要点

| 功能 | 验收条件 | 优先级 |
| --- | --- | --- |
| 首次上手 | 初次接触工具的初中生无需外部培训，30 分钟内完成指定兴趣案例 | P0 |
| 二次函数闭环 | 调整 a/b/c 后曲线、顶点、对称轴和性质实时更新，保存重开一致 | P0 |
| Definition/Instance | 自定义 UI、Blueprint 和 Prefab 均可创建两个独立实例并保留各自覆盖 | P0 |
| 跨编辑器组合 | UI 操作驱动 Blueprint，Blueprint 结果更新 UI/Scene，错误连接不能提交 | P0 |
| Blueprint 调试 | 可运行、暂停、单步，显示当前执行路径、调用栈与变量 | P0 |
| Scene 编辑 | 可漫游、选择、平移/旋转/缩放、保存并重开对象状态 | P0 |
| UI 编辑 | 可组合基础组件、自定义可复用控件、预览并挂载到课件 | P0 |
| 项目可靠性 | Explorer 与三编辑器修改共享 Undo；Checkpoint 后关闭重开无静默丢失 | P0 |
| 冲突 | 外部变化或陈旧 Revision 不得静默覆盖 | P0 |
| Agent 框架 | 核心 schema、权限、验证、Diff 和 Undo 测试通过；Stub 端到端链路为非阻塞增强 | P0/P1 |
| 可访问性 | 非颜色反馈、键盘路径和 Reduce Motion 可完成核心任务 | P1 |
| 埋点隐私 | 网络事件中不出现项目名、路径、节点文本、变量值或资源正文 | P0 |

### 5.2 V1 案例与能力覆盖

| 能力 | 二次函数 | 抛物线 | 内燃机 | 电动机 | 磁场 |
| --- | --- | --- | --- | --- | --- |
| UI 参数控件 | 是 | 是 | 是 | 是 | 是 |
| Blueprint 模型/行为 | 是 | 是 | 是 | 是 | 是 |
| 2D 可视化 | 是 | 是 | 可选 | 可选 | 可选 |
| 3D Scene | 可选 | 可选 | 是 | 是 | 是 |
| 调试与变量观察 | 是 | 是 | 是 | 是 | 是 |
| Definition 复用 | 是 | 是 | 是 | 是 | 是 |

### 5.3 当前基线与 V1 目标

| 范围 | 当前基线 | V1 目标 |
| --- | --- | --- |
| 统一应用 | 已有一个 ProjectSession、Explorer、History 和资源路由 | 集成三套可实际创作的业务工作面 |
| Blueprint | 已有图模型、类型化连接、基础执行与调试接口 | 完整创作、运行、单步、变量和复用体验 |
| UI | 已有稳定 UI 文档、层级、属性、布局和绑定适配 | 自定义控件 Definition/Instance、预览、场景挂载 |
| Scene | 已有 Scene/Prefab 文档、稳定实体/组件 ID 与项目适配 | 视口、导航、Gizmo、路径、运行投影 |
| Agent | 已有语义系统和部分领域 Action 基础 | 三编辑器 P0 操作全链路可观察、验证、Diff、Undo |
| 内容 | 此前有外部二次函数互动可视化经验，但当前 Cell checkout 尚无统一课件基线 | 4 个发布阻塞课件，另 1 个 Stretch |

### 5.4 关联依据

- [产品愿景](vision.md)
- [术语表](terminology.md)
- [CellEditor 当前入口](../../app/cell_editor/README.md)
- [Project Explorer 产品规范](ui/project-explorer.md)
- [Blueprint 编辑器 UI 规范](ui/blueprint-editor.md)
- [项目会话、单一 Explorer 与统一事务系统](../architecture/project-session-explorer.md)
- [轻量 Scene、Prefab 与 3D 资源文档系统](../architecture/scene-document-system.md)
- [Cell 语义系统](../architecture/semantic-system.md)
- [编辑器家族视觉方向](../../design/products/cell-editor-family/README.md)

### 5.5 待确认项

所有 **[待确认]** 和 **[假设]** 已汇总到
[PRD 待确认项清单](cell-editor-prd-open-questions-v0.1.0.md)，每项包含默认建议和影响范围。
