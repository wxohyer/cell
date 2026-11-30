# 蓝图走查修正实施计划

日期：2026-09-30。状态：已批准，分阶段实施中。

本版目标是让现有蓝图更容易理解、修改和可靠运行。围绕一份 UI 或 Scene 的主事件图，完成事件绑定、变量与实体引用、基础操作和场景预览的最小闭环。已有双发动机用例继续作为兼容基线；复杂子图编辑、通用组件编程和更完整的蓝图产品设计留给下一版。

主要依据为用户提供的《Cell 下午走查纪要与产品结论》《Cell 本地 Codex 实施任务单》，以及本次补充的“AI 负责繁琐创建，人保留简单修改入口”的方向。2026-09-30 用户批准开始编码实施，并要求此后提交说明默认使用中文。按下述阶段执行和提交，保护原人工验收工程。

## 1. 基线与结论

本次只读代码核对基线为 `/Volumes/App/worktrees/2030/Cell`，分支 `interractive`，提交 `f7defd9a`，核对开始时工作区干净。附件中的 `/Volumes/App/Cell`、项目修订 695/707、文档修订 111/114 和运行状态都是走查时刻的记录，不作为下一次实施的当前状态。

本次没有连接、保存或改写 QA 工程，没有重新运行应用或功能测试。下表是当前源码事实与由此得出的实施判断，不能替代真实窗口复现。

| 项目 | 当前代码事实 | 本版处理 |
| --- | --- | --- |
| 一张主事件图 | `EventHandlerDeclaration` 已有 HandlerId、GraphId、入口 NodeId；`ensure_event_handler` 为新处理器创建新图 | 复用主事件图，在同图增加不同事件入口；已有图要显式无损转换 |
| 同图多事件 | 编译器已登记多个入口，但 `program_compiler.rs` 会要求全图 Parameter 被每个入口声明 | 先修入口参数可见范围，再合图；Click 和 ValueChanged 的不同参数必须能共存 |
| 事件导航 | 已有处理器可直接打开原图，不写历史 | 单图后必须定位到对应事件节点，不能只打开同一张画布 |
| 内嵌与外部来源 | 已有 `BehaviorSource::Inline/Shared`、Library、来源切换和提取命令 | 收敛入口与文案，复用现有实现；共享代码与实例状态继续分离 |
| 变量与实体操作 | 已有变量 Get/Set、局部目标绑定、变换读写、Active 与 Animator 控制 | 提供少量容易理解的预设节点，避免第一版先建设通用反射 API |
| UI Logic 画布 | 与独立 Blueprint 共用 `BlueprintDocument/BlueprintViews`；`encode_gpu` 未见 UI Logic 的网格提交分支 | 先复现并补齐宿主接入差异，不重写画布 |
| Scene Preview | 当前 `SceneExecutionSession` 推进场景状态；完整 `ApplicationRun` 才建立行为 Owner 并启动事件 | 给现有完整运行设施增加明确的 Scene 预览作用域 |
| 运行布局 | ApplicationRun 放在普通 ViewGrid；Workbench 已有标题栏下独占正文的 `set_exclusive_body` | 复用独占正文及布局恢复能力 |
| 显示设置面板 | 已有 Collapse；通用 `FloatingToolPanel` 已支持拖动、取消、边界约束 | 复用浮动面板和现有用户偏好端口 |
| 特效提前出现 | 已有资源 readiness、渐进准备、Animator 时钟和目标绑定 | 先测量再修实例级等待；通用依赖图另行设计 |

文档漂移也需在实施时修正：`blueprint_definition/README.md` 的 M7 attachment 段仍称未接入 UI/Scene 和公开命令，但当前 App 注册、来源切换和相关 Adapter 已存在。不能按这段旧描述重新建立一套来源体系。

## 2. 本版产品合同

### 2.1 一个资源一份行为和一张主事件画布

- 一份 UI 或 Scene 最多配置一份主要行为来源，可选内嵌定义或外部 Blueprint Library。无行为的资源不因打开 Logic 自动生成作者数据。
- 新建行为后只有一张默认主事件图。Button.Click、Slider.ValueChanged、挂载、就绪等事件分别是这张图中的入口节点，各入口独立触发。
- “一张蓝图”不等于只有一个事件，也不等于把全部入口顺序执行。函数、任务、已有内部辅助图继续保留其作用域；不会为普通控件事件自动增加另一张顶层图。
- 主图由稳定身份确定，不使用显示名称 `main` 或数组首项猜测。建议增加明确的主事件图引用；格式与旧 writer 门槛在阶段 1 的设计中一起确定，不在本文预占 schema/epoch 编号。
- 外部来源沿用现有 Library 资产。普通独立 Blueprint 与可复用 Library 的宿主要求、版本和接口并不自动等价；选择器只列出兼容来源，不接受任意 `.blueprint` 文件后静默复制。
- 引用同一外部定义的两个 UI/Scene 实例各自拥有变量、绑定、任务与生命周期。编辑共享来源时明确显示影响范围，打开历史固定版本不能冒充当前可编辑来源。

### 2.2 Inspector 是人的主要绑定入口

Inspector 上部是常用属性，下部是“事件”。Button 显示“点击 Click”，Slider 显示“值变化 ValueChanged”；显示名称映射到现有宿主能力标识，不重新定义第二套事件协议。

未绑定事件提供“创建处理逻辑”或选择兼容的现有入口；已绑定事件显示入口名称和“打开”。创建、绑定、解除绑定各自走正式作者命令；单纯打开、选中和定位不写作品历史。当前已有 `event_handler_ensure`，独立绑定/解绑仍是需要补齐的作者能力，不能只接一个前端按钮。

第一版的入口兼容规则同时检查宿主事件、事件声明、参数类型和稳定 PortId；不能因两个参数都叫 value 或同为 Number 就直接复用。优先限制为同事件合同的绑定；跨事件重用须有明确端口映射，否则本版不开放。解除绑定保留逻辑正文，同时处理孤立入口及 Parameter 的编译规则，删除逻辑另有明确动作。

Shared 来源需要单独处理所有权：Handler、Event 和入口属于 Library，宿主只拥有自己的 Slot。事件导航须通过授权来源解析定位 Library 的真实入口；目前 `event_handler_graph` 只取内嵌定义，这也是本版的缺口。宿主配置引用走宿主 Command，修改共享逻辑走 Library Command，界面明确显示共享影响范围。第一版优先绑定库已声明的事件与目标；缺少入口时引导打开 Library 编辑，避免一次简单绑定隐含修改两份正文。

解绑一个实例不能删除 Library Handler 或改变其他实例。可选绑定在宿主侧解除；必需 Slot 不允许绕过领域校验清空，应明确说明限制。若最终产品方案确实需要一次跨资产修改，必须另用正式原子事务并设计失败恢复，不能顺次保存冒充一次事务。

首次创建入口可自动完成必要的事件声明、目标绑定和入口节点，让人先理解“何时发生、操作谁、做什么”。复杂声明、Slot 和接口配置仍有高级入口，不能让人每绑定一个按钮都先理解内部类型体系。

### 2.3 七步与七项如何验收

本计划把“七步”落实为一条面向用户的常用事件流程最多七个可理解的步骤，以及完成一次常见修改最多七个主要交互步骤；不会把整个 UI 的所有事件强行限制为七个底层节点。分支按每条可见执行路径分别检查，事件入口也计入可见步骤。

默认展示的常用可编辑属性一般不超过七项。名称、对象、数值、启用状态等优先；内部 ID、版本、接口参数和诊断放到按需展开的高级视图。复杂内容仍可检查，不能通过隐藏关键条件让图的表面含义与执行结果不一致。

本版不增加“超过七个节点禁止保存”的领域限制，也不自动拆解已有复杂图。旧例子中 PanelMounted 的复杂内容继续保留；新手入口按事件定位，只展示当前修改需要的上下文。默认模板和人工教程必须满足七步目标，完整封装交互下一版解决。

### 2.4 Entity 和基础组件的最小范围

“获取实体 Get Entity”首先作为现有稳定引用能力的易用入口：允许粘贴作者 Entity ID，也允许按名称搜索；显示名称、所属层级和身份，选定后保存完整类型化引用。重名必须选择具体对象，重命名不破坏引用，删除后明确报告失效，不根据名称偷偷指向新对象。

运行时沿既有 Binding/Handle 路径解析，并校验 Run、Owner、实例、类型和代际。本版 Get Entity 仅选择当前 Scene 或当前 Prefab 自有的作者实体；Scene 中不能通过这项 LocalTarget 能力任意访问某个 Prefab 实例的内部实体。内部实体由该 Prefab 自己的行为操作，经公开实例接口与外部交互。跨实例内部搜索留待后续，不能把实例 ID 加局部 ID 包装成当前已支持的引用。不把投影 ID 或显示名当作全局稳定 ID，也不引入按字符串遍历整个运行世界的 GetEntity。

| 默认能力 | 本版实现策略 |
| --- | --- |
| 获取实体 | 以实体为目标的 LocalTarget + GetBinding 预设，内部身份由原命令维护 |
| 读取变换 | 复用 `scene.get_transform`，明确本地/世界坐标含义，第一版只开放现有正式支持的坐标语义 |
| 设置位置、旋转、缩放 | 复用 `scene.set_transform`，修改一个字段时保留其余分量，提供明确单位和约束 |
| 设置启用 | 复用 `scene.set_active`，说明对子层级和运行投影的影响 |
| 动画基本操作 | 复用 Animator 播放、暂停、速度、进度；多 Animator 由用户选择，不默认取第一个 |
| 变量读取与设置 | 先整理 Boolean、Number、String 等已有常用类型及 Get/Set；高级复合类型保留高级入口 |

Entity 可以有子 Entity 和多个组件，但本版不新建 ECS，也不开放任意组件/属性路径反射、动态增删组件或脚本执行。UI 操作 Scene 对象时继续使用已公开的 Scene/Prefab 实例接口；内部 Entity 的操作由所属场景行为完成，不把私有 Entity 句柄随意扩大到公开 ABI。

蓝图运行中的 Set 改运行实例；人在编辑器确认属性或改节点参数走 Project Command。两者不混用，停止运行不能把模拟结果隐式保存成作品。

## 3. 范围与任务单对应

本版的发布核心是 T0、T2、T3、T4，并把已有复用点明确的小修 T1、T7 提前完成。T6 紧随其后。T5 先完成时序证据和窄范围依赖方案，再按下述门槛实施；不能把“加一个等待”扩展成全资源系统重构。

| 原任务 | 本计划阶段 | 交付边界 |
| --- | --- | --- |
| T0 基线保护 | 阶段 0 | 可靠副本、版本及数据清单、两种运行入口的复现 |
| T1 画布一致 | 阶段 2，可先做接入小修 | 复用同一画布；网格、裁剪、输入、历史对照 |
| T2 主事件图 | 阶段 1 | 多入口编译、默认创建、入口定位、旧图无损转换 |
| T3 人工创作 | 阶段 2 | Inspector 事件、变量、引用、基础 Entity 操作和教程 |
| T4 场景预览 | 阶段 3 | 所属行为与 UI、输入、暂停和停止清理 |
| T5 就绪依赖 | 阶段 4 | 实测时序及模型/Animator/特效之间的最小显式等待；通用 DAG 延后 |
| T6 叠加面板 | 阶段 5 | 拖动、折叠、隐藏、找回和偏好 |
| T7 运行区域 | 阶段 5，可先做独占正文接入 | 标题栏下占满、输入映射、停止恢复 |

上一轮图标、透明度、Color Picker、场景复制不重新启动；只有被本版改动直接影响时才做必要回归。本文不承诺日期，以每阶段通过验收为继续条件。

## 4. 分阶段代码实施

### 阶段 0 建立不会覆盖人工验收成果的基线

重新核对仓库、应用实际构建、项目会话、入口、dirty、运行及未确认 Draft。对原 QA 工程做授权只读清点；附件中的 EnginePanel 8 图和 Scene 2 图作为比较线索。

已确认但未保存的 author 内容必须包含在验证副本中。优先使用已有快照、导出或恢复能力；单纯复制磁盘文件不代表复制了当前工作状态。若当前机制无法可靠复制这些内容，先说明缺失内容并请用户选择保存到安全副本或导出，不能擅自保存、丢弃原工程。

交付：代码/应用版本、主入口、每图节点与连线、事件绑定、变量、接口、Slot、资源版本、双实例配置清单；独立副本的保存重开；Scene Preview 和 Run Project 的操作记录。查询必须消费完整分页，不能用截断结果做迁移比较。

通过条件：原工程状态不变，副本可重开并能复现。后续所有迁移和写入验收以副本为目标。

### 阶段 1 修正主事件图语义和旧工程转换

这是本版风险最高的一步，先完成可审阅的数据与编译设计，再修改默认作者行为。

1. 修复 `program_compiler.rs` 的全图参数校验。以每个入口可到达的执行节点及其数据依赖闭包核验 Parameter；包括分支、异步恢复和跨入口共享节点，不仅沿执行连线扫描。独立 Click 入口不能被另一入口的 Value 参数误伤，真正从错误入口读取参数仍必须拒绝。
2. 核对同图入口的 Return、同步调用限制、局部变量、调试来源与预算；实例变量按原 Owner 隔离，事件参数及临时值按 Invocation 隔离。
3. 在纯定义和版本化 codec 中确定主事件图身份与不变量。新建行为、GUI 与无窗口 `behavior.event_handler_ensure` 使用同一规则；重命名事件不能连带把主图改名。无变化的 ensure 保留全部既有身份。
4. Inspector 的导航结果从“图”扩展到“处理器及入口节点”，在主图中选中并居中定位入口；菜单可按事件列出跳转项。Shared 必须解析真实 Library 来源和版本；宿主 Slot 配置与库逻辑编辑分别定位其作者资源。旧数据未转换时保留多图访问入口，不把正文藏起来。
5. 实现显式转换的 prepare/apply 与报告。复用现有主图身份；没有可确定主图时在转换计划中指定。普通打开、保存和切换 Logic 不自动迁移。

主要落点：

- [纯定义与声明](../../blueprint_definition/src/data.rs)、[事件处理器](../../blueprint_definition/src/behavior.rs)。
- [共享作者操作](../../editor/blueprint/src/behavior.rs)、[程序编译](../../editor/blueprint/src/program_compiler.rs)及对应 codec/迁移/身份映射模块。
- [UI 事件能力](../../editor/ui/src/behavior.rs)、[Controller 事件入口](../../app/cell_editor/src/project_controller/ui_author.rs)、[图导航](../../app/cell_editor/src/ui/graph_navigation.rs)。
- Scene、UI、Library Adapter 和 `run_compile` 的相关调用方；外部 Shared 来源由 Library 的正式作者入口处理，不能把修改偷偷写成宿主的内嵌副本。

转换映射至少包含：

| 对象 | 规则 |
| --- | --- |
| Definition、Slot、Event、Handler、变量、Binding、Export、Import、Port | 无业务变化则保留原 ID、类型、初值和引用 |
| 纯事件图中的 Node、Pin、连线端点 | 保留身份与连接，移动到主图；图组平移可避免重叠，组内相对位置保持 |
| Handler.graph 与图地址 | 改到明确主图；entry NodeId 不变；记录旧完整地址到新地址映射 |
| 函数、任务、被公开接口引用的图 | 先分类，不能作为普通事件图直接合并 |
| 图局部变量及混合作用域 | 验证语义和初始化预算；无法等价搬迁时停止该项转换并列出原因，不升格为实例变量掩盖冲突 |
| 旧事件图 | 转移成功并完成所有引用重写后才移除旧容器；备份与迁移清单保留完整原数据，旧地址不能误指向新对象 |
| Shared 来源 | 只转换真正拥有 Definition 的 Library，列出使用者和固定版本影响；旧 pin 不静默改成最新版本 |
| 保存基线与工作副本 | 使用同一身份映射，保留各自作者差异；不遗漏已确认但未保存的内容 |

若语义/持久格式需要升级，使用显式版本门槛、备份和原迁移历史屏障；不承诺格式迁移可由普通 Undo 回退。若只是当前格式内的内容转换，则作为一次可撤销作者事务。阶段设计需明确最终采用哪种边界，并提供相应恢复方法。

验收：Click 与 ValueChanged 共图且参数互不污染；已有处理器打开零历史；新建处理器一次历史；UI/Scene 和兼容 Library 都适用；副本中旧 8 图/2 图逐项语义比较、双面板播放/暂停/重置/速度/进度一致；保存重开、取消、冲突和中途失败都不丢原内容。仅节点数量相等不能判定迁移成功。

子图扩展只保留现有 Graph/Export/Port 的稳定身份与未来父级导航的设计位置。面包屑应由调用/导航路径表达，共享函数可能有多个调用者，不能强行给它唯一父图。本版不加未使用的占位字段，也不实现自动按复杂度拆图。

### 阶段 2 完成人工编辑的最小闭环

先逐步复现附件报告的 Add Reference 灰色、声明/实例/参数/值路径不可选。记录真实 GUI 的可写、busy、活动表面、Definition/Graph/Revision、目标选择与元数据状态；Bridge 只读不等于 GUI 只读。

在现有表单上完成四项收敛：

1. 属性下方建立明确事件组，补齐创建、绑定、打开和解除绑定所需的正式作者操作；候选按事件合同和稳定参数身份筛选。分别覆盖 Inline 和 Shared 的所有权及必需 Slot 限制，解绑后孤立入口仍有确定的编译结果，已有数据继续可访问。
2. 提供变量的创建、默认值、Get/Set；默认显示名称、常用类型、初值、是否公开等少量字段，高级类型保留原入口。
3. 提供“获取实体”的名称搜索/ID 输入与明确层级候选，以及变换、启用、Animator 的常用预设。预设映射为现有正式节点、声明和命令，不额外维护一份图正文。
4. 每个禁用动作说明阻止条件及解决方式；空列表解释“没有兼容声明”“先选择实体”“正在读取”等具体状态。单纯 Local Target 选择不能切换图或运行对象。

同步处理 T1：对 UI Logic、Scene Logic 与独立 Blueprint 使用同一画布、网格、裁剪、缩放和平移接入。首先验证 `editor_documents::encode_gpu` 的 UI Logic 网格分支，再核对选中、连线、快捷键、上下文菜单与 Inspector 同步，不建立第二套蓝图界面。

主要落点：[UI 属性事件](https://github.com/wxohyer/cell/blob/b1dbf9daf83c2c3526e00915d18121408f352bf7/frontend/ui/src/inspector_rows.rs)、[声明表单](../../frontend/blueprint/src/author_members.rs)、[节点属性规则](../../editor/blueprint/src/inspector_schema.rs)、[局部目标入口](../../app/cell_editor/src/spatial_author_document.rs)、[引用命令](../../app/cell_editor/src/project_controller/blueprint_author.rs)、[场景 Host](../../app/cell_editor/src/runtime_scene_host.rs)、[画布宿主](../../app/cell_editor/src/editor_documents.rs)。

验收包含三层，而非要求 GUI 暴露全部 Command：

- 常见修改教程：选对象 → 改属性或打开事件 → 改目标/数值 → 预览，每项主要交互不超过七步，记录真实点击及判断步骤，不能用一条教程文字掩盖大量操作。
- 从空资源创作：不编辑 JSON、不调用 Command，完成按钮/Slider、变量、事件、实体基础操作；再复用同一 UI 建两个实例，分别控制 A/B。分阶段记录入口与缺口，不声称整个课程只能七次点击完成。
- 能力对等：核心作者能力均可从无窗口命令创建，并能由 UI 读取/继续编辑；GUI 创建的内容也可由 Command 读取/编辑。每次确认一次事务，取消零历史，保存重开一致。

推荐小用例：UI 的 Click → SetVariable → SetText；Scene 的 Ready → Get Entity → SetActive；跨资源用例由 UI Click 调用公开实例操作，再由 Scene 内部取得实体并修改。Slider 的 Value 参数必须沿所属入口正确传递。

### 阶段 3 让 Scene Preview 执行所属行为与 UI

推荐本版采用以下预览语义，作为实施前需要评审的产品取舍：入口 Scene 与非入口 Scene 均预览当前 Scene 及其显式依赖；执行该 Scene 的就绪行为和创建的 UI。项目全局启动、跨场景导航和预览范围之外的服务不自动运行；第一版不支持的行为明确报限制。

给现有运行输入解析和 ApplicationRun 增加“指定 Scene 的预览目标”，复用编译、Scene/UI Host、事件投递、输入、暂停和释放。`SceneExecutionSession` 保留为场景状态/渲染兼容设施，不在其中再放一套 VM。App 只组合运行能力，运行规则仍由 blueprint/runtime 及窄 Host 所有。

未固定修订的来源冻结当前已确认 author 内容，排除未确认 Draft；固定引用遵守 pin。启动不隐式保存，后续作者修改使来源标记过期，停止重启再读取。

主要落点：[运行目标](../../app/cell_editor/src/ui/run_targets.rs)、[场景预演](../../app/cell_editor/src/runtime_scene_host.rs)、[冻结输入](../../app/cell_editor/src/run_input.rs)、[应用运行](../../app/cell_editor/src/application_run.rs)、[运行界面](../../app/cell_editor/src/ui/application_run.rs)、[场景执行设施](../../frontend/scene/src/scene_execution.rs)。

验收：同一入口 Scene 在 Preview 与 Run Project 都出现正确的双面板并能操作 A/B；非入口 Scene 遵守相同局部规则；一次启动仅触发一次 Ready；反复启动/停止、失败、取消和迟到回执不残留 UI、任务或订阅；不写作者历史；已确认未保存内容的生效有独立用例。

### 阶段 4 测量并修正特效的就绪依赖

先记录资源读取、解析、运行实例建立、GPU 可用、首个实际可见帧、Animator 可采样、特效起始时间。不能把 CPU 已加载当成已可见，也不能仅凭截图推断线程根因。

本版范围限定为特效实例对已有模型/Animator 目标的显式等待。复用现有稳定目标、Effect 时钟绑定、phase map 和逐资源 readiness；无依赖的旧内容保持独立就绪。有等待的特效在目标达到约定状态之前不绘制、不提前消耗播放时间。

如需新增持久配置，建议最少展示“等待目标”和“就绪条件”，通过 Scene/Prefab Adapter、Inspector 和 Project Command 完整接入，保存后可重开；不把待配置依赖硬编码为 EngineA/B 名称。新增字段、默认兼容值与版本屏障必须随方案评审。

推荐失败策略：前置失败时停止相关依赖分支并显示原因；取消/Stop 退役等待及回调；循环依赖在接受配置时拒绝。超时时长与是否降级暂不指定数字，应根据测量提出方案；不得用无限静默等待冒充成功。依赖解除后按约定公共相位采样，Reset、Seek、变速与暂停恢复保持相同时间关系。

主要落点：[Scene 就绪与绘制](../../frontend/scene/src/scene_execution_view.rs)、[运行状态及时间](../../frontend/scene_view/src/runtime_overrides.rs)、[特效作者数据](../../three_d/src/document/effects.rs)、Scene 特效 Adapter/Inspector 与 `runtime_scene_host`。

验收：人为慢加载与缓存命中都记录首帧及时间；两实例互不影响；失败、停止后回调、目标删除/重命名、循环依赖不死锁；无关资源不被阻塞。通用资源依赖 DAG、全项目加载屏障和自动推导依赖不在本版。若窄方案仍要求通用调度重构，单列后续工作包，本版记录未解决限制，不冒充 T5 完成。

### 阶段 5 修正运行区域和场景叠加面板

T7 可在阶段 0 后提前实施：将 ApplicationRunSurface 接到现有 `Workbench::set_exclusive_body`，使用工具栏下的完整可用矩形。统一更新 main/left/right 布局和指针/键盘映射；停止、启动失败、异常退出都恢复原编辑树、侧栏、底部面板尺寸和焦点。保留停止入口，不切换操作系统全屏。

T6 复用 `FloatingToolPanel` 包装 SceneDisplay，保留折叠，提供标题拖动、视口约束及三点菜单的显示/隐藏/恢复。复用 `SCENE_TOOL_STATE_KEY` 所在用户偏好链路，拖动预览不写作品，确认只保存偏好；缩小窗口后仍有可找回区域。

主要落点：[运行工作区](../../app/cell_editor/src/ui/application_run.rs)、[Workbench 独占正文](../../eui_components/src/workbench.rs)、[浮动工具面板](../../eui_components/src/floating_tool_panel.rs)、[Scene 声明式布局](../../frontend/scene/ui/document.eui.xml)、[显示设置](../../frontend/scene/src/scene_display.rs)及项目用户状态端口。

验收：不同窗口尺寸/DPI、侧栏宽度、底部高度下画面占满且命中一致；连续运行/停止布局不漂移；面板拖动和折叠不驱动场景相机；隐藏后可恢复，偏好重开有效，作者正文与历史不变。

## 5. 执行顺序与检查方式

建议顺序：阶段 0 → 阶段 1 的编译/迁移设计 → 阶段 1 与阶段 2 的核心实现 → 阶段 3 → 阶段 4 的证据和窄修 → 最终联合验收。T1 网格和阶段 5 的 T7/T6 可在基线建立后穿插推进；不能因小修先完成，就把主图语义与预览标为完成。

代码按可解释边界分批交付：多入口编译、主图创建/迁移、人工入口、预览作用域、就绪依赖、布局分别可独立审查和回退。用户已授权提交，各批次提交说明使用中文。

每阶段遵守[输入、命令与作品权威契约](../architecture/editor-interaction-command-contract.md)。所有作者变更通过所属 Domain Adapter 和 ProjectSession；Draft 更新不改正文，确认一次事务；已提交但迟到的回执继续消费，未知写结果不得盲目重试。布局偏好与运行状态不混进作品历史。

下面是后续实施的验证入口，本次均未执行这些功能测试：

```bash
python3 scripts/check_environment.py
cargo fmt --all -- --check
cargo test --locked -p blueprint_definition -p blueprint_editor -p blueprint -p cell_runtime
cargo test --locked -p ui_editor -p scene_editor
cargo test --locked -p blueprint_editor_frontend -p ui_editor_frontend -p scene_editor_frontend
cargo test --locked -p cell_editor --lib
cargo check --locked -p cell_editor --target wasm32-unknown-unknown
python3 scripts/check_docs.py
git diff --check
```

实际按影响包选择必要回归，不在每个小补丁上重跑全部清单；涉及 eui_components、scene_view、cell_3d 或 project 时增加相应受影响包。先核对 `rust-toolchain.toml`、Cargo.lock 和 LFS，保留 `--locked`。跨 crate 新边更新依赖理由并运行 `scripts/workspace_dependencies.py --check`；综合 workspace/all-targets 门禁按最终变化风险决定。

真实验收必须另列 Native GUI、运行行为、视觉、保存重开及无窗口 Command 五类证据。wasm 编译只证明编译，浏览器运行另验。恢复、完整 Diff、身份、多实例隔离和权限冲突不能由截图代替；GUI 命中、网格、面板遮挡和运行区域不能由单测代替。

每批交付给出修改文件、实际命令与日志、人工操作步骤、兼容影响、剩余项。总体完成门槛是：新最小用例能由人创建和修改，旧双发动机用例等价运行，原工程未被覆盖，未验收项没有被写成通过。

## 6. 下一版保留的方向

下一版再具体设计选中节点封装、复合节点的公开参数、下钻与面包屑、子图调用与调试，以及更多组件和通用依赖能力。可先用本版人工走查记录判断哪些流程真正超过七步、哪些属性造成负担，再决定封装边界。

AI/Agent 可以通过正式 Command 创建复杂课程与内部逻辑，人首先看到事件、目标和少量参数，并能安全修改结果。高级视图保留检查和继续创作入口；不能把 AI 创建的内容变成只有 AI 才能修改的黑盒。

实施前需要随阶段设计确认的取舍只有三类：主图格式及旧图转换边界；Scene Preview 的作用域限制；就绪依赖的失败/超时与时间起点。它们已在本文给出推荐方向，不属于本次已经执行或验证的产品行为。


## 实施时补充的明确数据边界

2026-10-01 主画布采用 epoch12 / Intent10，增加稳定主图以及事件 host_event/entry 保留合同，空字段省略旧 wire。共享零端口 Task 与事件共图的旧用例使用显式包装：保留任务主体/GraphId，原事件入口移入主图，新建任务入口与 CallTask，地址映射分开报告。该操作新增一个真实异步调用边界，调试栈如实显示，非零端口、函数混用和局部作用域变换继续拒绝。正文转换作为一次可撤销事务；格式迁移仍使用原屏障及备份。

首帧修正复用现有 Animator 时钟绑定，不添加通用资源DAG或新作者依赖字段。仅相关动画等待实际 GPU 呈现回执；失败、等待和停止保持可见，不以全场景冻结替代实例依赖。实际实现及验证见[实施记录](blueprint-correction-implementation-progress-2026-09-30.md)。

## 2026-10-01 追加：UI 事件与宿主读取

用户明确要求三项均实现，并同意先在隔离验收工程升级 epoch 13。

1. Inspector 属性后提供默认展开的“事件 Events”。每行显示事件图标、名称和一个添加／跳转按钮；绑定已有事件和解除绑定收进“⋯”菜单。分组折叠只是视图变化，保留行身份和冻结的命令上下文。
2. 内嵌 UI 逻辑页默认发现当前宿主的自有控件。选控件后可获取控件，或一次正式 `behavior.host_node_create` 创建 GetBinding → UiGetValue/UiGetText。读取来自当前运行实例；不读取作者 Widget。资源实例内部控件、外部 Owner 和受保护值保留原权限边界。无对应值的控件禁用读取。
3. 新建带参数事件通过 `behavior.event_outputs=true` 生成正式输出 Pin；Slider 为 Number，Checkbox/Switch 为 Boolean，TextInput 为 String。默认显示 `Value`。兼容旧 EventParameter；Getter 读取执行时的当前态，事件输出读取此次触发时的载荷，Delay 不改变载荷。

### 格式转换与边界

- Project Head 增至 epoch 13，迁移 Intent 使用 schema 11。保留 epoch 12 / Intent 10 的旧恢复分支；旧 writer 不能写新事实。
- 旧构造器 `main_event_authoring()` 仍保留 epoch 12；新 `event_output_authoring()` 的作者屏障为 13。按实际正文判定最低 epoch；普通打开、保存和已存在 Handler 的 ensure 不补输出。
- 先通过正式迁移端口提升隔离工程屏障，再用 `behavior.event_outputs_enable` 明确转换指定图。Node/Event/Handler/PortId、原 then PinId 和执行连线保持；仅新增数据 Pin。
- 编译把每个事件数据输出降为读取当前 Invocation 参数的 Input；SourceMap 回指事件节点、Pin 和 Port。所有可达 Input 必须属于当前入口，跨事件接错值在编译时拒绝。
- 普通片段不能携带脱离事件声明的输出 Pin；全定义／资产复制走已有闭包映射。
- 原验收工程不自动升级。未知写结果必须消费原操作回执，不重放转换。

### 顺序与验收

事件面板 → 宿主 Getter → 事件输出与 epoch 13 → 保存重开和原生运行。各项需独立回归：GUI 与无窗口命令等价、一次事务／Undo、候选切换和旧引用拒绝、保存重开、类型与实例隔离、Delay 载荷、迁移各故障边界。原生检查使用隔离工程，保留已确认的用户修改；编译和自动测试不替代运行／视觉验收。
