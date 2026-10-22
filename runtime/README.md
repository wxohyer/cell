# cell_runtime

设备无关的应用运行会话：Owner/行为实例、私有变量、代际对象句柄、有界事件 FIFO、
可恢复 Task、Delay/WaitEvent/HostTask、公平时间片与主动停止。不包含 Project writer、
Widget、编辑器或 GPU。派生程序和执行协议来自 blueprint，作者符号来自 blueprint_definition。

## 内置标量函数库接入

数值Function通过`numeric_function`资格化，`begin_numeric_batch`冻结参数并在正常tick预算中求值。
可靠批结果、取消/Owner退休与累计预算见[数值函数合同](../blueprint/docs/numeric-functions.md)。

RuntimeHost 将 `library_function` / `begin_library_task` 绑定到当前实例的冻结程序，检查 scope、
调用身份和库参数，再委托正式 HostDispatcher。`authorize_library_call` 对非空 capability 默认拒绝；
可信适配器按当前 scope 和确切发布实现授权，并使用 SDK 的同源签名与调用 wrapper。
Query 宿主外部状态改变后，在下一 VM slice 前调用 `notify_library_query_changed`；write 无论成功
还是返回业务失败均推进实例 epoch，因为失败不能证明先前业务效果没有发生。

`LibraryHostPolicy` 由 Runtime 推导，普通标量 write 可以在同步公开函数中调用；Host Context
必须使用 `lifecycle_effects_allowed()` 拒绝该上下文禁止的结构效果。它不授予作品写权限，
不能通过库 wrapper 绕过现有 Host 的对象身份、权限和安全点。M1 SDK 示范仅支持受控标量状态。

`complete_library_task` 复用原 ticket、完成 FIFO 和容量门禁。在消费 ticket 前核验完整输出的
稳定 PortId、类型、约束和预算；非法输出转结构化失败候选，一次接纳后终止当前 invocation。
队列满不消费 ticket，不重跑算法，后端保留同一有界结果重试交付。暂停时仅入队，不推进 VM；
停止/Owner 关闭清除候选，重复或迟到完成不能恢复旧调用。RuntimeError.library_error 保留稳定
业务错误分类、code、冻结实现和实际 SourceLocation，不依赖解析错误字符串。

真实 SDK 的 compute/query/write 经 RunSession/RuntimeHost 的测试与 Task 受控回执测试分开。
Native／Web 后端、作者节点和导入 GUI 由应用组合根拥有，完成状态与实际验收见
[函数库 M6 方案](../docs/development/blueprint-function-library-m6-plan.md)及其各版证据；
Runtime 的票据／预算测试不替代这些应用验收。

## 启动与所有权

`RunSession::new(RunLimits, ExecutionLimits)` 创建新 RunId。解析器先以 `freeze_resources`
一次冻结完整确切资源清单，Owner 准备后不允许增补 latest；资源绑定、变量覆盖、事件和 Host
输入/输出中的 Resource 均查清单。纯蓝图没有资源时可省略这一步。创建 Owner 后可以登记静态对象、
解析绑定、登记实例；`mount_owner` 先经 HostDispatcher prepare/mount，再进入 Ready。
失败会 retire 候选。实例登记检查冻结资源、局部作者身份、对象类型和代际，以及完整 Host spec。
静态宿主可显式调用幂等 `prepare_owner` 先建立上下文，再准备候选、对象和绑定；
`mount_owner` 复用已准备上下文，旧调用方仍可由它自动准备。准备失败会清理整个候选子树。
随后调用 `start_startup` 或 `start`；业务输入在 Owner Ready 后用 `emit` 进入队列。

Handle／Resource 变量允许 `None` 默认与空覆盖，保留空值直到明确注入真实引用；空值不会生成句柄。
Host 的 Handle／Resource 参数仍要求真实引用，并继续校验代际、生命周期及冻结资源清单。

纯蓝图应用用 Application Owner，并在外部输入关闭后 `seal_external_sources`；无任务和事件
即进入 Completed。Ui/Scene/Prefab Ready Owner 保持外部来源，静态界面不会因没有行为任务立即
退出。作者变化只 `mark_source_stale`，切作者标签不影响会话；项目关闭或权限撤销由组合根 stop。
UI/Scene 实际宿主由应用组合根实现；此包只拥有 prepare/mount/retire 与类型化操作协议。

纯蓝图子实例使用 Blueprint Owner，保持真实 parent 链和独立 Instance。应用宿主的
`blueprint.create` 先登记 Preparing 候选，`blueprint.start` 再挂载并触发一次 ready；
公开属性初始化、函数/任务调用沿用同一实例绑定和公开 ABI。`blueprint.close` 经原关闭
协议后序清理子树，Ready 子实例发送 `blueprint.closed`，未启动候选静默退役。
Blueprint Owner 不算外部输入来源，纯计算完成后不会因保留子实例而永久运行。

## P6 共享执行索引

每个 RunSession 按精确 `Arc<CompiledProgram>` 的指针身份复用不可变
`PreparedProgram`。缓存强持有 prepared，prepared 强持有原程序；不按 Asset／Definition
ID 合并不同冻结版本，也不在可变程序公开字段上附加无失效缓存。实例登记先准备候选，
完整校验 Host、绑定、变量、来源与断点，预检全部实例存储后才原子发布缓存和实例。
登记失败不留下缓存项或实例；两种登记入口均计入候选绑定值的完整费用。
准备阶段将 Run 剩余容量扣除缓存记录预留后传入 Core 索引预算，在分配索引目录前
逐项检查；Core 的 16 MiB 上限仍生效，预算拒绝保留 Runtime Budget 错误分类。
Core 验证 scratch 默认另有 32 MiB 瞬时 reservation，在任何 validator 前预检；
它不是保留在 Plan 内的索引费用，也不按调用重复计入共享缓存。

Run live-bytes 对每份共享索引及缓存记录保守计费一次；Invocation 的 `retained_bytes`
继续只计私有累计数据。普通入口、事件扇出、公开 Task／同步 Function 和生命周期同步
关闭均复用 prepared 构造，不随新调用或新帧重复构建索引，也不逐 handler 累计共享费用。
调试来源策略与作者节点目录读取同一 prepared 索引，不推进 VM 或重建作者权威。

`live_bytes`／`retained_bytes` 是保守的逻辑数据与显式结构 reservation，不是精确物理
堆内存或进程 RSS 计量。Scheduler 的固定任务／队列／等待记录另受 RunLimits 的数量上限
约束，不能用固定任务记录费用替代 Core 内所有私有子帧和动态 Legacy 入口目录的累积预留。
共享 Plan 与冻结代码不逐帧重复计费；私有结构预留也不能随等待、子调用或返回而重置。
Core 已统一预留 VM 控制结构、三个 RunBudget Arc、根帧／Vec、子帧容量增长和 Legacy
动态入口目录／端口克隆；Runtime 直接使用这些私有费用，不额外收取根控制结构费用。

已完成任务的观察 FIFO 保留原条数、内存压力驱逐与 `take_completed` 消费规则；它不是
待恢复 VM 的完成票据。每项入队复用完整 `values_bytes` 费用并保持值不可变，私有队列在
入队、驱逐、Owner 退休、消费与 Stop 时同步总费用，`live_bytes` 不再逐次遍历历史结果。
总和溢出仍保守饱和计费；删除饱和队列项目时从保留的单项费用恢复，避免减法低估。
该缓存不改变真实 Bytes 所有权、冻结资源校验、任务调度或任意预算门禁。
每项额外保存一个 `usize`，默认 4096 项在 64 位平台最多增加约 32 KiB 固定费用记录，
不复制完成值。2026-10-22 的 277 项 Runtime 回归、显式计账 CPU 对照及 wasm 检查已通过；
完整课件的窗口交互和帧率验收仍单独进行，见[运行性能记录](../docs/development/engine-runtime-performance-2026-10-21.md)。
已明确的控制、数据、单值及 prepared 索引／scratch 预算错误按精确 Core 错误文本转换为
Budget，其他协议错误保留原文；公共调用的 scope 校验仍保持原协议分类。

Owner 退休取消旧调用后释放实例引用，回收只剩缓存引用的 prepared；执行步结束再次
清理 Host dispatch 期间暂时保留的最后引用。Stop 回收未使用索引，新 Run 不继承缓存。
专项回归位于 `src/tests/debug_execution_p6.rs`，用缓存项数、费用、精确 Arc 与 Weak
生命周期证明共享、版本隔离、失败原子性、预算边界和回收，不使用计时阈值或全局计数器。
Runtime 回归与 wasm 编译不替代完整应用或浏览器验收。

真实取消在公共调用关系和 VM 帧清理前，从已存在的确切任务捕获 Cancelled 终态；
调试取消、通用取消及公共票据取消共用既有历史字节／条数 reservation 与首次记录规则。
捕获不执行 VM、不合成调用或恢复退休帧，禁用捕获不保留记录，Owner 关闭和 Stop 仍清理历史。
Faulted 的首次记录不被后续取消覆盖，Host 取消次数和公开回执清理顺序不因捕获而改变。

2026-10-12 Core late fix 后定向验证：
`cargo test --locked --offline -p cell_runtime --lib` 144 项通过，其中新增 P6 回归 20 项；
`cargo check --locked --offline -p cell_runtime --target wasm32-unknown-unknown` 通过。
既有 FIFO、公平时间片、同步关闭、公开调用、P5 StopWorld 与 Host 边界回归保持通过。
两处旧容量 fixture 保留原绝对容量拒绝，并将原 1024／128 字节增量放在已计费基础结构之后，
原捕获原子性与 Host 效果前预留断言不放宽。

App 的 `ui::debug_execution_p6_tests` 行为矩阵 9 项通过（排除全部 `p6_keep_`），包含真实
child invocation 的 Cancelled 历史、Completed／Faulted 即时只读状态、嵌套 Function／Task、
共享代码冻结来源及作者权威保持。此前 136 项仅为 Core late fix 前的历史证据；
完整 App／workspace 门禁及重新构建后的 Native／Web 实际验收由应用整合阶段另行记录。

## Host 输入与关闭

宿主把复制出的设备无关意图交给 `host_event_routes`／`emit_host_event`，传入当前
InstanceHandle、正式 Host event 名与可选精确 `LocalSource`。查询返回各声明 EventId 和
稳定 PortId 参数，发送接受这些参数的并集。同一 EventId 可对应不同 Widget；Host 输入
只派发匹配的 handler，普通 `emit` 继续声明事件广播，WaitEvent 也继续按 EventId 广播。
一次输入的全部事件封装与 handler／waiter 扇出先预留容量，失败没有部分接受或执行。
大于整帧 `events_per_tick` 的输入组被拒绝；剩余帧容量不足时整组推迟到下一帧。
`observe_instance` 返回来源、Owner 状态、故障与任务计数；不返回作者资源或变量写入口。
`invalidate_host_state` 只增加实例查询缓存的 generation，宿主数据变化且没有 handler 时也调用。

`close_owner` 先将子树置为 Closing，取消旧任务和输入，然后按子树后序执行一次正式
owner 生命周期清理（UI 为 `ui.unmount`，Scene／Prefab 为各自 `closed`）。未 mount 的
候选静默退休。暂停时仍清理；清理共用 frame_steps 和分配预算，禁止 Delay、WaitEvent、
Yield、HostTask、CallTask 与递归生命周期操作，故障也最终退休全部对象。`destroy_owner`
保留候选失败时的静默清理，`stop` 使用正常关闭。迟到输入和任务结果不能复活旧对象。

HostDispatcher 的 `safe_point_required` 表示待安装生命周期效果：VM 保存 HostCommand
结果并 Yield，调度器停止整个 tick、保留 Owner 同步段；组合根在 borrow 外安装效果，
下一 tick 才继续。同步关闭忽略此前的业务安全点，仍拒绝新的递归生命周期。暂停期间
`mount_owner` 返回 Paused，不改变运行状态或调用 Host mount。

## 调度

事件在接受时分配递增序号，参数按稳定 PortId 固定。每个 Owner 保留 active_sync 与 ready FIFO。
Yielded 仅让出时间片，同 Owner 下一事件不能插入尚未结束的同步段；显式等待才释放同步段。
其他 Owner 采用轮转，单帧步数和每 Owner 时间片均由 RunLimits 声明。

WaitEvent 为一次性广播订阅，注册 barrier 是 last_enqueued_seq；排队的旧事件不会重放。
派发前预留全部处理器与 waiter 扇出，按处理器声明顺序和订阅顺序发布；容量失败没有部分投递。
跨实例 Emit/Wait 仅能访问目标声明的 public_events。私有变量始终通过当前 InvocationScope 实例读写。

Delay 使用活动时间；Pause 不推进计时器。HostTask completion 绑定完整票据，一次消费；暂停中
可以保留结果但不执行。销毁 Owner 清理子 Owner、任务、订阅、计时器、票据和对象；迟到结果
不能使对象复活。FakeClock 可精确推进，拒绝回退与溢出。

## 运行消息

Print String／Console Log 的整批消息经 `HostDispatcher::publish_messages` 交给应用。
Runtime 先核验活跃 Invocation 的完整 scope、effect call、冻结 Program 的 Owner／Graph／Node
来源和 SourceMap，再对最多两条消息的整批协议及载荷计费；任何一条失败均不交给接收方。
VM 继续拥有每调用消息数量和累计数据预算，消息不会写作者资源、历史或 Runtime 私有变量。

应用负责有界 Screen／Console 展示及过期；Kernel 不保存正文。消息 Debug 对文本和 key
脱敏，公开观察默认只提供计数与身份，不能把显示正文自动带入 MCP。程序执行不旁路输出
stdout；旧 Executor 的直接调用保持原有日志行为。

## ApplicationScope 服务与回执

HostDispatcher 在异步效果开始前用 `task_lifetime` 声明 Invocation 或真实
`Application(OwnerHandle)` 生命周期。Application 必须 Ready、属于同 Run 且为发起 Owner 的
祖先；服务及失败回执空间在效果前计入总 Task／内存预算。缺省仍为 Invocation，应用组合根只对
正式导航操作选择 ApplicationScope。

`service_wait(ticket)` 返回确切 origin、Application 代际及回执状态，供候选安装前复核。
发起 UI 或 Invocation 退出时 `DetachReceipt` 只撤销返回等待，已接受服务继续由 Application
持有；Application／Run 退出时 `CancelWork` 取消宿主工作并回收记录。宿主必须按该 disposition
清理自己的候选，不把已销毁的 origin 当作仍可执行的 VM scope。

`complete_service_task` 消费一次宿主结果：调用方仍活跃时进入原 HostTask FIFO，暂停或队列满时
返回 Pending 并有界保留；调用方已经退出时返回 Detached，不复活原任务。Pending 表示结果已
接受，宿主不能重新安装候选或再次提交该结果。旧 Run／Owner、重复或已消费票据明确拒绝。
`observe.service_waits` 包含还未完成的服务；无窗口应用存在服务时不会提前 Completed。

`observe_owners` 提供 Owner／Instance 的完整运行身份与父级目录，
`observe_public_interfaces` 只读取声明的公开接口及 variable-backed Property，Preparing 只给
签名。两者不提供私有变量读取或作者写入口；外部工具仍由应用重验冻结闭包权限、精确会话
代际，并按敏感策略脱敏 Text、拒绝受保护 Widget 值。

## 冻结版本的公开接口

实例在 Preparing 期间通过 `attach_source_resource` 一次登记完整 FrozenResourceRef。
`resolve_public_endpoint` 同时匹配调用方已编译的 import、完整 QualifiedInterface、稳定端口签名、
目标实例代际和精确冻结版本。历史 pin 与 current 同时在场时不会仅凭作者 DefinitionId 误选实例。
接口值允许声明的标量、受控集合及公开 Owner／Instance／Slot 句柄；私有对象、HostTask、动态 Object 与 Resource
不跨越该边界。

Getter 只读取目标公开的 variable-backed Property。Function／Command 在目标 Owner FIFO 中
执行同步程序，使用稳定 PortId 返回票据结果；禁止到达等待、跨调用或安装生命周期效果。
Ready Property setter 同样经过目标 FIFO。直接父 Owner 对 Preparing 子 Owner 的公开 Property
setter 则原子注入变量并完成调用方票据，使 `UiCreate → 注入目标 → UiMount` 可以继续；准备期
Getter、Function、Command、Signal 均不开放。跨 Owner Task 仍属于后续能力。

公开 Signal 订阅由 Owner 生命期管理，foreign export 端口明确映射到接收实例的本地 Event 端口。
每个信号形成新事件与调用，共享普通队列、扇出和分配限制。关闭源或接收方立即撤销订阅。
票据结果、请求、订阅和载荷计入会话内存；队列暂满时保留结果，输出超预算返回有预留空间的失败。
目标关闭或返回句柄在等待期间退休时，活跃调用方收到失败；关闭调用方同步回收待定结果与票据。

`report_host_install_failure(scope, message)` 只匹配确切安全点 Yielded 的 InvocationScope，
以当前节点 SourceLocation 记录 Host 故障并退休该调用，保留已经挂载的其他 Owner。
重复、退休或不匹配的 scope 返回 InvalidHandle，不能故障到另一调用。

## 共享代码与实例端点

`register_instance_plan` 接受冻结 `InstanceBindingPlan`，将代码的
`DefinitionSourceKey` 与宿主的 `BindingOwner {project,asset,slot}`、endpoint source 分开。
同一 `Arc<CompiledProgram>` 可用于多个 UI／Scene／Prefab 实例；局部对象和变量默认、覆盖、
公共 import 都由各实例计划精确解析。代码和端点的版本、类别、完整 slot 身份分别核验；
不改共享程序的 SourceOwner，也不把宿主 ID 伪装成蓝图库源码。
`observe_public_interfaces` 返回宿主端点 qualified 身份，`declaration_source` 保留代码声明来源。

跨 Owner Task 经原目标 ready FIFO 和 HostTask 回执运行，参数与结果使用多个稳定 PortId。
每个 callee 是独立真实 Invocation，不把它的图压入 caller 的 VM 栈；
`observe_public_calls` 只提供 caller effect、target 和 ticket 因果关系。
关闭 caller 取消 foreign callee 等待；关闭 target 给存活 caller 失败回执。
暂停保留完成结果，容量不足有界等待，不执行或重复提交宿主效果。

受控 Array／Struct／Enum 值按完整冻结 TypeKey 验证；每个接收实例以自己的 TypeTable
复核结构。所有 Handle／Resource 边界递归检查深度、节点数、逻辑字节、冻结清单与生命周期，
共享 Arc 不减免载荷预算。公开接口递归禁止私有对象、动态 Object、HostTask 和 Resource。
公开 UI Slot 是单独登记的能力：Preparing UI 用 `declare_public_slots` 登记真实 frozen UI 源，
Ready 后 `public_slot` 才可取用；猜测 slot、不同来源、旧 generation 或关闭 Owner 一律拒绝。

## 真实 VM 调试

调试复用唯一 Scheduler 与 ProgramInvocation。`debug_pause` 产生完整 scope、暂停代际、
查询 epoch、Host generation 的 `DebugTaskLease`；`debug_targets` 返回有界任务目录。
`debug_control` 支持 Continue／StepInto／StepOver／StepOut／Cancel，
`debug_advance` 仅推进所选真实 VM，保持 Run Paused，不派发其他 Owner、输入或计时器。
CPU Yield 保留同步段；异步 Waiting 保留原 Delay／Event／HostTask 与真实暂停游标。
Continue 才恢复普通调度。另一个任务占用同 Owner 同步段时不允许调试重排。

`debug_frames`、`debug_frame` 和 `debug_variables` 只读选定暂停现场，按显式条数和字节
预算返回真实参数、栈、临时值、lexical locals、实例变量；不为观察重新求值。
帧租约不得跨 Invocation；代际／query epoch／Owner 改变后旧租约拒绝。
这些私有接口供已授权调试适配器使用，不能拼入公开 observe；适配器必须对受保护文本脱敏。

`debug_pin_sites` 返回冻结程序实际映射的作者 Pin；`debug_watch` 校验完整帧租约与
`SourceLocation`，只读取 VM 已有值，区分 Cached、NotEvaluated、Unavailable 与 Truncated。
`debug_variable_sites` 提供私有变量身份与类型目录，不执行程序。参数绑定可以映射真实作者 Pin，
不能制造另一套执行位置或为查询求值。

Runtime 的 `DebugCapturePolicy` 缺省完全关闭，不预留历史或捕获预算。应用可在创建 Owner 前
调用 `set_debug_capture_policy(DebugCapturePolicy::editor(), DebugHistoryLimits::default())`。
Editor 策略保留每 VM 至多 128 条／32 KiB 轨迹，故障至多 16 帧、64 值／16 KiB；
`DebugHistoryLimits` 缺省为 32 条／2 MiB。安装策略先预检全部 VM 的已计费捕获增长、
会话 live-bytes、调试代际与查询 epoch，再统一更新。VM 捕获预留与 Runtime 终态历史
预留分别计费；历史预留始终计入 `debug_bytes`，故障时不临时申请新的执行预算。
正式 start、startup、事件处理器与公开 Task 均继承策略；同步公开 Function／Command
也继承有界捕获，但不获得交互暂停。同步 Owner 生命周期清理不启用捕获，仍只输出
有界 Runtime 诊断；关闭即退休历史，不提供关闭后的生命周期现场。

`debug_trace` 只读真实 VM 轨迹；`clear_debug_trace` 不推进程序、不重置累计序号，
增加 query epoch 使旧任务／帧租约失效，重新取 `debug_selection` 后继续查询。
待安装效果存在时拒绝清除，避免使已经接受的安装许可失效。关闭 trace 的策略可以保留
`capture_faults: true`；历史中已经捕获的终态轨迹保持不可变。

Scheduler 移除 Completed／Faulted VM 前，把启用的轨迹与故障现场复制到有界私有历史；
会话分配超限、选定 VM 终态、Host 安装失败与安装 panic 均在 cancel 清帧前捕获。
Runtime 历史不是第二执行器，读取不调用 Host、不重放效果。当前记录先在预留容量内
取得空间，再按 FIFO 淘汰旧记录；正文、容器、名称、值和摘要均纳入保留计量。
`debug_history(limit)` 返回实际保留的完整目录，显式 limit 不足时返回 Budget。
`DebugHistoryLease { scope, generation }` 是独立不可变现场身份，不能跨 Run、Owner、
Instance 或淘汰后的记录复用；实例 Faulted 后仍可读取，关闭 Owner 或 stop 清除并退休。
会话进入 Faulted 也不使仍存活的完整 Owner／Instance 身份失效，历史接口继续只读；
启动、调度、暂停／继续和实时调试控制仍拒绝 Faulted Run。当前会话 Faulted 路径是
Owner 退休期间 query epoch 耗尽：目标子树按原关闭协议退休，其他 Owner 的现场仍可查。
`debug_history_trace` 与 `debug_history_fault` 按请求条数／字节复制现有历史，不重新求值。
完整冻结代码来源与实例 endpoint 来源分别保留，不以作者 DefinitionId 混淆版本。

故障时同时冻结实例变量，最多 64 条／16 KiB，并与 Core 故障帧和 Pin 共用策略的
值条数及字节上限；变量最多占可用值数的一半，为实际 VM 现场保留容量。
`debug_history_variables` 仅对这份不可变副本分页，返回实际页 bytes、next_offset、原始
total 和 truncated；不会读取后续 live variables。摘要和故障变量同属私有调试数据，
适配器必须授权与脱敏，不能接入公共 observe。请求预算和已捕获容量不足均显式截断或报错。

所选 effect 执行时，`HostDispatcher::debug_step_enter/leave` 只临时放行完整选定 scope；
不得切换整个 Run 到 Running。实际 Host plan 经 `debug_install_identity` 返回完整
scope／EffectCallId／可选 ticket，Kernel 产生不可构造、不可克隆的 `DebugInstallPermit`。
`with_debug_install` 单次消费许可，安装期间 `debug_is_installing` 只匹配该身份；
完成后只确认原 VM effect，不推进后继节点。Run 保持 Paused，其他 plan 不能混入该许可。
未安装前拒绝继续，安装失败仅故障该调用；异常路径清理临时授权。

## 预算与观察

RunLimits 完整声明 Owner、Instance、Object、Binding、Task、Waiter、Queue、Variable、内存、
单帧步数、分配增量和诊断容量。默认值是 M3 初始配置，不替代 VM 每调用的 100,000 步、64 层、
16 MiB 累计数据和单值 1 MiB 上限；等待和子调用不重置调用预算。
会话内存对 VM 的累计已计费数据保守计量；任务结束回收计量。结果与诊断使用有界保留，过长诊断仅截断显示正文，不截断作者 Diff。实例连续故障达到
`instance_faults`（初始值 3）或完整事件扇出预算失败时进入 Faulted，取消其任务/等待，
其他实例继续；`observe.faulted_instances` 明示该状态。

`observe` 返回运行状态、计数、活动时钟、来源过期标记与定位诊断；`take_completed` 取完成结果。
诊断窗口附带累计 `diagnostics_total`，消费者按总数读取增量，环形窗口满后重复的同文诊断仍有独立位置。
`report_host_failure` 校验确切活跃 Instance 后将 Adapter 错误送入同一有界诊断窗口，不调度程序或修改作者状态。
观察不读作者正文、不产生项目历史。公开 API 错误保留 RuntimeErrorKind；时钟、预算和无效句柄
不会被静默当作成功。

## 验证

```bash
cargo test --locked --offline -p cell_runtime
cargo check --locked --offline -p cell_runtime --target wasm32-unknown-unknown
```

FakeHost/FakeClock 无窗口验证 FIFO、实例隔离、Yielded、公平、广播、暂停、取消、票据及代际。
编译通过不代表真实 UI/Scene 宿主已对接。

单实例断点策略安装先校验作者节点目录、可选冻结来源版本、全部受影响 VM 和总容量，
并预先检查 generation 增长；任何失败都不会先给前面的任务安装部分策略。
VM 的策略索引增长计入 Run live-bytes 门禁。

`set_debug_source_policies` 按完整 `DefinitionSourceKey` 原子替换来源策略批次，预检所有
受影响程序、VM、代际和预算；现有及后续实例继承对应策略。空批次清除来源策略，
显式实例覆盖保持独立，`clear_debug_policy_override` 恢复继承。目录查询分别提供
真实冻结代码来源与作者可执行位置，个人持久化仍由应用的项目用户状态服务拥有。

`debug_control_with_granularity` 与原 `debug_control` 共享租约、暂停和安装许可校验，
可为单次真实暂停后的单步选择 Node 或 Checkpoint。GUI 使用 Node，旧接口按接受时的
策略执行；断点重绑定不改变正在执行请求的粒度，也不制造实例覆盖。
`arm_debug_startup` 武装启动 VM 的 Node 暂停并保留来源断点。应用接口和验收边界见
[个人断点契约](../docs/architecture/blueprint-personal-breakpoints.md)。

## P4 验收更新（2026-10-12）

当前验收状态见[分阶段实施记录](../docs/development/blueprint-debugging-implementation-2026-10-11.md)，
此前 P4 Native 待补的说明以本节为准。Core 与 Runtime 各 98 项 lib 测试通过；
真实 App／ProjectSession 的保存重开与只读定位回归通过。Native 成功案例确认监视
不求值、单步后缓存 22、最终输出 30；除零案例确认任务移除后三层帧、故障时变量／
Pin 和有界轨迹仍可读取，原任务不可继续，Stop 清除检查现场。
Web 只有 wasm 编译证据；跨实例同步恢复、异步来源及 Host 边界增强仍属于 P5。

## P5 跨实例调用与因果来源

公开 Function 采用独立的 `new_public_synchronous` 模式，可保留真实 VM 现场并调试，
但不能等待、启动 Task 或安装生命周期边界。原同步生命周期清理仍禁止取得调试暂停。
同步公开调用保留 caller 的 Owner 同步段直到确切返回回执被实际消费；同 Owner 的
真实同步后代可以继续该段，无关事件不能插入。Into/Over/Out 使用同一 Scheduler
转移到真实 callee 或恢复 caller，目标 FIFO 前驱不能在 StopWorld 中被跳过或擅自推进。
全局 Continue 解除因选择变化而停放的实际 Core 暂停，不执行效果或推进时钟。

`debug_call_chain` 和 `debug_wait` 校验所选完整租约，只读返回真实调用关系与
Delay/Event/HostTask 等待。Task 来源不是同步栈帧。终态历史有界捕获双方冻结代码与
端点来源；公开回执入队后仍保留 Runtime 归属，实际消费或取消才回收，不能误送平台取消。
暂停中的 Host 访问匹配确切单步或安装 scope；效果及取消连续 panic 时也收回临时能力，
取消不重试。实现与平台证据分别见[跨实例调试契约](../docs/architecture/blueprint-debug-calls.md)
及[实施记录](../docs/development/blueprint-debugging-implementation-2026-10-11.md)。

## M3B 运行期 Bytes（2026-10-14）

`RunSession` 私有 `BytesIssuer` 是本会话唯一发行权威。`bytes_input` 接受当前完整 Owner，
`pin_bytes` 返回执行读取 pin；同 Run/Owner 公共 ID 的外部 issuer 仍因物理权威不同被拒绝。
输入、变量、事件、Host、locals、Library Task 完成及普通/调试恢复都递归核验接收 Owner；
公开接口递归禁止 Bytes。Bytes 变量可以有未注入的 `None` 槽，读取它返回 NotReady；
它不是空 buffer，也不能用作库输入。Bytes 不进入作者默认值、参数或作品编码。

默认单块 8 MiB、居民实体 32 MiB、staging 32 MiB、物理峰值 64 MiB、对象/pin 各 4096。
`new_with_bytes_limits` 只接受收紧的有限配置。每个值集合累计 Bytes 逻辑长度最多 16 MiB；
VM 独立累计处理量上限 128 MiB，计真实参数、guest 输入、同步/异步输出和返回边界。
原 scalar 单值 1 MiB、队列控制载荷 1 MiB 与 VM 私有保留 16 MiB 保持。
Run live-bytes 加入唯一居民、staging、copy/control reservation 与元数据；pin 的正文是
居民实体的子集，不重复计费。clone 只保留实体；正式容器接纳仍校验控制槽与逻辑聚合额度。
`reserve_bytes_copy` 在实际复制或候选控制结构分配前预留费用，Drop 后归还。
所有申请新 reservation 的 Runtime API 使用独占会话借用。

`prepare_library_task_bytes` 只接受真实 suspended Library Task 的确切 ticket，输入 pin
在原 VM dispatch 时取得，调用方不能提供 scope 或替换输入。`LibraryTaskBytesPermit`
保留冻结 binding、输入 pin 与未发布输出：`reserve_library_task_output` 预留各稳定 PortId，
`write_output`/`seal_output` 填充 buffer，`seal_library_task_outputs` 冻结完整 scalar/alias/staging
候选。`complete_staged_library_task` 先校验所有端口、类型、长度、实际 Owner、完整 ticket、
冻结 binding、居民/控制预算及原 FIFO 容量，然后一次 `transfer_batch`，替换预先准备的
输出槽并消费 ticket。提交段不再建立字符串 key 或第二个可失败完成门。
`RetryableNotAccepted` 保留同一候选，容量恢复后只重试交付；`Accepted` 不可再次提交。
拒绝、迟到与取消清除未发布 stage，执行 input pin 直到真实后台执行退出并 Drop permit
才释放。Owner Closing/Destroy、Stop 和会话 Drop 立即撤权；已持有 pin 的物理数据继续
计账。完成值按实际 Owner 清退，关闭其他 Owner 不删除仍活跃 Owner 的完成结果。

同源 Native/浏览器回归位于 `src/bytes_tests.rs`，覆盖实际 VM 输入→Task→返回与下个 Task、
完整权限身份、整批坏输出、队列重试、暂停/关闭/Stop、物理 pin 生命周期、嵌套接收边界，
以及 8 MiB 成功与 scalar 1 MiB 保留。此 Runtime 阶段不构成 SDK buffer profile、Native/Web
压缩 guest、Editor 导入、接线或保存重开验收；这些属于后续 M3C/M3D。

## M4A 类型来源边界基线（2026-10-14）

Core 的 `TypeKey` 现在持有显式 `TypeSource`：既有 Definition 完整冻结来源仍为 Copy，
Library 来源持有完整、不可变且有界的共享身份描述。`TypeKey` 与 `ValueType` 使用 Clone；
Runtime 在验证与转换时借用类型，只在实例/调试返回值真正取得所有权时克隆，
不克隆持久 ID 或把 Library 伪装成 Definition/FrozenResource。

M4A 基线 Runtime **没有可信冻结库类型 manifest**；下述默认拒绝策略由 M4B 的可信冻结入口扩展。Core synthetic Library 类型证明布局与
完整身份，不授予 Run 使用权限：两种正式实例安装入口在共享 prepared 缓存查找前拒绝
Library 来源，包括类型表成员、变量/locals、入口/事件、Host spec、公开签名、节点 kind/
Pin 类型、常量值和嵌套 SubGraph。扫描只借用正文，按既有有限 scratch/graph 上限工作，
用图 allocation 身份避免别名 DAG 放大；该身份只用于去重，不用于类型身份或授权。
未通过安装不发布实例或新缓存，也不会保留不可信 Library source backing。

入值的有界递归仍逐层核验 Definition 的真实 FrozenResource；遇到 Library 立即拒绝，
不走 `Library => Ok` 或生成假资源身份。Owner/public/local/resume 边界共用同一检查。
既有 Definition 复合值中的 Handle、Resource 与 Runtime Bytes 保留原真实作用域、
冻结清单和退休校验，安装时不额外改变 Definition 资源政策。

Core 的 source backing 由 `CompiledProgram::type_source_bytes` / prepared shared index
按实际 Arc allocation 有界去重、计费一次。Value visitor 只收引用槽/TypeKey 结构费用，
不按每个别名重复收同一 source 字符串。M4A Runtime 拒绝 Library，所以没有新增
Run source ledger、库类型注册 API、作者格式或公开接口协议。

同源 Native/wasm 回归在 `src/type_source_tests.rs`：synthetic Builtin/Wasm 类型经两个安装
入口均拒绝，手工种入 generic Core prepared 缓存仍不获得权限，kind/签名中的来源不能
藏在 scalar Pin 投影中；值、公开、local 与恢复拒绝 Library，Definition 的混合
Handle/Resource/Bytes 及 Owner 退休保持。M4A 验证不包含可信库类型执行；M4B 的 Runtime 接纳规则见下节。Native/Web guest、GUI 和保存重开需要各自阶段的正式验收。


## M4B 可信库类型接纳与 canonical 值（2026-10-14）

`LibraryTypeClosureCandidate { source: Arc<LibraryTypeSource>, library: Arc<LibrarySpec> }`
只携带候选。`HostDispatcher::authorize_library_type_closure` 默认返回 Permission；正式 App
必须从实际冻结 catalog 重算完整 source、发布目标/包 provenance 与 types 布局再批准。
元数据 factory、guest 自报或 Arc 指针均不授予权限。`freeze_library_types` 只能在 Preparing、
尚无 Owner 时调用一次；最多 64 个 source，目录控制费用最多 1 MiB。无 callable 的类型构造
同样需要该入口；激活后不能追加 latest。Runtime 不依赖 SDK，SDK 仅用于测试生成 digest。

私有 manifest 保留 source/spec 的 Weak、有限 TypeId 证明及弱引用 allocation/header 费用。
调用方必须在整个 Run 保持原冻结证明的强引用；Weak 失效直接拒绝，不能重造或回退到 latest。
两种安装入口在共享 prepared 缓存查找前核验 source 的完整内容、真实声明布局及所有 program
类型 payload。generic Core prepared 缓存不提供 Runtime 权限。Definition 的安装政策不增加
新的冻结检查，入值时仍逐层核验真实 FrozenResource 与 Handle/Bytes Owner 边界。

动态入值先借用 Core 无堆、有限 dry scan 核验整批，随后预约实际 retained/copy/temporary
费用以及必要投影容器，最后才 prepare/materialize。普通 String 确有复制费用；同类型的 owned
值直接移动，已 canonical 的 typed backing 复用。独立但完整内容相等的 LibrarySource Arc
规范到**接收 Program 的实际 TypeTable key**；两个 Program 可持有内容相等但不同 allocation，
指针只检查规范后的物理来源，不是跨 Program 的类型身份或授权依据。变量/默认值、start、
事件、Host 与 Library 返回、FIFO completion、普通与 debug resume、公开调用/Property/Signal
都使用该接收规则，Definition 容器内的 Library 子值也递归规范。

Prepared cache miss 使用 Core `preflight_cost` 先算 index/scratch/source 费用再预约，候选信用
贯穿默认值/override 规范，到缓存与实例的原子发布门转换为正式 storage 费用；cache hit
复用原目录。source backing 由 prepared shared index 按本 Program 的实际 Arc allocation
有界去重一次，跨 Program 共享同 Arc 仍按每 Prepared 保守计费；不会按每帧或值别名重复计费，
也不引入另一份 Run source registry 或可执行 TypeTable。manifest 的 Weak 控制费用到 Stop 清退。

公开 endpoint lease 的私有不可变 payload 由 Arc 共享。resolve 使用可变 Run，预算允许后只复制
一次完整 raw signature/spec；其 Run guard 保留实际控制正文和所持 source backing，直到最后
一个外部/内部 lease 别名释放。它可以在 Owner 退休后保留物理 backing，但已经不能访问；Stop
同样撤销逻辑权限。源费在 Prepared 与仍存活的 lease 同时存在时保守重复计费，防止 prepared
清退后 lease 成为最后 source 强引用时漏账。`validate_endpoint` 借真实 frozen export，纯同步性
查询使用无堆 borrowed view。Property 返回规范到 caller 的 Program；Library signal 在首个
队列写入前准备所有 receiver 候选。Bytes 仍禁止跨 public 接口。

`src/library_type_tests.rs` 在 Native 和实际浏览器使用同源测试：默认 Permission、freeze 时序、
伪布局与过期 Weak、完整 identity/source map 反例、两个接收表、20 次变量别名更新不累计源费、
默认值/Definition 嵌套/事件、真实 suspended HostTask 与 FIFO 重试、Property receiver 与 20 个
lease 别名最后释放、预算拒绝时零 signature clone/零 prepared 构建，以及没有 required library
call 的实际 ArrayMake 执行。此 Runtime 接纳阶段不构成 Named SDK/guest profile 或 GUI 验收。

### M4C1 数值合同接纳

冻结Library布局逐成员比较numeric，删去/放宽也不能通过同Source。Definition的显式数值
合同走同一Core dry→reservation→materialize，来源授权仍由原门核验。BindingPlan初值与
public信号projection/fanout信用覆盖numeric；所有实际receiver先校验完整候选，随后才enqueue。
数值预扫描沿同target/event和有效endpoint规则跳过退休订阅，不让其他source的faulted订阅
阻止当前信号。typed WASM/SDK执行与GUI仍属后续验收。

## M4C2C typed Library Task permit

Runtime在原VM dispatch通过实际Program类型表和manifest检查后捕获source-less输入候选，
在复制前预约control/copy费用。`prepare_library_task_typed` 只接受原suspended ticket，
`take_library_task_typed_inputs` 复核scope后一次move输入；调用方不能提供或替换原参数。
`LibraryTaskTypedPermit` 保留实际binding、输入credit及一份未发布候选。

输出stage先检真实receiving Source/layout与全tuple，预约物化和临时费用，再通过Core
投影和原值验证；错误沿原LibraryCallError attribution，expired output proof也能交付失败
回执。最终完成复核ticket/Owner/binding与manifest，原FIFO满时保留同一candidate/credit，
未clone或重跑算法；容量可用后沿原commit_completion一次发布。取消/Owner退役/Stop清
Runtime捕获map，后台已持有permit/credit仍到实际退出或drop才归还。

独立真实Runtime协议专项Native10、Chrome10通过；这不等于guest/App授权接入或
编辑器保存冷重开。Root的实际包和后端集成证据由阶段进展另列。

### M4D typed 参数捕获

typed Task 的 Runtime 捕获现在包括输入和参数两组。先按实际 Program table 对完整元组
预检，检查参数专用 Named 的 manifest、完整布局与实际 Source，再预约复制额度，随后
才投影任何候选。`take_library_task_typed_arguments` 从实际 suspended permit 一次 move
两组；App 不再从 binding 另行深复制参数。旧 `take_library_task_typed_inputs` 同样消耗
整次领取，不能随后再次领取参数。领取前再次复核 proof，Owner 关闭、停止和迟到 ticket
沿原生命周期拒绝；原 FIFO 背压、冻结输出及最终信用归还规则保持。

## 受控库 Task 的日志与进度

声明 `cell.diagnostic.log`／`cell.diagnostic.progress` 的 compute Task 在原 Host 已授权后，
由 Runtime 捕获真实 `EffectCallId`（包括 evaluation ordinal），保留有界私有记录。普通空 capability
Task 不建立该记录。Host begin 只排队；应用在借用 Host Task driver 之外，调用
`prepare_library_observation_permit(ticket, host)`。只有原 ticket 已登记、VM 真正 Suspended
于同一冻结 LibraryCall、Run Running、Owner Ready、实例仍有效且中央 Host 策略当前批准时，
才签发不可构造／不可反序列化的 `LibraryObservationPermit`。重复签发共用同一真实 call，
不能重置累计计费。

`accept_library_observation(&permit, candidate, host)` 重新核验上述身份、冻结来源、单调序号、
已声明能力与当前授权。默认 Host 两个诊断 hook 均拒绝。日志和进度是 owned DTO，正文长度
分别限制为 4096／256 UTF-8 字节；进度总量固定且 completed 不回退。原运行消息与新候选共享
冻结 SourceLocation 和分配预算校验；不按字符串推断权限或 Budget 分类。

累计默认额度为每 call 64 条／64 KiB、invocation 128 条／128 KiB、Owner 1024 条／1 MiB、
Run 4096 条／4 MiB。实际接纳先扣所有层级额度，再交给 Host；显示清空、后续节点或接收失败
均不退款，不重发已接纳序号。Budget 始终是系统错误。调用完成只退休 call，invocation／Owner
在其原生命周期结束时清理；Run 总量持续至 Run 结束。

Paused 禁止签新 permit，已经生成的有界候选可按原 permit 接纳而不恢复 VM。完成 FIFO 满时，
原 ticket 仍有效，候选序号防止重复日志；算法与结果交付由应用分开保留。Stop、Owner 退出、
取消、完成或当前授权撤销后拒绝迟到候选。此协议不授予 Widget／Project 作者写能力，也不
构成任意 Rust callback 的抢占或内存沙箱。

2026-10-16 M6B1 Runtime 层定向验证：新增真实 VM 回归 9 项通过，完整
`cargo test --locked --offline -p cell_runtime --lib` 221 项通过，
`cargo check --locked --offline -p cell_runtime --target wasm32-unknown-unknown --lib` 通过。
新增回归覆盖实际 effect identity/source、默认拒绝／当前撤权、Paused 已有候选、Stop／Owner
退出、foreign ticket／Run、单调序号／进度、call 字节／条数、跨节点 invocation 与跨调用 Owner／Run
累计、满 completion FIFO 和接收失败不退款。首轮复用的旧 fixture 缺少 SourceMap 导致 9 项拒绝；
只在新诊断 fixture 中补齐冻结来源后通过，生产协议保持缺失来源即拒绝。应用组合根、实际
Native／Chrome 展示、正式作品保存重开仍由本版应用验收单独完成。

M6B1 整合追加：`revalidate_library_observation_permit(&permit, host)` 复用正式接纳前的私有
身份／冻结来源检查，并重新执行当前 Host 授权；它明确要求 Running，供应用在下一次 poll 前
核准旧 permit，不重签、也不重置计费。Paused 仍可走 accept 接收已生成候选。

`complete_library_task_with_outcome` 返回 `LibraryTaskCompletionOutcome.error_kind`，描述由
实际 receiving program／ExecutionLimits 验证并已进入原 FIFO 的规范化结果。原后端返回 Ok
仍可能在此转为 Budget／Output；展示不能根据原候选推断成功。FIFO 满或任何未接纳错误不
返回 outcome、不消费原 ticket。原 `complete_library_task` 保留原签名并委托新入口，现有调用方
行为不变；outcome 表示队列接纳，不宣称 VM 已恢复或整个任务已完成。

2026-10-16 追加验证：新低 value_bytes、满 FIFO outcome、poll 前重核真实 VM 回归 3 项通过；
`library_` 聚焦 43 项通过，完整 Runtime lib 224 项通过，wasm32 生产 lib 检查通过。三项门的
Runtime 源码前后 SHA 一致；首轮即通过，无新增编译错误或失败重试。旧 221 项结果保留为追加前
快照，实际 App 输出状态与唤醒修复仍需组合根独立验收。

## 可信对象同步短借用（M6B2a 实施中）

带目标的库Function通过原library_preflight后，Runtime从当前instance.bindings、真实
InstanceBindingPlan和ObjectRecord解析Local UiWidget。要求真实task或inflight scope、Ready UI
Owner、完整同Owner object/slot/endpoint/definition source、冻结资源与call一致；不接受App
自报句柄或任意UiNodeId。cleanup、Closing、裸Paused及安装期不获得新权限；既有明确
selected debug stepping scope保留原执行门。

`LibraryObjectContext`私有构造、无Clone/serde，仅借用当前Session registry/plan和原call，
在同一Host callback内有效。Runtime显式分借session/dispatcher，回调结束先释放proof，再更新
原write epoch和接纳输出；没有Session clone、另一个属性store或可重入RefCell<RunSession>。
`HostDispatcher::library_bound_function`缺省Permission；具体对象读写还需App当前确切发行和
非持久grant授权。对象访问协议不会授予Project作者写能力。

本版统一预检组合query/state epoch可表示性。公有方法签名不变，正常counter增量不变；
变量修改、外部Host invalidate、debug generation和public retirement使用相同组合检查，避免
饱和sum隐藏后续变化。库Write在效果前预留可增长epoch，即使Host返回失败仍按原规则失效。
普通Host command在效果前预检、保留原成功后递增行为。新增Budget边界不转换Business。
Owner退休遇epoch耗尽只诊断/故障并继续清理，不把组合预算失败变成退役前置条件。

2026-10-16 Runtime/Core门已执行：新增真实plan／VM回归13项通过；完整Core为212 unit +
13 integration，Runtime lib为237项，均0失败；两包wasm32 --all-targets检查通过。None原调用的
真实SDK compute/query/write及旧Runtime回归保持正常值。组合epoch耗尽的close/Stop回归确认
仍清理全部Owner、instance、object和task；单独外部invalidate/notify在变更前返回Budget。

首轮新增debug测试编译使用了旧DebugTargetState未实现的PartialEq；修为matches后，第二轮
12/1红为尚无core pause时重复StepInto。两次仅修夹具，最终沿debug_advance取得真实暂停，
再StepInto并确认Completed；生产身份与生命周期约束没有放松。原日志保留。wasm保留Core
1项及Runtime 2项既有dead_code warning，不宣称无警告。完整计划见
[M6B2](../docs/development/blueprint-function-library-m6b2-plan.md)，实际应用数值来源、敏感值、
中央grant、作者Command与双端保存重开仍由应用整合阶段单独验收。


## Animator 同步对象 proof（M6B2b，待主测试中心集成验收）

`LibraryObjectContext` 沿用 B2a 的全部 getter、私有构造和同一 callback 的短借用。新的
`HostContextObjectKind::Animator` 只接纳 Ready Scene Owner、Scene endpoint 及精确
`ObjectKind::Animator` Local binding。Prefab Owner 或 Prefab endpoint 明确拒绝，普通
Component/Entity/UiWidget 不通过类型匹配；原 Ui Owner / Ui endpoint / UiWidget 分支保持。
Core 的 bound call 构造仍限 Builtin 标量 Query/Write Function，完整 Program 与 capture 图
都按正式 metadata 的精确 object kind 检查 required binding，不把所有 Local target 放行。

proof 仍来自实际 VM task/inflight scope、当前冻结 call、真实 InstanceBindingPlan 和完整
registry handle/run/generation/source。跨 Owner、缺失或替换 binding、错误 slot/code/endpoint、
Closing/cleanup、裸 Paused 和退休均拒绝；既有 exact selected debug stepping scope 保留。
checked combined epoch、write 效果前预约及失败后仍失效的原语义保留。Animator 库 Write 与
既有 typed Animator Play/Pause/Resume/Stop/Seek/SetSpeed/SetLoop 在原 Host 边界额外推进全局
query epoch，以使同 Owner 不同实例共享的实际 Animator 查询同时失效；不解析 capability 字符串，
不泛化无关 Host/UI 效果。预检同时覆盖 caller state 与全局 query 两个递增后的组合，Host 返回后
且 proof 借用结束才提交。库失败写仍递增 caller state；普通 Host command 保留成功后递增 caller
state 的原规则，但可能已改模型的失败也全局失效。外部 Scene 推进需 App
在下一 VM slice 前调用 `notify_library_query_changed`，耗尽时由 App failclosed 停止原 Run。

`src/library_object_context_tests.rs` 新增 `animator_context_` 回归：真实 Scene plan/VM 读0.25、
写0.5及第二目标隔离，plan/registry/Owner/代际反例，真实 Prefab plan 和独立 endpoint 拒绝，
暂停/退休、真实 selected debug、epoch耗尽/失败写、外部失效后的双依赖重算、同 Scene Owner
两实例（不同 slot、同作者 Animator）中 cached Query 持有同步段时拒绝另一实例 debug seek
且零效果，reader 正常结束后再执行合法 debug seek、核对全局 epoch 与后继 Query 实际值、
7类原 typed mutation 的全局失效/组合预算效果前拒绝，以及精确 Core
binding-kind 校验。Host 是受控标量 test double；这些测试不代替真实 AnimatorPlayback/clip、
Scene Host、App grant 或 Native/Web 作者作品验收。此次开发 worktree 未运行 Cargo，所有
编译/测试由主调度测试中心统一执行；下游需要先整合新增 Animator metadata/helper。

## UI 公开 Number 函数与真实 Write Task（M6B2c，待中心验证）

`UiPublicPropertyNumber` 使用实际 Owner/Instance 的保留 `public_target` Handle Pin，
经本实例冻结的 ImportId 与完整公开端点 lease 定位变量；它与 BoundObject、Object 和
PublicSlot 权威分开。Query 只借用真实 Ready UI 行为实例的 Number 变量，先核实完整
endpoint/code/version/slot/signature/generation 与 finite，再复制 f64；不先 clone 任意值。
`LibraryPublicNumberContext` 只在同步 Host callback 中借用当前 Session，SDK QueryContext
只能获得该有界标量。Query 缓存使用原全局 query epoch；写变量与撤权通知仍走原失效入口。

Write 必须是真实 SDK TaskFactory。原 VM dispatch 先捕获真实端点和冻结 callable，Host
创建原 SDK Task 与 ticket；VM Suspended 后才能签一次 opaque `LibraryPublicNumberTaskPermit`。
应用先 `revalidate_library_public_number_task`，SDK `poll`/`take_public_number_write_request`
发出一次标量请求，再 `submit_library_public_number_write` 排入原目标 Owner FIFO。
运行前再次核对原 caller/ticket/source、完整端点与当前 Host 授权；准备时授权不延续为永久写权。

FIFO 完成产生结构化 ack，经 `take_library_public_number_write_ack` 一次移交 SDK；只有
SDK `complete_public_number_write`/闭合 typed rejection 后再次 poll Ready，应用才交付原
`complete_library_task`。成功完成必须已消费 success ack；系统失败不会变成 Business。
已经产生的失败 ack 可在撤权或目标退役后交付，不能因此重新执行效果。Paused 不派发新
请求、不运行目标 FIFO；原 typed 完成候选仍遵守既有队列接纳规则。

SDK 终态失败退役尚未执行的 setter，即使最终 completion FIFO 满也不留旧效果。
取消、Caller 退役与 Stop 清理关联票据；Permit 的共享预算守卫保持到实际持有者 drop。
Target 退役给原 SDK Task 结构化失败。原公共节点仅在旧 Host 完成边界转换为文本；内部
公共回执、Number FIFO 和 LibraryTask 完成保留错误分类，不解析 Display 还原权限或预算。

该独立源码切片的 `public::number_tests` 包含 12 项 Runtime/真实 SDK 回归；本工作区未执行
Cargo、Native/Web 应用或视觉验收。中心测试、App grant/driver 与正式作者作品双端保存重开
仍是后续独立门禁，不能据此宣称 B2c 已完成。

M6C3d Animator外部Task使用原allocation/ticket签发的私有owned identity capture。完整plan
在预算预留后复制，原program Arc/BindingId/source/object/作用域冻结；opaque permit无构造器、
Clone或serde。每次safe point重验原VM悬挂后构造短借用对象context，仅Scene可用；并等待
同Owner其它同步段释放。seek预留checked caller/global epoch，callback后失败也失效。
完成、取消、debug退役、Owner/Run关闭均沿原Task生命周期清理capture和信用。此源码切片
尚未执行中心Cargo/Native/Web门，实际Scene/guest接入与编译分别验收。
