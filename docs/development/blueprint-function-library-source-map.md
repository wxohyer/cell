# 蓝图函数库 M0 源码接入与格式影响清单

> 核对日期：2026-10-11；源码基线 `5730aef29c9054435b6ccadc5e83f4f9f35aa2e6`。
> 本文是实施前的源码映射，不表示 LibraryCall、SDK、Bytes 或 WASM 后端已经实现。
> 2026-10-18 路径维护：已迁移的函数 bridge 链接指向 Player 唯一实现；历史基线与范围说明保持原记录。
> 这是基线接入审计；M0 新增静态契约的实现与验证见[阶段进展](blueprint-function-library-progress.md)。

设计权威见[统一设计](../architecture/blueprint-function-library-design.md)，阶段与产品验收见
[实施里程碑](blueprint-function-library-milestones.md)。下列路径以本基线为准，实施时重新检索具体调用方。

## 1 正式入口与增量边界

| 领域 | 当前正式符号与文件 | M1/M1A 增改范围 |
| --- | --- | --- |
| 作者定义 | `BlueprintDefinition` / `InterfaceDeclaration`， [behavior.rs](../../blueprint_definition/src/behavior.rs) | 独立 `library_imports` 与库描述；不得借现有图接口伪造 Rust 函数体 |
| 模板/属性 | `NodeTemplate` / `NodeProperty` / `FunctionPurity`，[types.rs](../../blueprint_definition/src/types.rs) | 一个 LibraryCall 模板和显式引用/覆盖/端口绑定；保留 Pure 与等待两个维度 |
| 节点正文 | `NodeData` / `GraphData`，[data.rs](../../blueprint_definition/src/data.rs) | 保持逻辑与 presentation 分开；新字段进入结构、数量和字节预算 |
| 类型化签名 | `node_signature` / `HostSignature`，[signature.rs](../../blueprint_definition/src/signature.rs)；`configure_node` / `configure_nodes` / `apply_typed_node_property`，[author_signature.rs](../../editor/blueprint/src/author_signature.rs) | 接受冻结库契约；缺库只保留静态占位，不由占位签名执行 |
| 作者计划 | `BlueprintAuthorPlan::from_kind_for_graph` / `BlueprintEditKind`，[author_commands.rs](../../editor/blueprint/src/author_commands.rs) | 同一正式计划原子增加 import、节点、真实 PinId；GUI/Agent 不各自拼接正文 |
| Project Adapter | `BlueprintProjectAdapter`，[project_adapter.rs](../../editor/blueprint/src/project_adapter.rs)；[program_adapter.rs](../../editor/blueprint/src/program_adapter.rs) | source requirements、资源引用、完整 Diff、候选验证同步覆盖库依赖 |
| 内存作者权威 | [incremental_adapter.rs](../../editor/blueprint/src/incremental_adapter.rs) | working definition/graph、增量 delta、materialize 和恢复覆盖新增字段；不得每次字段编辑重建全库目录 |
| 图编译 | `CompileProgramInput` / `CompileDefinitionInput` / `compile_program` / `compile_definition_with_types`，[program_compiler.rs](../../editor/blueprint/src/program_compiler.rs) | 新增只读 FrozenCallableCatalog 和已解析绑定；标准图、Shared/Inline 与 typed 路径一致 |
| 试跑 | `trial_definition`，[trial.rs](../../editor/blueprint/src/program_compiler/trial.rs) | 选中入口闭包纳入实际使用的库依赖；不把未调用库函数强行变成可执行要求 |
| 运行协议 | `CompiledProgram` / `Host` / `HostTaskHandle` / `ResumePayload`，[program.rs](../../blueprint/src/program.rs) | LibraryFunction/LibraryTask 的精确绑定、结构化错误和冻结结果 schema；不把库函数塞入封闭 HostOperation |
| VM | `NodeKind`，[graph.rs](../../blueprint/src/graph.rs)；`ProgramInvocation`，[invocation.rs](../../blueprint/src/invocation.rs) | 数据求值、执行到达、多输出、调用帧、取消、调试源定位接入同一协议 |
| Runtime | `HostDispatcher`，[host.rs](../../runtime/src/host.rs)；`RuntimeHost`，[bridge.rs](../../runtime/src/bridge.rs)；`RunSession::complete_host_task`，[scheduler.rs](../../runtime/src/scheduler.rs) | 库调用窄入口、scope 授权、结果接纳与错误归类；复用唯一调度器 |
| 应用准备 | `FrozenRunInput` / `resolve_asset`，[run_input.rs](../../app/cell_editor/src/run_input.rs)；`prepare_run`，[run_compile.rs](../../app/cell_editor/src/run_compile.rs)；[shared.rs](../../app/cell_editor/src/run_compile/shared.rs) | 内置发布清单与精确外部包描述组成冻结目录；[frozen_function_input.rs](../../app/cell_editor/src/frozen_function_input.rs) 核验授权、blob、archive 和模块闭包 |
| 外部导入 | `ProjectSessionPort` 的 begin/stage/seal/prepare，[session_port.rs](../../project/src/session_port.rs)；`prepare_import_graph`，[import_prepare.rs](../../project/src/import_prepare.rs) | [FunctionPackageProjectAdapter](../../editor/blueprint/src/function_package_adapter.rs) 消费 sealed import；Project 提供领域无关聚合校验，不识别引擎或执行 guest |
| 目录与执行权限 | [function_library_catalog.rs](../../app/cell_editor/src/function_library_catalog.rs)、[function_package_execution.rs](../../app/cell_editor/src/function_package_execution.rs)、[function_library_integration.rs](../../app/cell_editor/src/ui/function_library_integration.rs) | 授权 Query 形成静态目录；精确来源 proof 在原 Session/generation/cursor 的 Host 安全点应用，权限不进作品 |
| 异步执行 bridge | [function_tasks.rs](../../player/src/application_runtime_host/function_tasks.rs)、[function-tasks.js](../../player/web/function-tasks.js) | 真实 Native/Web guest、scope/ticket、完整结果、暂停 FIFO、取消与预算；只交付原 Runtime，不推进第二份 VM |

所有作者写入仍由 owning Domain Adapter 经 Project Command 接受；保留完整图目标、Revision、Principal、
取消和迟到回执合同。内置注册表不等于作品锁，前端目录也不成为第二份可编辑签名。

## 2 LibraryCall 逐节点效果、缓存与模板使用方

### 2.1 不可遗漏的语义使用方

当前 `NodeTemplate::has_external_effect()` 只接收枚举值；LibraryCall 一个模板对应多种效果后，
必须新增基于已解析 CallableSpec 的共同查询，不得简单把 LibraryCall 永久归类为 pure 或 impure。

| 使用方 | 当前行为 | 实施要求 |
| --- | --- | --- |
| [types.rs](../../blueprint_definition/src/types.rs) | 模板级 external effect；Pure 默认值为 Impure | 引入逐节点 resolved effect/suspension，未解析时不能默认 pure |
| [signature.rs](../../blueprint_definition/src/signature.rs) | 按本地函数声明决定调用执行引脚 | LibraryCall 依据实际 call mode/effect，Task 即使 compute 也有执行引脚 |
| `validate_sync_entries`，[program_compiler.rs](../../editor/blueprint/src/program_compiler.rs) | Pure 拒绝 external effect；所有同步函数拒绝 Task/Delay 等 | 递归检查 LibraryCall；Pure Query 可用，任何 Function 不等待 LibraryTask |
| `CompiledProgram::validate_function_purities`，[program.rs](../../blueprint/src/program.rs) | 已编译图再次校验效果和等待 | 与作者编译相同契约，不能只信调用点保存的 purity |
| `NodeKind::has_external_effect/can_suspend/has_execution_input`，[graph.rs](../../blueprint/src/graph.rs) | 决定执行与数据读取边界 | LibraryFunction 细分 compute/query/write，LibraryTask 总是 suspend |
| `ProgramInvocation::execute_evaluation/step/resume`，[invocation.rs](../../blueprint/src/invocation.rs) | Pure 动态 guard；Host epoch 失效；恢复清 cache；effect 结果按 ordinal 保留 | 编译和运行双重校验；多输出一次调用；CPU Yield 后不得混用旧查询 epoch |
| `stable_value` / `total_data_template`， [extraction.rs](../../editor/blueprint/src/extraction.rs) | 抽取使用更严格的闭合、全定义、无可变读取数据切片 | **pure 不自动意味着 total**：NodeResult 可失败，Query 可变；M1 对无法证明安全的库节点保守拒绝抽取 |
| [function_layout.rs](../../editor/blueprint/src/function_layout.rs) / [behavior.rs](../../editor/blueprint/src/behavior.rs) | 函数签名同步入口/返回/调用；作者操作检查模板 | 核对库引用与本地图接口两种来源，不把库调用绑定到不存在的图 ExportId |
| [execution.rs](../../blueprint/src/execution.rs) | 旧 Executor 有独立 cacheable_nodes 与 NodeKind 分派 | 新库节点旧路径明确 unsupported；不遗漏 match，不另实现不同语义的库运行器 |

M1 的 Query 必须有完整 Host epoch。若读取来源无法按 epoch 表达，拒绝注册可用 Query Function。
未来支持非缓存查询时，必须传递到下游缓存及包装 Pure Function，不能只禁 Query 节点自身缓存。
当前 Pure 查询证据在 [invocation_function_tests.rs](../../blueprint/src/invocation_function_tests.rs)：
纯函数内实际使用 HostQuery。该事实不证明跨运行确定性。

### 2.2 目录、前端与自动化使用方

`NodeTemplate::ALL` 当前为 53 项。一个新增通用模板可以增加该数量，函数目录条目数则不能再与
模板数量相等。以下固定数量和“一个模板一个条目”的假设必须逐一调整：

- [semantics.rs](../../editor/blueprint/src/semantics.rs)：`BlueprintNodeRegistry::default`、节点定义和 schema；
  [inspector_schema.rs](../../editor/blueprint/src/inspector_schema.rs)：属性 schema 与模板穷举测试。
- [blueprint_palette.rs](../../frontend/blueprint/src/blueprint_palette.rs)：groups、matches、icon、选择/拖入条目身份及 ALL 测试；
  一个选择项必须携带 CallableRef，不能只携带 NodeTemplate。
- [blueprint_surface.rs](../../frontend/blueprint/src/blueprint_surface.rs)、[blueprint_paint.rs](../../frontend/blueprint/src/blueprint_paint.rs)、
  [runtime_projection_tests.rs](../../frontend/blueprint/src/runtime_projection_tests.rs)：签名投影、执行/数据 Pin、多输出和诊断。
- [hierarchy.rs](../../frontend/blueprint/src/hierarchy.rs)、[inspector_metadata.rs](../../frontend/blueprint/src/inspector_metadata.rs)、
  [inspector_rows.rs](../../frontend/blueprint/src/inspector_rows.rs)、[blueprint_field_feedback.rs](../../frontend/blueprint/src/blueprint_field_feedback.rs)：
  库显示来源、参数/属性控件、字段反馈；颜色等专用模板分支只保留原意义。
- [runtime_projection_tests.rs](../../frontend/blueprint/src/runtime_projection_tests.rs) 当前显式断言 53；
  [reuse_authoring.rs](../../editor/blueprint/tests/reuse_authoring.rs) 遍历 ALL；
  [automation/schema.rs](../../app/cell_editor/src/automation/schema.rs) 校验模板 inventory，需另发布同源 callable inventory。
- [model.rs](../../editor/blueprint/src/model.rs)、[organization_tests.rs](../../editor/blueprint/src/organization_tests.rs)、
  [presentation.rs](../../blueprint_definition/src/presentation.rs)、[public_interface.rs](../../blueprint_definition/src/public_interface.rs)：
  核对模板匹配和结构验证；不得将库名义类型冒充现有图公开接口类型。

上表是语义改动清单；Rust 枚举穷举报错仍需全部处理。实施前执行以下检索，并区分生产使用方、
fixture 与测试计数，不能只修改匹配失败的地方：

```bash
rg -n 'NodeTemplate::ALL|has_external_effect|can_suspend|FunctionPurity::Pure' blueprint_definition blueprint editor/blueprint frontend/blueprint app/cell_editor
rg -l 'NodeTemplate::|use NodeTemplate::\*' blueprint_definition/src editor/blueprint/src frontend/blueprint/src app/cell_editor/src
rg -n 'CompileProgramInput|CompileDefinitionInput|compile_definition_with_types' . --glob '*.rs'
```

## 3 Host completion、错误与取消接入

| 环节 | 当前源码事实 | 需新增的库调用规则 |
| --- | --- | --- |
| 开始任务 | [bridge.rs](../../runtime/src/bridge.rs) 校验 scope、参数、private targets、lifetime 和返回 ticket 的 instance | 冻结 CallableRef 与结果 schema，完成派发前预留配额；外部首版 invocation lifetime |
| 等待 | [invocation.rs](../../blueprint/src/invocation.rs) 保存 suspended node/outputs/schema；Function 发出 HostTask 前拒绝 | LibraryTask 复用等待机制，不能伪装同步函数 |
| 完成入口 | [scheduler.rs](../../runtime/src/scheduler.rs) `complete_host_task` 校验实例、队列/载荷、引用与 ticket，一次入队 | staged 候选完整校验、结构化 CallError 与同一原子接纳点；后端不自行恢复 VM |
| 恢复 | [invocation.rs](../../blueprint/src/invocation.rs) `resume` 对 `Err(String)` 直接传播；输出再校验和计费 | 业务错误保留稳定分类与调用来源；失败不生成默认输出或 failed Pin |
| 恢复失败 | [scheduler.rs](../../runtime/src/scheduler.rs) 当前按 Protocol 诊断并移除任务 | 新库错误不能全部降为 Protocol；扩展类型化载荷或有界关联诊断，不解析 guest 文本判断等级 |
| 取消 | `ProgramInvocation::cancel` 与 `cancel_runtime_task` 清 frame/票据/等待/ready；[service.rs](../../runtime/src/service.rs) 有独立 service lifetime | 票据退休与 guest 停止分离；原生中断/Worker termination 后清理；迟到完成必须释放 staging |
| 调试暂停 | [debug.rs](../../runtime/src/debug.rs) / [invocation.rs](../../blueprint/src/invocation.rs) 保持执行游标和 lease | 后台可完成到 bounded staging；不推进 VM；执行 deadline 不因 Run 暂停而冻结，staging 等待另计限额 |

必须定义 preparing/running/staged 与终态的区别。完成队列满时保留同一候选并背压，不能重跑 guest；
取消可赢得尚未接纳的候选，AlreadyCompleted 只指完成门已接纳。错误 code 和字段可来自受控 guest payload，
SourceLocation、scope、包身份与错误等级由可信宿主绑定，不能相信 guest 自报的宿主身份。

M3 Bytes 对 [value.rs](../../blueprint/src/value.rs)、[controlled_value.rs](../../blueprint/src/controlled_value.rs)、
[events.rs](../../runtime/src/events.rs) 的递归检查与预算也是正式扩展。store 存活引用包括 VM、变量、
效果缓存、队列和后台任务 inputs/staging lease。取消后先撤销访问，确认 guest/Host 调用退出后再物理释放；
句柄小不代表底层字节免费。M1/M1A 不提前增加 Bytes 或借 String/Any 绕过预算。

## 4 格式与身份映射

权威表是 [format-baseline-registry.json](../architecture/format-baseline-registry.json)，2026-10-13 合并后所有登记格式均为版本 1，移除格式代际字段。下表按当前基线调整，不恢复旧版迁移。

| 格式 | 当前 schema | codec/常量归属 | M1A 计划 |
| --- | --- | --- | --- |
| cell.blueprint_program | 1 | [program_document.rs](../../editor/blueprint/src/program_document.rs)，BLUEPRINT_PROGRAM_SCHEMA_VERSION；decode_program/encode_program | 当前版本 1：完整库 imports、LibraryCall、覆盖、pin map |
| cell.blueprint_library | 1 | [attachment.rs](../../blueprint_definition/src/attachment.rs)，BLUEPRINT_LIBRARY_SCHEMA_VERSION | 当前版本 1：蓝图 Library 本身可调用 Rust 库，不能只升级 standalone |
| cell.ui | 1 | [layout_document.rs](../../editor/ui/src/layout_document.rs)，LAYOUT_DOCUMENT_SCHEMA_VERSION；[composition.rs](../../editor/ui/src/layout_document/composition.rs) | 当前版本 1：ResourceDocument.attachment 内嵌同一 BlueprintDefinition |
| cell.scene | 1 | [scene.rs](../../three_d/src/document/scene.rs)，SCENE_DOCUMENT_SCHEMA_VERSION；[scene_codec.rs](../../three_d/src/document/scene_codec.rs) | 当前版本 1：嵌入 attachment 的结构与引用验证 |
| cell.prefab | 1 | [prefab.rs](../../three_d/src/document/prefab.rs)，共享 SCENE_DOCUMENT_SCHEMA_VERSION | 当前版本 1：与 Scene 同批，不能遗漏 Shared/Inline |
| cell.blueprint_fragment | 1 | [fragment.rs](../../editor/blueprint/src/fragment.rs)，FRAGMENT_SCHEMA_VERSION | 当前版本 1：明确携带库依赖或拒绝不完整复制；不能只复制节点文本 |
| cell.ui.fragment | 1 | [fragment.rs](../../editor/ui/src/layout_document/fragment.rs)，版本 literal 1 | 当前仅 nodes/stylesheet/public_slots，不含文档级 attachment；无新增载荷则保持 1，并回归不夹带库依赖 |
| cell.scene_fragment | 1 | [fragment.rs](../../editor/scene/src/fragment.rs)，版本 literal 1 | 嵌套 SceneDocument 需跟随新 scene codec；目前显式拒绝 owner-level behavior，外壳无新语义则保持 1 |
| cell.session / cell.publication_journal / cell.recovery | 各 1 | [session_refs.rs](../../project/src/session_refs.rs)、[publication.rs](../../project/src/publication.rs)、[session_recovery.rs](../../project/src/session_recovery.rs) | 重建/重放/验证新领域正文；外壳没有新字段不机械升级，领域工作状态 schema 另核对 |
| 外部函数库包及 Wire/profile | 当前统一版本 1，已登记 | [WASM 包与 Wire](../../blueprint_function_wasm/README.md)、[项目包描述](../../editor/blueprint/src/function_package_document.rs) | M2/M2A 由各自正式 owner 校验；不复用蓝图 Library 的 schema_id |

当前完整模型同批更新机器登记的 formats、related_types、codec_sources、serde call inventory 和公开自动化 inventory。
不修改无关 model/material/texture 等版本。旧作者正文不受支持、失败保留原字节，不提供转换或迁移入口；
旧版本拒绝、正确版本往返和错误类型拒绝需要真实 codec 测试，不能只让静态检查表通过。

身份重映射具体入口：

- [remap.rs](../../blueprint_definition/src/remap.rs) 的 `BehaviorIdentityMap` 及完整 Definition/Graph/Node/Pin 引用处理。
- [behavior.rs](../../editor/blueprint/src/behavior.rs) 的 `remap_embedded_behavior` / `remap_embedded_behavior_with_sources`。
- [program_adapter.rs](../../editor/blueprint/src/program_adapter.rs) 的 `ProjectDocumentIdentityMap` 接入；
  [behavior.rs](../../editor/ui/src/behavior.rs)、[behavior.rs](../../editor/scene/src/behavior.rs) 的 owning 文档复制/引用。
- 库发布 ID、函数/端口字符串与实现摘要保持；作者 NodeId/PinId/LibraryImportId 按复制范围重映射；
  项目资源引用按 Project 复制计划重映射。禁止通过端口位置或显示名猜配。

## 5 模块依赖检查范围

| 模块 | 当前直接 Cell 依赖（以 manifest 为准） | 计划新增与限制 |
| --- | --- | --- |
| blueprint_definition | cell_id | 纯 DTO/作者库引用；不依赖 blueprint、Project、宏执行后端 |
| blueprint | blueprint_definition、cell_id | 调用协议和值语义；不依赖具体函数库、Wasmtime、Widget |
| cell_runtime | blueprint、blueprint_definition、cell_id | 生命周期/接纳/Bytes；不增加 Project writer 或 UI 依赖 |
| blueprint_editor | blueprint_definition、blueprint、cell_core、cell_id、cell_semantics、cell_project、db、math | 作者/编译/Adapter；运行时执行后端不进入编译器 |
| SDK（拟议） | 尚无 crate | 依赖纯描述与 Wire；guest 不需要依赖整个 runtime/editor；具体依赖由 M0 契约固定 |
| proc macro（拟议） | 尚无 crate | 编译期语法与代码生成；运行实例不读取 Rust 源码 |
| 包工具/平台 executor（拟议） | 尚无 crate | 分离纯静态包校验与 Native/Web 执行适配；Wasmtime 只在 Native 窄模块 |
| app 组合根 | 当前工作区既有组合依赖 | 注册内置库、后端、授权和冻结输入；正式库不反向依赖 app |

新第三方版本放 workspace.dependencies，子包继承；更新
[dependencies.md](../architecture/dependencies.md)、[workspace-policy.json](../../scripts/workspace-policy.json) 与
[workspace_dependencies.py](../../scripts/workspace_dependencies.py) 的可执行规则。不要为“统一接口”扩大 core/math/storage 的职责。

## 6 现有验证库存与新增范围

以下是已存在的测试文件，不表示本次执行或已经覆盖新功能。

| 层 | 现有库存 | M1/M1A 新增关注点 |
| --- | --- | --- |
| 作者/签名 | [behavior_tests.rs](../../blueprint_definition/src/behavior_tests.rs)、[tests.rs](../../blueprint_definition/src/tests.rs)、[function_semantics.rs](../../editor/blueprint/tests/function_semantics.rs) | 稳定 callable/port 身份、未知库结构保留、逐节点效果与 Task 禁止 |
| 编译/调用 | [program_compiler.rs](../../editor/blueprint/tests/program_compiler.rs)、[invocation_function_tests.rs](../../blueprint/src/invocation_function_tests.rs)、[invocation_debug_tests.rs](../../blueprint/src/invocation_debug_tests.rs) | 冻结契约不一致拒绝、Query 包装及跨 Yield epoch、多输出一次效果、失败源定位 |
| 抽取/复制 | [extraction.rs](../../editor/blueprint/tests/extraction.rs)、[fragment.rs](../../editor/blueprint/tests/fragment.rs)、[persistent_identity.rs](../../editor/blueprint/tests/persistent_identity.rs) | pure 可失败不冒充 total；库引用复制完整、重排/改名保留 PinId |
| 作品/历史 | [project_session.rs](../../editor/blueprint/tests/project_session.rs)、[presentation_separation.rs](../../editor/blueprint/tests/presentation_separation.rs)、[incremental_adapter_tests.rs](../../editor/blueprint/src/incremental_adapter_tests.rs) | 创建/覆盖/重绑定一次事务、Draft 零历史、完整 Diff、Undo/Redo、恢复 |
| codec | [format_baseline.rs](../../editor/blueprint/tests/format_baseline.rs)、[json_format.rs](../../editor/blueprint/tests/json_format.rs)、[format_baseline.rs](../../project/tests/format_baseline.rs) | 下一版本 roundtrip、当前旧版本拒绝、错误 generation/schema/字段、缺库无损保存 |
| UI/Scene 嵌入 | [layout_project_session.rs](../../editor/ui/tests/layout_project_session.rs)、[behavior/tests.rs](../../editor/ui/src/behavior/tests.rs)、[behavior_copy_tests.rs](../../editor/scene/src/behavior_copy_tests.rs)、[fragment_tests.rs](../../editor/scene/src/fragment_tests.rs) | owning 文档中 imports/依赖/复制/保存重开，不只 standalone 通过 |
| 运行/完成 | [tests.rs](../../runtime/src/tests.rs)、[application_runtime_host_tests.rs](../../app/cell_editor/src/application_runtime_host_tests.rs)、[shared_tests.rs](../../app/cell_editor/src/run_compile/shared_tests.rs) | M1 内置真实调用；M2A ticket、错误、取消、暂停/队列背压与冻结包，不由 mock 代替 guest |
| 项目导入 | [import_graph.rs](../../project/tests/import_graph.rs)、[desktop_import_graph.rs](../../project/tests/desktop_import_graph.rs)、[web_import_graph.rs](../../project/tests/web_import_graph.rs)、[copy_identity.rs](../../project/tests/copy_identity.rs) | M2A sealed import、坏包原子拒绝、权限/锁、整资产复制、精确旧包 Undo |
| 产品 UI | [blueprint_sidebar_tests.rs](../../app/cell_editor/src/ui/blueprint_sidebar_tests.rs)、[runtime_projection_tests.rs](../../frontend/blueprint/src/runtime_projection_tests.rs) | 函数目录不等于模板数量；实际搜索创建/连线/运行/保存冷重开，Native/Web 分别记录 |

格式脚本 [check_format_baseline.py](../../scripts/check_format_baseline.py) 核对 owner、常量、codec/header、
Serde inventory 和自动化读取同一登记表；不能证明 roundtrip 或错误恢复。
[check_docs.py](../../scripts/check_docs.py) 检查文档，[workspace_dependencies.py](../../scripts/workspace_dependencies.py) 检查边；
两者都不代替真实 Command/输入/写入边界验收。

M0 本清单的完成条件是具体入口和影响范围可定位，未来契约 fixture 能映射这些入口；不以 M0 fixture
通过宣称 M1 已实现。M1 验证库适配器与 VM 的真实调用；M1A 另验证 GUI/无窗口、Draft、格式、Undo 和重开。
本轮未运行 Rust 测试、wasm 检查、GUI 或浏览器；产品验收状态仍为未验证。
