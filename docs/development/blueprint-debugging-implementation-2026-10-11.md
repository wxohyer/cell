# 蓝图断点调试与 VM 改进实施记录

用户于 2026-10-11 批准整体方案，起始基线为 `blueprint-improve@5730aef2`。
每个阶段完成相关验证后独立提交，不将后续阶段混入前一提交。
测试项目按当前格式新建，不支持旧数据兼容或迁移，也不改写既有用户项目。

## 阶段

| 阶段 | 内容 | 当前状态 |
| --- | --- | --- |
| P1 | 作者位置、版本身份、节点访问与单步、原子校验及预算 | 已提交 `b4a67612` |
| P2 | 离线配置、用户状态持久化、范围与冻结运行绑定 | 已提交 `f93445e6` |
| P3 | F9、节点菜单、标记、命中高亮、列表与折叠图导航 | 实现、相关回归与 Native 界面验收通过，独立提交 |
| P4 | 调用栈、变量、Pin 监视、轨迹与故障现场 | 待实施 |
| P5 | 跨实例同步调用恢复、异步来源与 Host 边界 | 待实施 |
| P6 | 执行模块收敛、热点索引化与完整应用验证 | 待实施 |

条件断点、日志断点和命中次数作为后续增强。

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
