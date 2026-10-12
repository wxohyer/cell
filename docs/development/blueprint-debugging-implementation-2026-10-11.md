# 蓝图断点调试与 VM 改进实施记录

用户于 2026-10-11 批准整体方案，起始基线为 `blueprint-improve@5730aef2`。
每个阶段完成相关验证后独立提交，不将后续阶段混入前一提交。
测试项目按当前格式新建，不支持旧数据兼容或迁移，也不改写既有用户项目。

## 阶段

| 阶段 | 内容 | 当前状态 |
| --- | --- | --- |
| P1 | 作者位置、版本身份、节点访问与单步、原子校验及预算 | 已提交 `b4a67612` |
| P2 | 离线配置、用户状态持久化、范围与冻结运行绑定 | 已提交 `f93445e6` |
| P3 | F9、节点菜单、标记、命中高亮、列表与折叠图导航 | 已提交 `145f8d3d` |
| P4 | 调用栈、变量、Pin 监视、轨迹与故障现场 | 已提交 `2d66dd44`；相关回归与 Native 界面验收通过 |
| P5 | 跨实例同步调用恢复、异步来源与 Host 边界 | 实现、当前格式阶段回归与 Native 界面验收通过，独立阶段交付 |
| P6 | 执行模块收敛、热点索引化与完整应用验证 | 已完成；固定候选的完整 App 与 Native/Web 验收通过，见 [P6 验收记录](blueprint-debugging-p6-acceptance-2026-10-12.md) |

条件断点、日志断点和命中次数作为后续增强。

P6 的当前执行归属、准备预算、回执及调试投影契约见
[执行内核说明](../architecture/blueprint-execution-kernel.md)。后文 P1-P5 中的
“尚未开展”描述是对应阶段的历史边界，不覆盖上述 P6 最终验收记录。

## 当前边界

- 断点是个人用户配置，不写作品正文，不改变 dirty、Revision、作者游标或 Undo。
- 作者声明与运行绑定分离；代码资源与宿主实例来源分离；运行绑定使用确切冻结版本。
- 默认 Run 级暂停；只有选定 VM 能在单步许可内推进，其他队列和时钟保持暂停。
- 纯节点仅在实际求值时命中；读取值不执行节点、Host 或改变缓存语义。
- 折叠端口、注释和路由不是运行节点，不创建虚假断点或调用帧。
- 移动和布局不触发当前 Run 重编译或断点配置回读回写。
- GUI 和 Agent 复用正式服务；迟到请求分别校验项目、会话、配置、运行和暂停租约。

## P1

`DebugSite` 目录保留作者 SourceLocation、运行节点和可选精确 DefinitionSourceKey，
拒绝不可执行位置、重复位置和版本不匹配。`ParameterBinding` 保留入口参数值来源，
不生成额外可见断点位置。Node 单步与原 Checkpoint 低层诊断模式分开。

按 Frame、作者节点和访问 ordinal 去重，同次访问的依赖计算不重复命中；覆盖循环再次
命中、函数步入／步过／步出、内部断点优先和 Delay 等待。单实例策略先预检全部 VM、
版本、generation 和内存预算，再统一安装；索引和访问记录纳入预算。

`Engine.prefab` 测试夹具通过正式 `initialize_function` 一次建立当前函数入口、返回
和默认执行连线，不恢复旧函数事件入口兼容。其他 Command 接口保留自己的事件语义。

## P2

详细接口、身份和权限契约见[个人断点配置与冻结运行绑定](../architecture/blueprint-personal-breakpoints.md)。

- 纯配置模型保存 Project/代码 Asset/Definition/Graph/Node 和 enabled；修改幂等、有 generation、数量和字节预算、有界分页，恢复失败不覆盖原状态。
- Controller 复用现有 `ProjectUserStateWriter`，不创建旁路文件通道；区分内存接受、入队、实际写入完成和失败，匹配真实 writer generation。
- 项目安装、关闭、同项目重开和切换均退休旧加载身份；读取绑定 project/session generation/serial。读取未完成或损坏时禁止空配置覆盖。
- 读取接入 Host completion waker，写入复用现有生命周期 flush；旧写入回执不能确认新配置已保存。
- 个人状态加载成功不冒充作品命令完成。曾发现此信号干扰异步命令等待，已修复生产路径并新增阻塞真实 CreateAsset 的回归，未批量放宽既有测试。
- 运行准备等待配置时保留已经编译的输入，不重新编译，不消耗作者冲突重试预算，不增加全局作者 busy；取消及会话退休仍优先处理。
- 应用从本次不可变编译输入解析作者节点，按完整冻结代码键生成 Node 策略。不同版本分别匹配；未进入本次运行或不可执行的节点保留为未绑定记录。
- Runtime 完整替换 source 策略批次，先预检所有相关 VM、版本及预算后统一安装；已有和后续三种正式实例注册路径均继承，空批次清除继承断点。
- 显式实例覆盖保持独立，支持清除覆盖后恢复继承；启动暂停不清除断点，也不制造阻断后续更新的隐式覆盖。
- 新增离线 `project.debug.breakpoints.list/set/remove/clear`，不要求 live Run。修改需明确 Host opt-in，但不要求作品写租约；不放宽旧作者命令或 live 调试权限。

### 当前格式项目验证

持久化测试通过真实 Desktop provider 新建项目和 UI 文档，制造未保存作者修改，再设置
断点并核对 dirty、作者游标、历史和 Revision 不变。正式保存后关闭重开，校验用户配置、
UI 内容及已发布版本；同时覆盖写入失败重试、损坏读取、同项目迟到结果和旧 writer 回执。

实际 CellEditor 测试通过作者命令建立 `BeginPlay → PrintString`。Shared 路径从该当前定义
正式导入 Library，再经当前 Program codec 和正式 ImportFiles 创建引用该 Library 的新宿主，
始终在 Library 中查看作者图，不打开 Shared 宿主的非自有图。未依赖当前不支持的 Blueprint
提取入口，没有伪造 CompiledProgram，也没有忽略不正确的宿主投影请求。

Inline 和 Shared 均在普通 Run 的首次 Print effect 前暂停；禁用、重新启用和删除策略不
推进 VM、队列或时钟，不改变作者状态。移除后实际打印一次；Screen 和 Console 各一条且
具有相同调用、作用域、来源及文本。重新启用后连续两次重启均再次命中。Shared 的代码
Asset/Definition/冻结版本与宿主 endpoint 分别核对，确认为不同资源身份。

## P3

画布通过独立的 `BlueprintDebugContext` 和调试请求队列接入个人配置服务。
上下文保留 Project、代码 Asset、Definition、Graph、项目会话与配置 generation，以及
可选的完整冻结代码版本；作者编辑租约与调试视图租约分别校验。

- F9 经统一 Input 的 `blueprint.breakpoint.toggle` 进入聚焦画布；文本输入、被覆盖的作者画布与其他弹层不能误触发。
- 真实节点右键提供添加、移除、启用和禁用；菜单保留完整来源、配置代际、节点与投影租约，拒绝迟到动作。合成区块边界不进入断点目录。
- 断点区分已配置、已启用、本次冻结版本已绑定和当前暂停位置。只有暂停游标的节点不会被误当成禁用断点；标记独立于节点与 pan mesh 缓存。
- 调试页支持离线分页列表、启用／禁用、移除、明确清空和保存重试；显示期望、已保存及运行绑定状态。首次选择调试页即挂载列表，不要求先启动 Run。
- 普通项目运行命中后自动打开调试器。当前可见作者画布的完整版本匹配时直接定位；其他情况从本次 `PreparedRunInput` 的确切冻结字节建立只读视图，校验代码来源、指纹、作者位置与运行节点，不读取最新作者正文替代。
- 定位使用原 `focus_node` 进入包含命中节点的折叠组，并把节点居中到固定工具条下方的可见区域。独占运行遮挡作者画布时明确使用冻结视图，不能把保留的几何误判为可见。
- GUI 步入／步过／步出明确请求 Node 粒度。每次已接受请求捕获粒度并跨 CPU slice 和策略重绑定保留；移除最后一个断点不会让该次单步回到内部效果检查点。旧 Agent 入口仍按请求接受时的策略粒度执行。
- 普通命中的 Host generation 只在用户明确控制且完整暂停租约仍有效时接管。调试读取、自动展示和断点修改不推进 VM；效果安装继续使用原确切许可。
- 单次事件的调试暂停时间不占 10 秒执行预算，恢复后保留此前已使用的时间；1000000 步上限保持。

冻结视图绑定具体 Run 和暂停租约。恢复、停止、运行切换或策略更新使租约退休时关闭旧视图。
独占运行下需要先关闭只读冻结窗口再继续或单步，关闭本身保持运行暂停。

### Native 当前格式验收

通过正式作者命令新建 `BeginPlay → PrintString` 项目，保留独立 QA 用户状态，
在实际应用中创建并保存包含 Print String 的折叠组。验收应用使用独立 Bundle ID
`dev.cell.bpdebug.p3-c03e`。

- 实际 F9 移除并重新添加断点，节点右键禁用后变为启用入口；这些个人配置操作保持作者文档干净。
- 普通“运行项目”在 Print String 效果前暂停，自动显示本次冻结源码、进入折叠组，显示红色已绑定标记和黄色当前节点边框。
- 在只读冻结画布按 F9 移除最后一个断点，随后实际点击“步过”，出现一次 `Hello Cell` 屏幕输出，控制台仅有一条相同文本；未再停在内部效果阶段或重放输出。
- 临时展开 QA 组、设置个人断点后，作品 Undo 只撤销展开；个人断点保留。保存后状态明确为已保存、Ready。
- 正常退出并重开应用，蓝图及折叠组恢复且文档干净；首次点击离线调试页显示同一完整代码／图／节点身份的启用断点，普通运行再次命中。
- 验收中发现并修复独占区域遮挡、工具条覆盖命中标题、来源说明越界和首次离线调试页为空，均保留相关回归或实际界面证据。

QA 项目为 `p3-app-breakpoint-BjSU6N/canvas-breakpoints.cell`，用户状态位于同目录的
`user-state`，应用位于 `native-p3/Cell Editor.app`；均相对下述生成物根目录。
界面截图在验收对话中展示，结构化结果保存在 `native-p3-acceptance.json`。
本次 Native 视觉案例为 Inline 蓝图；Shared 的代码／端点分离仍以 P2 无窗口整合测试为证据。

## P4

P4 于 2026-10-12 完成 Native 验收。接口、身份、预算与隐私边界见
[调用现场与只读调试检查](../architecture/blueprint-debug-inspection.md)。

- 调用栈来自真实 VM 帧，可选择入口参数、局部变量、返回值与临时值；实例变量独立展示，类型及结构字段来自冻结定义与 TypeTable。
- Pin 目录只列正式作者数据 Pin。监视绑定完整调用、代码版本、帧和 Pin 来源；读取不求值、不执行 Host、不推进 VM、队列、时钟或作者历史。缓存空值、未求值、不可用与达到预算分别展示。
- 轨迹记录真实节点、effect、进入／返回及等待安装阶段，保留序号、访问 ordinal、帧、源码与步数。环形缓冲有数量／字节预算、累计与淘汰数；开启／关闭策略原子预检，后续任务继承。
- 终态历史在取消／清理 VM 前捕获，保留故障帧、当前来源节点 Pin、故障时实例变量与轨迹。任务移除后仍可读，不用最新实例值冒充故障值；历史具有独立 scope/generation 租约，并在 Stop 或 Run 退休后清除。
- Core 默认不采集。Editor 显式启用 128 条／32 KiB 轨迹，故障最多 16 帧／64 值／16 KiB，Run 历史最多 32 条／2 MiB。所有预留与复制纳入预算，超限显式截断或拒绝。
- GUI 的文本、对象及资源内容默认隐藏，故障检查摘要使用已知类别；Agent 私有读取沿用 Host opt-in、项目授权、完整身份与响应预算，不进入公共 Observe。
- 新增八个正式 Agent 工具：`run.debug.pins/watch/trace/capture/history/history_fault/history_trace/history_variables`，不新增第二执行服务或 CLI 写入路径。
- 源码定位使用本次 Run 的确切冻结字节。实时帧、轨迹与历史分别校验身份；历史定位不依赖已移除的活跃任务。

### Native 发现与修复

实际应用发现函数调用的临时值显示内部 Port ID，已在展示层改用冻结定义的正式端口
名称，并增加 Outer 临时参数名称和值的回归。运行时值、Pin 身份和作品正文不变。

P4 控件增多后，默认底部辅助区的固定高度挤掉了调用栈与值区。调试页现默认位于右侧
高侧栏，仍使用原 `debugger` 页身份并保持可移动，不重置用户停靠偏好；PROJECT 与输出
继续位于底部。21 项布局／工作台回归及 7 项既有调试器回归通过。

### 当前格式 Native 验收

新建、正式导入并保存两个当前格式项目。成功图为 `main → Outer → Inner`，Outer 的
真实循环三次访问 Branch，将局部计数从 40 增至 42；Inner 计算 `(42 + 2) / 2 = 22`，
Outer 再加 8 返回 30。故障图仅将分母改为 0，不更换执行器或伪造 CompiledProgram。

- 实际界面显示三层帧、Inner 参数 `42 / 2`、局部值 42、操作数 `44 / 2`，以及 Outer 参数 `40 / 2`、局部计数 42、临时端口 `numerator = 42 / denominator = 2`；文本隐藏。
- 添加 Divide 输出监视时显示未求值，轨迹仍为 53 条；真实单步后同帧监视显示已缓存 22。两个函数返回后仅剩 main，旧 Inner 监视显示帧已返回，不重新绑定。
- 循环轨迹保留不同访问 ordinal，选择记录可定位冻结的 Outer 分支。实际完成后 Screen／Console 输出 30，作者图仍为五节点五连线、Clean，无新增 Undo。
- 真实除零后活动调用目录为空，控制按钮禁用；故障记录自动选中，保留 Inner／Outer／main 三帧、参数 `42 / 0`、局部值 42 与 `44 / 0` 操作数，以及 53 条轨迹。
- 任务移除后仍可选 Caller 帧并定位只读冻结源码，离开现场再选历史得到相同快照；在历史中添加 Divide 输入 Pin 监视仍读到缓存 44，不重算。最终日志仅有除零诊断，没有打印 30。
- 成功与故障项目验收前后作者文件 SHA-256、HEAD 的 generation、commit、catalog 与 session hash 全部一致，保持发布代际 2。正式保存／关闭／重开以及只读定位的无窗口回归也比较完整作者字节、Revision、dirty 与历史。

生成物根目录仍为 `/Volumes/App/codex/cell-blueprint-debugging-20261011`：成功项目
`p4/success-dCqltq/p4-success.cell`，故障项目 `p4/fault-vK3yaa/p4-fault.cell`；
最终侧栏应用分别为 `native-p4-success-sidebar/Cell Editor.app` 与
`native-p4-fault-sidebar/Cell Editor.app`。成功侧栏仅带入同项目正式保存的个人断点文件，
未复制旧停靠偏好。作者前后证据及结构化结果位于 `p4/`，界面截图在验收对话中展示。

### 被隔离的早期样例变化

早期 `success-Nq7PKs` 样例发生真实作者变化：运行之前调用节点的数据 Pin 重生、三条
数据边删除，随后两条输入边重新连接并保存，造成最终打印默认文本。该样例不作为
P4 通过证据，原文件、出版档案与限定该应用／时间段的输入记录保留在
`p4/unexpected-change-evidence/`。

记录存在声明选择、拖拽、Dirty 与保存，但不记录输入发起者。用户明确未编辑；
不能把控制工具报告的应用变化归因于用户，也不能据此认定正常载入或 Runtime 检查
自动写作品。源码审计确认程序化 Select 更新不提交作者事件，同值声明选择是 no-op；
保存重开及只读定位两项独立回归均未复现。输入来源仍未确认，不作确定归因；
之后使用隔离新项目、不同应用名及应用内调试入口，并核对完整作者前后状态。

### P4 回归与限制

| 验证 | 结果与证据 |
| --- | --- |
| `blueprint` / `cell_runtime` lib | 各 98 项通过；`logs/p4-core-runtime.log` |
| Blueprint frontend lib | 234 项通过，1 项既有 GPU 测试忽略；`logs/p4-frontend.log` |
| App P4 检查 | 新增检查目标分别通过，包含过期／跨作用域拒绝、只读、脱敏与故障任务移除；`logs/p4-app-inspection-final.log`、`p4-app-fault-final.log`、`p4-author-port-captions.log`；首次全组中的故障 Pin 预期已按当前来源节点契约修正并单独重跑通过 |
| 保存重开／只读定位 | 2 项通过；`logs/p4-native-independent-regressions-run2.log` |
| 自动化协议／授权回归 | 99 项通过；`logs/p4-automation-regressions.log` |
| 应用运行回归 | 10 项通过；`logs/p4-application-run.log` |
| 布局／既有调试页 | 21 项及 7 项通过；`logs/p4-default-debugger-dock.log`、`p4-default-dock-breakpoint-regressions.log` |
| Native 全目标／wasm lib | 最终源码检查通过；`logs/p4-final-native-check.log`、`p4-final-wasm-check.log` |
| Native 签名及实际界面 | 两个隔离侧栏应用签名检查通过，成功／故障界面路径通过；`logs/p4-native-sidebar-package.log`、`p4-native-fault-sidebar-package.log` |

Web 仍只有编译证据，未完成浏览器实际存储与交互验收。八个 Agent 新工具有严格协议、
授权与正式服务回归，但未单列逐工具 Native 传输端到端验收。未声称完整 workspace、
GPU 像素或跨实例／Shared Native 调试通过；P5 与 P6 保持独立阶段。

## P5

契约见[跨实例同步调用、异步来源与 Host 边界](../architecture/blueprint-debug-calls.md)。
公开同步 Function 与严格生命周期清理采用不同 VM 模式；前者允许真实断点和 CPU
时间片，但所有帧都禁止等待、异步 Task 及生命周期安装。声明与编译器只接受完整
导入签名为 Function 的跨实例调用，Runtime 在 begin 前重验确切冻结端点。
Pure Function 的外部效果限制保持，不引入新节点模板或作品格式迁移。

调用方的同步段保留到确切回执实际消费；同 Owner 的无关事件不能插入，同步后代
沿原 Scheduler 继续。Into/Over/Out 进入真实 callee 或恢复 caller，真实作者实参
依赖仍可先命中；目标 FIFO 前驱不在 StopWorld 中被跳过或擅自执行。
每个 VM 的真实预算独立累计，异步 Task 来源不能拼成假同步帧或虚构共同计数。

GUI 增加因果来源、等待来源及完整身份校验的调用方选择。现有 Agent Frames 与
History 响应增加调用关系、截断标记及等待状态，无新增调试工具或平行协议。
历史在清理前最多捕获 16 条／16 KiB 真实关系，保留双方冻结代码及端点来源，
纳入原历史 reservation。Function 等待按确切 scope、ticket、kind 区分同步队列／
返回，不误标为独立异步 Task；等待查询不推进时钟、事件、VM 或 Host。

本阶段回归发现并修复：公开返回已入队、调用方尚未消费时的票据取消归属；改选
调用方后全局 Continue 遗留旧 callee 暂停；同步 Host 边界遗漏 Prefab 销毁；
Host 效果及取消连续 panic 遗留临时许可。公开票据在消费或取消前保持 Runtime
归属，关闭先取消真实 VM 再回收孤立记录；异常终态只捕获及取消一次，不盲重试。

当前格式新建 Function 与 Task 项目使用正式导入、保存、关闭及重开路径。
caller 用 1 ms Delay 让 child Ready 在普通调度中完成，再暂停 PublicCall；不能
让单步自动执行初始化前驱。嵌套公开 Function 正式编译和执行打印 `42`，保留
`leaf → child → root` 两条真实关系。QA 生成器已实际执行 `KEEP=1`，不是未启用
开关的空测试通过。

| P5 阶段回归 | 结果 |
| --- | --- |
| Blueprint Core lib | 106 通过，包含 8 项公开同步模式回归 |
| Runtime lib | 124 通过，包含 20 项调用链／只读查询及 6 项 Host 边界回归 |
| 作者定义／编译器 lib | 分别 14／56 通过 |
| Blueprint Frontend lib | 234 通过，1 项既有忽略；其中调试筛选 8 通过 |
| 当前格式 App | 9 通过，包含公开端口命名及重号隔离；原生 QA 保留生成器另行启用并 1 通过 |
| Agent 因果输出／脱敏筛选 | 4 通过 |
| App 自动化／运行集成 | 分别 132／73 通过；自动化嵌套子进程另有 1 项通过 |
| 旧调试器／P4 现场／布局回归 | 分别 7／7／21 通过 |
| Native／wasm App 全目标编译 | 均通过，不等于浏览器或 Native 界面验收 |
| 文档／格式／差异检查 | 473 Markdown 文档检查、fmt check、diff check 通过 |

生成物根目录为 `/Volumes/App/codex/cell-blueprint-debugging-20261011/p5`。
当前 Function 项目为 `function-5s5l0g/p5-function.cell`，Task 为
`task-g8HDO4/p5-task.cell`，各有独立 `user-state` 和确切冻结 metadata。
`native-author-before.txt` 保存六个作者文件 SHA-256 与两个项目完整 HEAD。
完整回归日志为 `runtime-complete-final-2.log`、`author-compiler-regressions-final.log`、
`frontend-regressions-final.log`、`app-ready-positive-nested-final.log`；
`native-qa-fixtures.log` 记录实际保留项目。

Native Function 已实际完成参数依赖步入、真实 callee 参数 `41`、同步来源展示、
内部 Add 断点优先、步出返回原 caller、整段步过及缓存 result `42`；两次 Run 的
屏幕与 Console 输出均为 `42`。验收后六个作者文件与两个完整项目 HEAD 与基线一致，
记录在 `native-author-after-function.txt`。

Native 检查发现公开调用 Pin／Watch 名称显示内部 PortId，已按冻结定义的节点、
导入和端口上下文修复，避免本地及不同导入重号串名；Function／Task 缓存监视、
重号隔离与既有 P4 临时值定向回归通过。两份新版应用已重新打包。

2026-10-12 完成新版 Native 复验：Function 的公开 Pin 选项显示 `argument/result`，
Watch 显示 `P5 public call.result · Number · 已缓存 · 42`；刷新前后轨迹保持 16 条，
整段步过返回原 main 帧，继续后实际输出 `42`。本次 Run 为
`bprun:01a12d24-8ff1-7ab3-92c0-76d7a0f5f961`。

Task Run `bprun:01a12d22-e826-7dd0-9766-178ee2d215b8` 在独立 child 的 Delay
断点暂停，展示确切 Task 异步来源和双方冻结代码／端点。单步安装 Delay 后，
刷新仍为 0.250 秒、4 条轨迹；选择真实 caller 显示等待独立 Task 的 HostTask
回执。由 caller Continue 正常命中 child 的 Host 创建节点断点，继续后输出 `42`。
Completed 保留现场仍展示同一来源，等待显示已结束且不能改选活动调用方；停止后
所有调试授权退休。另一次只读运行确认 Task Pin 选项同样显示 `argument/result`。
Native 证明 Host 创建节点及返回路径可完成；第三 Owner 和效果精确次数由当前格式
App 与 Runtime 回归证明，不以 GUI 截图推断未展示的内部计数。

最终六个 P5 作者文件 SHA-256 与两个完整项目 HEAD 均与基线一致，
`native-author-after-final.txt` 与 `native-author-before.txt` 逐字节比较通过。
完整结果见 `native-p5-acceptance.json`。Task Console 仅一条业务输出 `42`，
另有一条 Audio Xrun 缓冲告警，未阻止本次执行；不据此宣称音频验收通过。

首次 Task 与新版 Function 载入曾阻塞于 OS 读取项目清单；堆栈与系统日志已保留。
本次系统日志明确记录旧授权 code requirement 不匹配及可移动卷授权等待，随后项目
正常载入。主代理未改系统权限、未申请全盘访问，也未修改存储／VM 来掩盖阻塞。
证据为 `logs/native-task-opening-sample.txt`、
`logs/native-function-restart-opening-sample.txt` 和 `logs/native-restart-file-access.log`。
完整 Agent／应用旧回归和最终 Native／wasm 门禁已通过；原始日志在 `p5/logs/`。
P5 作为本次独立阶段提交，未开始 P6；浏览器交互、GPU 像素和完整 workspace
门禁不由阶段编译或本次 Native 用例替代。

## 验证证据

生成物根目录：`/Volumes/App/codex/cell-blueprint-debugging-20261011`。
构建缓存：`/Volumes/App/codex/cell-blueprint-refactor/current-native-acceptance-target`。
P2 的临时目录通过该任务目录下的 `tmp` 或显式 `tempdir_in` 创建。
Cargo 使用工具链 1.99.0 和 `--locked`。筛选集存在交叉，不相加宣称独立测试总数。

### P1 门禁

| 验证 | 结果 | 日志（相对生成物根目录） |
| --- | --- | --- |
| Blueprint / Runtime all-targets | 157 通过 | `logs/p1-core-runtime-final.log` |
| 函数布局编译回归 | 4 通过 | `logs/p1-compiler-final.log` |
| 应用 all-targets | 通过 | `logs/p1-app-final.log` |
| Blueprint / Runtime / Editor wasm | 通过 | `logs/p1-wasm.log` |
| 应用调试筛选 | 16 通过 | `logs/p1-app-debug-current-function.log` |
| 运行宿主共享夹具 | 8 通过 | `logs/p1-host-current-fixtures.log` |

### P2 门禁

| 验证 | 结果 | 日志（相对生成物根目录） |
| --- | --- | --- |
| Runtime 全部 lib 测试 | 77 通过，0 失败 | `logs/p2-runtime.log` |
| 配置、绑定目录、权限及持久化首轮筛选 | 32 通过；2 个端到端夹具问题已在下列定向测试关闭 | `logs/p2-app-breakpoints-final.log` |
| Inline CellEditor 端到端 | 通过 | `logs/p2-ui-breakpoint_binding_tests-final.log` |
| Shared Library CellEditor 端到端 | 通过 | `logs/p2-shared-current-import.log` |
| 后台运行准备 | 5 通过，0 失败 | `logs/p2-ui-application_run_preparation_tests.log` |
| 自动化协议及权限 | 91 通过，0 失败 | `logs/p2-automation-.log` |
| Controller 全部专题 | 246 通过；1 个异步等待断言已在下一行关闭；5 个按原设置忽略 | `logs/p2-project_controller--final.log` |
| Controller 剩余浏览器状态失败用例 | 1 通过，0 失败；保留错误可见和最终后台空闲断言 | `logs/p2-browser_state_failure_is_visible_without_project_conflict-passed-check.log` |
| 运行宿主 | 8 通过，0 失败 | `logs/p2-application_runtime_host-tests.log` |
| 应用运行 | 10 通过，0 失败 | `logs/p2-application_run-tests.log` |
| Native all-targets 编译 | 通过 | `logs/p2-native-all-targets.log` |
| Runtime / App wasm lib 编译 | 通过 | `logs/p2-wasm-complete.log` |

Controller 的既有忽略项未被取消或伪称通过。历史失败日志保留，以上定向重测明确记录其
最终结果；没有因测试失败放宽当前格式、作品发布或 Shared 所有权规则。

### P3 门禁

| 验证 | 结果 | 日志（相对生成物根目录） |
| --- | --- | --- |
| Blueprint 全部 lib 测试 | 81 通过，0 失败 | `logs/p3-core-runtime-final.log` |
| Runtime 全部 lib 与修正后定向回归 | 78 通过；新增夹具的暂停／挂载顺序修正后剩余 1 项通过，共覆盖 79 项 | `logs/p3-core-runtime-final.log`、`logs/p3-runtime-inheritance-passed.log` |
| Frontend 最终全量与居中断言定向重测 | 全量 227 通过，1 个旧坐标期望修正后通过；共覆盖 228 项，原 GPU 像素比较 1 项忽略 | `logs/p3-frontend-delivery.log`、`logs/p3-hierarchy-focus-passed.log` |
| 前端断点投影与有效视口定位 | 4 通过，0 失败 | `logs/p3-viewport-focus.log` |
| App 断点、持久化与运行绑定筛选 | 54 通过，0 失败 | `logs/p3-app-breakpoints-final.log` |
| App 原有调试筛选 | 51 通过，0 失败 | `logs/p3-app-debug-regressions.log` |
| 独占区域遮挡回归 | 1 通过，0 失败 | `logs/p3-covered-author-canvas.log` |
| 首次离线调试页回归 | 1 通过，0 失败 | `logs/p3-offline-tab.log` |
| 最终调试页回归 | 6 通过，0 失败 | `logs/p3-debugger-delivery.log` |
| 最终 Native all-targets | 通过 | `logs/p3-delivery-native-check.log` |
| 最终 App 与共享依赖 wasm lib | 通过 | `logs/p3-delivery-wasm-check.log` |
| Native QA 应用构建及签名 | 通过 | `logs/p3-native-package-delivery.log` |
| 实际 Native 输入、定位、步过及保存重开 | 通过 | `native-p3-acceptance.json` |

筛选集与定向重测存在交叉，表中不累加为独立测试总数。历史失败日志保留，
定向重测关闭了具体失败；未降低精确坐标、作者数据不变、暂停或当前格式校验要求。

环境检查的锁定 metadata 成功，正式 EUI 字体为 10499104 字节；已有 48 个 Arena/export
LFS 资源未实体化仍作为环境限制保留，没有扩大修复范围。编译器既有警告及 Web 尚未由
GUI 使用的 P2 服务警告未作为错误隐藏。

P2 的运行证据来自真实 CellEditor/ProjectSession 的无窗口测试；P3 补充了上述独立
Native 应用验收。浏览器实际存储与交互、自动 GPU 缓存像素比较、Native Shared 场景及
更完整的函数调试流程尚未在本阶段验收。Web 当前只有编译证据，跨实例同步公开调用
调试仍待 P5；P4、P5 和 P6 保持待实施。
