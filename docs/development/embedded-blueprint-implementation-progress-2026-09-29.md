# 内嵌蓝图实施记录

用户于 2026-09-29 批准[实施计划](embedded-blueprint-implementation-plan-2026-09-29.md)，要求每个 M 阶段一个中文提交。实施基线 `interractive / 210a2386`，规划基线为 `e36049ad`。基线切换只新增此前规划文档，生产代码相同。

## 阶段状态

| 阶段 | 状态 | 提交 |
| --- | --- | --- |
| M0 公开接口与合同 | 已完成 | `ea69c1c0` |
| M1 纯定义与地址 | 已完成 | `8dd812f6` |
| M2 资源内嵌与持久操作 | 代码与自动门禁完成；原生操控待解锁 | `fc5e5e92` |
| M3 运行内核与会话 | 无窗口协议与自动门禁完成；实际宿主按 M4/M5 接入 | `90800b23` |
| M4 UI 交互 | 代码与自动整合门禁完成；原生窗口待解锁 | `a9fe2e07` |
| M5 Scene/Prefab 行为 | 代码与自动整合门禁完成；真实窗口视觉待连接 | `106fb97d` |
| M6 三入口与组合 | 代码与自动门禁完成；公开创作后半段和真实原生视觉待解锁 | 本阶段提交 |
| M7 复用与调试 | 未开始 | — |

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


## M6 当前整合与公开创作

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
