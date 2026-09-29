# 内嵌蓝图实施记录

用户于 2026-09-29 批准[实施计划](embedded-blueprint-implementation-plan-2026-09-29.md)，要求每个 M 阶段一个中文提交。实施基线 `interractive / 210a2386`，规划基线为 `e36049ad`。基线切换只新增此前规划文档，生产代码相同。

## 阶段状态

| 阶段 | 状态 | 提交 |
| --- | --- | --- |
| M0 公开接口与合同 | 已完成 | `ea69c1c0` |
| M1 纯定义与地址 | 已完成 | `8dd812f6` |
| M2 资源内嵌与持久操作 | 代码与自动门禁完成；真实作品公开创作及保存重开已验证，GUI 手工验收待用户检查 | `fc5e5e92` |
| M3 运行内核与会话 | 无窗口协议与自动门禁完成；实际宿主按 M4/M5 接入 | `90800b23` |
| M4 UI 交互 | 双面板长期刷新、A/B 全部控制、四阶段文本与隔离已实测 | `a9fe2e07` |
| M5 Scene/Prefab 行为 | 用户模型与 A/B 独立控制、双模型视觉摆放已实测 | `106fb97d` |
| M6 三入口与组合 | 真实模型运行、双 UI 挂载与旧句柄退休已验证；组合自动门禁保留 | `e47b1ad4` |
| M7 复用与调试 | 代码、自动门禁、原生双引擎与公开调试已验证；用户手工验收待进行 | 本次提交 |

## M0 合同冻结

- Blueprint 作者定义使用 schema 3，UI 行为格式 schema 4；Scene 与 Prefab 行为扩展使用 schema 6。Prefab 当前外层升级跟随内部 Scene 版本，不引入第二份行为 Owner。
- 新 ID 由纯定义领域拥有：Definition/Graph/Variable/Event/Export/Binding；原 `bpnode`、`bppin` UUID 和文本前缀保留。完整作者地址的项目和资源身份由 Project 请求上下文承载。
- 纯定义的资源/局部目标绑定使用泛型容器，实例化时沿用宿主的 canonical AssetId/AssetRevisionId、UiNodeId 或 Scene 局部目标。运行句柄不进入作者 Literal。
- 精确资源版本复制使用全批次 identity map；未提供完整版本映射时拒绝对应 pin 重写，不以 latest 补缺。
- RunLimits 初始约定：调用 100,000 步、深度 64、累计分配 16 MiB、单值 1 MiB；每帧 20,000 步；最多 1,024 行为实例、4,096 任务、4,096 排队事件、4,096 一次性 waiter、32 MiB 实例变量。具体实现可在不放宽持久/安全边界的前提下根据运行证据收紧。
- 时间片 Yielded 保留同步段所有权；WaitEvent 广播仅接受注册后事件；副作用结果按调用帧和执行序号保存；运行状态不会产生作者历史。

## M0 已发现并处理的基线问题

`font_edit_cache::tests::sparse_font_edit_matches_full_adapter_and_rejects_bad_inputs` 把字号 0 放进成功序列，完整 Label 构建明确要求正字号。原始复现见 `/tmp/embedded-font-baseline.log`。修复测试保留 4 次合法稀疏编辑，并明确检查两个路径拒绝非法字号、失败不污染缓存。

环境检查：`python3 scripts/check_environment.py` 已执行，Rust 1.90.0、原 Cargo.lock，LFS_failures 为空。构建与测试结果在各阶段真实完成后补充。

## M0 实现与证据

- `ProjectEntrypointPolicy`、当前单角色查询、Desktop/Web 端口及候选类型门禁接通；注册相同声明幂等，变更失效旧计划，清空和历史恢复均验证政策。入口跨目标错误脱敏，Remote Unsupported。
- Native 与声明式文件菜单增加选中资源设为 main/清空入口，使用确切版本的正式 Command。Host 委派保留前后资产授权。
- CLI/MCP 公开 `operation.ack` 与 `project.entrypoint`，活跃回执与去重 tombstone 分离；Pending、不确定 Failed 与 Completed diagnostics 不可释放或过期。公开完整 wire schemas、Slot 两种编码与 ID 前缀。
- 编译：最终 Native QA 包、Bridge 可执行程序构建通过；Cell Editor、Project 的 wasm 库检查通过，新增 Web 入口测试可编译。
- 测试：Project 默认全包 258 passed/1 个既有 ignored，memory-first 272 passed/1 个既有 ignored；UI Editor 全包 86 passed；自动化相关 45 passed（含 500 轮 query/prepare/apply、1500 次 ack）；Recovery diagnostics、入口桥、最新 schema 定向补充通过；GUI 主入口共享历史 2 项通过。
- 原生运行：独立 `/tmp/cell-embedded-m0-qa.cell`，菜单选中 UI 并设置 main；新独立 MCP 客户端读取菜单结果，再 prepare/apply 改为 Blueprint、Undo 后恢复 UI。工具发现 19 项并读取正式嵌套 schema；没有读取源码来构造这些作者请求。
- 生成物：`exports/embedded-blueprint/m0/native-mcp-acceptance.json`；完整测试日志 `/tmp/embedded-m0-*.log`。QA 最终实例 `93a64cbe-907b-490c-84bb-77672b486367`，验证后的 ProjectRevision 7。
- 文档、受影响文件 rustfmt、diff --check、依赖政策检查通过。

M0 没有宣称浏览器运行通过。扩大 wasm all-targets 时，已有 Native-only 测试缺少隔离/pollster/Desktop 类型；新增 Web 用例单独编译通过。旧项目仅只读打开且未通过可写 Host 补齐 project.view 时，入口查询明确 PermissionDenied，不在读取中赋权。

## M1 实现与证据

- 新增纯 `blueprint_definition`，仅依赖 cell_id/serde；抽取原 17 类模板、属性、Node/Pin/Connection，保留原 ID 与旧 schema 2 编码。纯 Definition、GraphData 与泛型 BehaviorSlot 校验身份、连接和预算，未完成图可保存。
- 图级语义请求、AuthorPlan、EditSession、回执重放与编译门面接受显式 GraphTarget；旧 graph/main 与 Definition/Graph 路径严格区分，完整身份校验不猜测路径后缀。
- 前端快照、Inspector、Palette、连线、层级和 TitleBar 视图租约包含完整所属图；导航缓存按图隔离且限制 128 项。切图取消旧 Draft/视图输入，已接受作者写入仍消费，迟到结果不覆盖新图。
- 测试：纯定义/Blueprint Editor 共 58 passed；Blueprint 前端 154 passed/1 既有 GPU ignored；共享前端 19 passed；App 蓝图定向 41 passed/7 既有 ignored。补充 App 回归证明 A 写入后切 B 不丢确认结果、切回 A 可读持久值；双图 scoped Session 不互相命中。
- 编译：纯定义、Blueprint Editor/前端与 Cell Editor 的 wasm 库检查通过；Cell Editor Native tests 编译通过。日志 `/tmp/embedded-m1-*.log`。
- 文档、受影响文件 rustfmt、diff --check 和依赖政策检查通过。M1 未进行新的 Native/Web 视觉验收；这是作者身份与定义抽取阶段，UI/Scene 内嵌持久化及运行闭环在后续阶段完成。

## M2 实现与证据

- Blueprint schema 3、UI schema 4、Scene/Prefab schema 6 已接入；旧构造器/旧正文普通保存保留格式，新正式适配器显式启用。Project epoch 8 与 Intent 6 防止旧 writer/恢复器重写新文档。
- 纯 EmbeddedBehavior、变量/事件/接口/端口/Binding/Handler 身份及 Slot 已实现。普通创建不复用删除过的 ID；确定性映射用于初始化、迁移和复制双镜像。None 只适用于 Object/Any，未知字段和新增 Slot map 的重复 JSON 键拒绝。
- 同一个 owning asset 的行为 ensure、处理器、图/节点/连接、变量、初值、接口和绑定使用共享 helper、宿主校验及完整正逆 Diff；GUI Controller 与公开 Command 走同一资源 Adapter，不建隐藏资产或独立历史。
- 字体、布局/Slot/批量属性、Transform、材质/特效等原有编辑保留完整行为。含关联目标的子树/片段复制明确拒绝尚未支持的逻辑闭包；整资源复制与包导入重映射内部身份、资源与精确版本。
- 新 ProjectDocumentIdentityMap 为 saved/dirty/历史镜像提供全批次精确版本映射；有限循环与多历史普通复制已验证。现有包仍每资产一份正文，非当前历史 pin 明确拒绝，没有退回 latest。
- 正式 opaque 迁移 Port 与 CLI/MCP `domain.migration.prepare/apply` 支持完整审阅、授权复核、预算和一次消费。SameSession、Head、作者状态、注册配置与权限变化使旧计划失效；Applied 后通知故障保留原成功回执。
- Cell Editor 新建空项目初始化到 8；已有项目菜单明确“备份并归档旧历史”。缓存 Session 的领域注册配置可由可信组合根更新，不推进作者历史。CreateAsset 的初始正文在发布前验证格式屏障，memory-first 确认采用同一门禁。
- Controller 完整读取所属资源图，采用确切 Definition/Graph；真实双图切换仍消费 A 的迟到成功，不能安装到 B。完整 graph record 用于内部 Diff，公开查询裁剪大记录且声明被省略值，短身份/类型/端口可查询。属性/移动局部重放严格匹配完整确认结果，未用弱比较换取性能。
- 测试：纯定义/Blueprint Editor 73 passed；UI Editor 全包 99 passed，资源 strict 定向 1 passed；cell_3d/Scene Editor 315 passed/1 既有 ignored。Project 定向 182 passed、精确复制 memory-first 5 passed；Root 最终 Project lib 156 passed 与 Native 迁移端口 3 passed。
- App Controller 最终 133 passed/6 既有 ignored，memory-first 作者整合 14 passed。新增 UI/Scene 所属图创建、共享 Undo/Redo、保存关闭重开与字节一致性均通过；新格式属性回显、真实双图和旧版本门禁覆盖。自动化迁移/宿主创作 2 passed、schema 6 passed。
- 编译：纯/编辑器、UI/Scene、Project 与 App wasm 库检查通过；原生 QA Bundle 和独立 Bridge 已构建。完整日志 `/tmp/embedded-m2-*.log`、`/tmp/ui-embedded-*.log`。Scene 全包 doc 初次遇 E0463 artifact 错误，单独重跑 doc 通过；初次命令没有标为整体成功。

原生操控当前受环境限制：更新 QA Bundle 后，CUA 启动报告 Mac 已锁屏且不能自动解锁；已请求用户手动解锁。实际菜单点击、运行中的独立 MCP 创作与 App 关闭重开尚未完成，不能将 Native Session 测试或原生构建替代这些证据。解锁后继续该验收；浏览器实际运行仍未验收。M2 没有宣称行为已运行，执行内核及宿主仍按 M3–M5 推进。

## M3 当前兼容决策与范围

动态 Pin、Handle/Resource 和函数/任务属于已批准 M3 运行节点的新增字段。为防旧 writer 忽略
未知字段后丢失正文，Project Head 提升为 epoch 9、Intent 为 7；正文 schema 3/4/6 保持。
普通旧 basic 定义仍可按 epoch 8 读取，旧 schema 2 原 17 节点仍可无迁移编译。启用新版
适配器的新项目先初始化 9，已有项目由原正式迁移端口备份并升级；回退旧二进制先恢复备份。

M3 新依赖：blueprint → cell_id/blueprint_definition 用于运行 Scope 和稳定作者来源，不引入
Editor；cell_runtime → blueprint/blueprint_definition/cell_id 用于消费编译协议与实例注册；
App → cell_runtime 为唯一组合入口。运行内核不接 Project writer、UI、渲染或 Storage。

实际 Host 仍由 M4/M5 建立；M3 的公开操作目录说明 ABI，不将未接通的业务操作标为可运行。
UI/Scene 静态准备必须返回已创建的精确局部目标，缺失或不匹配整批回收；Ready 后才调度
启动处理器。运行变量、对象与事件不会变成作者 WorkingCopy 或 Undo。

## M3 整合验证记录（提交前）

运行器共用旧 Executor 计算语义，新增 ProgramInvocation 使用迭代求值和调用帧；多输出
副作用按帧/节点/序号冻结。RunSession 独立持有实例变量、FIFO、任务、waiter 和 Owner。
prepare_owner 可幂等建立候选上下文，静态树/对象绑定完成后 mount，Ready 之后才启动处理器。
冻结资源清单一次提供，运行 Host 不接受未声明 Resource 或外国/退休句柄。

Root 的 resolve_main 不从作者页签推断入口。ConfirmedAuthor 按确切项目版本读取完整授权
闭包，memory provider 另复核 Session Cursor；SavedPublished 明确映射浮动引用到授权保存
版本，与历史 pin 分开。Lazy payload 固定 revision/role/hash 并重新授权，单份 32 MiB 上限；
描述总量最多 16,384 项/4 MiB，正文闭包最多 128 MiB。候选失败整批丢弃。Compiler fingerprint
包含项目版本、全部精确资源版本、Host ABI 和闭包指纹；当前没有引入热更新缓存。

运行默认容量较 M0 提案收紧：Owner/Instance 256、Task/Waiter 1,024、每帧 10,000 步、
Owner 时间片 256 步；队列 4,096，变量单实例 2 MiB、会话动态状态 64 MiB。定向小时间片、
2000 节点纯链、50 次变量循环和容量故障覆盖公平/跨恢复保护；本轮没有真实应用负载基准，
因此这些仍是保守初始配置，不宣称性能调优完成。

Controller 全组首轮 132 passed/1 timeout/6 既有 ignored；同一个保存用例单独两次在首次
创建 Label 的 10 秒有界等待超时，已捕获栈定位。单独后续通过（7.87 秒），原组以 4 线程
完整重跑 133 passed/6 既有 ignored（65.67 秒）。没有增加等待门限或跳过失败用例，测试
诊断增加最后回执与等待状态。CPU/IO 负载是推断，未将其当作已定位生产缺陷修复。

## M3 最终证据

- 纯定义/Blueprint Editor 全包 90 passed；Blueprint VM 全包 42 passed；cell_runtime 18 passed。
  包括变量隔离、稳定广播、等待/暂停/取消/迟到结果、迭代链、重复副作用、空引用和累计预算。
- Blueprint 前端全包 163 passed/1 既有 GPU ignored；最后真实声明签名投影专项 1 passed、
  Metadata memo 专项 5 passed，增量变更已单独验证。Root 按 context 缓存授权声明，离开表面
  清租约；变更仍完整校验，避免每帧两次扫描 Definition。
- App 无窗口服务 9 passed，累计编译预算 1 passed；全闭包累计不超过 65,536 runtime nodes /
  262,144 typed pins。输入 Resolver 默认 8 passed、memory 10 passed，真实 Desktop 保存关闭
  重开、ReadOnly、历史 pin、权限撤销、dirty 闭包、Cursor 冲突均验证。文档时钟 3 passed。
- Controller 133 passed/6 既有 ignored，memory 作者回归 14 passed；epoch 9 新屏障及保留
  epoch 8 的故障恢复、UI/Scene/Prefab/DB 门禁 focused 14 passed。
- 自动化 schema 8 passed、MCP 4 passed；新增只读 editor.capabilities，共 22 项工具。目录
  发布 37 模板/24 Host ABI 与正式 typed symbol 配置路径，不代表业务 Host 已实现。
- Native QA Bundle 已构建，Bridge 构建通过；相关库与 App 默认/memory 的 wasm 检查通过。
  文档、所有受影响 Rust 的格式、diff --check 与生成依赖政策检查通过。未升级第三方依赖。

日志 `/tmp/m3-{core,blueprint,automation}-*.log`、`/tmp/embedded-m3-*.log`。运行 Host 无 Project
writer，作者字节/dirty/revision/history/Head 比较来自真实会话测试；服务快照比较与持久化证据
分开记录。Mac 解锁回复仍待到达，Native GUI/MCP 独立创作及 Web 视觉未验收，继续保留该门禁。
M3 不宣称 UI/Scene/Animator 已可在真实应用中执行；后续 M4–M7 仍未完成。

## M4 实施中的关键边界

- UI 的 Layout/Logic 与 Design/Preview 是两个正交维度；App 组合独立 UI 与 Blueprint 前端，
  未引入高层 frontend 的交叉依赖。事件入口捕获完整项目/资产/ProjectRevision/文档版本；
  通过同一 `behavior.event_handler_ensure` 一次事务创建，然后定位所属资源图。
- 独立 RuntimeUiInstance 持冻结 IR、RuntimeUiState、UiScene、输入/Focus/Clipboard 租约，
  不持 UiAuthorViews 或 Project writer。共享 builder 在样式完成后添加 Visibility，保留
  原 source/ID、CSS 选择器关系和父 Slot；数值状态使用原控件归一化规则。
- UiCreate 是准备任务，UiMount 首次成功才 Ready；UiMount/UiClose 在 VM 安全点完成，
  continuation 不先访问尚未 Ready 的对象。关闭走有界同步清理，禁止等待/新异步任务，
  随后撤销 Owner、旧输入/计时器/票据。暂停时完成箱保留、挂载不解除暂停。
- Runtime Host 精确按 host_event 与局部来源路由；普通声明事件仍广播。同输入多事件组
  保留稳定 PortId、完整接受与扇出预算，失败不部分执行。
- 真实 TitleBar pointer 按下曾在 Activated 前触发 Inspector blur 提交。增加通用
  ActivationFocusPolicy::Preserve，工具条与事件入口采用此策略；普通按钮、Tab、显式 Focus
  的旧行为保持。运行/预览在焦点转移前冻结真实 Draft/Pending 门禁。
- main/left/right 为单占区域，有界实例/请求；Root 运行视图独立于作者页签。几何变化退役
  捕获/IME 租约；运行变量保留。视图 paint_revision 与正式 invalidate bridge 避免静态 UI
  持续重绘，同时确保 VM 改值穿过 EUI 快速缓存路径。

### 保留的后续里程碑

- `INPUT-IME-ORIGIN`：当前 Collector 的标准 IME 序列是 empty-preedit + Text。新 Runtime
  adapter 用 composition/Run/Owner/Region/driver 租约拒绝已退休提交，并在批次结束清标记。
  退休后没有有效 preedit 来源的 direct IME commit 明确拒绝；完整平台 provenance 协议仍待
  后续 Host/Input 层扩展，不能宣称各种 Native IME 实现已全部验收。
- `UI-RUNTIME-AX`：基础运行区域已真实支持指针、键盘、IME 与剪贴板，内部 Native AX 代理
  尚未完成。当前外层只声明 Group 及限制；后续公开运行观察/操作与 Native 代理一起补齐。
- `SECURE-UI-HOST`：密码字段值及保护载荷不进入普通 VM/观察输出。既有作者 String 端口与
  Handler 存读保持兼容，公开能力标注不可运行，Runtime 明确 Unsupported；认证/凭据后端
  与安全宿主另行实现。本轮 Counter 不依赖该能力。

上述是当前未完事项，不是已经实现的能力。M4 整合和门禁结果收齐后再形成阶段提交。

## M4 最终自动整合证据

- Runtime 核心 26 passed；Blueprint VM 44 passed。精确 Host 路由、同步关闭、Pause 与
  安全点 continuation 均覆盖；新声明 Handle/Resource 的正式 Query schema 已补齐，并验证
  Project Command 创建、事件/接口端口、保存重开。
- EUI 完整 576 passed/1 既有 ignored；25 项 clipboard/ordered-input/semantics 调用方通过；
  最后 keyboard-owner query/Modal 路由增量专项通过。默认普通按钮/Menu 不变，保留焦点策略
  仅由 App 指定。实际 Menu open→idle→Run→Escape 不再提前确认作者字段。
- UI 前端整包 136 passed/1 既有 GPU ignored；driver 16 项及后续 paint/dt 3 项专项通过。
  作者事件目录与密码保护兼容 12 项、事件按钮真实 Preserve 路径通过。
- RuntimeUiHost 10 passed：正式 Project Command 构造两个 Counter，A 三次/B 零次；作者
  bytes/dirty/revision/history/Head 不变；闭合 Create/Mount/Close、Ready 一次、旧 Delay/输入
  失效、UI2、初值、protected payload、Typed getter/setter、Theme/DPI 与 Focus intent。
- Root 运行区域 8 passed：真实 UiInputCollector 两区、Pointer capture、IME 来源/批次、
  clipboard idle completion、静态停帧与同 rect VM 改值重绘。真实 Grid 的临时零尺寸曾使
  region generation 两次变化而清焦点；仅最终正尺寸安装 driver，真正零区域仍阻输入/回执。
- CellEditor Control 默认组合 11 passed、memory Cursor 专项 1 passed，最后独立运行输入
  所有权专项 1 passed（当前默认 12 项）：main 不取当前页签、页签关闭续跑、同项目重开停止
  旧会话、准备/取消/晚回执、作者变更 stale、Pending 作者写保留、菜单 Draft、UiFocus 与
  不抢隐藏作者焦点。运行背景或文本输入不会触发 Project Undo/Redo。
- Controller 133 passed/6 既有 ignored，memory 作者回归 14 passed；TitleBar 定向 31 passed，
  Root 最终 TitleBar GUI 子组 15 passed。同步授权 Project 完整包 276 passed；专项默认7/
  memory8 passed，ReadOnly/Busy/撤权/retired/无 IO/无作者态变化覆盖。
- Native QA 包与 Bridge 构建通过；受影响库、App 默认/memory 的 wasm 编译通过。
  文档、受影响 Rust 格式、diff --check、依赖政策与 LFS 环境检查通过。日志 `/tmp/m4-*.log`
  与 `/tmp/embedded-m4-*.log`。源兼容屏障仍为 Project epoch 9 / Intent 7，无第三方升级。

每帧业务输入和 VM 前采用绑定 Principal 的完整冻结资源组授权，失败不读 cache绕过；
权限明确失效停止本 Run，Busy/Conflict 只阻当前帧输入。作者 PublishedRevision/MemoryCursor
变化但仍授权时保持原 frozen 程序。Native 内部 AX、少数无来源 IME 提交、运行文本本地Undo
与快捷键转发仍属后续输入/公开运行接口事项，不冒充 Project历史操作能力。

上述 Native 是真实会话与 CPU EUI/输入整合测试，不是实际窗口/GPU截图。Mac 解锁回复仍待
到达，UI author/runtime 实际菜单点击、独立 MCP 创作和 Native/Web 视觉门禁尚未闭合；用户
作品 wcr.cell 未迁移或直写。后续 M5–M7 继续实施，全部需求尚未完成。


## M5 实现与证据

- Scene／Prefab 的 Layout／Logic 复用独立作者画布，GraphTarget 指向真实所属资产。就绪入口与局部实体／Animator 引用使用正式原子 Command；切表面仅取消未确认 Draft，保留已提交的写入及回执。局部目标表单使用领域原始身份，不借投影内部 ID。
- 新增 `SceneSnapshotReadPort` 和 `FrozenSceneReader`，复用原有 SceneLoadPlan 的验证、准备与取消流程。Author／Published 来源、正文 hash、作者 Cursor、真实载荷 pin/role 明确保留；私有投影版本从不送入 Project 发布读取。闭包指纹包含授权路径，编译 ABI 标识更新为 `cell-program-v2`。
- 唯一 RuntimeSceneState 维护 TRS／Active 覆盖与每 Animator 的相位。静态 Prefab Owner 共享父 Scene 的采样状态；动态实例独立采样并命名空间合成实体、Draw、灯光、Gaussian、bounds、FX 与精确资源层。Pause 保持相位，零速度保持相位，Seek／变速失败保留旧完整帧。Standalone Prefab-local FX 只在明确 `cell.prefab` 来源上下文中解析。
- 公开接口以 Project／所属资产／Definition／Export／Port 标识；作者候选签名经授权关系读取验证，floating 使用当前已确认作者正文、pin 使用确切发布正文。运行编译目录按 `(FrozenResourceRef, QualifiedInterface)` 区分历史 pin 与当前作者版本。公开同步函数禁止等待、跨调用及生命周期安全点；旧局部函数保持原语义。
- epoch 10／Intent 8 屏障和正式 opt-in Adapter 接通，旧 basic/program Adapter 门槛仍保持 8／9。资源仓库同步支持 Head 10；旧 writer、失败边界恢复和保存重开有回归。复制包含目的项目与完整 foreign Definition／Export／Port 映射。
- Composite 是所有 UI／Scene／Prefab 候选安装、挂载与关闭的唯一 Dispatcher。UI Create／Mount／Close 使用一次消费的 FIFO 计划。未发布候选失败静默销毁，已接受对象才发关闭生命周期；同批次替换后再次检查旧调用来源，迟到第二计划不再安装。Mount 安全点失败退该 Invocation，不终止无关场景。
- SceneRenderSource 只读供既有渲染器消费，包含 sample epoch 和完整资源层来源。暂停时投影修改也刷新 GPU；场景图像在关闭后退休。观察器意图与 UI/HUD 命中分离；命中查询沿真实裁剪、平移、Overlay、禁用、捕获及滚动能力。换 Owner、失焦、取消退旧观察手势，旧 Move 不会影响新场景。

### M5 已完成门禁

- Core Definition／Blueprint／Editor：142 通过；相关五包 wasm 通过。正式导入、dirty-author 签名验证、伪签名拒绝、复制与保存重开覆盖。
- 3D：176 通过／1 benchmark ignored；SceneView：44 通过／1 GPU ignored；实际独立 GPU epoch 回归通过。Scene 执行渲染 18 项通过，Presentation 6 项真实归一化输入通过。
- 正式冻结读取：默认 6／memory feature 7 通过，含真实 Desktop Provider、未保存资源、历史 pin、载荷完整性、撤权和作者 state／Head 不变。
- SceneHost 8 项通过；正式双发动机 Composite 1 项通过：Scene Ready 查询两份实例公开 Owner，创建两份 UI，准备期初始化公开 TargetEngine 属性后挂载；真实按钮经 PublicCall 控制各自相位，Ready／Closed 各一次，作者正文、Revision、dirty、历史保持。
- UI Host 13 项通过；候选回滚 3 项通过；应用 Control 默认 12／memory 13、原 ApplicationRun 9、Surface 8 通过。
- 作者界面：Spatial 3 项及完整字节冷重开加强 1 项通过；Blueprint frontend 169／1 ignored；TitleBar 15、布局 14、文档分屏 15 通过。Scene 原 54 组中的现代格式 fixture 断言已更新；其原失败项经 Material 8／Gaussian 1 项重跑闭合，没有放宽旧格式迁移门禁。
- Project 默认全包 279 通过／1 ignored；memory library 179 通过。Controller 133 通过／6 ignored；初次默认线程数下保存测试触及原 10 秒等待门槛，单独重跑通过，再以 4 线程全组通过，没有放宽超时。
- Native QA 包与 App wasm 已构建通过；日志为 `/tmp/m5-native-package-final.log`、`/tmp/m5-app-wasm-final.log`。独立 GPU 回归不等于真实窗口场景／HUD 视觉验收。

运行时公共端口最终 35 项通过，wasm 通过；请求、订阅、结果与票据计入预算，队列满保留结果，引用退休转失败且关闭清理完整。最终 135 个受影响 Rust 文件格式检查、379 份文档、依赖政策及 diff 检查通过。主要日志为 `/tmp/m5-*` 与 `/tmp/embedded-m5-*`。Mac 原生窗口验收仍待此前解锁请求；未宣称真实 Native／Web 视觉通过。真实用户 `wcr.cell` 未改写。跨实例 Task、复合值及自定义 UI 资源按 M7 接入；导航的 ApplicationScope 生命周期与公开无源码创作按 M6 验收。

M5 原生连接复核：桌面 inventory 可读，但通过 CUA 打开最新 QA app 返回 `Computer Use server error -10005: timeoutReached`；没有把窗口建立或视觉验收报告为通过。此前的解锁请求仍未收到新答复。

原生进程证据：CUA 尝试确实启动了 QA 包；公开 Bridge `instances/state` 确认实例 `028fda67-67d1-4efc-ad3a-9f946a461a35`、QA Project、session generation 1 与 write_enabled=true。第二次 AX 连接仍 timeout；公开接口可用于 M6 创作，不把 AX／窗口视觉报告为通过。


## M6 整合与公开创作（提交前历史快照）

当前尚未宣称完成 M6。项目设置与三个运行目标接同一个正式项目会话；当前图试跑绑定完整作者来源，只启动所选零参数入口一次，挂载不会再次触发它。Scene 导航服务归实际 Application Owner；原 UI 关闭只分离调用回执，应用停止才取消工作。旧场景在新候选完整安装前继续保留。Prefab 销毁退休完整投影和 FX 锚点，不删除作者实体。

公开端口新增项目 Create/Open、正式 3D 导入准备/取消、运行控制及 UI 语义操作。生命周期回执等待真实 Controller 完成，仅本次完整 sequence 对应的最小结果能随新会话换代；项目生命周期使用显式宿主写授权，不把新打开的只读项目误当作旧操作权限撤销。确认未保存的作者文档、未确认 Draft、活动运行或未知作者结果阻止项目切换。导入复用原有转换器和单次 opaque Project prepared command；Unknown 保留暂存与原会话，不清理或重试可能已发布的工作。

无源码独立创作代理仅经公开 CLI/MCP Schema/Query/prepare/apply/poll/ack，在 QA 副本 `/tmp/cell-embedded-m0-qa.cell` 保存了 EnginePanel.eui、Engine.prefab、EngineTeaching.scene，ProjectRevision 231 / epoch 10，main 为 Scene。799 次操作回执均确认，没有未决未知结果。原始记录 `/tmp/cell-m6-public-evidence/events.jsonl` 与 `phase1-report.md`。该段还未完成真实动画注入、双面板挂载与运行 A/B 交互，因此不作为综合样例通过证据。

综合样例来源 `app/cell_editor/fixtures/four-stroke-engine.glb` 是有界的教学几何，包含 piston/crank/rod/intake/exhaust 等局部节点与 8 秒 Cycle_720 动画，不宣称物理仿真。后续由独立代理通过公开正式导入命令接入 QA；不是编辑器生成作者正文或剪贴板导入。真实用户 wcr.cell 没有改写。

本轮 all-targets Native 编译、379 份文档、依赖政策及错项目 Catalog 负回归已通过。原生 QA 包构建成功；重启桌面工具明确报告 Mac 锁屏，实际窗口/点击/视觉和公开创作后半段等待解锁。后续完整测试与最终提交证据继续追加，当前记录不把编译当作真实 Native/Web 验收。


### M6 最终自动门禁与限制

原生全 App 库门禁首轮是 494 通过、17 失败、22 忽略（416.46 秒，`/tmp/m6-app-full-tests.log`），没有把失败计为通过。逐项收敛后：导航 5、候选回收 3、生命周期默认 4/内存作者 4、Settings 严格四线程 6、SceneDrop 2、普通 UI 21、运行 Stop 2 全部通过。原失败包括旧阶段 fixture 在资产没有保存版本时建立新导航关系、旧手工 Host hook 没注册真实 service 票据、生命周期 fixture 未先等已知 Busy 的视图偏好发布、旧菜单/Overlay/初始迁移 checkpoint 数量假定、以及只读 Orbit 加载 Pending 时直接请求 Undo。各项保留了正式 Command、版本、历史及保存重开的有效断言；没有删除失败或扩大超时掩盖问题。

Settings 并发下的 Busy 确认属于本轮生产修复：一个 worker 仅调用一次正式端口，按 Entrypoint → 每页 Assets → Entrypoint 验证推进；保留成功阶段，Busy 只重试当前阶段，固定原 Session/ProjectRevision，部分数据不呈现。新增确定性阶段回归，并经两轮严格四线程验证。停止运行后可见页签恢复 Controller；作者命令 Pending 时保留原作者页签并继续消费原结果。

最终受影响层证据：Blueprint 内核 150、Runtime 50、UI 作者 104、EUI 586（1 忽略）、Runtime UI 实例 21、Scene Host 13、正式双发动机 Composite 1、GLB 导入既有 12 + 教学来源 1、公开协议 53（含 500 次操作与 ack）、原生 Socket/权限/重开整合 9，均通过。真实 Print 已从 PointerRun → VM → MessageItem 验证文本、RGBA、RunId 换代和保存冷重开。典型日志 `/tmp/m6-*` 与 `/tmp/embedded-m6-*`；各测试层计数不能相加冒充单次全 workspace 测试。

116 个受影响 Rust 文件格式检查、379 份文档、依赖政策及 diff 检查通过；Native all-targets 检查、最终原生包和 wasm all-targets 检查通过。首次 wasm all-targets 暴露两组使用 Native 项目 Picker/Controller fixture 的旧测试未正确 gate，现按真实平台能力标为 Native-only；共享生产与其余 wasm 目标仍编译。实际 Native/Web 窗口与像素验收没有通过，原生包重启时 CUA 明确 Locked，已请求手动解锁。QA 副本公开创作 phase 1 已保存；phase 2 与真实动画面板交互在解锁后继续。M7 代码尚未实施，当前不宣称全部需求完成。


## M7 起步状态（历史快照）

M6 之后确认了[复用与类型合同](../architecture/embedded-blueprint-reuse-contract-2026-09-29.md)。
起步时并行代理收到平台 usage-limit 错误，主任务独立推进基础代码。后续已恢复并行实施，当前状态见下节。
已加入纯 `BehaviorAttachment` / `BehaviorSource`、显式 SlotId、抽象 LibraryRequirements 与同一
类别枚举；旧行为验证与新 attachment 复用同一个 Slot 校验器，旧 codec 没有升级或回退试解析。
新增纯结构和 wire 负回归，确保共享正文互斥、Slot 不误复用、未知字段／重复键被拒。

这是 M7 的基础改动，尚未接入 UI5／Scene7／Prefab7／BP4 Adapter、正式迁移与提取、共享
编译缓存、嵌套资源运行实例、结构值、跨 Task、调试 GUI。M7 未完成且未提交，不能作为用户
完整验收版本。原生桌面仍受锁屏限制；真实用户 wcr.cell 未改写。


M7 基础合同本轮验证：纯定义 10/10（`/tmp/m7-attachment-pure-tests2.log`）、
attachment wire 3/3（`/tmp/m7-attachment-wire-tests.log`）、VM 库回归 38/38
（`/tmp/m7-category-vm-tests.log`）；App 库编译及 blueprint/blueprint_definition wasm 检查通过。
380 份文档、依赖政策、受影响 Rust 格式与 diff 检查通过。未升级工具链或 Cargo 依赖。
本轮重试原生 QA 连接仍返回 CUA timeoutReached；未报告实际点击或视觉通过。
M7 基础修改保留在工作区，按完整阶段一次提交的约定尚未提交。


## M7 整合进展（最终门禁前快照）

本节是生产实现进展，尚不是完整验收或提交声明。M7a / M7b / M7c 统一形成一次 M7 中文提交。

- 正式 Adapter 组合已切 BP4 / UI5 / Scene7 / Prefab7，并注册 `cell.blueprint_library`；新项目初始化目标为 epoch 11 / Intent 9，既有项目仍走显式备份与历史屏障迁移，普通打开不升级。
- 查询、编辑与提取复用同一受授权来源解析器；浮动资源读取已确认作者镜像，确切 pin 读取校验 CAS 的保存镜像。查询游标包含来源指纹，发布前重新校验所有实际来源读取权限。
- 泛型提取准备创建一个 sealed 双资源候选，保留原资源保存基线、Definition / Graph / Slot 身份；一次事务创建 Library 并更换宿主来源，Undo / Redo 保持相同新资源身份。Preview 返回声明地址迁移映射，不隐式修改其它消费者。
- GUI 声明表单、来源选择、实例参数和 Runtime 调试面板已接同一 Command / Kernel。共享宿主不制造或复制作者图，打开共享 Library 当前版本与宿主 Slot 编辑有明确来源身份。
- 资源包 schema 2 已接确切历史镜像与来源证据，schema 1 保留读取。保存镜像、当前作者镜像及历史 pin 分别映射；不以当前正文替代旧 pin。便携包与项目复制均使用实际来源验证与完整身份表。仅完整正文、辅助块和规范化结果均相同的当前保存镜像复用目的当前版本，保持模型动画 ImportRecord 基线；历史和未保存差异仍独立。
- Runtime 新增实例计划、受控复合值、图级真正局部变量、跨 Owner Task、公开 Slot 和实际 VM 调试。App / UI Host 已整合嵌套独立资源、调用者槽内容、多视图输入与单次调试安装许可；键盘跨区域导航的最终门禁仍在收尾。

早期 Project lib 曾为 **172 通过、1 失败**（`/tmp/m7-root-project-lib.log`）；新增来源查询 fixture 未声明 discovery schema，修复后 **173/173** 通过。当前最终全包回归另记录在下文，不以早期日志代表最终门禁。

基础内核及分域日志由各阶段原始门禁支持，完整 App / wasm / 原生包与 GUI 验收仍待整合后汇总。最新桌面连接返回 `Computer Use server error -10005: timeoutReached`；实际窗口与视觉仍未通过。用户 `wcr.cell` 未改写。


### M7 Root 整合门禁续记

Project 最新库门禁 **173/173 通过**（`/tmp/m7-root-project-lib2.log`），包括新查询游标来源
指纹、私有来源撤权、提取原保存基线、一次 Undo / Redo、提交前撤回 create 权限与坏 CAS
拒绝，以及 epoch 11 / Intent 9 每个写边界恢复。这轮仍早于最后的资源包专项补充，不替代
最终 Project 全包证据。

Root 新增 UI 资源组合 GUI，读取当前选中节点的正式公开契约，支持插入 / rebind、类型化
构造覆盖 / reset、公开槽声明 / 移除与调用者内容挂入 / 移回。固定原 Project / Document /
Session / 可选 EditCursor；字段仅是 Draft，完整授权查询后才启用写动作，取消或换代退休
Widget 来源。选择预算 4096 作者节点 / 2048 UI 资源 / 1024 公开参数与槽，单轮查询 2 MiB，
Busy 只重试当前读取阶段，来源变化不偷换写基线。真实 ActivityBar / EUI 表单回归已通过：
默认模式 **3/3**（`/tmp/m7-resource-gui-save-reopen.log`）、memory-first **3/3**
（`/tmp/m7-resource-gui-memory-first.log`），包括草稿零写入、构造覆盖与 reset、调用者内容
挂接 / 移回、一次历史提交、Undo / Redo、释放旧会话后 Native Port 冷重开与正文比对。
App wasm 检查通过（`/tmp/m7-resource-gui-app-wasm.log`）。这些是正式 EUI 与端口测试，
不冒充操作系统窗口或视觉验收。

自动全库检查一度占用共享 Cargo 锁近十分钟。Root 已确认该 cargo 的父进程为 rust-analyzer，
取消一次自动检查而保留 IDE 和作者应用，安排必要阶段门禁；最终仍需统一全库检查。取消
不是测试通过，也不以等待锁的日志报告成功。

### 最终整合回归（早期失败与修复记录）

- 嵌套资源键盘导航、滚轮消费与有效叶节点 IME 已收口：EUI 焦点 **31/31**、
  RuntimeUiHost **22/22**、RuntimeSurface **9/9**；Driver **27/27** 包含同批次 IME
  提交和纯绘制刷新不吞回执。Tab / Shift+Tab 使用实际 focus order 与挂载代理，首尾
  交还原外层焦点环，隐藏 / 禁用 / 关闭目标退出目录。原始日志为
  `/tmp/m7a-eui-focus-final.log`、`/tmp/m7a-host-navigation-final.log`、
  `/tmp/m7a-surface-navigation-final.log`、`/tmp/m7a-driver-final16.log`。
- 完整 App 前轮 **524 通过、19 失败、22 忽略**；已按真实失败分别修复 BP4 回显、
  现代附件 fixture、焦点和组合 GUI，当前重新执行完整门禁，不把专项通过冒充全包通过。
- 最终 Project 首轮库 **173/173**，集成 `authorization` 发现无来源作者 Action 被额外
  要求 owner `asset.view`。现在查询仍校验 owner，Action 使用原 `domain.edit`，每条
  实际来源读取继续独立校验 `asset.view` 并记录到发布读集；原权限回归 **5/5** 通过
  （`/tmp/m7-final-project-authorization-fix.log`），完整 Project 正在重跑。
- 无源码代理从真实隔离 QA 实例报告 GLB 导入被 Host 委托白名单拒绝：正式
  `project.resource.import` 未进入允许能力；已补仅导入准备 / apply 的窄委托，专项回归进行中。该请求
  已确认失败并 ack，没有重复 apply 或重试 Unknown。用户 `wcr.cell` 未改写。
- 公开创作 phase 2 已在隔离 QA 保存到 **ProjectRevision 305**：三份 M6 作品读回
  `dirty=false`，main 为 EngineTeaching.scene，运行与准备均停止。累计 **1085** 个
  operation 全部 ack、未决列表为空。代理仅通过公开命令补公开 Property 模式、签名导入、
  86 条合法样式与滑块范围、A/B TargetEngine / Title 注入及挂载、标题初始化。
  证据 `/tmp/cell-m6-public-evidence/phase2-report.md`。GLB / Animator / 阶段轮询与
  真实 A/B 运行仍未完成，不能以创作成功当作运行验收。
- 独立审查确认正常 Library 声明路径可用，并发现零图 Library 不能建立图作者上下文，
  进而阻止首个函数和类型 GUI 创作；已补独立 Definition 声明上下文，4 项实际 GUI 及
  最后游标核验补验通过。Local 创建漏传显式初值也已修复，改名保留原默认值。
  不创建假图或第二份作者正文。相关日志 `/tmp/m7-library-gui-final.log`、
  `/tmp/m7-library-post-prepare-gui.log`、`/tmp/m7-library-frontend-tests.log`。
- 本次环境、文档和依赖检查通过；workspace fmt 检查发现未改动的
  `app/cell_editor/src/ui/visual_regression.rs` 基线格式差异，保留用户范围并单列。
  M7 修改文件另作 scoped fmt 检查。Native 工具当前明确报告锁屏，已请求手动解锁；
  真实窗口、像素和 Web 运行仍未验收。

### 最新自动门禁与公开运行推进

- 完整 Project 最终命令 `cargo test --locked --offline -p cell_project --no-fail-fast`
  **287 通过、1 忽略、exit 0**（`/tmp/m7-final-project2.log`）；包含库 173 项与所有当前
  Native 集成入口。Native 上编译为零用例的 Web 测试不算 Web 运行证据。
- 全 workspace Native all-targets 检查通过（`/tmp/m7-final-workspace-native.log`）；
  最后 Library GUI 改动的 App Native all-targets 增量通过
  （`/tmp/m7-final-app-native2.log`）。App wasm all-targets 最后导入授权补丁通过
  （`/tmp/m7-import-auth-final-wasm.log`）。资源 GUI 最后游标补丁 memory-first 真输入
  **3/3**（`/tmp/m7-final-resource-memory3.log`）。新 Library 声明 GUI 的 memory feature
  目前只有编译证据，不把默认模式四项称为 memory GUI 通过。
- 整 App 再跑为 **553 通过、1 失败、22 忽略**（`/tmp/m7-final-app2.log`）。旧布局页面
  预期已通过；剩余失败发生在真实 Library 参数分阶段读取，提示需先读取宿主实例参数。
  正在定位该完整队列时序问题，不把专项四项通过替代整 App 最终通过。
- 新 M7 QA 包构建和签名成功（`/tmp/m7-final-native-package2.log`），路径
  `target/embedded-m7-qa-app-bundles/Cell Editor.app`。CUA 打开返回 timeout，实际 Native
  Bridge 确认新实例 `7ce3455c-f818-4e78-93ab-108cf3ecc4bb`。独立代理经公开命令完成
  带备份 epoch 11 迁移（rev 307），GLB 导入原 opaque plan Applied（rev 308）：1 Model、
  6 Material、1 Animation、1 Imported Prefab 与 import record。没有通过剪贴板或作者文件写入。
- 无源码代理随后发现 Model / Animation 元数据 discovery 未实现，无法知道实际 clip
  名称和 duration，也不能准确将 0–720° 转换为 seek 秒数。正在补正式 Adapter 的只读
  元数据发现；禁止用源码知识或猜测 clip 名称代替公开发现。真实 Animator / A/B 运行
  与 Native/Web 视觉仍待闭合，M7 尚未提交。

用户随后提供最终验收来源：
`/Volumes/App/Models/petrol engine/Petrol_Engine_512_Repeat_Animated.glb`。
预检查为 GLB 2、13,916,152 bytes，首部总长一致；原文件保持不变。独立代理将通过正式
导入 Command 接入隔离 QA，实际 clip 名称 / duration 从新增公开查询发现。原教学来源
仍保留为回归 fixture，不能用它的运行结果替代用户真实模型验收。

### 最终整包通过与真实模型恢复

完整 App 第三轮 **559 通过、0 失败、22 忽略**（707.86 秒，
`/tmp/m7-final-app3.log`）。Project 最后只读保护修改的库回归 **173/173**
（`/tmp/m7-final-project-readonly.log`），此前完整 Project **287 通过、1 忽略**。
最后 App Native all-targets 通过（`/tmp/m7-final-app-native3.log`）。Library 参数读取
缺口已修为先完成同租约宿主投影，再枚举库；有限退避和 pending 期间暂停重复同步查询
避免自身争锁。确定性缺投影恢复及原实测用例 **2/2**，未增加超时或重放写请求。

资源元数据纯投影 **2/2**、正式 Project 授权分页只读集成 **1/1** 已通过
（`/tmp/m7-resource-discovery-codec-tests.log`、`/tmp/m7-resource-discovery-project-final.log`）。
公开 Native 查询也已由独立代理读取真实 Model / Animation 信息。查询不输出顶点、索引、
关键帧值或 Blob；Project 保留领域 `read_only`，不将可写会话误报为可写描述。

真实模型导入准备期间一次 `operation.wait` 遇到读取 EAGAIN，错误误标该读请求 envelope ID，
代理最初查询错 ID。核对原公开 Pending 回执后，原 prepare ID 正确恢复 Completed。
已补 get / wait / ack 的 attach / select / read / decode 错误保原目标操作 ID，
窄回归 **17/17**（含真实 Unix EOF）及 wasm 通过；没有重放作者写请求。

旧 QA 进程随后退出，原 apply 在选择实例前失败，未发送作者请求。系统日志有正常 exit
handler，未找到 crash report，退出原因未确认。新包重开后公开核对已确认作者状态
**rev 354 完整恢复**，SaveAll 发布为 **rev 355**，三个作品 `dirty=false`。
旧 Session 的 Run/Seal 不恢复为可写令牌；manifest/CAS 留作 retention，未手工清理。
公开 capabilities 确认当前 staging jobs/unresolved/reserved 全为 0 后，新的健康导入
成功 **Applied rev 356**，共 53 资源：5 Animation、31 Texture、14 Material、1 Model、
1 Prefab、1 import record。原源文件未改写。

独立代理从公开查询得到真实模型 **202 节点、193 renderer 节点、无 skin**；Cycle_720
8 秒、9 轨道；Intake / Compression / Power / Exhaust 各 2 秒、9 轨道。
这些数值来自实际查询，不从源码或教学 fixture 推给模型。
公开资产引用槽合法 choices 已补齐，并保留现有整列替单项语义，正式查询→命令→保存冷重开
专项通过；最新包的无源码选择与双实例运行仍在继续。

Native CUA 已恢复，当前实际窗口与工作台截图已读到；这只证明窗口和初始布局，不代表
双发动机、所有 UI 交互、调试、Web 或视觉完整验收。M7 暂未提交。

### 最终冻结包与验收收尾

- 最终 App Native 与 wasm all-targets 检查通过：`/tmp/m7-final-app-native4.log`、
  `/tmp/m7-final-app-wasm4.log`。最新 Native Bundle 构建并签名完成
  （`/tmp/m7-final-native-package4.log`），路径为
  `target/embedded-m7-final-app-bundles/Cell Editor.app`，当前公开实例为
  `e309d4f8-d76b-429d-b6d4-37d1095f370f`。
- 最终完整 App **559 通过、0 失败、22 忽略**，Project 完整 **287 通过、1 忽略**，
  最后只读保护库增量 **173/173**。232 个受影响 Rust 文件 scoped fmt 通过；
  381 份 Markdown 检查与 diff 检查通过。以上为自动门禁，未代替 Native 像素或 Web 运行。
- 新 Scene / Prefab 合法引用槽发现专项各 **1/1**，保留正式组件完整身份和预期资源类型，
  不扩大旧整列替换的持久语义。无源码代理已经从最新公开资料选择真实用户模型与
  `Cycle_720`，三份作品 SaveAll **rev 431**；当前正在构造 0.1 秒间隔的公开
  `SampleAngle` 查询与 UI 状态更新，随后进行 A/B 实例隔离和保存重开验收。
- 只读最终复核未发现新阻塞：资源描述只读且无几何 / 关键帧正文；私有调试及缓存回执
  每次重新授权；Unknown 不重放；GUI Library 分阶段读取保留原租约并只退避重试读请求。
  具体运行结果仍等待独立公开工具记录，不预先将作者图构造成功标为运行通过。

完整公开交互原始记录在 `/tmp/cell-m6-public-evidence/events.jsonl`；phase 4 的保存状态和
真实模型资料在该目录的 `phase4-report.md`。其“Remaining”是当时快照，后续状态以最新
公开回执和本节收尾记录为准。真实用户 `wcr.cell` 和源 GLB 均未改写。

公开运行图收尾发现执行合流缺口：第二个状态分支连接同一 Delay 输入时，正式准备 Diff
声明移除第一支连接；启动与 Delay 回边共用采样输入也遇到同类限制。原审阅记录为
`/tmp/cell-m6-public-evidence/prepared.json`。代理未 apply 该替换计划，尚未启动半成周期图；
该问题已确认为作者连接约束错误，正在窄修正式入口与公开规则。代理冻结后续作者写入，
待新包重新发现资料并重连周期；A/B 运行验收仍未通过，不能以已有自动门禁代替。

收尾实例 `e309d4f8-d76b-429d-b6d4-37d1095f370f` 随后不可用：只读核验 PID 61109
已退出、公开 `instances=[]`、CUA 标记该 Bundle 未运行。代理在 discover 前置选择失败，
没有发出半成图 SaveAll，也没有运行 / 关闭请求；最后确认作者版本为 **508**，最后保存
为 **431**。本次退出原因未确认，重开后需正式核对已确认作者状态，不能把未发送保存
说成成功，也不能将旧句柄或 Unknown 直接重放。
系统同 PID 的 `cpu_resource.diag` 记录 176 秒内使用 90 秒 CPU，`Action taken: none`；
最重采样栈在后台 Scene 来源描述与授权关系读取。它只提供性能线索，不证明系统因 CPU
终止应用，也未定位此次退出原因。

### 执行连接窄修与新实例恢复

正式作者连接规则已与运行 IR 对齐：Flow 输入允许多条入边，Flow 输出只保留一个出口；
Data 输入单入、重连替换旧输入边，Data 输出允许多路。Strict decode 拒绝非法连接而非
静默删边，GUI 临时投影与 Command 使用相同规则；没有新增隐藏 Merge / Loop 模板。
公开 schema 的描述已发布这些约束。

窄修累计 **265 通过、1 个既有 GPU 忽略**，wasm 通过。原 Project 保存重开用例的
语义说明断言曾失败，补齐实际说明后该用例 **1/1** 重验通过；原失败日志仍保留。
记录为 `/tmp/m7-flow-unit-tests.log`、`/tmp/m7-flow-core-tests-final.log`、
`/tmp/m7-flow-project-tests-final.log`、`/tmp/m7-flow-frontend-tests-final.log`、
`/tmp/m7-flow-wasm-final.log`。

第五版 Native Bundle 构建签名完成（`/tmp/m7-final-native-package5.log`），真实实例为
`18865452-09b2-4226-9fb4-840147124b58` / PID 65947。公开实例列表及 Native AX 均可读。
独立代理已重新启动验收，先核验确认版本 508 与保存，再按新公开连接规则重连周期，
随后测试 A/B 运行和保存重开。最后 App Native all-targets 增量已通过
（`/tmp/m7-final-app-native5.log`）；同版 wasm all-targets 已通过
（`/tmp/m7-final-app-wasm5.log`）。独立公开核验恢复 **508** 后，SaveAll **509 Applied**，
诊断为空、UI `dirty=false`；证据为 `phase6-restored-ui-query.json` 与
`phase6-restored-save-all.json`。确认修改恢复已验证，完整循环与运行验收仍继续。

此次中断原始报告为 `/tmp/cell-m6-public-evidence/phase5-interrupted-report.md`。
当前授权改动候选清单共 261 项，其中 Rust 238 项；新增 Flow 文件包含模型 / 片段约束及
GUI 连接反馈回归，最终格式与文档检查仍由主任务汇总。

### 公开周期完成与启动失败

新实例正式恢复后，独立代理按公开规则完成执行合流：Sample 输入两条入边、Delay 输入
四条入边，SaveAll **548 Applied** 且诊断为空。图构造与保存成功不代替执行验收。
原 `run.start` 操作 `c56a0f50-6b83-42fe-bfa9-5656837ae023` 一度为 Preparing / sequence 1，
最后正式终态为 **Failed / run_start_failed**；代理读取后 ack，没有第二次启动。
证据为 `phase6-complete-ui-poll.json`、`phase6-complete-save-all.json`、
`phase6-run-preparation-observe.json`、`phase6-run-start-failure.json`。

公开错误仅提示检查编辑器诊断，未包含具体原因。只读 Native AX 与截图仍是空中央工作区，
激活窗口后也未安装运行界面；原失败早于本次窗口激活，不能归因为该动作。
后台采样在终态之后显示事件循环空闲，不能解释此前的准备耗时。当前异步具体错误虽保存在
应用状态，却没有对应可见诊断或日志交付；该观察缺口已上报，需先取得真实原因再修复，
没有凭泛化错误猜测编译器或重放启动。

本机补充只读证据：`/tmp/m7-run-start-original-operation-read.json`、
`/tmp/m7-run-start-65947.sample.txt`、`/tmp/m7-final-run-start-system.log`。
A/B 运行隔离、所有界面操作、Native 渲染与调试完整验收仍未完成。

### 真实读取竞争修复与模型运行

包 6 的原生状态栏实际给出入口查询 `Busy: resource session is busy`；原读取的八次
Native `yield_now()` 没有退避等待。修复采用每个不可变读取阶段 16–128 ms 退避，最多
9 次调用，保留原 ProjectRevision、作者游标与取消令牌；移除整个依赖闭包的外层重试。
晚阶段竞争不重读之前已完成的作者资源。读取回归 11/11、内存作者模式 13/13、派发后
发布变化拒绝 1/1、桥协议 4/4 通过。

包 7 越过入口读取后，在冻结场景的 `authorize asset views` 同步授权处实际遇到 Busy。
场景异步读取计划增加默认委托原同步规则的异步查询口，Frozen Reader 在当前授权阶段
独立退避；同步口不 sleep、不跳过授权。载荷完成后的授权竞争保留已读载荷与计划进度。
默认冻结场景 9/9、内存作者模式 10/10、渐进计划 6/6、资源快照 19/19 通过。

独立复核另外修复两处竞争：安装前的 Busy 保留同一准备结果 Arc，并在帧间有限重验，
真实来源变化仍拒绝；运行桥预检共享原操作 Context，项目或运行退休时取消，随后消费
原回执。对应候选回归 2/2、共享取消回归 2/2、ApplicationRun 调用方 12/12 通过。
最新 Native/wasm all-targets、245 个受影响 Rust 文件 scoped fmt 与 diff 检查通过。
原未修改的 `ui/visual_regression.rs` 全库格式差异仍保留，不声明全库 fmt 通过。

包 8 构建、签名及真实窗口启动成功。无源码代理重开核验版本 **548**，UI/Prefab/Scene
均 clean，文档作者版本为 252/175/86。单次新启动操作
`ec0d7728-6f04-4f48-8fad-701266b0bee9` 正式 **Completed/ack**，Run 为
`bprun:01a0ed03-8466-71d3-a865-15048eb67e65`。Native 像素实际显示用户提供 GLB 的
剖面模型；两个不同 Prefab Owner 已 Ready，公开接口读取成功。这些证据没有代替动画
控制与双面板输入验收。

首个 UI Owner 仍 Preparing，实际 UI 目录为空，Scene Ready 任务已结束并留下 Host
诊断；公开消息按约定隐藏文本，本地尚无可见详细交付。因此当前 Host 失败原因仍未知，
正在补本地诊断可视后复现，没有预设它是 Busy 或图错误。代理随后正式停止原 Run，
停止操作 Completed/ack；旧 UI Owner 和 Engine Instance 均在受理前以 `stale_run`
拒绝。没有伪造尚未存在的 Widget 语义操作。版本 548、正文及 clean 状态不变，全部
**2079/2079** 操作已 ack，pending=false、staging=0，可安全换包。

当前代码范围为 268 文件/245 Rust；尚未形成 M7 提交。详细公开记录见
`/tmp/cell-m6-public-evidence/phase7-report.md`、`phase8-report.md`、`phase9-report.md`；
场景授权证据为 `/tmp/m7-frozen-scene-authorize-evidence.json`，整合包日志为
`/tmp/m7-final-native-package8.log`。源 GLB 与真实用户 `wcr.cell` 均未改写。


### 双面板实际输入与 UI5 导入端点诊断

包 9–10 的本地诊断揭示原作者绑定传入 Entity，而 `scene.get_prefab_instance`
要求 Component。无源码代理从公开 Scene 查询取得完整组件引用，通过正式 Command
修正 A/B 绑定并保存 **551**。随后公开 `run.observe.regions` 接入实际宿主区域目录，
提供当前 Run、区域 generation、尺寸、可用性、占用者和保留者完整身份；没有新增写入接口。
代理独立选择合法左右区域并保存 **554**，两个 UI Owner 实际 Ready。

包 11 首次 Focus 操作后原进程退出，原回执
`0a8e0326-f02e-4212-af3c-fe285cf16d71` 保持 **Unknown**，未 ack 或重放。
系统确认原 PID 以 101 退出，但未取得原进程 Rust 堆栈。随后真实无窗口整合回归复现
同路径 BorrowError：公开 Focus 持有应用状态可变借用时，重建焦点索引触发运行表面的
状态读取。修复在外层焦点操作前释放借用，之后重新校验原完整目标及挂载/观察 generation；
没有吞掉 BorrowError。失败前日志和修复后回归分别保留于
`/tmp/m7-phase12-focus-regression-before.log` 与
`/tmp/m7-phase12-focus-regression-after-final.log`。

包 12 恢复后，代理通过公开布局与属性 Command 调整双面板宽度并保存 **557**。
三个按钮、两个滑块和四个冲程说明均在实际区域内；Native 截图已显示完整控制面板与
用户 GLB。新 Focus 回执 Completed/ack，A 播放、暂停、倍速 1.75、定位 450 度均成功；
B 仍保持停止、速度 1、角度 0。A 的阶段和部分文本随后未刷新，不能声称完整交互通过。
本地诊断确认原单次无限 Delay 循环耗尽累计求值预算；预算没有提高或重置。

代理按公开模板将一次刷新改为 Delay 后发出私有事件并结束。正式 UI4→UI5 迁移先审阅
备份、历史屏障及完整身份映射，再一次 apply；未注入作品正文。事件 handler 调用自身
资源公开 Task，最终保存 **576**，UI/Prefab/Scene 作者版本 **270/175/90**，全部 clean。
正式处理器编译曾错误依赖 Legacy binding 投影；修复改用已校验的正式 UiWidget binding
合同，保留 Legacy 路径及运行时完整身份检查。专项编译、运行实例计划及 Native/wasm 检查通过。

包 13 的单次新 Run 已安装，但本地实际诊断为：
`runtime InvalidHandle: public import endpoint and code/type sources differ from the frozen contract`。
目前定位为编译器将调用者 attachment 的 BindingOwner 写入导入端点计划；修复需从冻结
目标 attachment 取得真实 Slot 身份，不能放松运行内核合同。作者 **576** 保持不变。
原 Run 已通过公开 `run.stop` 正式退休：操作
`53bc6bb9-90f7-4cb9-946d-ea19688bb079` Completed/ack，Run/preparation 均空，
作者历史未变、pending=false、staging=0。累计 **2284/2283** 操作受理/ack；差额仅为
上述已退休旧进程的 Unknown Focus，不将它伪称为已解决。

本节对应 `phase11-report.md` 至 `phase15-report.md`，位于
`/tmp/cell-m6-public-evidence/`。持续刷新、B 全部输入、最终保存冷重开及调试视觉完整验收
仍继续；Web 仅编译检查通过，未宣称浏览器运行。桌面工具最近一次重连仍报告锁屏，
已再次请求手动解锁；代码与公开 Command 验证继续。


### 导入身份最小修复与包 14

故障前回归使用两个真实 UI5 编码文档，经 App `prepare_run` 后调用真实
`register_instance_plan`，复现完全相同 InvalidHandle；失败日志
`/tmp/m7-public-import-owner-before.log` 保留。修复由已验证 attachment 记录真实
BindingOwner，导入计划读取精确冻结端点的 Owner。Inline 和 Shared 宿主均使用宿主
Slot；纯 Library 仅能提供代码来源，不能伪造宿主 Slot。运行内核严格守卫与类型规范化未改。
同一回归修复后成功完成目标/调用方注册、挂载和公开属性读取值 7，见
`/tmp/m7-public-import-owner-after.log`。扩展矩阵随后发现另一个真实签名失配：
自导入的标量接口由解析器生成空 type_sources，而正式编译器为同一接口保留定义的
import context；严格签名比较因此拒绝。真实注册与公开读取回归 **3 通过、2 失败**
（`/tmp/m7-public-import-owner-all-tests2.log`），失败调用未被删除。
正在统一从冻结定义取得完整类型来源，同时保留循环预算和来源歧义拒绝。

包 14 构建并签名成功（`/tmp/m7-final-native-package14.log`），公开 wire/schema 未变，
无须单独重建 Bridge。当前旧进程已无活动 Run；包 14 暂不启动，待签名修复后重新打包，
再于桌面解锁后正常退出旧进程并启动新包。
这里没有将最小回归或包构建标为实际双面板验收。独立只读交付审查未发现新增高置信
源码阻塞，确认 M7a 资源实例、M7b 声明/提取/迁移与 M7c GUI 帧驱动/公开调试入口存在，
但仍不替代持续刷新、B 输入、冷重开、Native 调试和 Web 运行证据。


### 自导入完整来源合同修复

第二处修复复用正式编译器的 `compiled_import_sources`，保留原聚合与歧义拒绝规则。
解析器按完整冻结端点及代码来源访问去重，通过有界队列收集 import context；
端点项数受冻结资产数约束，来源项数受原冻结载荷预算约束。标量导入循环不递归，
真正 ImportedType 的端口解析保留原深度预算。Runtime 签名严格比较没有放松。

原有实际注册/公开读取 **5/5** 已通过，涵盖跨端点、Inline/Shared、自导入、
同计划 self+Prefab 与外国身份/类型/Slot 拒绝；原失败调用完整保留。
日志为 `/tmp/m7-public-import-owner-all-tests4.log`。首轮新增预算类型转换的编译错误
保留在 `all-tests3.log`，修正后未将它算作通过。生产窄修文件是
`app/cell_editor/src/run_compile/shared.rs`、`editor/blueprint/src/program_compiler.rs`
和 `editor/blueprint/src/lib.rs`；后两者仅将既有聚合 helper 公开并再导出。
Blueprint 端点、真实 ImportedType 和循环预算扩展回归仍在继续。


包 15 构建签名成功（`/tmp/m7-final-native-package15.log`）。桌面重连已恢复，旧进程
90392 正常退出且公开 `instances=[]`；新实例
`e669514e-cf1a-4bf0-ba93-4e0715364b5c` / PID 95505 实际启动。
公开重开确认 **576 / 270 / 175 / 90** 全部 clean。单次启动操作
`3f3c1394-91bd-4ef5-a756-3c2141c55018` 明确 Failed/ack，本地诊断为
“公开导入端点缺少正式行为Slot身份，请显式迁移端点格式”。当前 UI 已迁移到 UI5，
引用端点尚需从公开资料检查旧格式及正式迁移，不能伪造 Slot 或放松内核身份要求。
Run/preparation 为空、作者未改，累计 **2289/2288** 回执受理/ack，仅旧 Focus Unknown。
无源码代理正在通过正式迁移 review 处理必要端点；没有再次盲目启动。


### 必要端点迁移与独立刷新事件验收

无源码代理从公开查询发现 Engine.prefab 为 schema 6，而 UI 的十个 EngineControl
导入均指向它。正式迁移 prepare 只选择该必要 Prefab，审阅备份、历史屏障、四份原样
identity map 后一次 apply，保存 **578**；没有迁移整个项目或 Scene。新 Run 实际挂载
双 UI 与 GLB，本地诊断随后为 `complete event fanout cannot fit; no partial delivery`。
公开结构确认刷新 Emit 与 ui.mount 复用 PanelMounted 事件，关联两个处理器。

代理正式停止后，用公开 Command 删除旧 custom handler 与无引用旧图，创建独立私有
RefreshTick 及唯一 custom handler；挂载事件身份保留，有限 Task 结束发新事件。
保存 **589**，单次新 Run `bprun:01a0eda5-434a-7423-80bd-ff9e489563a1` 成功，运行超过
**460 秒**无 Host/预算诊断。tasks=0、waiting=0、queued_events=2 稳定不增长。
只读审查确认 App 连续帧谓词已经包含 queued events；VM 在一帧尾部 Emit 可产生此稳态，
没有据计数修改调度规则。A 真实播放及角度/阶段文本更新成功，B 保持停止、速度 1、角度 0。
不同查询采样时刻不相同，没有拿非同帧数值判为同步一致。

实际输入另发现动态租约缺陷：两批共 **10 次** fresh observe→Pause Focus 均为
`stale_observation` 确定 Failed/ack。正式全局 pause 后 UI gate 禁止输入，未绕过；
resume 正常完成，不能将该定位操作算作暂停按钮通过。源码确认全 Owner 观察 generation
包含所有节点 label/value，角度与进度更新会退休无关稳定按钮的租约。正在保留完整身份与
真正目标变化拒绝的前提下补目标节点租约回归。仍未完成 B 全部输入、最终冷重开及调试验收。
原始证据为 `phase17-report.md`、`phase18-report.md` 与
`phase18-dynamic-lease-rejections.json`，均在 `/tmp/cell-m6-public-evidence/`。

最终导入矩阵 **8/8**、编译器契约 **26/26**，包含 Blueprint4/UI5/Scene7/Prefab7
Inline/Shared、自导入、真实 ImportedType 品牌、同代码不同宿主资源绑定、资源环及预算、
外国 Slot/身份/类型来源拒绝。最新 Native/wasm all-targets 均通过
（`/tmp/m7-final-app-native6.log`、`/tmp/m7-final-app-wasm6.log`）。当前授权候选为
269 文件 / 246 Rust，scoped fmt、381 份文档与 diff 检查通过；尚未形成 M7 提交。

原 Saved589 Run 已正式退休：stop
`796c87f0-ae11-4af1-bd9c-c1e0244055da` Completed/ack，作者历史未变。
**589 / UI280 / Prefab176 / Scene90** 均 clean，run/preparation 为空，pending=false、
staging/unresolved/reserved=0。累计 **2385/2384** 受理/ack，唯一差额仍是旧进程的
Unknown Focus。当前 PID 95505 尚未退出，可以在租约修复后安全换包。


### 目标租约修复与双引擎控制实际通过

真正 UI5 回归复现：静默角度文本 180→529 后，Pause 按钮的对象、来源、标签、动作、
布局、clip、可用性及焦点均未变，但全 Owner generation 改变，Focus 被拒绝。
原失败为 `/tmp/m7-target-input-lease-before.log`。修复新增节点 `input_generation`，
旧 Owner generation 的严格语义保留；目标 token 绑定完整 driver/view/focus/source 与
实际目标状态，再由 Host 加入 Run/Owner/Object、区域及挂载上下文。
借用释放重获按原 token 类型复核，不偷换成新观察。

新真实 UI5 正例成功 Focus/Activate，Host/Frontend/FocusBorrow/MCP 共 **8 项不同测试**
通过，Native/wasm 检查通过。原 Owner 严格失效、目标自身标签/值/可用性/geometry、
实际焦点、区域退休、伪造 Owner 和输入后旧 token 重放拒绝均保留。
目标 token 的嵌套资源重新挂载、modal 重排和 Web 浏览器交互尚无新增专项运行验收，
不以静态完整边界审查替代它们。详细日志为 `/tmp/m7-target-input-lease-*.log`。

Bridge 与包 16 已重建签名，新实例
`9f8292d1-96b7-418d-bd01-1c9d032c7858` / PID 98073 实际启动并激活。
无源码代理从 tools/list 与实际节点发现新字段，恢复 **589/UI280/Prefab176/Scene90**。
动态播放中的 Pause 首次新观察 Focus/Activate 成功，没有全局暂停或 stale 重试。
A 倍速 1.75/定位 450 做功，B 倍速 0.5/定位 90 进气、270 压缩、630 排气，
UILabel 的速度、角度和阶段精确匹配；B 操作期间 A 一直保持暂停/1.75/450。
A Reset 后 B 仍为 0.5/630；B Reset 后 A 仍为 1.75/0。运行超过 **344 秒**诊断为空、
队列稳定、作者历史未变。停机后旧实际 Widget activate 在受理前以 stale_run 拒绝。
证据为 `phase19-report.md`、`phase19-functional-isolation-summary.json` 及同目录原始回执。

视觉布局先以公开 primitive local bounds 初摆两实体 x=-3.5/+3.5，保存 **592**，
只改平移并保持旋转/scale。Root 保持双暂停实拍后发现模型虽不重叠，但缩为很小轮廓；
因此此摆放不算视觉通过，正在依据 Prefab 实际尺度做公开作者调整。
两侧控制面板及 Engine A/B 标签完整。最终冷重开与调试仍继续，M7 未提交。


### 世界尺度视觉通过与最终冷重开

公开 Model 根节点实际 scale≈0.03。独立代理按完整公开父子关系及 T*R*S 组合，投影
各 primitive 八角求参考世界 bounds：约 [-0.082,0.001,-0.048]→[0.083,0.30045,0.035]，
extent≈0.165×0.29945×0.083；未称其为完整动画包络。仅将 A/B 平移改为 -0.15/+0.15，
旋转与 scale 保持。保存 **595** 后保持双暂停，Root Native 实拍确认两模型尺寸清楚、
不重叠且均位于中央区域，两侧控制与阶段说明完整。证据为 `phase20-report.md` 及
`phase20-effective-model-bounds.json`；没有使用源码、剪贴板或直接作者文件注入。

正常退出 PID 98073 后公开 instances=[]；同包 16 冷启动 PID 99920，公开节点集合、
完整身份、kind/label 及全部属性逐项比较 UI273 / Prefab187 / Scene96，差异=[]。
**595/UI280/Prefab176/Scene94** 全 clean，slot/图/widget/参数及 ±0.15 均保留。
当次窗口输入 gate 持续阻挡，未伪造焦点；CUA 真实激活请求多次超时，不能以请求证明成功。
用户随后说明程序已退出并要求重开，Root 确认 instances=[] 后重新开启同包，新实例
`2b3ef076-eb41-46a0-86fe-81c772a4e2ad` / PID 1123。作品再次逐项相同，实际 gate=false。
冷后 fresh Run 实测 A 播放→播放中暂停→Seek450 做功，UILabel 精确，B 停止/1/0 保持，
作者未改；原正常 Run 停止并 ack。证据为 `phase21-report.md`、`phase23-report.md` 与
相应完整比较、输入及原操作回执。

### 私有调试回执原 ID 恢复

第一次独立 debug Run 实际暂停在启动入口；首 targets 操作
`402d1a9a-debe-4c25-bd95-1cd2f90df286` 受理后读取 Busy，随后 Run 退休、进程退出，
没有取得可确认终态。此操作保持 Unknown，不 ack 或 replay；和更早 Focus Unknown 分开记录。
没有堆栈证明该退出由 Busy 导致，不猜具体原因。重开后的第二个 targets 原操作
`c19600cd-8951-4d6a-86f7-8f196458c24c` 又遇私有授权/metadata Busy。

只读审计没有发现原 receipt/context 携带 Project 守卫或暂停绘制遗漏完成唤醒。
现有 wait 对所有 Err 立即返回，不能恢复可重读 Busy。最窄修只改 Bridge 的 wait 读取循环：
在原 ≤30000 ms 预算内对 Busy/Pending 退避同一 ID，零超时读取一次；其它错误/终态立即
返回，每次仍完整重授权，不 ack、不重放意图。修改前 3 项 Busy 回归真实失败，修改后
MCP **9/9**、Native transport **4/4**、Bridge 构建及 wasm 检查通过；原全库 fmt 差异
仅在范围外 visual_regression.rs，未改该文件。

新开 Bridge 客户端后，同原 c196 操作在 **2.41 秒**内取得 Completed 并 ack，没有第二个
 targets 请求；真实任务/Invocation/lease 返回，SceneReady BeginPlay ordinal1/BeforeNode，
冻结 Scene94/Project595，作者历史未改。后续调用栈/变量/单步实际验收继续。
证据为 `phase22-targets-original-receipts.json`、`phase23-debug-targets-original-receipts.json`、
`phase24-original-targets-wait-result.json`，及 `/tmp/cell-m7-wait-busy-*.log`。


### 公开调试实际进展与异步 UI 安装诊断

新 Bridge 对原 `c19600cd-8951-4d6a-86f7-8f196458c24c` 执行一次有界 wait，
2.41 秒返回 Completed 并 ack。debug=true Run
`bprun:01a0edf2-78fd-7581-8765-0a26cca7f9aa` 在 SceneReady/BeginPlay
BeforeNode 启动暂停，真实任务、Invocation 与 lease 可读。公开 frames/variables 成功，
此时 PanelA/B 尚未创建，值为 null；不能把 null 当作脱敏通过。StepInto 到 UI.create，
StepOver 在异步边界受理后任务 Waiting。旧暂停 lease 读取被 debug_rejected 确定拒绝。
随后 StepOut 对根等待态被受理但未完成 out，Continue 受理后任务消失、UI0、Host诊断。
Root Native 实际状态栏消息为 `UiHost.Paused`；这证明受控调试的异步 UI 安装路径
仍有阻塞，不宣称完整调试通过。已安排最小真实 App/Host 暂停调试回归，修复只能针对
已选 Invocation 的一次性安装许可，不能全局打开 Paused Host/Input。
证据为 `phase24-report.md`、`phase25-report.md` 及同目录具体 targets、frames、variables、
step 与原回执。作者 **595** 始终未改变，当前 debug Run 由公开 Command 正式停机后再换包。

Mac 在 Root 展开原生调试 ScrollView 时再次锁屏。解锁后 AX 和 Native 截图已确认调试页
真实显示 Run、Owner/Instance/Invocation Waiting、暂停、继续、步入/步过/步出、断点控件，
文本默认隐藏。下方调用栈与变量行尚未完成原生像素验收；一次 Scroll 调到 PROJECT 标签，
不能声称展开成功。公开 frames/variables 内容验收与原生像素验收分别记录。


### 包 18 异步调试与解锁后的双实例

真实包 17 StepOut 后的私有回执持续 Busy。私有读回先前对冻结闭包逐资产读取，
Native Project metadata `try_lock` 在竞争时立即返回 Busy；只读资产阶段已改用同一项目、
版本和资产的有界 9 次退避，成功资产不重读，完成端的 Run/权限/版本与原回执校验保持。
原实现两项回归分别复现首次/后续资产 Busy 失败与永久 Busy 只读一次；修复后
private_readback **6/6** 通过，永久 Busy 仍明确失败，未把它吞掉。待包 18 实际 StepOut
验证，不提前宣称所有私有读回已经稳定。

原生调试面板刷新时对等待调用仍显示“启动节点边界暂停”。按所选真实任务状态更新状态
文字，Waiting、Paused、Faulted 映射专项 **1/1**；旧 Owner/Instance/Invocation 和公开
frames/variables 权限不变。包 18 已构建签名启动，作者 **595** 经公开查询完整恢复。
新 debug Run 在 SceneReady/BeginPlay 暂停，StepInto 到 UI.create，StepOver 到真实异步
Waiting；StepOut 原操作在新包首次 wait 即 Completed/ack。Continue 后无
`UiHost.Paused` 诊断，左 UI Ready，右 UI 初时 Preparing。

Mac 随后锁屏，公开运行计时 `active_seconds=54.192367554` 在相隔 12 秒观察中相同，
右区域仍空；Root 的原生工具明确报告锁屏。之后桌面连接恢复，当前 Run
`bprun:01a0ee35-29d9-7a80-9a42-56aa877147f1` 计时达到 228.2815 秒，左右 UI
均 Ready、各占实际区域，全部六个 Owner Ready、diag[]、作者历史未变。Root Native 实拍
也确认完整左右面板与两台分开的真实发动机，运行栏无诊断。因此将锁屏期间的快照作为
平台暂停观察，不把它记为已证实的右 UI 安装故障。当前 Run 仍由无源码代理完成适用
调试控制与正式停机；最终 Native/Web 限制及提交在其原回执闭合后更新。


### M7 当前交付状态与手工验收入口

包 18 的公开 Command 验收已闭合：ProjectRevision **595**、UI 作者版本 **280**、Prefab
**176**、Scene **94**，三文档 clean。正常退出/冷重开后 UI273、Prefab187、Scene96 个公开
节点的完整身份、kind、label 与全部属性对比差异为空；A/B 平移 -0.15/+0.15 保留。
隔离作品在 `/tmp/cell-embedded-m0-qa.cell`，本机原生包为
`target/embedded-m7-final-app-bundles/Cell Editor.app`。用户提供的 GLB 源文件 SHA-256
仍为 `93cc35a7f485e5de20283e5635bc3da0c1cff05ea2b2806f4f445d4fcd90544e`；
`/Volumes/App/Cell Projects/wcr.cell` 未改写。

包 18 使用真实 SceneReady→UI.create→异步 StepOver→StepOut→Continue，旧
`UiHost.Paused` 消失；Mac 锁屏时 Run 计时与右 UI 安装暂不前进，解锁后计时恢复到
228.2815 秒，左右 UI 均 Ready，六个 Owner Ready、两个实际区域各由其 Owner 占据，
诊断为空。Native 再次实拍左右完整控制面板与两台尺寸清楚、不重叠的模型。公开右 UI
RefreshTick 断点命中真实 Task；frames 显示 UI595 处理器，TargetEngine 的 Handle 和
Title 的 Text 均为非空运行值但仅输出 `{redacted:true}`。取消右 UI 调用后左 UI 任务独立
保留，两个 UI 仍挂载；旧取消租约被 `debug_rejected` 拒绝。调试 Run 已正式 stop/ack。
证据见 `/tmp/cell-m6-public-evidence/phase29-report.md` 及其中列出的原始回执。

当前已留下普通 Run `bprun:01a0ee58-7a72-79c0-8879-2539fd45f673`，双 UI 挂载、
诊断为空、作者历史未变；Codex 前台时公开 UI 输入 gate 会报告 blocked，手工验收时
需将 Cell Editor 窗口置于前台。Root 已验证原生调试面板的 Run/Owner/Invocation、
暂停与单步控件及当前所选任务状态；较小 Dock 下栈和变量正文的原生滚动像素未完成
验证，公开 frames/variables 回执与脱敏则已验证。内层 Runtime UI 的 Native AX 代理
仍未实现；公开语义动作已实测，桌面指针点击留待用户手工验收。

三条旧进程/旧 Run 的受理回执仍无法确认最终结果：Focus
`0a8e0326-f02e-4212-af3c-fe285cf16d71`、private targets
`402d1a9a-debe-4c25-bd95-1cd2f90df286`、旧 StepOut
`9783a837-145c-4f68-a472-227113b9d800`。它们都没有 ack 或重放；包 18 新操作
均取得确定终态并 ack。独立代理的作者命令构造依据来自公开工具 schema、查询与审阅回执；
协作过程中它后来见到其它代理的实现路径摘要，但没有读取源码正文或据此构造作者命令。

当前完整 App 单测 **593 通过、0 失败、22 忽略**（`/tmp/m7-final-app-full-latest.log`），
Native 与 wasm all-targets 检查、247 个受影响 Rust 文件 scoped rustfmt、381 份
Markdown、依赖政策、环境/LFS 和 `git diff --check` 均通过。完整 Project **287 通过、
1 忽略**是较早代码快照，不能冒充最新版 Project 全量结果；后续实际缺陷均保留
修复前失败与修复后通过的定向回归。实际 Web 浏览器运行与嵌套资源新目标 token 的专项 UI 操作未完成，
按验收限制列示。公开 `public_state=ready` 当前只表示 ABI 结构有效，不能证明旧端点具备
新版正式 Slot；代理已用公开格式查询发现并迁移必要 Prefab，未来可为模型补更直接的
“端点需要迁移”只读状态。原作者能力缺口计划的 E5 按用户约定不在本次实施范围内。
