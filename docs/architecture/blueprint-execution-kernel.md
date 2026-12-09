# 蓝图执行准备、共享索引与应用调试投影

状态：P6 已实现并完成限定范围的 Native/Web 验收。验证版本、命令和限制见
[P6 验收记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/blueprint-debugging-p6-acceptance-2026-10-12.md)。

## 执行与作品权威

`blueprint` 拥有运行语义，`cell_runtime` 拥有 Run、Owner、任务、票据及调度。
App 的项目运行、当前图试跑和 UI 测试使用正式 ApplicationRun，不由画布更新、
切换页签、缩放或平移推进 VM。Frontend 不再保留无人调用的独立运行器。
既有直接 Core 图执行调用方仍可使用旧适配接口；这不构成第二套 App 运行入口。

作者定义和连接仍由 Project/Document 管理。执行索引、调试目录和控件都是可重建
投影，不拥有作品正文、作者 Revision、Undo/Redo 或新的连接权威。

## 不可变准备与复用

`CompiledProgram` 保留公开可变 payload；不在其中放入需要猜测失效时机的缓存。
`PreparedProgram` 私有强持有原 `Arc<CompiledProgram>`，准备节点、入口、稳定 Pin、
Host 规格及调试目录。外部 `Arc::make_mut` 得到独立分支，修改后必须重新准备。

Runtime 的每 Run 注册表以确切 Arc 身份复用准备结果，并再次校验 `Arc::ptr_eq`。
强引用覆盖缓存存续期，地址不会被另一份程序重用。实例与新增共享索引在合计
容量检查成功后一起发布；失败不能留下部分注册。退役实例不再需要的 Plan 可回收。

Frame 共享只读目录，保留自己的值、控制结构和累计预算；正式 `ProgramInvocation`
不再持有旧 `Executor` 的运行、断点和输出状态。旧 `new*` 是直接 Core 调用的准备包装，
只有显式共享 PreparedProgram 的入口承诺跨 Invocation 复用。

## 有界准备

- 共享索引的保守 reservation 上限为 16 MiB；准备前验证 scratch 上限为 32 MiB。
- VM 私有累计预算保留 16 MiB、100,000 步及 64 帧深度等原有限制，暂停和恢复不重置预算。
- `event_schemas`、`locals` 的外层条目以及 `node.outputs` 的序列项在遍历前计费；空集合和空字符串也消耗预算。
- 规范 PortId 与友好别名属于不同命名空间，规范身份优先，不能被同名别名覆盖。
- reservation 不是分配器统计或 RSS；规模与复用断言不等于已经测得端到端性能提升。

实现入口为 [PreparedProgram](../../blueprint/src/prepared_program.rs)、
[验证前扫描](../../blueprint/src/prepared_program/scratch.rs) 和
[Runtime 实例注册](../../runtime/src/instance.rs)。

## 调试面板只读投影

选择以完整 task/scope 身份保留，不按旧列表下标选择移动到该位置的其他任务。
已挂载面板通过正式、有界的 `debug_targets` 查询比较 task、scope 和状态；任务总数
相同不代表目录未变。未变化的空闲轮询不重建控件，也不推进 VM、时钟或 Host。

Completed、Cancelled、Faulted 历史使用确切终态租约，不能借用仍存活调用方的状态。
继续运行后任务退役会自动更新目录和控制按钮，不依赖用户点击“刷新”。
首次选中调试页根据实际 SideBarHost 的 Tab 身份挂载，不假定固定面板 ID 或位置。

## 作者提交回执与回显分离

`BlueprintSubmissionReceipt` 关联原 `SemanticRequestId`，明确区分 Accepted 与 Rejected。
来源仍须匹配原 ProjectSession 和绑定 generation。状态文字与 `model_changed` 不作为
提交成功的证明，其他请求、普通通知和未知结果不能解除本次提交等待。

已接受命令即使首次投影交付失败，仍保留原结果、作者基线和接受游标；后续只重读
投影，不重放 Command。正式投影与该回执对齐后才完成表单确认。明确拒绝解除提交
等待但保留 Draft，允许用户修改后重新确认；未知写结果不盲目重试。
同源恢复任务冻结或确认资源状态时，作者读取服从现有读取准入，避免消耗无效重试。

实现见 [作者事件消费](../../app/cell_editor/src/project_controller/blueprint_author.rs)、
[声明表单](../../app/cell_editor/src/ui/blueprint_functions.rs) 和
[调试投影](../../app/cell_editor/src/ui/debugger.rs)。

## 冷启动 GPU 准备

蓝图缓存仅在 atlas、mesh 与 viewport 全部准备成功后发布 ready 身份。真实提交预算
拒绝产生 Deferred，并沿共享 frame-resource 通道保留到 Host 的原有完成回调重试机制。
后来的成功 producer 不能覆盖先前 Deferred；不依赖额外缩放、输入或持续重绘恢复文字。
渲染缓存及重试不改变作者状态或 VM 执行。
