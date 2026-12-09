# Host 运行上下文迁移接口

本文件记录 P2 之后的 P3 协作切分和源码迁移状态。共享上下文已实现为 `PreparedPlayerInput`，
三个 Host 已使用同一上下文；阶段验收仍以统一测试和实际运行记录为准。审查基线为
`14fb6ae1` 上的三个 App Host，按 [阶段计划](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-player-refactor-plan.md)
逐项迁移原实现，保留同一个 Player/RunSession，不新增简化的产品 Host。

## 运行准备与作者证明分开

`RuntimeInput` 暴露生命周期所需的冻结程序、绑定计划和资源。P3 的只读
`PreparedPlayerInput` 在它之上提供域运行输入、精确资源反查和函数实现；以下是职责映射：

```text
PreparedPlayerInput: RuntimeInput
  exact_key(FrozenResourceRef) -> Key
  ui(Key) -> shared PreparedUiRuntimeData
  scene(Key) -> shared PreparedSceneRuntimeData
  function_catalog() -> borrowed [LibraryCatalogEntry]
  task_libraries() -> shared PreparedFunctionLibraries
  sync_libraries() -> shared PreparedSyncLibraries
  entry_policy() -> ProjectMain | StandalonePrefab
```

`exact_key` 必须验证完整 Project/Asset/Kind/Version，不按 AssetId 单独匹配，不将 pinned
旧版本代替浮动版本。映射可预构建，只保留一份权威冻结目录。`entry_policy` 只表达运行入口
差异，替代 `trial_graph.is_some()`；不把 BlueprintEditContext 传入共享 Host。

UI 数据由 UI 迁移任务定义：`cell_ui::UiRuntimeData<R>` 持有稳定身份、节点树、样式、公开
Slot，制作侧将其转换为可校验的 Prepared UI IR。`PreparedUiDocument::decode/from_layout`
留在制作适配器；运行端不得通过作者 Frozen bytes 重新解析编辑信息。Widget、焦点、IME、
Clipboard、资源子视图和公开 Slot 的原实现迁入 `player::ui`，平台输入继续经过统一 Input。

Scene 数据由资源迁移任务定义：`cell_resources::scene::SceneRuntimeSnapshot` 仅保留 scene、
资源、预处理数据、projection、需求/就绪、版本映射和运行预算统计。作者 wrapper 保留
ProjectRevision、author revision/dirty/cursor、provenance。编辑器入口完成现有
`matches_provenance`、资产正文、完整版本闭包及载荷 hash 核验后，才提供共享快照。
中立 source identity 是内容相等性 stamp，不授予执行或读取权限。

共享 `PreparedSceneRuntimeData` 只再组合冻结 key、共享 SceneRuntimeSnapshot、投影版本到
精确运行 key 的映射。发布端从已验证容器构造同形输入，不构造伪造的 ProjectSession 或作者
Revision。动态场景准备继续通过有序请求/结果和 OperationContext 完成，迟到结果归原 Run。

## 函数目录、实现与权限

现有 `LibraryCatalogEntry` 仅包含 `Arc<LibrarySpec>`、`ExactCallableRef` 和
`Option<LibraryPackageSource>`；它不持有函数指针或 Host 注册对象。该类型由 SDK
`cell_blueprint_function` 拥有，编译器与编辑器重导出，Player 无需依赖编译器。

当前已提取的唯一共享实现位于 `player::functions`：内置注册、外部与同步实现容器、可撤销
grant、诊断状态和 advance 预算。App 已通过重导出实际调用共享实现；同步复用策略由 App
显式注入，原单测一并迁移，测试结果以统一测试代理报告为准。

以下原执行实现已整体迁入共享 Host，协议保持唯一：

- Task FIFO、typed/buffer 预算、任务回执、公开 Number/Animator 操作、同步实例复用与失效。
- Native process/网页 Worker 平台执行实现，以及完整取消、退休和输出预算。

Project 中的函数包发现、冻结读取、持久文档解码和用户授权表留在 App/发布构建。验证后的
包与本地授权进入运行实现准备器；发布文件永远不序列化 grant。grant 的 active/generation
继续由共享原子状态维护，撤销影响所有克隆，不因切换新 Run 绕过原过程隔离或预算。

Native helper 的 `current_exe` 与构建时预期摘要由各可执行程序注入；固定布局、摘要格式、
拒绝符号链接与受控 `HelperPlan` 的校验唯一位于 `platform::helper::plan_at`。
Player 持有同一 ProcessBackend/Supervisor，不能每次新 Run 重置全局 quarantine。
每个 Host 在访问进程缓存前验证自身 provider 与可信计划；已知未执行的缺配置/计划错误不占用缓存，
已有成功 backend 也不能使缺 policy 的 Host 获得执行能力。新计划与已接受计划不一致时明确拒绝。
Web 后端继续使用 `player/web/function-tasks.js` 的同一 Worker bridge，不复制执行语义。

`eui_winit::HostWaker` 实际为 `Arc<dyn Fn() + Send + Sync + 'static>`。共享层定义同形的
RuntimeWaker，App 可以直接传入该类型；函数后端无需为唤醒而依赖 EUI 窗口层。

## 运行输出与显示适配

共享输出结构只包含运行语义：

```text
RuntimeOutput
  message: blueprint::RuntimeMessage
  host_source: blueprint::FrozenResourceRef
  host_kind: cell_runtime::OwnerKind
```

`message.source` 继续指向实际代码位置，可能来自共享 Blueprint Library；`host_source`
指向产生输出的 UI/Scene/Blueprint 宿主，两者不能合并。Owner 已退休后仍使用产生消息时
捕获的身份，不去当前选中作品重新查来源。完整 RuntimeMessage 继续携带 Run/Owner 身份。

App 将共享输出映射为现有 OutputSource/OutputOrigin，并从可选符号或作者冻结表恢复显示名。
进程全局 OutputService、输出面板、过滤与用户设置留在 App；原 Host 有界消息队列迁入
Player，容量、字节统计、截断和错误分类保持原行为。无符号的发行包可以显示精确资源身份。

## 文件所有权与迁移顺序

| 任务 | 源码范围 | 输出与交接 |
| --- | --- | --- |
| UI | `frontend/ui/runtime_instance*`、`prepared_scene` 运行部分、resource proxy | `player::ui` 与 Prepared UI IR；制作转换保留上层 |
| Scene/资源 | `editor/scene` 快照 wrapper、`frontend/scene_view/runtime_overrides*`、运行渲染 snapshot | `cell_resources::scene`、共享场景运行状态/帧接口 |
| 纯目录 | 编译器当前 `LibraryCatalogEntry` 及重导出 | SDK 类型，编译器/Player 单向依赖 SDK |
| 函数准备/执行 | `frozen_function_input`/`frozen_sync_input` 运行部分，builtin/diagnostics/function_tasks | `player::functions`，Project 读取和 helper 清单留 App |
| 三 Host 整合 | `application_runtime_host*`、`runtime_ui_host*`、`runtime_scene_host*` | 原 Host 使用 RuntimePrepared；整体移动到 Player，App 重导出/薄适配 |
| App 验收接入 | 运行控制、Scene prepare IO、输出面板和平台设备 | 只调用共享实现和窄端口，统一测试代理运行全部检查 |

UI/Scene 运行 DTO、SDK 目录和三个 Host 已完成源码下沉。任何过渡泛型都不得把作者类型带进
发行端依赖闭包。内部任务、记账、权限和同步工厂回归已迁到 Player 原模块；纯编译器仅为
dev-dependency 测试 oracle，图 fixture 不依赖 Editor/Project。运行 maps、grants 和预算
保持私有，App 真正 Project 集成测试使用指定 Owner 的只读观测与受控故障 API；
`test-support` 字段和分支不进入普通发行。原有 GUI、公开 Slot、任务/取消、音频和动画
验收仍是独立门禁。


## VM 引用与附加载荷的身份

`PlayerRunAsset.source` 是 `Option<FrozenResourceRef>`。UI/Scene/Blueprint 等可绑定运行资源
具有 `Some` 完整来源；函数包、字体、图像等没有对应 VM ResourceKind 的附加载荷为 `None`，
目录仍保留完整 project/key/kind/内容身份。`frozen_reference` 对 `None` 明确拒绝，
不能用 BlueprintLibrary 分类代替函数包身份。函数包类型合同由精确 PackageSource、真实
SDK 合同/发布 digest 与经验证的包目录匹配；运行 grant 仍由本地宿主单独授予。

`ApplicationRun::drive_frame` 统一执行原前后回执接纳、对象安装、场景采样/查询失效、VM 时间片
和后续安装。App 只保留来源授权、作品试跑政策和显示适配，Cell 使用同一入口。准备失败或
推进失败停止并退休候选；已成功的 VM 步数在后续安装失败时仍通过 partial tick 报告保留。

真实 Host 通知发生在普通 UI frame 外时，组合根为该独立 turn 打开并结束 advance epoch；
帧内 service/control 重入仍共用同一 quota。观察、授权或重复 drain 不能续期同一预算；
下一次真实 Host turn 也不能永久复用上次已经到期的软时限。service 仍使用零模拟时间。


## 发布输入的执行许可与预算保留

发行包只声明代码来源和合同，不携带执行授权。组合根核验内容、归档和实际所需精确函数后，依据本机启动动作创建 `FunctionInstallationLease`。该不可序列化对象绑定 content id、本机安装 generation，以及精确函数包来源、调用引用（含实现摘要、profile 和合同摘要）与能力集合。每个发行 Task/Sync grant 必须来自同一 lease；无 scope 的编辑器会话 grant 不能移植到发行上下文。

`ApplicationRun` 在冻结和安装之前认领单次 Run。安装任一步失败会通过 RAII 撤销已认领的 lease；停止、运行故障或释放 Run 后，保留的 Prepared Arc 和 grant 别名均不能重新启动。另一 Run 的认领失败不会撤销原 Run。重新打开已验证的内容需要新的本机准备动作与安装上下文，不能从包中恢复许可。编辑器的会话审批由原适配层维持。

`PreparedPlayerInput.resource_retention` 只保留非序列化预算所有权，没有调用或授权方法。Native 加载器将领域解码之前取得的内容闭包 admission 锚定在输入生命周期内；Host 和 Run 的字段销毁顺序使运行数据先于 admission 释放。此字段不宣称限制渲染器、第三方分配器或整个进程 RSS。
