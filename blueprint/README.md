# blueprint

`blueprint` 定义 Cell 的运行时图、节点语义、值类型、执行器和调试接口。它不依赖
编辑器、UI、渲染或平台事件循环。

## 模块结构

- `value.rs`：`Value` 与 `ValueType`；
- `bytes.rs`：不透明字节 lease、读取 pin、staging 与物理预算机制；正式签发由 Runtime 安装；
- `graph.rs`：`Graph`、`Node`、`NodeKind` 和连接关系；
- `execution.rs`：保留真实调用方使用的旧图求值、可恢复控制流与调试适配；
- `run_support.rs` / `value_compute.rs`：共享预算、取消、值计算与消息生成，不拥有执行控制器；
- `prepared_program.rs`：不可变且构建过程有预算的执行目录；
- `numeric_function.rs`：完整调用闭包的[数值函数资格](docs/numeric-functions.md)，不持有Plot或Widget；
- `invocation.rs` / `invocation/`：正式可恢复 VM、私有 Frame、调试检查与受控集合。

## 当前能力

- 数据图迭代合法性检查，递归求值有 64 层深度上限；输入/输出 pin 必须存在且类型兼容；
- 只缓存传递依赖全部为纯计算的节点；输入更新、循环迭代和恢复执行开始新缓存阶段；
- 事件、异步结果、输出、日志和子图不缓存，循环中的副作用按次执行；
- 同次运行和子图共享 100,000 步、累计 16 MiB 数据记账与取消标志；跨子图求值深度最多 64；
- 普通单值上限 1 MiB，日志/诊断列表最多保留 4,096 条；格式替换在分配前检查增长；
- BeginPlay、Branch、Delay、PrintString 等执行流；
- `Format Text` 只替换原模板里的位置标记，按渲染结果的实际字节数检查单值上限；
- `Append` 和类型化输入；
- 可恢复的 `FlowExecution`，由宿主逐帧推进 Delay；
- `Debugger` 与 `LiveValueListener` 扩展接口；
- 独立 `ExecutionContext` 和 `run_id`。
- Delay/PrintString 共用可失败的时长转换，超出 Duration 范围返回错误；PrintString 在输出副作用前校验。

## 边界

M3B 的 `Value::Bytes(BytesLease)` 只携带不透明引用，正文不进入作者默认值、参数或
序列化。Bytes 只能按精确类型传递，不能隐式转换成 Any、String、Object 或 None。
普通 retained/control 预算仍为 16 MiB、普通单值仍为 1 MiB；Bytes 单块 8 MiB、集合
逻辑长度 16 MiB、Invocation 累计处理量 `MAX_BYTES_PROCESSING = 128 MiB` 独立计量。
实体共享计一次，别名的实际交付按长度收费；普通缓存校验不重复收处理量。
实体、staging、复制和后台读取保留由唯一 Runtime store 计费，见
[Runtime Bytes 契约](../docs/architecture/runtime-bytes.md)。M3C 已提供独立 buffer SDK/guest，
App 的正式 Bytes Task 桥接与作者窗口验收继续在 M3D。

- `blueprint` 拥有运行语义，`blueprint_editor` 负责把可视图编译为运行时图。
- 执行器不读取 Widget、Shape、窗口或 GPU 状态。
- 宿主负责时间推进、通过 `ctx.budget.cancel()` 发出取消并显示结果；取消在下一求值/循环安全点生效。

## 验证

```bash
cargo test --locked --offline -p blueprint --all-targets
cargo check --locked --offline -p blueprint --target wasm32-unknown-unknown --all-targets
```

编辑器模型见 [`blueprint_editor`](../editor/blueprint/README.md)，正式应用集成见
[`app/cell_editor`](../app/cell_editor/README.md)。

执行记录的墙钟时间使用共享 `web-time` 适配：桌面重导出标准库时间，浏览器使用其受支持的实现。
它只服务日志时间戳；Delay仍由宿主推进的 `Duration` 决定，不根据墙钟调度。
`execution_timestamp` 回归同时支持原生测试和 wasm-bindgen 浏览器测试。

## 多入口程序与可恢复执行

### 流程控制节点

在节点搜索中输入下表的英文名称即可创建节点。选中 Switch、MultiGate 或 Sequence，可以在检查器的「参数」中添加或移除引脚。整数开关可以调整起始整数，字符串开关可以编辑每个分支的匹配文本。两个开关都支持可选的 Default 输出。

| 节点 | 验收示例 |
| --- | --- |
| Switch on Int | 起始值设为 3，添加两个输出。输入 4 时走第二个分支，输入 2 时走 Default。 |
| Switch on String | 添加两个分支并命名为 Idle 和 Run。输入 Run 时走对应输出；重命名后匹配新文本，原连线保留。 |
| DoN | N 接整数 2。连续三次 Enter 仅前两次触发 Exit；Reset 后下一次 Enter 再次放行。 |
| DoOnce | 连续两次主输入仅第一次触发 Completed。Reset 恢复下一次机会。 |
| FlipFlop | 连续触发三次得到 A、B、A。相应 Is A 值为真、假、真。 |
| ForLoop | First Index 接 2，Last Index 接 4，Loop Body 依次读到 2、3、4，然后触发 Completed。 |
| ForLoopWithBreak | 使用同一范围，在索引 3 时接回 Break，随后走 Completed。 |
| Gate | 保留 Start Closed 的默认值，Enter 被拦截。Open 后 Enter 放行，Close 后再次被拦截。 |
| MultiGate | 保留两个输出，关闭随机和循环。连续三次输入依次走 Out 0、Out 1、无输出；Reset 后可再次选择。 |
| Sequence | 给两个输出分别接打印 A 和 B，一次输入按 A、B 顺序执行。 |
| WhileLoop | 将条件接到可变计数器的小于比较，在循环体中递增计数器。条件首次为假时直接走 Completed。 |

DoN、DoOnce、FlipFlop、Gate 和 MultiGate 的状态属于当前运行实例。循环沿用程序的步数预算和取消机制，CPU 时间片结束后由宿主继续推进。
同一调用帧内的 Sequence 分支遇到 Delay，后续就绪分支会先执行。WaitEvent、HostTask 和挂起的子任务沿用 Cell 的调用级等待语义，恢复后才继续后续分支。
如果同一个 Sequence 的前支直接等待某事件、后支才发送该事件，当前调用不能自己唤醒前支。请把发送放在独立事件入口（注册等待之后触发）；提前发送也不会重放。选中 Sequence 时，画布会提示已绑定同一事件的这种直接连线；不会禁止合法的外部发送者，也不推断跨函数或间接控制流。

Timeline 与同一帧内的 Delay 按到期时间推进。启动播放时先执行首个 Update 和起点事件，
再继续 Sequence 的其他就绪分支。Stop 或重新播放使旧的待推进路径失效。正放或倒放循环到边界时，
依次发布本轮终点和下一轮起点的采样，每次经过边界触发一次对应事件。等待保留已发布的采样值，
调试游标指向该等待对应的 Timeline 访问。

重复访问共享准备好的节点。求值栈、后续分支栈和延迟队列在扩容前计入新容量，
复用已有槽位不再扣费。已规范且无需复制正文的参数通过完整预检后直接构造结果，
省去临时类型和引用数组。额外的文本副本、值交付和分支载荷仍累计计费。循环播放
属于同一次调用，仍受总步数和总数据预算限制，等待与循环边界均不重置预算。

### 调用帧、Pin 检查与有界诊断

`debug_snapshot` 和 `debug_watch` 校验暂停 generation、实际 FrameId 和完整作者
SourceLocation。`CompiledProgram::debug_pin_sites` 只列出确实映射到运行时数据 Pin 的
作者 Pin；入口参数绑定可读取当前帧的真实参数，生成默认值不冒充作者执行位置。
Pin 查询只观察已有求值输入、当前缓存阶段、已执行副作用结果与入口输入/输出，
不会求值上游或调用 Host。`Cached` 的 `Some(Value::None)` 表示真实空值；
`NotEvaluated`、`Unavailable` 与 `Truncated` 分别表示尚无求值、上下文不能提供值与预算省略。
栈快照包含参数、帧私有 locals/epoch、输出和已有临时值，父帧来源保留实际待返回调用位置。

`DebugCapturePolicy::default()` 完全关闭 trace 与故障捕获。`editor()` 启用最多 128 条、
32 KiB trace 和最多 64 帧、256 值、64 KiB 故障快照；`debug_capture_policy_growth`
供 Runtime 预检新增 reservation，`set_debug_capture_policy` 在启用前计入 Invocation
累计预算，各类容量按高水位预留，重复切换不重复收费。Trace 观察真实可见检查点，
无需断点策略；同一帧/访问/阶段去重，生成绑定不作为可见执行节点。`debug_trace`
按行数与字节返回最近记录，保留累计 sequence/total/dropped；`clear_debug_trace`
不执行 VM，不重置累计序号。容量或查询省略由 `truncated` 标识。

`debug_failure_snapshot(message, limits)` 在预留容量内只读导出真实调用帧、故障位置
Pin 和受限消息，支持 Faulted 或 Runtime 清理前仍处于暂停/等待的失败上下文。
执行预算耗尽不会阻止已预留的诊断；查询不会新增 VM 步数或预算扣款。
Runtime 必须在取消/清理调用帧之前捕获，并负责保留终止后的不可变历史；Core 不另建
执行器、故障正文存储或 UI/Editor/Project 依赖。快照和 trace 的值/消息属于实际调试
数据，上层仍须按会话权限显示，不能作为默认日志正文。

`program.rs` 是编译器、Runtime 与应用 Resolver 共用的窄协议：
`CompiledProgram` 保存 SourceOwner、Graph/Node/Pin/Port 来源、Handler/Function/Task 入口、
稳定 PortId 参数、变量初值、绑定声明、Host 规格、事件签名及公开事件集合。
`ProgramInvocation` 由 Runtime 创建，拥有调用帧、heap EvalStack 和跨恢复共享的预算。

- `step(host, slice_steps)` 返回 Ready/Yielded/Suspended/Completed/Cancelled/Faulted；
  Yielded 保留同步段，Delay、WaitEvent、HostTask 才显式等待。
- 数据链使用迭代栈，长纯链可跨时间片推进；调用帧深度仍限制为 64。
- 多数据输出按节点实际输出 pin 读取。执行流副作用结果保留 FrameId、节点、访问 ordinal
  和各 pin；读取第二个输出不会再执行副作用，循环下一次 flow 到达会产生新 ordinal。
  缓存与执行结果被复制到消费节点输入时，独立文本副本在分配前计入累计预算。
- Variable/Host 写和恢复使纯数据缓存失效；Host state epoch 变化同样失效。
- Function 可 Yield，不能 Delay/WaitEvent/HostTask，也不能调用可挂起 Task；
  非法等待在发出 Host 副作用前拒绝。
- 默认每个 Invocation 总计 100,000 步、64 层调用、16 MiB 累计数据、单值 1 MiB。
  子调用、Yield 和等待不重置预算；取消和错误保留可定位的源身份。
- 新路径不进入旧 Debugger 的同步暂停循环；旧 Executor/FlowExecution 保留兼容接口。

`HostOperation` 是纯定义层的类型化目录；`builtin_operation_specs()` 发布版本 1 的参数、
输出类型、调用分类与对象类别。目录发布不代表具体平台已实现；Compiler 和 Runtime 必须
匹配实际注册的 frozen spec，不能通过自由字符串执行 RPC。
Scene Transform 的 `rotation_euler_degrees` 为本地 XYZ 欧拉角（度）；它不是作者存储的 Quaternion。
Animator seek 为秒，运行宿主进一步检查有限 speed >= 0 与冻结 clip 库存。
Audio `seek(target, time)` 使用秒，只定位持续声音或记住下次持续播放起点，单次声音不受影响；
`get_position(target)` 返回 `seconds: Float`、`valid: Bool`、`playing: Bool`。`valid=false`
表示没有有效持续声音，不能把零值当作实际声音相位；暂停定位的设备观察可能在恢复后才更新。
AudioSource 操作包括 `audio.play/play_one_shot/pause/resume/stop/seek/get_position/set_volume/set_pitch/fade/is_playing`。
Play 与 PlayOneShot 返回 Integer `serial`，仅用于关联结束事件，不能作为 RuntimeObjectHandle；
Pause/Resume/Stop 控制该声音源的全部 voices，Play 的持续播放不重复叠加，OneShot 遵守组件并发配置。
Volume 范围 0..1、Pitch 范围 0.125..8；Fade 的目标音量范围 0..1，duration 为 0..60 秒，均要求有限值。
这些范围由实际音频宿主校验，纯 ABI 只发布类型签名。IsPlaying 是 Query，返回 Boolean `value`。
`audio.ended` 只接受真实 AudioSource 目标，参数为 `serial: Integer` 与 `reason: Text`；
原因目录为 finished/stopped/replaced/stolen/inactive，关闭 Owner 后不再向退休实例发布事件。
组件私有访问沿用完整 Run/Owner/类别/object/generation 校验，不从 Widget 读取运行状态。


运行对象采用带 Run/Owner/对象类别/object CellId/generation 的 RuntimeObjectHandle。
冻结资源引用区分 Published 精确 revision 与已确认作者镜像 fingerprint；BindingId 在实例
上下文解析。Handle/Resource 变量和入口值允许 None 作为待实例注入的空引用；
空引用不生成对象身份。Host 的 Handle/Resource 参数与结果必须有真实类型化引用，
包括没有 object_kind 限定的参数，以及 HostTask 冻结结果；空值在调用前拒绝。
旧 Object(String) 不会转换为 live handle。跨实例事件只能通过公开事件声明，
变量始终在所属 BehaviorInstance；Runtime 继续负责存活、generation 与 Owner 权限核验。

验证包括双输出、禁止数据读取触发副作用、超过旧 nodes×2 次数的合法循环、变量读写、
两千节点纯链、等待恢复、任务 generation、函数与稳定 PortId 调用，以及 Native/wasm。

## Prefab 实例销毁

`scene.destroy_prefab` 是版本 1 的类型化 Host Command，输入 `target: Handle`，无数据输出。
它只接收当前作用域或其直接父级所拥有的 Prefab Owner/Instance，实际 Host 校验 Run、存活代际、
来源类别与所属关系；私有 Object/HostTask 不通过这个入口。销毁排入已有生命周期安全点，
下一节点执行前完成关闭与取消，不读取作者树，也不写 Project。同步公开函数不能排出这个结构操作。
该操作的作者属性遵守当前 schema 1 格式与 v1 操作库存；旧 epoch 格式不再接入。

## 程序输出消息

新 VM 的 PrintString/ConsoleLog 保留原节点与字段，通过 `Host::publish_messages` 发送当前 effect 的完整批次。
`RuntimeMessage` 带 InvocationScope、EffectCallId、SourceLocation、Screen/Console 通道、正文、颜色、时长与替换键；
屏幕消息字段继承旧 ScreenMessage。每 effect 最多两条、每 invocation 最多 4096 条，单正文/键各最多 1 MiB。
Host 必须先核验整批配额再接收，拒绝时 VM 保留源定位；数据输出预算同样在消息发布前预留。
消息在 effect 执行时立即交给宿主，不依赖调用帧仍存在，Delay、函数返回、结构安全点不会丢失。
重复读取 effect 输出复用原结果，不重复发消息。Program 路径关闭原 stdout，旧 Executor 默认 stdout 语义保持。
实际 UI 可显示用户程序的真实输出；RuntimeMessage Debug 和工具默认观察正文/替换键脱敏。


## 受控复合值与代码/实例分离

`DefinitionSourceKey` 保存确切 FrozenResourceRef 与 DefinitionId；`TypeKey` 再限定 TypeId。
`ValueType::Typed` 保持 Copy，但不同 pin/作者 fingerprint 不会按同 UUID 隐式互转。
`TypeTable` 验证有限无环 Array／Struct／tag Enum；TypedArrayValue、TypedStructValue、
TypedEnumValue 的字段私有，只能经表验证的构造器创建。更新返回新 immutable Arc，
遍历中的输入快照和其它实例不被修改。Typed 不能进入 Any／Object／String／None 后门。
递归 `visit_value` 明确字节、深度和节点预算，供 Runtime 逐层检查引用、存活与公开边界。

编译程序保存代码 `definition_source`、类型、静态 required_bindings 和解析后的公开签名；
`InstanceBindingPlan` 保存真实 BindingOwner/Slot、endpoint_source、对象/资源、覆盖与 endpoint imports。
SourceMap 和名义 TypeKey 指向代码库，不能改为宿主伪造来源。`new(owner)` 仅为旧标量兼容路径；
新 typed/shared 程序用 `new_with_source`，不生成虚假 Published revision 或 Author fingerprint。

VM 提供类型表验证的 ArrayMake/Get/Set、StructMake/Get/Set、EnumConst/Is 和 ForEach。
ForEach 以 immutable 输入依次进入明确的 Function/Task body，参数为稳定 item/index，
每元素共享原调用预算并可跨 CPU slice；Task body 等待不会重置 iterator 或总预算。
旧 Executor 对这些新增类型节点明确返回 unsupported，正式执行走 ProgramInvocation。

## 非阻塞调试

`ProgramInvocation::set_debug_policy/debug_request_pause/debug_resume/debug_snapshot` 使用
`DebugPaused`、单调暂停 generation、真实 FrameId 与 SourceLocation。CPU Yield 并不等于节点单步。
Into／Over／Out 跟随真实调用帧；生成默认常量通过 SourceMap.debug_sources 与作者边界区分。
Pause 保留求值进度与 effect 缓存，BeforeEffect 尚无效果，AfterEffect 已保存 outputs/next，
继续不会重放。等待可读取真实帧快照，原 Suspension 和共享预算保持；快照不求值或调用 Host。
帧数据准确区分参数、返回、临时值与真正 lexical locals。Graph 声明的 LocalVariableId
在每个真实 Frame 独立初始化，GetLocal／SetLocal只访问当前 Graph；递归同声明拥有不同
FrameId 和状态。局部默认值禁止自动绑定运行引用，SetLocal核验引用、计费并增加本 Frame
local_epoch、清本 Frame数据缓存；返回/取消回收局部map，累计调用预算不因回收重置。
调试快照 locals组保留真实ID，实例变量仍由 Runtime检查，不能互相替代。

结构安全点报告 scope/effect/ticket 的 DebugInstallIdentity；Runtime 签发 sealed permit，
应用仅安装该步计划。Core `debug_ack_install` 匹配确切已执行效果，完成前不能继续旧暂停点。
真正 StopWorld、active_sync、私有变量授权与生命周期租约由 Runtime/App 拥有；
Core 不同步回调 GUI，也不把整 Run resume 作为一次单步。旧 Debugger 保留兼容语义。

## 内置标量函数库运行协议

`library::CompiledLibraryCall` 由已验证的函数库描述、精确实现引用和参数覆盖构造，签名、
效果与稳定 PortId 映射为只读值。`CompiledProgram.required_library_calls` 拥有共享绑定；
`NodeKind::LibraryFunction/LibraryTask` 必须引用其中实际注册的 Arc，不能复制一份签名假冒注册。
同一实现可以注册不同参数覆盖的调用绑定。库输入要求精确运行类型，需要转换时使用明确的 Cast 节点。

Function 通过 `Host::library_function` 调用真实适配器。compute/query 按数据需求求值，
一次返回的所有结果共同缓存；write 经执行流调用一次，输出读取不重放效果，并遵守 Host 安全点。
Query 仍使用 Host epoch，不能仅关闭单节点缓存规避父表达式或 Pure 图函数中的旧状态。
调用结果完整检查类型、约束、有限数值和预算后才发布，Number 负零在函数边界归一为正零。

Task 通过 `begin_library_task` 和既有 HostTask ticket 等待；恢复执行引脚为 `completed`。
`ResumePayload::LibraryTask` 保留结构化 `LibraryCallError`；`ProgramInvocation::library_error`
保留错误 code、kind、字段、冻结函数身份与实际调用源位置。业务失败终止当前 invocation，
没有隐式失败引脚或默认成功结果。纯函数不能写或等待，任何同步 Function 不能挂起 LibraryTask。

本层仅提供运行协议，作者格式和 LibraryCall 编辑节点另行接入。Task 的受控完成测试不代表
Native 后台执行器、WASM 或浏览器 Worker 已实现。旧 Executor 对新库节点明确拒绝。

验证仍使用 locked/offline 的 blueprint 包测试与 wasm 检查；Core 编译/回归不能代替 GUI 验收。

## 作者节点调试边界

`CompiledProgram::debug_sites()` 从编译来源生成确定顺序的作者节点目录，并携带
`definition_source`。`DebugPolicy.source` 可约束确切冻结代码版本；不存在的节点、
辅助绑定、合成默认值、外来版本和重复断点在安装策略前拒绝。
函数／事件入口展开出的参数 Input 标记为 `ParameterBinding`，仍保留 Pin 来源，
但不作为独立可见停止位置。

`DebugGranularity::Node` 以作者节点访问为单步单位，步过会跳过当前节点的依赖和调用内部，
内部已有断点仍可中断；步入直接进入真实子帧，步出停在调用者返回位置。
`Checkpoint` 保留底层效果阶段协议，仍为低层策略默认值；画布调试入口显式选用 Node。
`AwaitInstall` 和真实等待不能被节点粒度跳过，继续仍服从原安装许可与票据协议。
同帧、同节点、同 ordinal 的断点只命中一次，循环新访问和递归新 Frame 可再次命中。
访问记录随帧退出清理；断点索引按容量高水位计入调用预算，反复启停不重复计费。

`debug_resume_with_granularity(expected_pause, command, granularity)` 为一次恢复请求明确指定
粒度。旧 `debug_resume` 在接受请求时捕获当前策略粒度；已接受请求跨 CPU slice 和策略更新
保持自己的粒度，下一请求重新选择。清除断点不改变正在执行的 Node 单步，GUI 请求也不把
后续 Agent 请求永久变为 Node。源码视图与个人配置接入见
[个人断点契约](../docs/architecture/blueprint-personal-breakpoints.md)。

## P5 公开同步函数与生命周期隔离

`ProgramInvocation::new_public_synchronous` 保留原 VM、真实调用帧及累计预算，
允许断点、单步与 CPU 时间片，但在所有帧中禁止显式 Yield、Delay、WaitEvent、
HostTask、CallTask 和跨实例 Signal 订阅。`new_synchronous` 仍是严格生命周期模式，
不能取得调试暂停，也不能跨实例调用。

PublicCall 在 begin 前通过 Host 查询确切同步种类；同步 Function 只可调用同步 Function，
异步目标在任何 begin 副作用之前拒绝。同步调用只保留原 suspension、ticket、缓存与
待完成单步请求，不把等待变成已执行返回，也不创建外来实例的假帧。
`debug_pending_command` 与 `debug_clear_step_request` 服务 Runtime 的跨 VM 调试收口；
清请求不推进 VM、不恢复 suspension、不重放效果。真实作者实参依赖仍是单步位置，
不能为直接进入 callee 而隐藏作者节点或强制求值。

详细身份、FIFO、异步来源及 Host 边界见
[跨实例调试契约](../docs/architecture/blueprint-debug-calls.md)。

## P6：不可变执行准备与热点目录

正式 `ProgramInvocation` 不再使用 `Executor` 或 `ExecutionContext`。
值计算、时长转换、累计预算、取消和消息生成在窄内部模块共享；旧图执行接口
仍保留给已有调用方，递归求值、旧调试器和 stdout 只是旧适配器的职责。
正式 VM 的 Frame 不持有旧控制器的断点、日志、run_id 或流执行状态。

`CompiledProgram` 是可变的公开编译 payload，不包含 OnceLock 或需要猜测失效的缓存。
`PreparedProgram::prepare(Arc<CompiledProgram>)` 校验一次并返回不可变共享 Plan。
Plan 私有持有原 Arc，禁止原地改变仍在执行的代码；调用方可通过
`Arc::make_mut` 修改自己的 payload 分支，再重新 prepare。新旧版本的完整冻结来源、
入口、Node/Pin 和 Host 目录互不混用，不能按 DefinitionId 或程序地址替代版本身份。

正式 Runtime 应在程序注册时准备，并让实际实例共享 `Arc<PreparedProgram>`，使用
`new_prepared`、`new_synchronous_prepared` 或 `new_public_synchronous_prepared`。
旧 `new*` 保留为直接 Core 调用方的 prepare 包装，不宣称它们跨 Invocation 自动共享。
`program()` 返回原程序 Arc 的只读引用；`debug_sites()`、`debug_pin_sites()` 返回
已准备的只读切片，`validate_debug_policy` 使用完整来源目录。

Plan 一次准备正式及嵌套图的节点输入顺序、节点保留成本、入口稳定 PortId/别名目录、
公开调用实参目录、Host 操作/冻结规格与节点签名目录、可执行作者节点、规范 Pin 及
按作者节点分组的故障 Pin 目录。Frame 直接共享目录；不为每次求值排序输入、不为
每个 Frame 构建纯性拓扑、不为断点或 Watch 重建整个目录，故障 Pin 不再扫描全表去重。
这些索引可从冻结 payload 重建，既不是第二连接权威，也不是第二作品事实来源。

索引在每次分配目录之前预检保守 reservation，包含容器余量、Arc、字符串和构建临时
空间，上限 16 MiB；`prepare_with_index_budget` 可提供更小上限，超限明确失败。
`index_bytes()` 是保守共享 reservation，不是实际分配器内存测量。
Runtime 应按共享 Plan 的确切身份计一次；冻结代码仍沿原规则计费。
`ProgramInvocation::retained_bytes()` 仅计私有累计预算，不包含共享索引，暂停、
恢复或重新选择不会重置该预算。100,000 步、64 帧深度、16 MiB 私有预算、单值上限、
取消、消息先验证后发布、真实 Into/Over/Out 与既有缓存阶段均保持。

Core 回归覆盖公开 payload 修改后重新 prepare、两份冻结版本隔离、共享 Arc 的不可
原地修改与实例私有状态、目录直接复用、确定性规模增长、预分配预算失败、规范 Pin、
只读 Watch、Host 冻结版本与节点签名及两类同步模式。Core 测试和 wasm 编译不替代
Runtime FIFO 或实际应用保存、重开、调试及视觉验收。

### P6 审计补充：命名空间与全部准备／私有控制预算

入口输入的规范 PortId 字符串与名称别名使用不同目录；`NodeKind::Input` 先查规范
目录再查别名。规范身份不因另一个端口的名称等于该 ID 而被覆盖，也不依赖端口声明
顺序。正常规范 ID 和名称仍可读取；名称与别的规范 ID 冲突时，规范 ID 明确优先。
真实函数返回的规范输出同样优先于显示名称别名。本轮用相同输入先复现读到 22，
修复后两种声明顺序均读到正确的 11；不将该缺陷归因为一定由 P6 新引入。

`prepare_with_index_budget` 在任何语义验证器前先建立索引预算并预检基础 reservation。
随后以无堆分配的借用扫描检查图／节点／连接／端口／类型／签名／值与文本上界，
使用 checked arithmetic 和明确的扫描工作量、嵌套深度限制。只有全部验证 scratch
保守上界通过后才运行程序、端口、类型及 Kahn 图验证，不先 collect 再收费。

验证 scratch 与保留索引分开：索引默认上限仍为 16 MiB；验证 scratch 默认上限
为 32 MiB，`prepare_with_budgets(program, index_limit, scratch_limit)` 可分别收紧。
`scratch_bytes()` 报告本次验证的保守瞬时 reservation，不是实际分配器观测值，也不
计入完成后 Plan 或 VM 的保留费用；`index_bytes()` 继续包含索引容器、字符串、
Arc、容量余量及索引构建临时空间。无分配扫描对重复 legacy 子图按展开工作量有界
检查，复杂共享 DAG 不能使扫描变成无界工作。

`ProgramInvocation::base_control_bytes()` 提供根控制结构 minimum。创建三个
RunBudget Arc 前先比较私有上限；通过后预扣 VM 本体与控制分配，根 Frame 与
帧容器也在构造前预扣。每个子 Frame、帧容器增长及动态 legacy 入口的
CompiledEntry、端口、参数目录、字符串、HashSet／Vec／Arc 都在对应分配或克隆前
预留。费用属于同一私有累计 reservation，弹栈、返回、等待和取消均不重置或返还；
共享 prepared 目录不按 Frame 重收。因此空参数／空局部变量调用也有非零
`retained_bytes()`，Runtime 的任务费用沿该值消费，不另收同一 VM 基础费用。
该预算是逻辑数据与显式结构的保守 reservation，不是精确堆内存或进程 RSS。

审计回归保留两项修前失败，并用线程内确定性探针证明零准备／scratch 预算不会进入
验证器，控制 minimum 不足不会创建预算 Arc，legacy 目录预算不足不会进入目录构造。
另覆盖 128 图的验证前拒绝、规范输入／返回、子帧及动态目录累计费用不退回。

## 精确库类型来源（M4A Core）

运行名义类型使用同一 `TypeKey` / `TypeTable`。`TypeSource::Definition` 保留真实
`DefinitionSourceKey`；该定义身份仍为 Copy，不能拿库身份伪造定义资源。
`TypeSource::Library` 保存共享不可变的完整库 id、namespace、version、当前类型合同版本
`1` 与摘要、Builtin release／规范化 targets 或 WASM package digest，以及 WASM 的真实
project／asset／revision provenance。来源按完整内容比较，不按 Arc 地址、裸 TypeId 或仅摘要判等。
创建 `LibraryTypeSource` 只检查有限元数据形状，不授予目录或项目授权。

`TypeKey` 与 `ValueType` 使用 Clone；`Typed*Value::ty()` 返回借用，类型兼容与转换也借用
`ValueType`。库闭包限定同一完整来源，List 的 Array 上限至少为 1，禁止递归、跨来源子类型、
Bytes、Handle、Resource、Object、Any 与 None 成员。原 Definition 类型能力仍保留。

Array／Struct 构造与替换先借用校验完整类型、形状、有限数值和结果成本，再复制内容。
公开 preflight 只接受稳定引用 slice；VM 先预留有界的引用快照、复制工作和结果控制预算，
然后 clone 实际输入。不能以任意 iterator 的 Clone 或声称的长度作为复制前校验保证。

来源的 String／Vec 实际容量有硬上限，每个来源 allocation 的保守费用不超过 2 KiB；
`type_table_source_bytes` 与 `CompiledProgram::type_source_bytes` 用有界的局部 allocation 去重
计算物理共享费用。相同内容的独立 Arc 类型身份相等，但实际保留两份 backing；普通值的
`ValueVisitCost.bytes` 只计 key／slot 控制结构，不按列表每元素重复收来源字符串实体。
Program 的元数据门与 Prepared 的共享 reservation 包含完整来源费用；Prepared 会核对 table
以外的 pins、NodeKind、entries、默认值与其它运行声明，不把未知 TypeKey 放行。

1 MiB 来源物理费用上限覆盖 frozen Program metadata/source；单个来源 allocation 的
2 KiB 上限仍独立生效。动态值的 key／slot 成本与来源 backing 费用分开计量，不能把
`ValueVisitCost.bytes` 当作完整来源实体费用。

M4A 的 Native／浏览器 Core 回归用 synthetic Library 来源验证 Record、List、tag Enum
经过真实 VM 构造和读取，示例输出为 `2.5`。这不代表 SDK 类型导出、可信 manifest 解析、
作者控件或库运行授权已接入；这些属于后续阶段。Runtime 在 M4A 明确拒绝尚未可信冻结的
Library 来源；公开接口仍保持已有真实 Definition 路径。

## 精确库类型接纳（M4B Core）

`CompiledProgram` 使用一个实际 `TypeTable`，并按库 import 与公开接口保存完整来源映射；
Definition 与 Library 共同遵守同一表的名义身份与闭包校验。`compile_library_type_table`
只投影有界、无环、同来源的声明，不验证发布者权限。`CompiledLibraryCall::new_typed`
核对完整库身份、合同摘要、实现 release／targets 或 package／provenance，解析 Named
端口为实际名义类型；无表的 scalar 调用入口拒绝 Named。SDK 的 typed 执行入口留在 M4C。

动态接纳先通过 `estimate_canonical_cost` 无堆扫描全部实际根值，核验完整来源、成员形状、
深度、节点数、String 容量、聚合与复制费用；调用方先预约费用，再创建 sealed
`CanonicalBatch`／`BorrowedCanonicalBatch`，最后 materialize。prepare 重验实际输入，
candidate 的正文与 recipe 不可替换，借用输入在整个 candidate 生命周期内保持不可变。
返回成本分别列出 retained、copy、temporary，不把 dry scan 当作 Runtime 的预算授权。

materialize 将所有 Library key 归到接收方实际表中的 source Arc。同内容独立来源按完整
Eq 匹配，并分别归到各 Program 自己的 backing；Arc 地址只用于物理共享与避免复制，
不授予库身份或访问权限。已经规范的复合值保留整个 immutable body，无正文复制或
recipe scratch；独占 owned record 可移动 String，共享 record 重建先按 String 正文与
控制结构预约费用。只需替换 Array header 时继续共享 items。Definition 外壳中的 Library
成员也会递归规范化，不用全局 UUID／Source registry。

VM 在根／子入口参数、locals、常量、Host 与 Library 入参／返回、事件与 task resume、
变量写入、effect 缓存和返回边界使用该接纳。恢复先规范化，再预留结果缓存结构及标量
字符串副本，最后更新恢复状态。库 scalar 校验复用 owned map；Named／String 正文不
在校验中复制。无类型表的旧 Graph-only Executor 拒绝 Library 值。

`PreparedProgram::preflight_cost` 在准备前无堆扫描 shared index／scratch 与完整来源费用，
供 Runtime 在创建目录前预约。`public_signature_retained_bytes` 借用扫描 Raw public
signature、嵌入 Library 合同、类型与参数实际容量，先拒绝超限，再允许复制公开签名；
来源 backing 的物理共享另计。以上均是保守逻辑 reservation，不是精确进程 RSS。

Native 与实际 Chrome 回归覆盖两份同内容来源归到各自接收表、规范值零正文复制、
owned move／shared String 收费、批次末项错误与预算不足在复制前失败、Definition 外壳、
实际 VM 常量／Host 返回／事件恢复／HostTask 和 LibraryTask 恢复，以及 Prepared dry
费用一致性。可信目录、项目权限和跨实例存活校验继续由正式 Runtime／App 权威完成。

### M4C1 数值成员

CompiledStructField.numeric 和 Array.element_numeric 保留唯一 Definition NumericContract，
两类来源编译都携带合同。构造/替换先借用校验；canonical dry scan 对成员 f32 舍入/正零
变化计入 path rebuild、items/fields复制和recipe临时容量，正式预约后才materialize。
VM constructor在首次clone前另保守预留完整第二payload与bounded recipe scratch；该费用
可能高于实际唯一owned重建，不宣称最小物理成本。普通Definition的None成员不加数值规则。
数值专项实际Native/Chrome与Command codec重开测试不等同typed SDK或GUI冷重开验收。

## M4C2C 外部 typed 候选投影

`CompiledLibraryCall::preflight_input_projection/project_inputs` 与输出同类入口只读真实
Compiled TypeTable，将已检查运行值投影为 AuthorValue 候选，再按同一实际 binding 为
完整候选恢复名义类型。它不创建类型表、Runtime issuer 或来源授权；foreign完整Source、
Type/Field/Variant IDs、Bindings、None、Bytes与动态句柄拒绝。numeric依照既有
NumericContract归一，Color/Vector保持有限及正零。全tuple在任何builder进入前借用预检，
限制只能收紧；返回的bytes/nodes是保守物化费用，Named输出另列2MiB constructor临时费用，
由Runtime在分配前预约。实际Native/Chrome Core专项各8通过不是App/GUI验收。

### M4D 编译参数与库内作者默认

`CompiledLibraryCall` 冻结的参数使用同一 `AuthorValue`，并保存由实际库 Source 解析的
parameter `ValueType`；这只是编译派生数据，不是新的作者权威。构造器先借用检查完整
LibrarySpec、默认与覆盖值及所有复制份数，整体通过后才复制。`retained_bytes` 包括结构
与稀疏 map，而非仅计算字符串；单 binding 仍为 1 MiB，Program 所有 binding 仍为 4 MiB。
旧 Native/scalar WASM/buffer 适配器通过 `scalar_parameter` 明确拒绝复合值。

`preflight_task_projection/project_task_arguments` 将实际输入与冻结参数作为同一元组
检查累计 bytes/nodes/depth/string 额度；最后一个参数失败时不会先物化输入 DTO。
`project_input_default` 只使用实际接收 Program 的 TypeTable 和本 binding Source，
库内 Named 候选不会得到自由选择的运行来源。输入默认仍由编译器生成 Const，运行输入
元组必须完整；非法或缺失运行输入不回退合同默认。Runtime manifest/原 ticket 的权限
检查独立于这些纯 Core API。

## 可信绑定对象函数

`CompiledLibraryCall::new_bound` 原子冻结 scalar Builtin Query／Write Function 的 BindingId；
context不进入业务Pin或ScalarValue。旧new/new_typed只接受无host_context合同，不通过public
setter暴露半配置call。新target为私有字段，只提供只读getter，参与冻结call全等及retained费用。
普通与有界 Program 验证都要求它属于 `required_bindings` 且是与函数合同一致的 Local
UiWidget 或 Animator。作者未配置目标可以保存，Editor 须在编译阶段拒绝；运行时不推断
Self、同名对象或首个对象。

对象解析、完整代次、Owner/slot/source、当前执行scope及授权由Runtime/组合Host拥有，Core
不读取Widget或Project状态。当前实现与验证状态见[本版计划](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/blueprint-function-library-m6b2-plan.md)；
此处API说明不代表App/Native/Web已完成验收。

## 公开 Number 属性调用

`CompiledLibraryCall::new_public_property` 原子冻结原 ImportId 与单一 Host context。
`public_context_import()` 只读返回导入身份；普通与有界 Program 校验均验证 Property Number 签名。
`input_types()` 包含独立 `public_target: Handle` Host pin，业务 `inputs()` 不包含该 pin。
VM 只接收真实 Owner/Instance，抽出 receiver 后才验证业务元组，并分别调用
`Host::library_public_function` / `begin_library_public_task`。默认实现拒绝授权。
Runtime 继续拥有完整来源、lease、Ready UI、原目标 FIFO 与 typed 回执校验；Core 不读 Widget。

## 同步 Function 的显式业务错误分支

`cell.sync-number-errors.v1` 复用原 `LibrarySyncMeter` 与同步 Number Host 入口。
默认 `propagate` 保留纯数据求值和缓存；只有显式 `CaptureBusiness` 模式增加执行输入、
`then` / `failed` 分支及宿主稳定错误端口，属于内部控制流，不属于外部写入或等待。
Core 在调用 Host 前按冻结错误目录预收有界诊断复制信用，与 Number 成功值的 8 字节信用分开。
返回错误先核验完整声明 code/field，只有冻结 code/description、无 field 的 Business 可进入失败分支；
未知错误和技术故障继续终止当前调用。同步 Business 也必须完成真实计费，已记录的首个技术错误优先。

每次执行流重新到达调用节点时退休前次成功与错误结果；同次尝试只发布一组对应分支的数据。
共享编译/准备校验追踪最近一次调用的 `then` 与 `failed` 支配关系，不能从失败路径读取旧成功值。
Pure Function 图拒绝显式捕获控制流；普通同步 Function 仍可按数据需求求值。
具体 profile、静态包与 App 运行门由
[函数库契约](../docs/architecture/blueprint-function-library-contract-v1.md)及对应阶段证据管理。
