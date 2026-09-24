# Cell Editor 组合根审查与重构方案

> 状态：**待评审，尚未实施本方案的产品代码**。2026-09-24，审查基线
> `main@a98bbb7c`，起始工作区干净。范围为正式 `app/cell_editor`、直接依赖的
> `cell_project::ProjectSessionPort/ProjectTaskHost` 和三个领域 Adapter；Arena 只用于对照。
> 本文区分源码证实的调用路径与尚未量化的运行时耗时。已批准的
> [内存优先作者会话](editor-memory-first-authoring-proposal-2026-09-23.md)和
> [输入、命令与作品权威契约](editor-interaction-command-contract.md)继续约束实施。

## 结论与重构边界

保留 `cell_editor` 作为单一应用组合根，不按现有大文件机械拆 crate。优先重构四条实际责任链：
**项目生命周期与保存、作者命令调度、文档投影交接、资源预览驻留**。当前性能放大来自一个
局部命令的完成结果引发全局版本变化、Controller 广泛失效、Shell 同步所有文档和预览；
UI 拖拽还在每个 Update 执行作品级全树校验。仅移动文件或增加线程不能解决这些因果链。

ProjectSession 保持唯一已确认作品权威、权限、Undo/Redo、作者修订和保存发布者；画布仅持
Interaction Draft、选择、相机和可重建只读投影。`AcceptedInSession` 与耐久 `Applied` 不混用。
Native/Web 共用命令与领域规则，平台选择器、窗口退出、IndexedDB 和 Worker 留在窄 Host。
首轮不改 `.cell` 格式，不把 UI 状态或 GPU 缓存塞进 Project Core，也不新增第二份作者正文。

## 审查事实与优先级

下表的“影响”是源码可达路径及其风险；具体毫秒占比须在 A0 阶段实测。

| 优先级 | 已证实的路径 | 影响与处理方向 |
| --- | --- | --- |
| P0 | 菜单 `SaveProject` 到 [Controller](../../app/cell_editor/src/project_controller.rs) `:1924–1931` 只执行 `CreateCheckpoint`；[Project](../../project/src/history.rs) `:1262–1321` 的检查点仅收集已有 `current_revision`。Blueprint/UI/Scene 另有各自的文档 Save。 | “保存项目”不能保证 dirty 作者正文已保存。先分清 Save All、Save Document、Checkpoint 的命令、状态和回执；内存优先默认开关必须等此协议完成。 |
| P0 | [Controller](../../app/cell_editor/src/project_controller.rs) `:441–449, 1874–1921, 2890–2928` 切项目仅以任务 Busy 为门禁，打开完成直接替换 Session；主窗口关闭由 [EUI Host](../../eui_winit/src/lib.rs) `:695–702, 1345–1350` 立即退出。 | 现行逐命令耐久模式尚可依赖已发布工作副本；切到内存优先后会丢失未发布编辑。需在切项目/退出前处理 Save、保留恢复记录、取消和未知结果。 |
| P0 | [ProjectTaskHost](../../project/src/task_host.rs) `:149–170, 205–248` 只有一个 pending 槽；Web `spawn_local` 不隔离 CPU。Controller `:460–470, 2771–2813` 将作者、读、保存争用同一门禁。 | 保存或恢复刷盘可挡住后续确认；不能仅把现有 `save_all_in_session` 挪到另一线程并宣称可并发，它仍独占 Session。先在 Project Core 完成冻结快照、发布回执和更晚 EditSeq 的安全重基。 |
| P1 | 通用命令在 [Controller](../../app/cell_editor/src/project_controller.rs) `:2407–2435` 派发前使 Scene 失效，Scene 失效又连带 UI；完成分支 `:2940–2975` 即使拒绝也先失效，Applied 后 `refresh()` `:2494–2533` 查询 Explorer、元数据及四类预览。 | 非相关文档和资源的投影重复计算；改为命令回执携带受影响资产、领域和视图的精确失效范围，未知 Diff 才走完整授权回读。 |
| P1 | [Shell](../../app/cell_editor/src/ui.rs) `:598–707` 普通结果统一调用文档、Inspector、层级、缩略图和绑定同步；[EditorDocuments](../../app/cell_editor/src/editor_documents.rs) `:108–143, 608–795` 再遍历多页签。 | 已证实重复遍历与分配，不能据此直接声称每次 GPU 重绘。应让目标文档消费类型化 PresentationDelta；Scene 的 `scene_residency_only` 快径要保留。 |
| P1 | UI 文档修订变化时 [EditorDocuments](../../app/cell_editor/src/editor_documents.rs) `:708–727` 和 [Shell](../../app/cell_editor/src/ui.rs) `:781–803, 1115–1125` 分别包装 `Arc::new` 后调用 `set_document`；[UI View](../../app/cell_editor/src/ui_author_view.rs) `:525–559` 仅在相同修订且 `Arc::ptr_eq` 时跳过。 | 同一文档可能重复执行包含 IR/CSS/Widget 构建的完整预览。合并唯一文档交接入口，复用同一个 `Arc` 或已验证局部补丁。 |
| P1 | UI 拖拽 [Pointer Update](../../app/cell_editor/src/ui_author_view.rs) `:3420–3496` 每帧克隆作者文档并调用 `set_layouts`；[LayoutDocument](../../ui_editor/src/layout_document.rs) `:420–430, 456–486` 对每次 Draft 做前后两次全树验证。 | 将已存在的局部 slot/几何校验和 `LayoutPreview::apply_layout_slots` 用于可丢弃预览；End 仍一次 Project Command 完整确认，取消不能改作品。 |
| P1 | 图片/缩略图/模型/材质缓存把全局 ProjectRevision 放入 scope/key（[images](../../app/cell_editor/src/project_controller/images.rs) `:339–360`、[thumbnails](../../app/cell_editor/src/project_controller/asset_thumbnails.rs) `:363–370`、[model](../../app/cell_editor/src/project_controller/model_previews.rs) `:278–322`、[material](../../app/cell_editor/src/project_controller/material_previews.rs) `:201–249`）。 | 无关资产编辑推进 Head 后可清缓存或使预览重新读取。缓存身份改用 ProjectId、精确资产/依赖版本和权限验证 epoch；**不能**为提速删除原有授权检查。 |
| P1 | [Model](../../app/cell_editor/src/model_document.rs) `:200–213`、[Material](../../app/cell_editor/src/material_document.rs) `:101–113`、[Effect](../../app/cell_editor/src/effect_document.rs) `:126–140` 页签 inactive 即清 GPU 资源；文档同步还清 Controller 预览输入。 | 切回已打开页签会重建预览。隐藏只暂停动画/帧准备；已打开文档保留受预算约束的引用，关闭或显式驱逐时释放。Scene 已有的缓存机制保留。 |
| P2 | Blueprint 快照以全局 Explorer generation 为 key（[blueprint_author](../../app/cell_editor/src/project_controller/blueprint_author.rs) `:81–98`），正常位置局部交付仍克隆整图 `:564`；无法解释的回执完整回读并重建 Browser 投影 `:1035–1053`。 | 区分 Head 并发基线、作者修订、EditSeq 与视图 generation；按完整 Diff 原位更新受影响节点/Pin，保留回退全读。 |
| P2 | [Web 创建](../../app/cell_editor/src/project_controller.rs) `:3437–3459` 直接调用 Provider，Native `:1795–1816` 使用 LifecycleCommands；Web 创建成功后列表读取失败被报告为整体失败。 | 平台只负责选择与存储 Host，业务生命周期统一调用正式命令；“创建成功、列表刷新失败”保留创建成功事实并另报提示。 |
| P2 | [Input Adapter](../../app/cell_editor/src/editor_input.rs) `:24–31` 的 `PointerIntent` 仍携带按钮/修饰键，Blueprint View [继续解释设备按钮](../../app/cell_editor/src/blueprint_surface.rs) `:3917–3945`；绘制遮挡 Pin 逐个扫描后续节点 `:2455–2499`，命中 `:2530` 使用另一规则。 | 后期让窄适配器输出 Begin/Update/Commit/Cancel 等设备无关意图；绘制和命中共用可见性索引。必须保留 macOS 触控板与 Pin 层级行为。 |

文件体积是上述耦合的信号，不是独立验收指标：`project_controller.rs` 约 6,700 行，
`blueprint_surface.rs` 约 6,200 行，`ui_author_view.rs` 约 5,500 行，整个 `src` 含测试
约 91,873 行。只拆文件而保持同样的全局刷新与版本耦合，收益有限。

## 目标责任与消息合同

第一步在 `app/cell_editor` 内部抽取清晰模块；只有多个正式应用确实复用同一稳定能力时才上移
到 `cell_project`、`eui_components` 或领域 crate。

| 目标责任 | 持有 | 不持有 |
| --- | --- | --- |
| ProjectLifecycleCoordinator | 一个 `ProjectSessionHandle` 的打开/切换/关闭状态、保存与恢复请求、未知结果交接 | 作者正文、第二套 Undo、平台对话框 |
| AuthorCommandCoordinator | 串行命令 ID、ProjectId/SessionId/EditSeq、结果对账和轻量背压 | 具体 Blueprint/UI/Scene 规则、持久化字节 |
| DocumentHost | 按打开文档与 ViewId 管理选择、相机、Draft、只读投影、请求 generation | Project 作者状态与持久 revision |
| ProjectionRouter | 从可信 Project Diff/会话回执计算 `PresentationDelta`，局部投递 Browser、文档、层级、Inspector | 领域校验、权限决策、后台存储 |
| PreviewResidency | 精确资源及依赖版本的 CPU/GPU 缓存、打开文档引用数、预算/驱逐 | 作者资产关系、发布历史 |
| PlatformHost | Native/Web picker、菜单与窗口退出桥、Worker/线程、存储与通知适配 | 与平台分叉的作品业务规则 |

建议的首轮迁移映射如下；路径是内部模块落点，不是要预先固化的公共 API。

| 现有入口 | 首轮落点与迁移办法 |
| --- | --- |
| `project_controller.rs` 的 create/open/switch/save/close | 抽到 `project_controller/lifecycle.rs`，统一 LifecycleCommands 与 Save/恢复状态；主 Controller 只保留 Session 句柄和当前项目路由。 |
| `execute_scene_edit`、`ui_author::execute_ui_command`、`blueprint_author::execute_blueprint_command` | 公共请求信封、序号和回执交接进入 `project_controller/author_commands.rs`；Scene/UI/Blueprint 的参数与领域准备仍留在各自模块。 |
| `ProjectTaskEvent`、`ProjectControllerOutcome`、`apply_task_event` | 逐步迁入 `project_controller/presentation.rs`，以明确影响范围替代“任意 Applied 就刷新所有 View”的布尔组合；外部完成回执仍必须被消费。 |
| `ui.rs::apply_project_outcome/refresh_scene_ui` 与 `editor_documents.rs::sync` | Shell 保留绑定调用；文档更新按 `DocumentHost` 身份及 `PresentationDelta` 定向交接。UI 文档只保留一个 `set_document` 所有者。 |
| 图片、缩略图、模型、材质及特效的缓存状态 | 先抽取共同的精确资源键、权限验证与驻留生命周期；各领域解码/绘制仍在现有模块，避免一个巨型通用预览器。 |
| Native/Web picker、菜单与 Web 项目列表分支 | 保留平台文件选择能力，统一返回类型化选择/取消/失败；项目创建打开与保存由同一生命周期命令处理。 |

不在本轮顺便重写渲染器、EUI 基础 Widget、Scene/Blueprint/UI 作者格式或整个工作台视觉布局。
行数减少只作为可维护性结果，不能代替行为与性能验收。

```mermaid
flowchart LR
    I[Host 输入] --> A[领域意图适配]
    A --> D[单次 Interaction Draft]
    D -->|确认| C[串行 AuthorCommandCoordinator]
    C --> P[唯一 ProjectSessionPort]
    P -->|AcceptedInSession + EditSeq + Diff| R[ProjectionRouter]
    R --> V[目标文档和 Browser 投影]
    P -->|冻结序号| S[保存与恢复通道]
    S -->|Published 回执| R
    P --> Q[授权只读资源快照]
    Q --> K[按精确版本驻留的 PreviewResidency]
    K --> V
```

`PresentationDelta` 至少区分 `Document(asset, author_revision)`、`BrowserEntries`、
`Hierarchy(asset)`、`Inspector(selection)`、`PreviewResource(version)`、`Status`，并带
ProjectId、文档身份和 generation。它只是投影失效/更新描述，不是新的作品 Diff 或作者状态。
不能解释完整 Project Diff、命令 ID 不匹配、权限 epoch 变化或回执序号有缺口时，回退到授权
全量快照。即使视图已切到别的文档，迟到的已接受/已发布结果仍须消费到原项目，再决定是否展示。

作者命令仍按 ProjectSession 顺序执行；可取消的读取另排队，GPU 准备仍由 Host 帧预算推进。
恢复批次与 Save 使用冻结快照，并在确认 `saved_through_seq` 后只清已覆盖记录；Save 期间继续
编辑的能力以 Project Core 的重基/冲突协议通过为前提。Web Dedicated Worker 持唯一可写
Session，页面持 Draft 和只读投影；`spawn_local` 只调度，不当作后台 CPU 线程。

预览缓存不得把“资源内容没变”和“权限仍有效”混成同一布尔值。精确资产/依赖版本保证像素可复用；
Head 或权限变化先使授权状态待核，再经 Port 验证后展示缓存或重新读取。打开页签持引用，切 Tab
不释放；关闭页签、项目关闭、设备丢失及明确超预算分别执行可测试的回收或重建。

## 迁移顺序、门禁与回退

每阶段独立提交、保持 Native/Web 可编译；改正式行为时同时更新本计划状态、模块 README 和
对应回归。切片只在用户可观察的行为有证据后推进，`memory-first-authoring` 仍不得提前打开。

| 阶段 | 实施范围 | 完成门禁与回退点 |
| --- | --- | --- |
| A0 基线与保护 | 在真实大工程及 1k/10k Blueprint/UI/Scene 样本标记输入、Draft 首帧、Session 接受、投影、Browser 刷新、预览读解码、GPU 上传、Save；补明确的计数器和状态回归。修正已过期的测试夹具假设。 | 固定同机 Native/Web P50/P95/P99、长任务和资源重载次数。只增诊断与测试，可独立回退。 |
| A1 保存与生命周期 | 先纠正菜单 Checkpoint 文案；实现统一 Save All/Save Document 意图和 dirty 切项目/退出选择。Web 创建也走 LifecycleCommands；列表刷新失败不吞已创建结果。 | GUI/无窗口同一 Save 命令；切 Tab 不丢修改，切项目/退出在 Save、保留恢复、取消三种选择下可重开；未知结果不盲重试。Save Document 的依赖集合需列明。 |
| A2 命令与任务编排 | 把 `execute_scene_edit`、`execute_ui_command`、`execute_blueprint_command` 的共同信封/回执对账抽到一处，保留领域准备器；分串行作者、可取消读取和独立恢复/发布通道。 | 一次确认只一条 Project Command；迟到 Applied/Accepted 不丢、不重放；读忙不阻塞可确认编辑。并发 Save 仅在 Project Core 冻结/重基门禁通过后开启。 |
| A3 精确投影与 Draft | 引入 `PresentationDelta`；先去掉 UI 同修订双重 `set_document`，再移除普通命令的全局 Scene/UI/Browser 失效；UI 拖动 Update 用局部约束和预览，End 完整确认。Blueprint → UI → Scene 逐域扩展可信 Diff 原位安装。 | 每个单属性结果只更新受影响文档/控件；无关场景和 Browser 不重算；UI Drag Update 不运行全文校验；不认识的 Diff 安全回读。撤销、重做、取消与保存重开一致。 |
| A4 资源驻留与查询 | 以精确 AssetRevision/依赖版本和权限 epoch 重键图片、缩略图、Model/Material/Effect；按打开文档持引用。通过 ProjectSessionPort 增加有预算的精确资产/目录查询，替代热路径全 Explorer/Catalog clone。 | 改蓝图属性与切 Tab 不重新读/解码未变模型贴图；关闭最后引用或超预算会回收；权限/外改/设备丢失不展示过期资源。 |
| A5 平台与作者会话切换 | Web Worker 持 ProjectSession；Host 收窄选择器、菜单、退出与恢复提示。按已批准 D3 顺序让 Blueprint、UI、Scene 使用内存接受、会话只读作者快照与 Save 发布。 | Native/Web 相同 Command/Undo/Save/恢复结果；Web 主线程无 Project 同步计算造成的 >50 ms 长任务；Remote Deferred 明确 Unsupported。旧耐久路径作为短期回滚开关，仅在门禁全通过后移除。 |
| A6 总验收与清理 | 以三领域真实项目检查多文档、分屏、外改、强退恢复、Web 多 Tab/配额、慢盘、渲染资源、输入。删已替代的全局刷新和重复缓存，不留并行作品写入。 | 对齐[内存优先验收指标](editor-memory-first-authoring-proposal-2026-09-23.md#验收指标与必须通过的情境)，运行窗口与实际浏览器；缺门禁不切默认模式。 |

阶段 A1/A2 与已批准内存优先 D2 是同一迁移链，不另造第二个 Save/Recovery 协议；A3/A5
分别对应 D3/D4 的应用接入。先消除可独立验证的重复构建与失效，再扩大为跨文档调度。

## 测量、回归与风险

- **性能口径**：暖态普通单属性 Session 命令 P99 目标 <1 ms；输入到可见反馈 P95 不超过
  1 帧、P99 不超过 2 帧。每档至少 5 次独立运行及足够样本，保存耗时单列；不拿合成领域
  的亚毫秒成绩替代 Blueprint/UI/Scene 或实际浏览器。记录 Preview build、作者 decode、
  全 Explorer 查询、资源 read/decode/GPU upload 的次数及字节。
- **状态口径**：分别显示已接受、恢复已同步、保存中、已发布和失败。GUI 与无窗口 Command 的
  作者状态、权限、完整 Diff、Undo/Redo 等价；Draft Update 不改作品。保存/重开、失败边界、
  未知结果和晚到结果均有单独回归。
- **平台口径**：`cargo fmt --all -- --check`、受影响包测试、
  `cargo check --locked -p cell_editor --target wasm32-unknown-unknown`、文档检查是基础门禁；
  Native 实际窗口和 Web 浏览器/Web Locks/IndexedDB/Worker/触控板输入另行验收。
- **主要风险**：按 AssetRevision 缓存却忽略权限会泄漏旧内容；发布期间安装旧快照会覆盖较新
  EditSeq；投影漏消费 Diff 会显示错误结果；Web `beforeunload` 不能等待异步保存。对应防线是
  权限 epoch 复验、冻结与重基协议、完整 Diff 兜底和周期恢复同步。任何一条未证实，保持
  当前默认路径。

本次基线检查：`cargo check --locked -p cell_editor --lib` 与
`cargo check --locked -p cell_editor --lib --target wasm32-unknown-unknown` 均通过；后者当前有
`WebProjectSession.database` 在未启用内存优先 feature 下未读取的 warning，非本方案阻断项。
`cargo test --locked -p cell_editor --lib -- --test-threads=4` 为 578 通过、28 忽略、1 失败。
失败是 [Scene 工具区拖放夹具](../../app/cell_editor/src/ui/scene_drop_tests.rs) `:503` 断言工具区
数量 4，实际为 5；单独重跑同样失败，后续拖放断言未运行。A0 应核对新增工具区后调整夹具，
再验证每个工具区均拒绝资源放置；不可直接把这次失败说成拖放业务已失效。
