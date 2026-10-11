# 蓝图断点调试与 VM 改进实施记录

用户于 2026-10-11 批准整体方案，起始基线为 `blueprint-improve@5730aef2`。
每个阶段完成相关验证后独立提交，不将后续阶段混入前一提交。
测试项目按当前格式新建，不支持旧数据兼容或迁移，也不改写既有用户项目。

## 阶段

| 阶段 | 内容 | 当前状态 |
| --- | --- | --- |
| P1 | 作者位置、版本身份、节点访问与单步、原子校验及预算 | 已提交 `b4a67612` |
| P2 | 离线配置、用户状态持久化、范围与冻结运行绑定 | 实现及相关验证通过，作为独立阶段提交 |
| P3 | F9、节点菜单、标记、命中高亮、列表与折叠图导航 | 下一阶段 |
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

环境检查的锁定 metadata 成功，正式 EUI 字体为 10499104 字节；已有 48 个 Arena/export
LFS 资源未实体化仍作为环境限制保留，没有扩大修复范围。编译器既有警告及 Web 尚未由
GUI 使用的 P2 服务警告未作为错误隐藏。

本阶段运行证据来自真实 CellEditor/ProjectSession 的无窗口测试，不等于原生视觉验收。
P3 再通过当前格式新建 QA 项目验收实际 F9、菜单、标记、列表和命中导航；Web 目前仅有
编译证据，浏览器实际存储与交互需单列验证。跨实例同步公开调用调试仍待 P5。
