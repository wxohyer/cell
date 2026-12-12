# 蓝图调用现场与只读调试检查

本文描述 P4 的当前实现。断点配置与冻结源码绑定见
[个人断点契约](blueprint-personal-breakpoints.md)，分阶段证据见
[调试实施记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/blueprint-debugging-implementation-2026-10-11.md)。

## 所有权与正式入口

- `blueprint` 拥有真实 VM 调用帧、已求值缓存、Pin 来源、执行轨迹与故障快照。
- `cell_runtime` 拥有 Run/Owner/实例/Invocation 身份、暂停租约、实例变量与有界终态历史。
- `cell_editor` 在既有授权入口编排查询、冻结源码解析、个人监视列表和界面选择。
- `blueprint_editor_frontend` 只展示有界投影并产生设备无关调试意图，不拥有 VM 或作品正文。
- GUI 与 Agent 使用同一 Runtime 服务。调试检查不走作品修改旁路，不修改 Project Revision、dirty 或 Undo/Redo。

## 身份与生命周期

暂停检查使用完整 `DebugTaskLease`，帧检查再加入 `FrameId`，Pin 使用完整
`SourceLocation`。代码来源是确切 `DefinitionSourceKey`，宿主 endpoint 是另一身份；
不能只凭节点 ID、实例序号或展示列表下标授权查询。

继续、单步、策略更新及 Run 退休会使旧暂停租约失效。界面在上下文变化时退休旧
Widget 投影，使迟到选择不能解释成新列表中的同一序号。源码定位只读取本次 Run 的
冻结定义，不用最新作者正文替代。调用帧定位默认指向该帧的实际调用位置；明确选中
轨迹后才定位对应轨迹来源。

终态历史使用独立的 `DebugHistoryLease { scope, generation }`。历史在任务取消或
清理帧之前捕获，因此任务目录已不包含失败调用时仍可检查。已故障 Run 可以读取已
保留历史，但不能因此恢复控制权限；Stop、Run 关闭或切换清除旧历史与界面身份。
历史不是跨 Run 的日志文件，也不写入作品或个人断点持久化文件。

## 调用栈与值

调用栈来自 VM 的实际帧，不根据作者图推测调用关系。当前帧可选择，展示入口参数、
局部变量、返回值与临时值；实例变量单独展示。名称和结构字段来自确切冻结定义与
TypeTable，保留真实类型。数组和结构递归展开有深度、子项和总行预算。

字符串、文本、对象、Handle 和 Resource 的内容默认隐藏。故障检查摘要和任意自由文本
不直接拼接到检查面板；展示已知诊断类别。Agent 私有检查仍需现有 Host opt-in 和项目
授权，不把私有值放进公共 Observe 响应。

## Pin 监视

`CompiledProgram::debug_pin_sites` 返回正式作者数据 Pin，排除 Flow Pin、合成默认值
节点与重复编译映射。监视绑定调用、冻结代码版本、帧及完整 Pin 来源；换调用或旧帧
退休后不能把监视自动绑定到碰巧同名的新对象。

`debug_watch` 只读取实际参数、正在求值的输入、缓存或已完成 effect 值，绝不为了
显示值执行节点、推进 VM、调用 Host 或写缓存。状态明确区分：

| 状态 | 含义 |
| --- | --- |
| `Cached` | 已存在真实值；`Value::None` 也是已缓存的空值 |
| `NotEvaluated` | 对应 Pin 尚未求值，不使用猜测值或隐式执行补齐 |
| `Unavailable` | 当前帧、类型或来源不支持读取 |
| `Truncated` | 值超出本次快照预算，明确省略 |

故障历史只能读取故障时捕获的 Pin，不把其他节点的最终值重算为故障值。故障 Pin
优先保留各帧当前来源节点的操作数，再与帧变量共享行数和字节预算；这不是全图 Pin
转储，也不是任意时刻回放。

## 执行轨迹

轨迹记录 VM 实际发生的 `BeforeNode`、`BeforeEffect`、`AfterEffect`、`CallEnter`、
`CallReturn` 和 `AwaitInstall` 阶段，带单调序号、已用步数、Frame、来源和访问 ordinal。
不会制造未实现的 `AfterNode` 或把展示节点当作执行事件。循环重复访问保留不同 ordinal。

轨迹为有界环形缓冲，显示总数、丢弃数与截断状态。清空保留累计序号和丢弃计数。
开启或关闭采集使用 Runtime 原子预检，已有 VM 与后续任务继承同一策略；预检失败不
部分安装。轨迹查询与清空都不会推进执行，修改采集策略也不改变作品。

## 预算与故障现场

Core 默认关闭采集，不改变普通 VM 的既有预算。Editor Run 显式启用：

| 项目 | Editor 默认预算 |
| --- | --- |
| 当前调用轨迹 | 128 条、32 KiB |
| 故障快照 | 64 帧、256 值、64 KiB |
| Run 终态历史 | 32 条、2 MiB |

Runtime 在安装策略前核对全部 VM 增量、会话预算和历史预留，不用固定估算绕过
Core 实际需求。复制历史前先腾出容量，变量、故障帧/Pin 与轨迹均计入保留预算，
历史按 FIFO 淘汰。查询有独立数量和字节限制，截断必须显式返回；历史目录预算不足
不能悄悄遗漏记录。

栈快照先预留各层调用帧，再分配参数、局部变量和输出的展示空间。默认执行深度
上限为 64，包含最外层入口。深度或步数耗尽时，当前调用以故障结束。编辑器在调度时
启用超限暂停，先保留故障现场并结束超限任务，再暂停会话供检查。继续运行不会重新执行已耗尽预算的调用。

故障现场保留来源、实际调用帧、当前来源节点 Pin、故障时实例变量与有界轨迹。
捕获发生在 VM 清理前；之后读取不依赖已移除任务，不读取变化后的实例变量冒充
故障值。取消、恢复失败、Host 安装失败和预算错误均通过正式终态捕获路径处理。
无法保留的部分报告截断或不可用，不保证无限深调用栈或无限大值。

## GUI 与 Agent

调试页默认位于右侧高侧栏，保持原页身份和可移动性，不重置用户已保存的停靠偏好。
运行中的默认底部辅助区高度固定，不再以该低区域承载 P4 的完整现场检查。
调试页提供帧选择、分组值、Pin 选择与监视、轨迹开关/清空/选择、终态历史和冻结源码
定位。故障自动打开调试面板并选择故障记录。冻结源码视图保持只读；它与检查视图
分别持有正确的暂停或历史身份，关闭视图不清除 Runtime 故障记录。

新增 Agent 工具沿用正式 `NativeRequest`、权限校验与响应预算：

- `run.debug.pins`
- `run.debug.watch`
- `run.debug.trace`
- `run.debug.capture`
- `run.debug.history`
- `run.debug.history_fault`
- `run.debug.history_trace`
- `run.debug.history_variables`

未知字段、跨 Run/Owner/实例/帧请求、过期暂停或历史 generation 均拒绝。本文不声称
新增 CLI 快捷语法；实际字段及权限见[自动化接口](../../app/cell_editor/docs/automation.md)。

## 验收边界

Core、Runtime、展示投影、真实 ProjectSession 的无窗口回归与 Native 界面验收分别
报告。Web 编译不能代替浏览器交互与存储验收。跨实例同步调用恢复、异步来源及 Host
边界依[跨实例调试契约](blueprint-debug-calls.md)，阶段证据见实施记录；
执行模块收敛与完整应用门禁仍属于 P6。
