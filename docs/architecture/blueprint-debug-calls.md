# 跨实例同步调用恢复、异步来源与 Host 调试边界

本文是 P5 的运行契约。实施与各平台的验收状态以
[实施记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/blueprint-debugging-implementation-2026-10-11.md)为准。
它延续[个人断点](blueprint-personal-breakpoints.md)、
[只读现场](blueprint-debug-inspection.md)与
[输入、命令及作品权威契约](editor-interaction-command-contract.md)。

## 唯一执行与真实身份

跨实例调用仍使用 `RunSession` 的唯一 Scheduler、目标 Owner 队列和
`ProgramInvocation`。调用方与被调用方分别拥有真实的 Run、Owner、Instance、
Task、Invocation 与 Frame 身份；不能把外来实例的图塞进调用方 VM 后伪装成同一栈。
代码身份继续使用完整 `DefinitionSourceKey`，端点身份继续使用确切冻结资源、
公开接口与实例代际。共享同一个程序不合并实例变量、调用现场或权限。

公开 Function 采用可调试的同步调用模式。它可跨普通 CPU 时间片保留现场，
但在任何根帧或子帧都不能执行 Yield、Delay、WaitEvent、HostTask、CallTask
或跨实例 Signal 订阅。真正的生命周期清理仍使用原严格同步模式，不能取得调试暂停。
这两个模式不能因名称相似而混用。

## 同步调用与返回

PublicCall 在 begin 副作用前解析目标种类。普通 Handler 调用公开 Function
同样走同步调用入口；Function 调用另一个实例时只接受公开同步 Function，
不能用 HostTask 返回票据绕过异步限制。查询 Property 仍沿用原只读公开入口。

调用方保留实参、局部变量、求值缓存、执行位置和待返回的确切票据。
目标端沿正式端点解析、参数验证、任务容量预检及目标 Owner 队列建立真实 callee。
CPU Yield 不完成调用；返回以稳定 PortId 封装结果，一张票据只能消费一次。
观察现场不能为了显示返回值而推进 callee，也不能再次安装已经接受的 Host 效果。

调用方的 Owner 同步段一直保留到返回回执被调用方实际消费，而不是在 callee
退出或结果入队时提前释放。同 Owner 后续事件不能插入这段调用。
同 Owner 的真实同步后代允许作为该同步段的延续；无关任务仍遵守原 FIFO。
跨调用祖先深度、任务、待返回票据与保留数据均受现有预算约束。
每个实际 VM 的累计执行预算独立保留，不因暂停或恢复清零；这不表示多个 VM
拥有一份虚构的共同执行计数。

## 跨 VM 单步

| 操作 | 规则 |
| --- | --- |
| StepInto | 实参尚未准备时先经过实际作者依赖；调用被接受后进入真实 callee 的可见作者边界，重新签发完整暂停租约。 |
| StepOver | 在当前同步调用链内运行 callee，尊重它自己的断点；完成后返回调用方的下一可见边界。 |
| StepOut | 先退出当前真实 VM 帧；公开同步 callee 完成后回到其保留的调用方。 |
| Continue | 取消待完成的跨调用单步请求，恢复普通 Scheduler；不重放已接受效果。 |
| Cancel | 退休选定调用，按确切返回票据通知仍存活的调用方；旧租约不能控制新调用。 |

所有单步仍保持 Run Paused，只推进获准的调用链，不推进 Run 时钟、计时器、
外部输入或无关 Owner。目标 Owner 若存在不属于该同步段的 FIFO 前驱，调试不能
擅自执行或跳过该前驱；等待保留真实现场，Continue 才恢复普通调度。
切换到 callee、返回 caller 或恢复运行都退休旧暂停租约。

普通帧列表只展示所选 Invocation 的真实帧。跨 VM 关系另外展示为同步调用方，
不创建不存在的 FrameId，也不把异步来源混入同步栈。

## 异步来源与等待

公开 Task 是独立真实 Invocation，使用目标原 ready FIFO、自己的等待与返回票据。
`PublicCallObservation` 保存 caller、caller effect、target、ticket 与接口种类。
这些信息描述因果关系，不授予任意执行 caller 或 target 的能力，也不暴露实参正文。
关闭调用方或目标继续沿原取消及失败回执契约处理，迟到结果不能复活退休对象。

`debug_call_chain` 校验所选完整暂停租约，按所选 callee 到实际 caller 的顺序
读取有界关系目录。请求上限不足明确失败，不把截断的祖先链冒充完整来源。
Function 与 Task 的来源必须分别标示为同步调用方与异步发起方。

`debug_wait` 只读取 Scheduler 已安装的暂停：

- Delay 返回基于活动时间的剩余时长；暂停期间不会因墙钟经过而减少。
- WaitEvent 返回实际 EventId、目标实例与注册 barrier，不重放旧事件。
- HostTask 返回已经接受的确切 ticket，不再次提交任务或安装候选。

等待位置来自真实 VM 的 SourceLocation。普通断点暂停与已经安装的等待不能混淆。
终态诊断只能保留清理前确切捕获的有界关系及冻结代码来源，不能从后来出现的同名
实例或当前作者版本补造来源。历史来源不等于仍可执行的活跃调用。

## Host 边界

Host Query、Command、Task 仍使用冻结的类型化规格和原 HostDispatcher。
暂停中的 Host 访问只接受当前单步 scope 或确切结构安装 permit 的 scope；
真正的同步清理使用其既有专用授权，不借调试许可开放普通业务效果。
许可匹配完整调用身份，而不是仅匹配 Owner、实例名称或代码资源。

调试只能在进入 Host 前及结果已经接受后的真实 VM 安全点停住，不能暂停在平台
调用内部。Query 和 Command 返回前没有可供观察的成功结果；Task 接受后必须等待
其确切一次性回执。结构效果在 borrow 外安装，原 sealed permit 与匹配回执规则保持。

公开同步 Function 和同步生命周期清理都禁止通过命令排队安装 Blueprint start/close、
UI mount/close 或 Prefab destroy。同步 Function 也禁止启动包括 Scene replace 在内的异步平台工作。

Host entry、效果或 leave 抛异常时，故障现场先有界保留，临时单步与分配许可必须
收口。取消本身再次抛异常也不能遗留可执行许可；取消只尝试一次，未知平台效果结果
不能盲目重试。独立 Owner 和其已确认效果不能因另一个调用故障而被伪造回滚。

## 作者权威与验收

单步、等待查询、来源选择、监视与只读冻结源码定位都不是作品 Command，不写
作者正文、dirty、Revision 或 Undo。GUI 与获得授权的 Agent 查询共享 Runtime 数据，
外围重新验证项目、会话、运行、暂停及冻结闭包权限；旧索引不能重新解释为新调用。

回归应分别覆盖真实跨实例函数返回、内部断点、Into/Over/Out、同 Owner 排队、
其他 Owner 与时钟冻结、共享代码身份、取消/关闭及迟到回执、异步等待来源和 Host
异常收口。实际应用使用当前格式新建并正式保存、重开项目；验收前后比较完整作者
字节与项目发布身份，不以节点数相同代替作品未改变。

编译、无窗口回归、Native 界面验收、浏览器交互与 GPU 像素证据分别报告。
P5 不冒充 P6 的完整执行模块收敛或 workspace 全量应用验收。
