# 内嵌蓝图与三类入口实施计划

> 状态：2026-09-29 用户已批准实施；每个 M 阶段形成一个中文提交。设计事实基线 `interractive / e36049ad`，实施接续 `210a2386`。进度与实际证据见[实施记录](embedded-blueprint-implementation-progress-2026-09-29.md)；本文不是已完成功能清单。

设计依据：[资源内嵌蓝图与应用运行会话设计](../architecture/embedded-blueprint-runtime-design-2026-09-29.md)。需求来自[《审查蓝图入口设计》对话](https://chatgpt.com/c/6aba4f29-b718-83ea-9bfb-248ed936dd5e)。强制遵守[输入、Command 与作品权威契约](../architecture/editor-interaction-command-contract.md)。

## 1. 交付路线与需求映射

第一条交付路线是：公开命令准备 → 纯定义 → 内嵌作者事务 → 无窗口运行会话 → UI 双实例计数器 → 双发动机场景 → 三入口导航与组合。复用组件与完整调试在上述闭环之后推进。

| 需求 | 阶段 | 可验收成果 |
| --- | --- | --- |
| UI/Scene/Prefab 真正拥有内嵌蓝图 | M1–M2 | 编辑、迁移、复制、撤销、保存均与所属资源同一事务边界 |
| UI 用蓝图处理交互 | M3–M4 | 同一 UI 两份计数器，按钮分别更新各自标签 |
| Scene 协调整个场景 | M3、M5 | 场景 Ready 创建 UI，连接两份发动机的公开接口 |
| Prefab 拥有独立行为 | M5 | 两份相同 Prefab 的变量、Self、动画相位互不影响 |
| Blueprint/UI/Scene 可选主入口 | M0、M3–M6 | 设置 main，按冻结版本启动，切作者页签仍运行 |
| 蓝图可无界面、创建 UI 或加载场景 | M3、M6 | 纯逻辑退出、UI 导航、场景组合均有成功/失败/取消路径 |
| 用户自定义控件与共享行为 | M7 | 真正资源实例与参数覆盖，未复制作者树冒充实例化 |
| 大模型通过公开 Command 完整创作 | 每阶段，M0/M6 集中验收 | 无源码辅助构造参数、无剪贴板/作者文件直写的创作记录 |

M4 是第一版可用交互闭环，M6 完成三入口与内燃机综合应用目标；M7a 才完成原始需求中的自定义控件资源归属，不能在 M6 宣称全部需求完成。M7b/M7c 继续增强复用与调试。每阶段单独验收与提交，不以一个巨型提交跨越全部层次。

## 2. M0：冻结合同与公开接口基础

依赖：无。修改范围优先为文档、Project 窄查询、本机自动化协议与能力描述。

1. 确认格式清单：Blueprint v2、UI v3、Scene 现有 v1–v5、Prefab 外层与内部版本；列出解码、局部 patch、保存、复制、迁移、包导出/导入的全部调用点。
2. 固定 Definition/Graph/Variable/Event/Export ID、GraphAddress、绑定类型与运行句柄的区分；明确纯定义的宿主参数化绑定，保持 db 领域 ID 所有权。
3. 新增从当前资源状态读取的版本绑定入口查询；复用 SetEntrypoint，补组合层可运行类型描述器、GUI 入口设置和 Bridge 正式授权。类型策略经资源无关注册端口进入 prepare/apply 共用校验，缺少 main 策略拒绝设置，策略变更失效旧 prepared；不得只在 GUI 校验，也不得从缓存 Manifest 读最新入口。
4. 补公开 Command 嵌套参数 schema、类型化 ID 前缀、当前目标 affordance、预算和结构化错误；每个后续新增操作同时发布这些描述。
5. 增加终态回执消费确认，例如 `operation.ack`。仅接受所属实例/会话下已完成的确定终态，释放大响应与活跃槽；保留请求去重 tombstone 和必要摘要，Pending/Unknown 不可释放或重放。保留当前协议明确的保留期边界，不宣称跨重启 exactly-once。tombstone 自身有预算，满时施加背压。
6. 将全包字体缓存的字号 0 用例失败单独定位到当前基线，确定应修测试还是实现；不能长期用跳过用例掩盖门禁。

ack 的 tombstone 不占 MAX_OPERATIONS 活跃槽；保留期从原操作确定终态起算，ack 重试幂等且不重新生成需 ack 的回执。generation 变化后，在既定保留期内仍拒绝同 startup 的旧请求 ID 重提交，同时不披露旧 payload；期满后的 Unknown 不表示可安全重试作者请求。用明确状态机覆盖释放前后及跨 generation 情况。

主要位置：`project/src/{command,transaction,authorization,session_port,open}.rs`、Web 对应端口、`app/cell_editor/src/automation/`、项目设置前端、`scripts/workspace-policy.json`。

验收：入口修改后查询立即反映同一 ProjectRevision；无权/陈旧/不支持类型明确失败；消费回执后连续完成至少 500 次 query/prepare/apply 不必重启；重复 apply、断连、未知结果和跨会话 ack 不执行第二次；公开 schema 能构造后续测试请求。

阶段内实现顺序：合同/接口描述；入口查询与设定接入；终态回执生命周期与回归。M0 验收后统一提交一次。

## 3. M1：抽纯作者定义与图地址

依赖：M0 的身份与地址合同。可与 M0 的回执修复独立推进，集成前统一基线。

1. 建立 `blueprint_definition`，抽现有持久 Node/Pin/Connection/NodeTemplate/属性 DTO；保留旧序列化值、ID 前缀和 UUID。旧导入路径 re-export，不让下游大量替换身份类型。
2. 将 BlueprintEditor 分成对规范定义的编辑投影与视图状态；只保留一份权威作者正文。纯图编辑辅助函数接受明确定义，不持 ProjectSession 或 Widget。
3. 把图级语义地址、AuthorPlan、快照与 Controller 解析从固定 graph/main 改为完整 GraphAddress。旧 schema 保留受限兼容入口，新格式必须带图身份。
4. 编译入口逐步改为 Definition + 已解析绑定上下文；可视编辑与编译仍由 editor/blueprint 拥有，运行 crate 只消费编译产物。
5. 将旧 view_origin/view_zoom 留作显式迁移数据/偏好种子，节点位置/尺寸继续作为作者数据保存。

主要位置：`editor/blueprint/src/{model,semantics,author_commands,project_adapter,fragment}.rs`，`frontend/blueprint` 的目标 key 与来源映射；新增依赖同步政策与生成图。

验收：原有 17 类模板编辑/编译行为保持；未完成图仍可保存；旧身份完整保留；同一资源两张图的同名节点不会互相命中；视图切换/缩放不推进作者历史；旧图引用不误解为内嵌图。

阶段内实现顺序：纯 DTO/类型抽取；GraphAddress 与作者请求；编译门面与兼容回归。M1 验收后统一提交一次，此阶段先保持原资产行为，不同时大改运行器。

## 4. M2：资源内嵌与全部持久操作

依赖：M1。先 UI，再 Scene/Prefab，复用同一低层行为编辑辅助能力。

1. 增加可选内嵌 Definition/Slot，采用设计文档的显式格式升级。Prefab 内部结构只存一份行为，由外层资源决定 Owner。
2. 增加 behavior.ensure、事件处理器与绑定原子创建、变量/图/接口编辑命令；宿主 Adapter 编排并提交完整资产。
3. 所有局部作者优化保留新增字段，尤其 UI 字体 patch、属性批量、Slot、Scene Transform/材质/Effect，以及所有 encode/decode 路径。
4. 建立保存基线/未保存工作副本的双镜像迁移与确定性身份映射；旧 writer 明确拒绝新格式。
5. 补复制映射、删除目标绑定诊断、referenced_assets 与包导入的资产/版本/内部目标重映射。检查现有复制端口对 pinned 引用的身份信息是否完整，不足时扩资源无关的 identity-map 端口。
6. 接入公开发现，允许模型查询所属资源的图/节点/变量/绑定，所有目标保留 OwnerAsset 与冻结 revision。

已迁移资源中的事件入口创建是一条作者事务；旧格式先返回 NeedsMigration 并走独立迁移/备份/历史屏障流程，再执行创建，不能宣称“迁移加创建”天然支持一次普通 Undo。

同时审计节点子树复制/剪贴板：有绑定时不得静默丢逻辑；P0 提供显式外观/结构复制或明确拒绝未支持的逻辑闭包复制，整资源复制必须完整。旧 fragment codec 不能成为丢行为字段的旁路。

主要位置：`editor/ui/src/layout_document*`、`layout_adapter*`、`font_edit_cache*`，`three_d/src/document/{scene,prefab}.rs`，`editor/scene` Adapter，Project migration/copy/package 端口及测试。

验收：GUI 与无窗口 Command 得到等价作者结果；创建处理器一次 Undo；取消/权限拒绝/旧 revision/失败 patch 不丢已有行为；字体与 Transform 修改后行为逐字节保留；复制两份资源内部绑定各指向自身；包不漏依赖；保存、退出、重开完整。

阶段内实现顺序：UI 格式与迁移；UI 行为命令；Scene/Prefab 格式与命令；复制/引用/包闭环。各部分通过回归后，M2 统一提交一次。

## 5. M3：多事件运行内核与 RunSession

依赖：M1；集成作者资源时依赖 M2。运行内核可以与 M2 后半段并行开发。

1. 编译产物由单一 entry 扩为 EntryId→执行入口表，携带 Definition/Graph/Node/Pin 来源映射；旧 BeginPlay 映射为旧图启动事件。
2. 分离 BehaviorInstance 变量与 Invocation 局部状态。实现 Get/Set Variable、Self/Owner、事件参数和最小类型转换/判断/算术节点。
3. 修多数据输出：副作用仅由执行流触发，结果按调用帧和节点执行序号保存；同次读取两输出不重复执行，循环再次进入则重新执行；变量和宿主写入后读取新状态。
4. 实现有界 FIFO、稳定顺序、每实例任务、Yielded 时间片让步、可恢复等待/暂停、取消和迟到结果校验；函数禁止等待。冻结设计文档的广播 WaitEvent 规则、注册序号与恢复顺序，同实例同步段不被后续事件插入。
5. 在 blueprint 定义 Executor 消费的 Host trait、句柄和 CompiledProgram 协议；cell_runtime 单向依赖并实现运行注册、派发、预算、Owner 与故障定位。以 fake host/fake clock 做无窗口验收，防止包依赖环。
6. 建立 RunInputResolver：当前入口查询、精确 ProjectRevision 下授权读取闭包、编译与缓存键、整体准备失败清理。先实现纯 Blueprint 主入口及静态 UI/Scene 启动协议。

主要位置：`blueprint/src/{graph,value,execution}.rs`、`editor/blueprint` 编译接口、新 `runtime/`，app 中窄 Resolver/Control adapter。不得把 cell_runtime 放进 cell_core，也不得让 blueprint 依赖 frontend。

验收：两个行为实例独立变量；同帧连续事件不覆盖；Yielded 后保持同步段顺序；等待任务不阻塞后续事件；多个 waiter 与处理器共同监听的结果确定；销毁 Owner 后 Delay 不执行；重复执行同一节点和读取两个输出的副作用次数正确；读写顺序正确；预算超限可定位且不无限占帧；无窗口纯图运行能正常退出。

阶段内实现顺序：共享类型/多入口和多输出；实例变量与事件；任务/句柄/宿主；RunSession 与入口冻结。每部分用端到端最小图验收，M3 统一提交一次。

## 6. M4：UI 内嵌逻辑与双实例闭环

依赖：M2 UI 与 M3。

1. UI 文档增加 Layout/Logic 两个作者表面，复用 Blueprint 画布；Preview 独立于作者表面，不把 Logic 塞进现有 Design/Preview 枚举混合职责。
2. 属性面板提供支持的事件入口；“创建处理逻辑”使用 M2 的单次原子命令，然后以返回的稳定地址定位节点。
3. 从现有 LayoutPreview 提取可复用实例构建/来源映射；每个 UiInstance 独立持有 RuntimeUiState、UiScene 与订阅，不借用 UiAuthorViews 的记录或 Drop 生命周期。
4. 接语义事件桥与类型化 UI Host 操作，包含最小 Create/Mount/Close UI、Owner/初始绑定注入、应用 UI 区域及布局参数，处理 IME、Focus、Visible/Enabled、回写不触发用户事件及重建输入租约。双计数器在两个运行区域挂载，不用作者 Tab 冒充实例。
5. 以 UI 资源作为 main 启动，静态 UI 无行为也可运行。项目运行不随作者 Tab 切换或关闭终止。

切表面按“取消 Draft → 恢复缓冲/抑制 blur 提交 → 转移焦点”的顺序执行；运行/预览启动遇到 DraftActive 明确提示确认/取消，Pending/Unknown 作者命令继续消费而不当成 Draft 丢弃。

主要位置：`frontend/ui/src/{author_view,author_preview}.rs`、EUI 声明式能力适配、`frontend/blueprint` 上下文/目标路由、`app/cell_editor/src/{editor_documents,ui/titlebar}.rs` 与运行宿主模块。

验收样例：两份 Counter.eui，连续点击 A 三次只使 A=3、B=0；输入提交更新对应标签；关闭 A 后旧输入/Delay 无效；主题/DPI 重建不串映射；运行操作前后作者字节、Revision、dirty、历史完全相同。模型仅通过公开 Command 构造样例并完成保存重开。

阶段内实现顺序：作者设计/逻辑入口；UI 事件与状态 Host；UI main 启动和双实例样例；Native/Web 输入与持久回归。M4 统一提交一次。

## 7. M5：Scene/Prefab 行为与双发动机

依赖：M2 Scene/Prefab、M3，综合样例依赖 M4。

1. 将 SceneExecutionSession 现有冻结来源、准备票据和取消语义接入 RunSession，逐步分离纯运行状态与渲染/作者依赖，保留已验证采样和资源读取路径。
2. 为 Scene 与每个 PrefabInstance 创建一次行为 Owner，解析自身局部实体/组件目标；复用 ProjectedEntityId，不扩张作者 local_to_entity 为所有内部对象。
3. 增加运行 Transform/Active 覆盖及每 Animator 的 clip/time/speed/loop/playing；实现设计文档的 Play/Pause/Resume/Seek/Stop/SetSpeed/SetLoop 相位规则，明确 Effect 实例时钟与采样优先级。
4. 注册 Scene/Prefab Host 操作与最小 EngineControl 接口。未知 Custom 组件、未实现 controller 仍明确拒绝，不伪装业务能力已支持。
5. 场景工具栏与 Prefab 文档提供逻辑入口；为当前以预览为主的 Prefab 补所属 Asset 的作者 GraphAddress、EditorRegistry 和 Command 路由；局部对象拖入图产生稳定引用，外部目标通过声明参数注入。

验收样例：同一个 Engine.prefab 两份实例，各 Ready/清理一次，A/B 分别播放、暂停、变速和 Seek；暂停保持相位，恢复不跳回零；A 的 Transform/Active 不改变 B；Scene Ready 创建控制面板并连接正确目标；停止后作者基线保持。

阶段内实现顺序：Scene 运行宿主适配；Prefab 行为身份/生命周期；Animator 独立状态与 Host 操作；双发动机 Native/Web 样例。M5 统一提交一次。

## 8. M6：三入口、导航、组合与公开创作总验收

依赖：M4–M5。

1. 项目设置提供 main 资产选择和推导类型；运行菜单区分运行项目、预览当前资源、试跑当前图，所有按钮绑定明确目标。
2. 在 M4 已有 Create/Mount/Close UI 上扩展应用级导航与 Load/Replace Scene，导航任务归 ApplicationScope；场景 HUD 与 Prefab 子任务按 Owner 清理。
3. 异步组合按准备/挂载/提交/回收旧对象推进；失败和取消不能留下半挂载对象、订阅或资源租约。
4. 完成内燃机样例 Engine.prefab、EnginePanel.eui、EngineLesson.scene。先用副本验证，用户项目按正式迁移/Command 接入。
5. 以无源码访问的独立代理验收：仅提供工具 schema、需求和授权项目，创建图、绑定、入口，运行观察、保存、退出重开。记录每条版本与回执，不用剪贴板/资产复制替代创作。

验收：三种 main 均可启动并组合其它资源；无窗口 Blueprint 入口可结束；UI 发起导航后关闭不取消应用级任务；场景替换失败保留旧场景；权限撤销/项目关闭停止正确会话；作者 Tab/版本变化不偷换运行输入。连续大规模作者操作无需等待 600 秒或重启释放回执。

阶段内实现顺序：项目运行 UI/Control；导航和组合；综合样例与公开协议验收记录。M6 统一提交一次。

## 9. M7：资源复用与完整调试

依赖：M6，按三个独立子阶段交付。

- M7a（原始需求必做）：自定义 UI 资源实例节点、声明式参数、公开 Slot/接口、覆盖与恢复默认。引入明确资源节点格式及有界展开，不能仅放开非 builtin Factory 过滤。每个子资源获得独立 UiInstanceId/Owner；同一父 UI 放两份相同子资源，内部同名同 ID 控件经实例限定后互不混淆，父级只能绑定公开接口。
- M7b：共享蓝图提取与引用、函数/任务声明和调用的完整作者体验、稳定 Export/Port ID、受控数组/结构/枚举及有界遍历。
- M7c：按具体 Run/Owner/Invocation 选择调试对象，异步暂停、单步、局部/实例变量和调用栈。复用现有 Debugger 语义，替换会占用 GUI 线程的同步暂停循环；不能把底层 Debugger trait 存在当作可视调试已完成。

每个子阶段单独验收数据迁移、资源复制/包重映射、Native/Web 和公开命令；按用户要求，M7a–c 全部完成后合为 M7 一个中文提交。嵌套 Prefab、热重载、物理、网络同步另立计划。

## 10. 阶段依赖与协作边界

```mermaid
flowchart LR
    M0["M0 合同/公开接口"] --> M1["M1 纯定义/地址"]
    M1 --> M2["M2 内嵌作者事务"]
    M1 --> M3["M3 执行/RunSession"]
    M2 --> M4["M4 UI 闭环"]
    M3 --> M4
    M2 --> M5["M5 Scene/Prefab"]
    M3 --> M5
    M4 --> M6["M6 三入口/组合验收"]
    M5 --> M6
    M6 --> M7["M7 复用/调试"]
```

M0 结束后可分作者事务、运行内核两个实现方向；M3 的 Host 协议冻结后，UI 与 Scene 宿主可并行。Graph DTO/值类型、Project API 和运行句柄由一个负责人整合，避免多个分支同时改同一合同。各方向返回基线、修改范围和未验证项，集成后复核证据。

M2、M3、M5 风险最高，优先做最小可运行切片，再扩节点覆盖。当前没有团队人数、交付日期或持续集成时长输入，不给虚假的日历承诺；用各阶段验收门禁衡量完成，不用“节点数量百分比”。

## 11. 验证、回退和提交要求

| 门禁 | 必须证明 |
| --- | --- |
| 定义/编译 | 旧格式、多个事件、多输出、完整身份、循环/预算、可保存但未完成图 |
| 作者事务 | Draft 不改作者；确认一次事务；取消/冲突/权限失败不丢数据；完整正反 Diff |
| 持久化 | 保存基线与 dirty 工作副本迁移；保存、退出重开；复制与包引用完整 |
| 运行核心 | 变量隔离、事件顺序、调度公平、暂停/取消、旧句柄、异步迟到与泄漏 |
| 作者/运行隔离 | 所有 Runtime Host 操作前后作者正文、dirty、revision、历史不变 |
| 实际应用 | 双 UI、双 Prefab、三入口与导航；点击、IME、焦点、平移/缩放、TitleBar 窄宽度 |
| 公开接口 | 能力发现足以独立创作；GUI/Agent 同能力；回执确认、未知写结果、权限、版本与预算 |
| 平台 | 受影响包和调用方测试、wasm 检查、实际 Native/Web 验收；不以编译替代运行 |

构建前按当前仓库检查工具链/锁文件和 LFS 资源，使用 `--locked`；只在新风险/失败时扩大测试。文档运行 check_docs、格式检查与 diff --check。每个阶段附代码、编译、测试、运行、视觉、生成物的独立证据。

格式升级先在 fixture/副本中验证，正式项目使用带备份的迁移 Command。功能开关只关闭入口，不能令旧 writer 重写新文档；回退到旧二进制前必须明确恢复旧格式备份，不能只 git revert 代码后继续保存。阶段失败保留此前已确认成功的作者状态。

每个提交对应一个可解释、可回退的边界，描述用中文。例：`抽取蓝图定义并保留旧节点身份`、`接入 UI 内嵌事件的原子作者命令`、`建立行为实例与有界事件调度`。不合并用户无关修改，不在完成前提交“全功能已验收”类描述。

## 12. 开始实施前需要确认的设计决策

本提案建议直接采用：资源级可选主行为、真正内嵌子文档、同一个 Project 事务、编辑器运行冻结当前已确认作者状态、三类 main 共用 RunSession、第一版无热重载、最小接口进入 P0、M4 作为首个交互验收点。

M0 冻结纯定义的泛型宿主绑定 API、正式格式版本号、复制中精确 revision 映射接口，以及 RunLimits 的初始默认值；它们必须在广泛改写文档和执行器前解决。用户已授权上述阶段的编码、验证和提交，正式项目迁移仍遵循备份与原子 Command。
