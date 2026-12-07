# M6B1 有界日志、进度与可信内置 Task

日期：2026-10-16。实现基线 `fd21f14566190c0812e2399b5ca532c7777d92ed`。
用户已批准 M6 五类范围、逐版验收和自主推进。本页细化已批准 M6B 的第一版，
本版已完成双端验收，真实结果见[验收证据](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-diagnostic-task-2026-10-16/README.md)；
本页保留实施合同，[总方案](blueprint-function-library-m6-plan.md)的后继范围保持开放。

## 范围与现有入口

本版只开放可信内置、标量 compute Task 的有限分片计算及日志/进度；不扩大旧 WASM
scalar/buffer/typed imports、guest raw、Query/Effect 对象绑定或同步 Function。
现有 NativeInvoker 没有 Task factory，App FunctionTaskHost 只接外包，Runtime 默认拒绝
非空 capabilities；必须真实贯通三个入口，不能用假 WASM/grant 或同步循环加动画代替。
SDK 与 Runtime 不互相新增依赖，Project/作者格式仍由唯一 Definition/Command 拥有。

## SDK 接口边界

新增 `task` 模块和明确 `observations = true` 标签，只允许 scalar compute Task，
首参数为 owned `OwnedTaskContext`，返回 `BlueprintTask<O>`；O 继续使用 sealed
`BlueprintOutputs`（包括 NodeResult）与原完整输入/输出校验。该 Context 不是输入 Pin。
宏和真正 trait/关联类型共同决定输出类型，不按返回类型拼写猜测别名。
旧 Function 同步入口仍拒绝 Task；guest 导出、buffer/typed 和普通借用 Context 拒绝此模式。

Task 通过 finite-fold 构造有限总工作量，单次 poll 最多 256 units，总量最多 1,000,000。
原函数是短时 factory；每个 step 必须是可信、有界的 Rust 算法。泛型 Rust callback 和 heap
不获得抢占、硬实时或内存沙箱保证；第一版只在组合根批准一个已审计的 SHA-256 32 字节状态。

`NativeTaskPoll` 区分 Pending、只出现一次的 Ready 与之后的 Consumed；每次返回本 poll
实际完成的 work_units，外层累计预算不会因 drain/轮询重置。Context、取消、fatal、输入、
诊断与输出共享同一次调用状态，禁止接受其他 factory 创建的 Context/Task。
系统错误和取消为 sticky fatal，函数捕获局部错误后返回 Ok 不能绕过它们。

能力仅 `cell.diagnostic.log`、`cell.diagnostic.progress`，注册声明与当前宿主授权都需满足。
SDK 不自行授予权限；Context 没有公开 new/Default。报告 Context 可共享同一状态，不能
通过 clone 重置累计预算。诊断每次先验证、计费再复制，和输入/输出共用 ValueBudget 的
Host-call 计数（默认 64）与总字节预算。另限制 log 4096 UTF-8 字节、label 256、诊断累计
64 KiB、有界 outbox，取走 outbox 不退款。序号递增、无 serde/Runtime 对象伪造入口。

有限 fold 的进度从真实 completed/total 派生，初始 0、最多 32 个里程碑；不按时间伪造百分比。
自动报告应在成功 step 之后计数；总工作完成不等于成功输出已经接纳。

## Runtime permit 与接纳

在原 `begin_library_task` 已经通过 library_preflight/Host 授权后，捕获真实 EffectCallId，
特别保留 evaluation 的 ordinal。不要从 App pending 构造 authority，不新增一份 Core call 身份。
私有记录、节点字符串与容器在复制/插入前有明确计费；外国/重复 ticket 失败时清理。

`prepare_library_observation_permit(ticket, host)` 只有在原 ticket 已登记，VM 真正 Suspended
于该 LibraryCall、Run Running、Owner/instance/generation 当前有效，并经当前 Host 明确
诊断授权后签发 opaque permit。许可不可反序列化；scope、真实 call、冻结引用与 SourceLocation
由 Runtime 绑定，App 不接受客体自报这些字段。

`accept_library_observation(permit, candidate, host)` 再检查原 ticket、permit、来源、序号、
声明能力和当前授权，然后调用正式 Host 诊断接收 hook。默认 hook 拒绝；只有组合根当前
精确内置发行被批准。Runtime 的原 publish_messages 和新日志共享实际 source/预算验证，
不解析字符串推断权限或预算类型。

初始上限：每 call 64 events/64 KiB；每 invocation 128/128 KiB；每 Owner 1024/1 MiB；
每 Run 4096/4 MiB。累计计数不能随显示清空、分片或下一节点重置；Owner/调用退休按原
生命周期清理有界记录，Run 总计保持到 Run 结束。预算失败为系统 Budget，不能被 M6A 捕获。

Paused 不启动 factory、不 poll 算法；已生成的有限候选可按原身份接纳，不续 VM。
调试在普通首帧前排队的内置任务明确等待 Resume；原外包 debug 完成语义保持。
Stop、Owner 退休、取消、授权撤销和迟到/重复候选必须拒绝。独立调试 Cancel 不退休 Owner 时，
按原 scope/call/ticket 终结对应非终态进度行，保留计数并显示“已取消”；同 invocation 的其他
已接纳调用不变。满 completion FIFO 只保留原
结果重试，不能再次运行算法或重复发日志。

## App 顺序与中央授权

`org.cell.diagnostic` / namespace `3525bf9c-3e9c-41b9-8d92-7aebacdf3200` /
version `1.0.0` / release `cell-diagnostic-1`，新增 `sha256_chain` compute Task。
输入 seed 默认 Cell、UTF-8≤4096；rounds 为 1..1,000,000、默认 65,536；输出 64 字符 hex。
先 SHA256(seed) 作有界初始化，随后迭代 SHA256(previous_digest32)；进度标签明确为“迭代轮数”。
日志只报告开始/计算结束，不泄露 seed。两端和独立 Rust 参考核对相同 digest。

组合根中央策略只允许此确切注册/发行/完整冻结合同的两种诊断能力，且作用于当前真实
Run/Owner/instance。目录、SDK capabilities 和外包执行 grant 均不能代替该策略。
提供当前运行的明确诊断撤销路径，并在 factory、poll 与接纳前重新核准；不持久化权限。

App begin 只排队 owned 参数；实际 Runtime permit 后才启动 factory。内置分流必须发生在
外包 resolver/Wire 前，不造 ValidatedModule、WASM reference 或 FunctionExecutionGrant。
为避免重入借用，App 分开收集待启动 ticket、签发 permit、有限 poll、逐候选 Runtime 接纳、
最后原 completion drain；Host hook 与 FunctionTaskHost 不同时持有重叠 mutable borrow。

每次 App advance 的前后 drain 共用 8192 work units，单 poll≤256、持续 round-robin；
2 ms 只软停止后续 slice，不能抢占一个 Rust step。只为真正可继续的内置工作重排公平 Host
轮次；外包等待、Paused、终态不自唤醒。原 normal_tick_started / startup / debug 门保留。

Live Run 的来源、cursor 或授权读取暂时 Busy／版本读取竞争时，不消耗掉最后一个继续通知。
只对 Running 且已有真实 builtin pending 的调用登记一个 Run／session generation 绑定的只读
等待槽，沿原 ProjectTaskHost 与 immutable-read retry 在 worker／Web timer 中从 16ms 起退避；
完成仅请求原 Host 再次同步核准，不能作为执行授权。成功核准与 Stop 清请求并取消 token，
晚回执不能造出新 Run 的执行请求；普通 startup 没有真实 builtin 时不会由这条 lane 启动。
瞬时 cursor Busy 不标记作者改变，实际读出不同版本才标 source_stale。

进度显示只读当前 Run，最多 8 行、10 Hz 投影；不把进度当作者数据、调试游标或最终成功。
日志走原 OutputService 与真实源。普通帧仍按原时钟推进，不宣称整个 App active_time 为零。

## 每版出口

SDK/macros 真正正反编译与取消/fatal/预算/Consumed；Runtime真实 Suspended/ticket/序号/源/
累计预算、Paused/Stop/revoke/FIFO；App 多 slice 参考 digest、同 advance 总配额、后台公平性、
准备及 debug-before-first-frame；wasm 检查与真实 Chrome；正式作者创建、双端实际运行、
撤销、保存新进程/页面重开、作者正文保持；文档/格式/依赖门和独立提交。

B1 准备阶段的历史清单在本机 m6/b1/preparation，本页与实际源码为当前实施依据。
后续真实对象绑定属于 M6B2；外部业务 Host 等待 M6C，不能以本版关闭整个 M6B。
