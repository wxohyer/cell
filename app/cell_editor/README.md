# Cell Editor

编辑器左下角的齿轮打开独立的「系统设置」。可按分类或关键词查找，筛选已修改项并逐项恢复默认。桌面端的设置自动写入设备的用户偏好，Web 设置保存在当前站点的浏览器偏好中。

| 设置 | 默认值 | 生效范围 |
| --- | --- | --- |
| 显示帧率（FPS） | 关闭 | 立即控制窗口底部的帧率显示。 |
| 启用原生无障碍 | 开启 | macOS 重启后应用于所有窗口。 |
| UI 实时渲染 | 关闭 | 立即为可见的 UI 编辑画布持续请求重绘。 |
| 场景实时渲染 | 关闭 | 立即为可见的场景编辑视口持续请求帧。 |
| UI 离屏渲染 | 关闭 | 桌面与 Web 均支持，立即控制整层 UI 保留合成与工作台离屏缓存。 |
| 模型预览光追 | 关闭 | 支持光追的构建中，立即控制模型预览使用光追或常规渲染。 |

实时设置关闭时，编辑器沿用原有的按需调度。交互、动画与资源完成事件仍可触发刷新。`CELL_NATIVE_ACCESSIBILITY=0` 或 `1` 可覆盖单次启动的无障碍设置。

文件菜单和资源浏览器右键统一提供蓝图、UI、场景、预设件与渲染配方创建。资源浏览器右键的「创建」子菜单可在目标目录下创建子目录。没有资源的显式目录可以重命名，子目录会随之更新，目录变更随项目保存。资源创建按各类型
实际 producer、权限和当前容量显示可用状态。Prefab 使用空间编辑视图，但保留其
独立 kind、唯一根和正式 prefab 命令。基础编辑、Undo/Redo、保存及冷重开范围见
[资源创建与基础编辑](../../docs/development/resource-creation-basic-editing.md)。
新建资源和目录元数据先通过“保存项目”发布，之后文档可独立保存；独立保存不会
暗中发布其它资源的未保存修改。

桌面和 Web 默认创建与打开 `cell-document-project` v2 工程。领域文档按各自协议版本解码，格式校验、保存、恢复和按文档 Undo/Redo 由共享的 ProjectSession 管理。浏览器可导入完整的 v2 `.cell` 目录，在当前站点保存并于刷新后重新打开。旧版课件使用冻结命令重建。见[按文档加载与事务设计](../../docs/architecture/document-scoped-project-storage.md)和[项目文件夹导入](../../project/docs/project-folder-import.md)。

从“打开项目”或“打开最近项目”切换时，编辑器会检查当前项目的未保存修改。选择“保存并打开”
会先保存整个项目，收到保存成功确认后再打开已选目标。取消会回到当前项目，保留编辑。
若目标无法打开，提示区分原项目的保存结果与目标的打开错误。

大文档 P0 增加默认关闭、有界的作者链路诊断；开启、导出及计时边界见[实施与观测记录](../../docs/development/large-document-authoring-progress.md)。诊断不改变当前格式、容量或保存语义。

默认关闭的 `read-scale-benchmark` 提供纯 Command 与正常 Inspector/UI 刷新的规模对照驱动，
`allocation-observation` 记录 Rust 全局分配边界的实际请求数值。两者只用于受控 QA，口径、
当前验收状态及 Native/Web 独立证据见[读取侧对照](../../docs/development/read-amplification-acceptance-2026-10-24.md)。
后续非默认 `allocation-diagnostics` 只增加执行阶段账本和有界真实分配栈，Inspector、层级树与
预览的来源诊断进展及优化建议见[UI 分配来源](../../docs/development/ui-allocation-hotspots-2026-10-24.md)。
层级 Vec 预留容量与图标借用比较的分项实现、测试及双端对照见
[层级临时分配优化](../../docs/development/hierarchy-allocation-optimizations-2026-10-25.md)。

“运行”菜单首项为“运行项目”；快捷键为 macOS `Cmd+R`，其他平台 `Ctrl+R`，
通过统一 Input 配置触发已有 `run.project` 命令。

默认 Native 构建的源码警告清理及验证范围见[编译警告清理记录](docs/compiler-warning-cleanup.md)。

Project Browser 右键可在系统文件管理器中显示位置，macOS 菜单为 **Show Location in Finder**。
有独立本机文件的资源、实体目录和项目根可直接定位。逻辑资源缺少独立文件时，定位到工程包，
状态栏会说明实际目标。只读项目也可定位。Web／Remote 无本机路径时隐藏入口。
语义意图、授权定位、平台Host与验收边界见[文件管理器定位](docs/project-browser-file-manager.md)。

通过工作台布局按钮或左侧项目入口收起底部 Project 面板后，编辑区使用腾出的高度。
展开和收起状态按项目保存为个人视图偏好，重新打开项目时恢复。

第一次使用蓝图函数库，请先读[快速上手](docs/blueprint-function-library-quickstart.md)：
从内置字符串拼接、连线、试跑开始，再接入外部函数包。
项目外部函数包的导入、Task 使用、来源恢复、升级和本次执行授权见
[项目函数库](docs/function-libraries.md)。
Native 三 profile 外部 Task 使用专用子进程，可信 helper 构建/发行、失败关闭与验收配方见
[Native 函数 helper](docs/native-function-helper.md)。C3a 已通过正式 App 自动门、Native/Bridge/Web
产品构建与 macOS 签名检查；Main cfgtest 清理版在独立缓存官方 clean 后重验 Task38/0、
正式 source2/0，9084项源在测试窗口不变。v1 生产闭包等价与 wasm r05 继承分列记录；
Scalar/Typed/Buffer Web 已分别通过实际运行与同项目冷重开复跑；Native 三类首轮及
新进程冷开已完成；missing/tamper拒绝及精确child crash的实际UI、原作者与Stop/Save已核对，
故障后两次正式作者事务/标题恢复、逻辑reopen及清洁PATH/已知源码根read-deny新进程
三profile也已实际验证。Linux/UX及完整OS边界单列，不代表C3b或整个M6C完成，见
[本版证据](../../docs/evidence/blueprint-native-process-c3a-2026-10-17/README.md)。

`cell_editor` 是 Blueprint、UI、Scene 的统一正式组合根。它拥有独立 XML/CSS 与页面布局；
系统层只创建一个平台 ProjectSession、一个 ProjectBrowser、一个全局 History 和
一个 EditorRegistry。现有 `ProjectExplorer` 是 Project Browser 复用的树组件，不能作为
第二份项目视图或状态所有者。

源码入口：`src/lib.rs` 装配模块与启动；`src/ui.rs` 连接 Workbench 与 Host；
`src/editor_documents.rs` 管理文档 Tab；`src/project_controller/` 按项目能力拆分
适配。三域视图与字段模板位于 `frontend/`，领域请求规则位于 `editor/`。
控制器整合测试在 `src/project_controller/tests/`，Workbench 整合测试在
`src/ui/tests.rs` 与同目录的专题测试文件中。测试入口不进入生产调用链。
蓝图作者读取的来源校验、有界重试与缓存租约见[读取租约契约](docs/blueprint-read-leases.md)。
GUI 与独立 CLI 的产品 Session 装配统一由 `session_api` 提供；长寿命无窗口 Host 位于
`headless`，使用原 automation engine、共享授权适配与 `session_recovery_host` 调度，作品
正文/历史/恢复权威仍在 ProjectSession。C4a 的实现和实际验收状态见
[阶段记录](../../docs/development/cell-editor-cli-c4a-evidence.md)，完整关闭/恢复与三域等价分别在 C4b/C4c 验收。
C4c 的batch仅在CLI前端编排原请求；本轮已由新GUI打开headless保存作品，核五张作者/
Inspector视图并以新受控冷开/exit0补正常退出；源码/三域owner及UI Canvas无文字、空Scene/
旧exit未知限制见 [C4c记录](../../docs/development/cell-editor-cli-c4c-evidence.md)。不声称RuntimeUI/mesh/声音渲染通过。
C5a 把 GUI、连接与单次只读 CLI 的保存发布装配统一到 `publication_service`，Native 外部
文件交付经 `publication_delivery`；原 Publish/Core 仍拥有冻结/编译/校验，App 不新建作者
保存或运行授权。本轮真实GUI菜单/保存弹窗后空闲交付、连接Checked与LocalSaved包全字节
相等及受控退出已通过，正确资源候选/旧panic/Canvas文字未显示等限制见
[C5a记录](../../docs/development/cell-editor-cli-c5a-evidence.md)，不借作者Inspector称RuntimeUI渲染通过。
C5a已提交e3556a20，以上验收不由C5b接线替代。
C5b 在新的隔离源码中将 Provider create/新项目初始化提为共享 lifecycle service，
原 GUI ProjectIntent、Session 与 Command 仍是唯一入口；资源交换/Settings 接入与有界验证范围见
[C5b记录](../../docs/development/cell-editor-cli-c5b-evidence.md)。本轮macOS范围已验收：九组Native、GUI三类导入保存冷开与Busy修后两来源交付、原71606正常退出/82项目文件镜像/正式冷开均已核。旧export与status FailedBusy保留，不伪造live-after相等；本次收尾App并非ReadOnly界面，只有无作者操作/Save/Run/grant的brief观察与正常Quit。代码与本轮验收记录纳入同一个独立提交。
C6 `author_run_service` 将GUI原作者准备closure薄委托到共享Main/Asset/UiTest/中立GraphTrial
工厂，并通过真实runtime_registry/完整player_input校验。可选headless-runtime只在明确
runtime控制时初始化模型，作者查询/编辑不建RunUi/GPU/audio；原Run/driver/函数批准/
helper ledger继续唯一。本轮macOS限定运行/诊断与新GUI同Run输入、暂停恢复停止、
作者纯度及正常退出已验收，旧窗口与Native CancelStart等限制见
[C6记录](../../docs/development/cell-editor-cli-c6-evidence.md)，代码与记录按同一独立阶段提交交付。
个人断点的用户状态、写入回执、离线 Agent 入口与冻结代码绑定见
[个人断点配置契约](../../docs/architecture/blueprint-personal-breakpoints.md)。
当前 Cell 自有文件与协议不写入格式代际标记，已登记格式统一使用版本 1，身份与完整正文仍须校验。
Blueprint Program/Library、UI、Scene/Prefab 使用当前完整作者模型，版本数字不表示兼容旧正文。
旧项目和旧作者文件已退出支持范围，必须重新创建；不提供旧 decoder、版本转换、迁移或升级菜单。
稳定 ID、Revision、Undo/Redo、权限、精确资源引用与当前事务恢复保持原语义。
格式边界见[当前格式基线](../../docs/architecture/format-baseline.md)，本次自动验证与窗口验收限制见
[格式与相机实施记录](../../docs/development/evidence/format-baseline-camera-2026-10-04/README.md)。
2026-09-27 的审查阶段见[历史修复计划](../../docs/development/cell-editor-review-remediation-2026-09-27.md)。

## 内置蓝图函数库

组合根在 `builtin_function_libraries.rs` 使用函数标签注册 `org.cell.standard`，实现发布为
`cell-standard-1`。第一组包含线性插值、限制范围、映射范围、字符串字符数、字符串拼接、
最小值与最大值；最后一个函数一次计算提供两个输出。字符串字符数按 Unicode scalar 计数，
并非 UTF-8 字节数或视觉字形数。范围错误使用已声明业务错误，非有限结果由共同函数边界拒绝。

Palette 的函数条目与自动化能力查询中的 `builtin_function_libraries` 来自同一只读目录。
点击/拖入条目转为 `CreateLibraryCall` 作者意图，再经 `blueprint.library_call_create` Project Command；
Agent/CLI 使用相同操作和当前图完整 SemanticRef。作者保存精确发布引用、签名、引脚及参数，
编译器从组合根冻结目录核验真实实现；运行使用实际 SDK wrapper，不执行节点保存的描述文本。
`PreparedRunInput` 保存此次运行的函数目录，编译 fingerprint 纳入精确引用，活动运行不追随作者升级。

生产目录另提供 `org.cell.diagnostic` / `cell-diagnostic-1` 的“分片 SHA-256 迭代”compute Task。
seed 最多 4096 UTF-8 字节，迭代轮数 1..1,000,000，默认 65,536；先计算 seed 的 SHA-256，
再对固定 32 字节摘要迭代，输出 64 字符 hex。进度来自实际迭代次数，“计算完成，等待输出接纳”
与 Runtime 的“输出已接纳”分开显示。首条进度打开现有输出面板一次，最多 8 行、每秒 10 次投影；
暂停不运行工厂或分片，停止、Owner 退休及本次运行撤权取消工作。独立调试取消保留原完成计数并
显示“已取消”，不终结同次 invocation 中其他已接纳调用。输出面板“撤销诊断授权”
及 Bridge `run.diagnostics.revoke` 共用当前 Run 和授权代次检查，不写作品或持久权限。
诊断能力只授权此确切可信内置发行，不开放旧外包 profile 的 imports。Rust 分片是可信协作计算，
不提供任意 Rust 回调的抢占或堆内存沙箱。实施范围与验收门见
[M6B1 方案](../../docs/development/blueprint-function-library-m6b1-plan.md)及
[双端验收](../../docs/evidence/blueprint-diagnostic-task-2026-10-16/README.md)。

M6B2a 在组合根接入 `org.cell.ui_value` / `cell-ui-value-1` 的“读取控件数值”和
“设置控件数值”。LibraryCall Inspector 的“对象绑定”选择正式 LocalTarget BindingId，
与输入值分开保存；编译冻结目标要求，Runtime 从真实实例 plan/对象/来源签发短借用上下文。
读写使用原 Runtime UI 模型，敏感值和非 Number 拒绝；设置沿原控件规则归一化，后继读取
取得实际值。中央策略只批准这个确切发行及当前真实 Run，read/write 分别检查。
输出面板“撤销对象函数权限”和 Bridge `run.ui_value.revoke` 使用同一 Run/授权代次 helper；
停止或新 Run 不继承旧授权状态，运行值不写入作品或 Undo。该版已完成Native/Web v2实际验收；完整App原红与修后模块结果、feature-off限制见
[本版证据](../../docs/evidence/blueprint-ui-value-2026-10-16/README.md)。范围、字段映射及后继对象能力见[M6B2 方案](../../docs/development/blueprint-function-library-m6b2-plan.md)。

M6B2b 组合根接入 `org.cell.scene_animator` / `cell-scene-animator-1` 的“读取动画秒数”与
“定位动画秒数”。首版只批准 Scene Owner 的 Scene endpoint，Inspector 从同一作者版本的
真实 Animator LocalTarget 中选目标；Prefab endpoint 明确拒绝。函数值是当前 Clip 的局部秒数，
读写均使用原 Scene 动画驱动，普通帧采样提交后在下一 VM slice 前使全局 Query 缓存失效。
输出面板分别提供动画读取与定位撤权按钮，Bridge `run.scene_animator.revoke` 使用同一
当前 Run/授权代次 helper，`access` 必须为 `read` 或 `seek`。App 正式来源回归与可选 QA 项目导出
配方见[Scene Animator 对象函数](docs/scene-animator-library.md)。分层回归、Native/Web v3实际运行与保存冷重开已完成；Web可见状态不扩为完整Session Query，见[本版证据](../../docs/evidence/blueprint-scene-animator-2026-10-16/README.md)。

M6B2c 组合根接入 `org.cell.ui_public_property` / `cell-ui-public-property-1` 的“读取公开数值”与
“设置公开数值”。作者选择正式 UI Resource 的完整公开 Property import，`public_target` 接真实
Owner/Instance Handle；上下文为独立 `UiPublicPropertyNumber`。读取使用实际 SDK Query wrapper，
设置使用真实 SDK Task 工厂、原 Runtime 目标 FIFO、类型化回执和原 continuation。输出面板与
Bridge 分别撤销本次 Run 的 read/write 权限，运行变量不写作者或 Undo。正式作者流程、边界、
回归与可选 QA 导出见[UI 公开 Number 函数库](docs/ui-public-property-library.md)。本版双端功能运行与保存冷开已完成；Web同选/UndoRedo未做且无完整作者Query，Native未知同正文事务保留不归因，见[本版证据](../../docs/evidence/blueprint-ui-public-number-2026-10-17/README.md)。

蓝图 Self 仍是行为 Instance handle；对象上下文要求真实 UiWidget 或 Animator，不按名字、整数
或 Self 推断对象。公开属性上下文保留原完整接口身份与真实 receiver，不构造 ObjectKind。
项目外部函数包已支持 scalar、buffer、
typed 三种正式 Task profile，导入、精确来源、复合参数编辑与执行授权见
[项目函数库](docs/function-libraries.md)。

无窗口回归从正式 Command 创建节点，检查 Undo/Redo、冻结运行输出和保存重开；它不能代替
真实 Native/Web 窗口的节点面板、连线与视觉验收。当前阶段证据见
[函数库实施进度](../../docs/development/blueprint-function-library-progress.md)，完整边界见
[函数库设计](../../docs/architecture/blueprint-function-library-design.md)。

## 项目入口与运行目标

文件菜单的 **Open Recent** 按最近成功打开顺序列出最多10个项目，附带位置区分同名工程。
点击复用正式打开与项目设置确认，未保存作者状态拒绝切换；桌面用户状态与Web既有索引在
重启后恢复。行为、平台与验证入口见[最近项目导航](docs/open-recent-projects.md)。


“文件 → 项目设置”在工作区打开可复用的设置页签，左侧仅含基本信息与项目入口。
基本信息支持名称、作者、描述、作品版本和内置图标；入口支持授权可见的 Blueprint、UI、Scene。
编辑先保留在表单 Draft，点击“保存设置”（或活动设置页中的 Cmd+S）经同一 Project Command
提交所有字段及 main，一次修订同步 `project.json`，保持其他文档已确认未保存状态。
关闭脏页签或切换项目须选择保存、放弃或取消；切换编辑器页签保留表单。

“刷新”重新查询当前设置；外部修改 `project.json` 后必须明确“载入文件更改”，
冲突不静默覆盖本地表单。当前基线的只读项目可以查看；旧格式在写租约与恢复前拒绝，
远程协议未接入时明确报告不支持。查询按设置、授权分页和 Revision 复核推进，临时 Busy 仅重试当前阶段。
持久边界与当前格式约定见[项目设置协议](../../project/docs/project-settings.md)。

Project Browser 右键“删除”与删除快捷键均一次执行，无确认框；通过正式
`ProjectCommand::DeleteEntries` 删除，可通过项目撤销／重做恢复或再次删除。

面板投影在进入可变 Widget 访问之前比较展示状态；输出观察、界面测试层几何读取、
停止的蓝图惯性和菜单可用性查询保持只读。隐藏调试面板仍消费运行、权限、断点与回执，
只延后控件投影；显示时恢复当前状态。Scene 显示／播放控件和工具条按可见分栏同步，
相同状态不请求窗口布局或网格重建。UI／配方属性表单保留原 Draft、确认和回执规则。

Project Browser 右键菜单的“创建”子菜单提供“创建蓝图”“创建 UI”“创建场景”和
“创建预构建”。在目录上右键使用该目录，在资源上右键使用其父目录，资源区空白处使用
当前目录；只读来源禁用创建。四个入口复用正式 `ProjectCommand::CreateAsset`，按现有
规则生成不重名的资源名，并在执行时重新验证目标、权限和项目 Revision。
新预构建为一个根实体，仅带默认 Transform，不包含子实体或其他组件；正文由已注册的
Prefab Adapter 提供，与无窗口创建命令共用默认内容、历史和保存路径。

运行菜单分别提供：

- **运行项目**：查询当前 main，冻结入口和完整授权依赖闭包。
- **预览当前资源**：UI 使用布局交互预览，Scene 使用独立且互斥的场景预演，Prefab 显示定义预览。
- **测试当前界面**：冻结当前 UI 和其完整蓝图，不要求项目 main 或选中事件；右侧测试视图持续响应控件输入。
  布局与内嵌逻辑页共用同一个 Run，停止销毁运行实例且不写回作者内容。
- **触发此事件一次**：事件节点右键菜单提供零参数单次执行；参数事件提示使用完整界面测试。
- **试跑当前图**：`TryCurrentGraph` 冻结完整所属资产、Definition、Graph 和作者版本，
  经正式 `ApplicationRun` 执行；逻辑图试跑不依赖项目 main。

Layout／Logic 控制作者表面；“布局预览”仅预览布局与控件交互，不执行蓝图。

Native Bridge 的运行控制与观察在 worker 中按完整冻结资产组调用一次权威 metadata batch；
逐资产保留权限／存在与当前项目版本检查，拒绝截断、重复或不同的返回集合，不为每个资产
重复解析整个 Catalog。批量仍核实已发布 Head 和 settled 状态，Host 安全点继续核实项目／
Run／generation 与权限；作者变化后的冻结运行仍按原 source-stale 契约保留。
“测试当前界面”使用完整运行管线，底部“输出”保留打印、错误及运行分隔，停止后仍可查看。
输出最多保留 256 条、1 MiB，超限移除最早记录并显示计数；测试打印不使用遮挡控件的浮层。
交互边界与验证记录见[界面行为测试实施记录](../../docs/development/ui-behavior-testing-implementation-2026-10-02.md)。
Logic 左侧的“图目录”列出内嵌定义的全部图与节点/连线数量，可直接切换。
首次进入 UI Logic 优先选择有内容的图；当前文档已有有效选择时保留选择，
包括显式选中的空 main。空图提示引导使用图目录，导航不创建图、不改作品修订或历史。
布局属性中已有事件处理器显示“打开…处理逻辑”，只有缺失的处理器才调用创建 Command。
图选择是本次打开文档的视图状态；重新启动后按内容选择默认图，作品图身份保持不变。
已接受的内嵌 Blueprint 增量属性保留 Layout 显示正文并显式延后其作者投影，不在每次
scalar 修改时解码完整 UI。切回 Layout（包括跨表面晚到 Accepted）时，仅延后租约通过
原 UI 读取入口恢复一次；同 Session、项目、资源、PR、generation 和作者游标核实后才
安装新正文。Logic 标题栏保存沿当前 Blueprint 的同资源作者租约进入既有文档发布通道，
不使用旧 Layout 正文的游标。读取状态不等于保存回执，Pending/Unknown 仍由原请求消费。
已读取 UI 候选在末次来源检查遇到 Busy 时，保留原候选并有界等待资格，不重读正文或
重放作者命令；来源、generation、基线变化和终态错误继续明确拒绝。
具体规则见 [UI 读取租约](docs/ui-read-leases.md)。
运行工作区的标题栏显示冻结资源目标，并提供暂停、继续、终止；按钮按运行序号退休旧来源。
作者页签切换或作者版本变化保留当前冻结运行，新的运行再读取当前作者状态。
UI 资源组合表单的来源暂时 Busy 时拒绝本次只读选择，提示稍后重试该选择；不会自动回放，
也不重试已确认命令。真正来源身份变化、修订冲突或撤权继续拒绝并提示刷新。
相关入口为 `ui/project_settings.rs`、`ui/run_targets.rs`、`ui/titlebar.rs` 与
`project_controller/entrypoints.rs`；运行冻结和实际 Host 仍由 `ui/application_run.rs` 组合。

## 发布已保存项目

“文件 → 发布已保存项目（Native）…”与“发布已保存项目（Web 目标）…”通过统一
`CellEditorCommand` 调用 `cell_publish`，沿 `SavedPublished` 冻结最后保存正文、正式编译并核验
完整静态保存依赖，生成 `.cellapp`。菜单当前不提供显式动态资源集合配置；依赖不能从任意字符串猜测。dirty 作者状态保持原状，不自动 Save，也不改变 PR、历史或作者
游标。必须先有可用的已保存入口；缺包、坏包、目标 profile 不支持、来源或修订冲突均明确拒绝。

UI 使用与实际运行相同的 EUI 注册表验证；Blueprint、UI、Scene/Prefab 转换为运行 DTO，
编辑历史、恢复记录和蓝图节点布局不进入运行包。函数包保留精确实现与许可，发布核验不运行 guest，
也不创建执行授权。旧项目、已替换 Session 及已排队后切换项目的结果不交给当前项目保存。

Native 保存窗口使用 `.cellapp`，禁止写入 `.cell` 工程内部，以同目录暂存与原子替换交付；
取消不写包，失败清理暂存。浏览器制作端使用明确的 `.cellapp` 下载窗口。
资源包与运行包的保存交接在正常UI turn末次异步结果消费之后执行，核验晚于本帧早期update完成时
也无需再点击一次工作区来唤醒保存窗口。两类交接均保留原picker busy门，运行包另经精确
Project/Session身份检查交付一次，
不增加持续轮询，也不在字体失败暂停内容的服务turn中打开对话框。
Native 目标文件供独立 Cell 加载，运行器实现与实际验收按 P4c 推进；
Web 目标包输出不等于已完成网页运行器嵌入，后者属于 P6。
实际阶段证据见[实施记录](../../docs/development/cell-player-implementation-progress.md)。

资源浏览器的“导出资源包”继续输出作者交换格式 `.cellpack`，由 Project 导入，不能当运行包打开。
下列既有函数库证据验证的是旧 `.cellpack` 交换流程，不能作为新 `.cellapp` 独立播放验收：

Native 静态 publisher 7 项、真实 Controller 3 项通过；两个 target 在同一 Native 测试进程核验。
正式菜单路由已接入；后续实际GUI导出两包、Native新项目导入/批准/隔离冷缓存复跑与Web导入编辑/
冷reload复跑有独立证据。该历史 constructor 修补快照的完整 App 为 1159 passed、0 failed、50 ignored，367.14s、exit0；
先前1157快照、随后recipe-worker fixture失败与修正完整保留；wasm all-targets也exit0、12.73s，
警告保留。UI构造参数的实际Native表单与完整保存冷重开见
[D4F](../../docs/evidence/blueprint-function-library-m4d4f-constructor-gui-2026-10-15/README.md)；
兼容重绑定的完整Undo/Redo、缺来源拒绝、冷重开和GUI精确恢复后授权运行见
[M5D](../../docs/evidence/blueprint-function-library-m5d-recovery-2026-10-15/README.md)。
各轮失败与测试修正保留。Native冷缓存不等于OS断网；Web采用完整本地静态服务形态，
不宣称禁用loopback或airplane时可reload；constructor新构建完整本地静态库存65项与11文件HTTP重放通过，旧库存保留，recipe另列。
GUI原件见 [M5C](../../docs/evidence/blueprint-function-library-m5c-gui-release-2026-10-15/README.md)，
源码、原始失败与精确范围见 [M5B 证据草稿](../../docs/evidence/blueprint-function-library-m5b-2026-10-15/README.md)。

## 渲染配方作者编辑

正式 Native 无窗口入口 `cell_render_recipe` 通过只读 Session 冻结已保存配方并检查 CPU 准备与
完整来源资格；`inspect` 输出有界检查报告，`render` 复用共享 Job 输出 PNG 或线性 HDR EXR 与完成报告。
CLI 支持保存配方的 `off`、`oidn`、`oidn_prefiltered`；后两者需开启可选
`pathtrace-denoise-oidn` feature 并通过 `--oidn-library` 提供 Native CPU OIDN 库。
缺少能力或库时明确拒绝，不自动改为 Off。完整 CPU 管理元数据预算门仍未关闭。
参数、预算、取消与不覆盖输出规则见[无窗口配方命令](docs/render-recipe-cli.md)。

可选 `pathtrace` feature 提供[冻结配方的 Trace CPU 输入工厂](docs/trace-recipe-input.md)，
复用同一 Session 读取的来源、模型桥和正式 prepare；相机／追踪参数小变化复用准备结果。
Controller 通过现有冻结读取接入有界 CPU 派生任务，安装前重新校验 Session、完整候选、
作者基线与依赖权限。文档默认光栅，光追按钮只改变临时视图状态；EditorDocuments 汇总所有
保留配方页的 CPU 上界并排空隐藏页回执，GPU 编码与提交复用共享 Host 帧。
这些路径不写作品，实际 Native/Web 渲染、交互和性能仍分别验收。

打开模型文档会显示右侧“模型预览”，包含光追、灯光、材质、展台、相机和动画六页。
新打开的模型默认以材质模式显示。窗口标题栏中间切换线框、白膜、材质和光追。点左侧网格会显示其材质槽，离开模型文档后恢复此前的右栏。
动画播放和暂停在右栏操作，面板设置只影响当前预览。

Editor 默认构建包含 `pathtrace`。“系统设置”中的“模型预览光追”默认关闭，改动即时应用。
已开启时，新打开的模型可在视口手动切到光追。正在预览模型时开启此设置，未播放动画的 Mesh 会切到光追。
参数页支持暂停、恢复、取消和重新采样。
动画播放时切到材质预览，暂停后按当前片段和姿态恢复光追。
模型预览相机与显示参数是临时视图状态，不创建 RenderRecipe 或作者 Scene。
RenderRecipe 与 Model GUI 均仅执行 Denoise Off；GUI 尚未接入 OIDN 与完整文件输出。
动画播放期间与高斯仍使用光栅；蒙皮暂停姿态暂不支持。Material／Scene 光追、正式 Compare、Trace 缩略图／批量和 Bake 仍属后续范围。
应用偏好、来源资格、取消与预算见[模型预览器](../../docs/development/model-previewer.md#模型预览光追)。
逐材质支持域、光栅近似与入口限制见[当前支持表与收尾计划](../../docs/development/path-tracing-closeout-plan-2026-10-12.md)。

Recipe 预览安装与取图均重新授权冻结的 Recipe／完整依赖资源集合；小参数派生复用同一
去重 ID 数组，取图不每帧重建该列表。冻结集合不是当前权限令牌，撤回权限仍会拒绝显示。

材质打开优先推进当前作者来源，纹理选择器通过一次授权 `ProjectAssetQuery` 批量获取至多256项
候选元数据，不逐纹理抢占 Session，也不读取未使用候选的像素。只读阶段遇到 Busy 按原基线退避，
不会因短暂争用永久锁成失败；工具栏“重试”同时重置作者参数和完整作者预览的读取状态。
模型下拉选项按 Session／发布基线缓存，并在项目投影刷新时失效，避免每帧复制整个 Catalog。
材质、蓝图、UI 控件和 Scene 节点复用共享属性面板。各领域入口、结构挂载和字段更新的调用关系见[Inspector 属性投影](../../docs/architecture/editor-projection-invalidation.md)。
基础 PBR 与表面组默认展开，扩展材质参数和纹理按用途折叠。操作单个参数时只投影
受它影响的可见字段，折叠后保留材质草稿。面板的「应用材质」确认一次完整语义命令。
冷打开先推进经过资格校验的完整作者来源并给予视口两个轻量帧，再安装高级表单；表单未挂载不阻止
已确认来源渲染。读取较慢时最多优先等待1秒便恢复表单安装，权限、版本或来源错误仍明确拒绝。
来源版本、权限与完整依赖资格继续核实，读取与重试不接受作品修改、不推进历史。

隐藏的 SideBar 在完成零尺寸布局后消费自身布局失效，重新显示时再安排保留内容；材质页滚动
不会因隐藏层级栏的残留状态反复布局整个窗口。Scene 拖放投影在空配置不变时直接复用，目标
数据更新保留 Widget 路径索引。原生菜单只对适用的运行命令查询启动门禁，同步生成一份菜单时
共享一次结果；下一次菜单生成与实际启动仍重新验证，不跨事件保留运行许可。

完整材质 Draft 的只读输入包装见
[Material Draft 输入合同](docs/material-draft-input.md)：原会话与缓存归属、真实历史 pin、
累计描述预算和零 IO 派生由封闭输入负责；窗口安装、迟到结果与当前权限仍由 Host 核实。

文件菜单“创建渲染配方”通过正式 CreateAsset 创建 `.cellrenderrecipe` Custom资源，默认正文由
已注册 RenderRecipeProjectAdapter 提供。打开后在右侧“渲染配方”编辑授权的保存版 Model、
HDR环境候选及相机/输出/追踪参数。Model/环境列表按当前Principal与同PR授权读取，候选每类
最多256项；HDR仅接RGBA16F TopLeft descriptor，累计descriptor读取8MiB。该列表不代替像素或GPU资格。

作者正文经原ProjectSession读取（256KiB预算），完整PR/作者revision/cursor/session-view lease
与options generation冻结；连续输入仅保留前端完整Definition Draft，取消不改项目历史。
默认内存作者模式下，“应用配方”将一次 `definition_set` 交给 `prepare_session_edit` 与
`apply_prepared_session_edit`，返回 `AcceptedInSession`，保留未显示的追踪/展示参数；
显式保存才沿统一 SaveAll 发布。保存及 Undo/Redo 后，原作者读取通道会重新取得配方正文、
cursor、saved revision 和 dirty 状态，不能继续使用只按 Published revision 判断的旧投影。
Doc首次挂载完成真实view身份后再次绑定，避免首个Draft被安装期间的租约变化取消。
主题切换与统一Cancel沿现Input逻辑边界；显式“重新读取”退休作者/候选投影，普通frame sync复用缓存。

已知 prepare 失败与提交未知结果分开：未知保留原 session/command/version/lease，给前端 Unknown
反馈并禁止盲重试。内存接受结果未知时不制造 durable outcome ticket，也不能执行发布恢复或
重置历史；迟到的 `AcceptedInSession` 仍由原会话消费。
仅在明确采用 PublishedOnly 的发布分支，prepare 消耗前才保存原 Session 的 opaque
outcome ticket；文件菜单“核实配方写入结果”沿正式 Core 元数据证据确认 Applied/确定未应用，
随后刷新真实作者/历史，不按正文相似或blob存在推断，也不伪造完整Diff。PublicationUncertain时
必须明确选择“恢复配方发布（重置撤销历史）”，沿原writer/冻结PR并拒绝dirty；已知恢复成功
即使核实仍Unknown也消费并刷新，不能重复恢复或重放。Default/Remote无ticket继续保守保留。

配方预览沿原read lane和同Session/cache解析完整保存版Model/HDR闭包，安装前重新核对
author/cursor/hash/当前权限、session-view lease/options generation/candidate generation。
同完整基线和Model/environment引用的scalar Draft从封闭输入快速派生，复用Model/环境/Prepared
Arc，不重读作者/资源、hash、解码或预过滤；基线/引用变化才重新冻结。当前光栅消费固定相机、
模型、真实HDR/内置中性或黑环境、背景与曝光。Stage/Studio/自定义灯组等未消费会明确Unavailable
并清旧输出；SPP/降噪/追踪质量只保存，光栅不执行。CPU资格和安装不等于实际GPU/窗口验收。

## Scene / Prefab 作者表面

Scene 与 Prefab 标签页由 App 组合内容表面和所属资源的 Logic 表面。
标题栏负责表面切换、所属资源保存/历史与图缩放；Scene 行为预演与项目运行共用
`ApplicationRun` 编排，运行目标不同且互斥，不建立另一套 SceneRun 作者或运行权威。
Prefab Logic 读取 Prefab 定义资产的原始作者图及局部 ID，不使用场景实例的投影实体。
空 Logic 不隐式创建行为；“就绪逻辑”通过正式 Command 创建或定位生命周期图。
Logic 中的“局部目标”小表单提供本资源实体和 Animator 的约束选择；选择仅更新视图，
“添加引用”一次 `behavior.local_reference_create` Command 创建 binding、slot 与 GetBinding 节点。
表单随完整资源/图/Revision 上下文退休旧 Widget 来源，作品与历史仍由 ProjectSession 管理。
切换表面取消未确认输入，已提交操作继续消费回执；隐藏内容不执行作者 GPU 绘制或接受旧视口动作。
入口见 `spatial_author_document.rs`、`editor_documents.rs`、`ui/scene_logic.rs` 和
`project_controller/blueprint_author.rs`；跨前端组合不引入 Scene frontend → Blueprint frontend 依赖。

## 场景创建、相机与属性编辑

场景右键菜单按相机、Mesh、Curve 和光源分组，共有 20 项创建预设；层级菜单共用相同
`SceneCreateKind`。Mesh 包含 Plane、Cube、Circle、UV Sphere、Cylinder、Cone、Torus、Grid；
Curve 包含贝塞尔曲线／圆和 NURBS 曲线／圆；光源包含 Point、Sun、Spot、Area。
每项通过正式 Scene/Prefab Command 创建 Entity、Transform 与对应组件，参数和资源预算
由领域校验；图标与场景 Gizmo 使用实际组件类型。

相机组提供普通相机、轨道相机、平面漫游相机和自由飞行相机。控制相机在同一 Entity 上
添加 Transform、Camera 与一个 Orbit/PlanarMove/Fly 控制器；创建不会自动指定主相机。
Inspector 编辑投影、视角／正交高度、裁剪面、主相机及控制器配置，并提供控制器添加、
替换和移除。替换生成新组件 ID；删除 Camera 在同一次事务中清除控制器和主相机引用。
控制器配置保存到作品，运行位置、速度、按键和惯性只保留在运行副本。
运行视口聚焦时，PlanarMove 与 Fly 使用 WASD 移动、Q 下降、E 上升和 Shift 加速。
PlanarMove 沿 world_up 升降，Fly 沿相机局部 up 升降；Orbit 使用拖动、Shift+右键和滚轮。

属性编辑按 Begin/Update/Confirm/Cancel 推进。输入和拖动只更新临时 Draft，确认后一次
Project Command；取消、无变化或失效来源不增加作者历史。光源、相机、Mesh、Curve 与
控制器字段共享这一边界，Inspector 内容超出面板时可滚动。

点击 Scene 的“预览当前资源”通过 `ApplicationRun` 冻结当前资源和依赖。有有效显式
主相机时使用它；没有设置主相机时继承最后成功呈现的完整编辑视角，包括方向、roll、
投影、pivot 和 clip。这个后备相机不序列化、不保存、不写项目历史，停止后丢弃；
已指定但失效的主引用仍报错。普通相机的存在不改变无主相机时的后备规则。

上述是当前代码能力；本次自动、GPU、浏览器合同验证和 Native/Web 实际窗口验收分别记录在
[格式与相机实施记录](../../docs/development/evidence/format-baseline-camera-2026-10-04/README.md)。

## 内嵌蓝图作者格式

正式注册使用 `BlueprintProjectAdapter::new()`、`BlueprintLibraryProjectAdapter::new()`、
`UiProjectAdapter::new()`、`SceneProjectAdapter::new()` 和 `PrefabProjectAdapter::new()`。
这些 Adapter 只读写完整当前 schema 1；主事件画布、事件参数输出、共享行为和类型化声明
均属于当前格式，不通过 epoch、opt-in 或历史 schema 选择不同作者能力。
UI、Scene、Prefab 的可选定义或共享来源与所属资产一起
保存、撤销与复制；公开行为及图命令由所属 Adapter 处理，不建立隐藏 Blueprint 资产。
Controller 从完整所属文档提取指定 Definition/Graph 的只读投影，编辑仍提交同一资产。

新项目直接创建当前 Manifest、Head、Catalog 与 Session。读取必须验证当前 generation、
格式身份和版本；缺失或不匹配时保留原输入并报错，不尝试历史解析器。GUI、CLI 与 MCP
共用当前 Command、Revision 和事务恢复，不提供领域迁移或格式升级入口。

### 资源组合、共享行为与调试

左侧“UI 资源组合”面板选择授权 UI 资产，在当前界面的真实容器中插入独立资源实例。
选中资源节点后，通过正式 `ui.resource_contract` 查询公开构造属性与内容槽；构造属性使用
类型化草稿，确认提交一次命令，恢复默认移除覆盖。公开内容槽由实际容器的布局与基数推导；
调用者内容保留原界面的作者身份和行为 Owner，挂入、布局和移回仍是当前界面的单次命令。
源码入口 `ui/ui_resource_author.rs`；域格式与校验在 `editor/ui`，运行实例在 `runtime_ui_host`。

“蓝图声明与实例”面板分开编辑定义、共享来源和实例 Slot。来源选择先读取授权 Library，
带必需参数的库先建立绑定草稿，再一次提交来源与全部绑定。提取在一个 sealed Project 事务
创建 Library 并更换宿主来源，保留原保存基线与可回退历史。共享宿主不复制或伪造作者图；
Library 当前版本由独立资产视图编辑。源码入口 `ui/behavior_reuse.rs` 与 `ui/behavior_slots.rs`。
声明页使用独立 Definition 上下文；没有图的 Library 也能创建函数、任务和类型，局部变量
只针对真实存在的图。读取通过 `ui/behavior_declarations.rs` 的授权异步端口，提交通过
原 Project prepare/apply；确认前后核验原作者游标，不创建占位作者图。

底部“调试”面板可启动调试项目或当前图，在第一段 VM 执行前停住，按实际 Run / Owner /
Invocation 选择帧、局部变量与实例变量。单步沿真实 VM 边界与租约推进，异步安装准备完成后
消费一次许可；等待期间不恢复全局时钟。GUI 与公开调试端口共用 Kernel，私有读取需独立
宿主授权与每次来源校验，文本及复合值默认脱敏。源码入口 `ui/debugger.rs`、
`ui/debugger_host.rs` 与 `ui/automation_debug.rs`。当前整合验收限制见实施记录。

底部输出面板优先显示打印和错误正文，后附冻结的资源名称、Run、Owner 与资产身份。
记录选择与原文复制保留完整消息和来源，运行标识不会挤占正文的起始可见区域。

纯蓝图通过资源绑定、`blueprint.create → blueprint.start → blueprint.close` 创建和管理
独立子实例。创建后的 Preparing 阶段允许直接父实例设置公开属性；启动后通过已有公开
函数、任务和事件接口通信，同一子资源的多个实例保有独立状态。关闭父实例递归清理子树。
画布上方的“打开所选引用 / 实现”支持资源绑定、创建节点、函数/任务和公开调用；面包屑
可逐层返回。固定历史引用以只读视图显示，不替换为当前可写来源。

标题栏“蓝图全屏 / 恢复”、视图菜单与 Command+空格 / Ctrl+空格执行同一编辑区域最大化
意图，再次执行恢复原工作区和分栏。临时最大化不进入作品或持久布局；系统截获快捷键时
仍可使用按钮。生命周期、身份和验收边界见[蓝图实例组合与导航](../../docs/architecture/blueprint-instance-navigation.md)。

完整设计、阶段边界和实际证据见[实施计划](../../docs/development/embedded-blueprint-implementation-plan-2026-09-29.md)
及[实施记录](../../docs/development/embedded-blueprint-implementation-progress-2026-09-29.md)。
M3 的 `run_input` 以确切 ProjectRevision、可选作者 Cursor 和完整授权闭包冻结当前已确认正文；
`run_compile` 生成携带完整 Host ABI、来源身份、变量和多事件入口的程序；`application_run`
独立管理一个 RunSession。它没有 Project writer，不依赖作者 Tab 生命周期；来源变化仅标记
stale。纯 Blueprint 可无窗口结束。UI、Scene、Prefab 的实例、局部对象与生命周期由
`application_runtime_host` 共用一个调度端口；UI/Scene/Prefab 的 Logic 作者表面提交所属资产。
编译指纹包含闭包、授权路径、项目版本、Host 签名及完整运行资源版本。

动态 Pin、Handle/Resource、函数和任务使用当前完整作者格式，运行编译从实际声明和
稳定引用读取能力；打开和编译不改作者正文。

公开跨实例接口与 Animator 相位查询属于当前格式。接口导入包含
Project、所属资产、Definition、Export 和稳定 Port ID，作者请求的签名通过已授权的关系读取
验证；运行编译和调用绑定确切冻结版本。准备期 UI 只允许直接父 Owner 初始化其公开变量
属性，挂载后再发 Ready。公开函数保持同步；跨实例 Task、受控复合值与实例调试使用
[M7 复用与类型合同](../../docs/architecture/embedded-blueprint-reuse-contract-2026-09-29.md)。

`frozen_scene_input` 经 `SceneSnapshotReadPort` 复用原场景准备流程；未保存正文使用明确
Author 来源及私有投影缓存身份，载荷始终读取真实发布 pin/role/hash。运行 TRS/Active 和
Animator 相位由独立 `RuntimeSceneState` 管理，渲染只消费只读 `SceneRenderSource`。
取消或失败候选静默回收；已接受实例才执行一次关闭生命周期，不修改作者历史。

编辑器输入映射由 [`input/cell_editor.input.ron`](input/cell_editor.input.ron) 定义。桌面与 Web
Host 在首帧前统一校验并加载该 RON；编辑器逻辑只读取 `InputFrame` 中的 Action，不在业务代码中
重新声明平台键鼠映射。

业务控制器只持有 `ProjectSessionHandle` 并调用 `ProjectSessionPort`；它不按
`DesktopProjectSession` / `WebProjectSession` 分支读取 Snapshot、Catalog、History 或执行命令。

项目异步操作完成时立即刷新工作台绑定；资源重命名后的属性面板无需等待下一次输入。
平台项目发现、创建/打开和 Browser 用户状态统一通过 `ProjectStoreProvider`；生产代码不直接
依赖 `DesktopFsStorage`、`WebStorage`、`ProjectWorkspace` 或 `ResourceRepository`。
项目 Future 统一交给 `ProjectTaskHost`：Native 在后台线程执行，Web 使用 `spawn_local`，两端通过
同一 pending/queue/poll 契约返回，实现在 `cell_project::task_host`；Controller 不再直接选择执行器。失败通过
`ProjectControllerErrorCode` 向 UI 暴露稳定类型。

Project Browser 节点右键的“导出资源包…”会将选中资源或文件夹以及递归依赖保存为
`.cellpack` 压缩文件；支持多选，导出不会修改工程。Desktop 选择项目外的保存位置，Web
使用浏览器下载。目标项目的文件夹或资源节点右键选择“导入资源包…”并选取该文件，可将
资源一次性导入独立的 `Imported Package` 文件夹；重名时自动添加序号。导入生成新身份并
重建引用，可一次撤销。目标项目与资源包均须通过当前基线校验；旧格式或损坏输入在
发布前拒绝，不做转换。文件选择取消不改变工程。协议与预算见
[资源包](../../project/docs/resource-package.md)。

Explorer 投影复用 [`eui_project`](../../eui_project/README.md)。Adapter 按领域名补齐注册，
支持部分注册后的幂等重试；受管只读会话也注册当前查询 Adapter。旧格式拒绝打开，
不建立只读兼容 Inspector 或另一套领域会话。

应用在创建 UiScene 时显式注册 [`cell_icons`](../../icons/README.md) 内置包，供 Project Browser
的文件夹、Blueprint、UI 和 Scene 图标使用。Activity、侧栏页签与 Web/Windows 的菜单也通过
`icon-ref` 引用同一包；图标准备与主题着色仍由 EUI 负责。

EditorRegistry 按 AssetKind 路由：

- Blueprint → `BlueprintProjectAdapter`；
- Custom(`ui`) → `UiProjectAdapter`；
- Scene → `SceneProjectAdapter`；Prefab Definition → 独立 `PrefabProjectAdapter`；
- Image / Texture → 中央图片浏览器；Cell Texture 经描述与像素块读取；
- Material → 支持材质编辑的资源会话提供中央材质球预览与完整 PBR Inspector，可切换圆柱或项目模型。默认文档工程当前将导入的材质保留为只读资源；
- Model / Gaussian 来源 → 单击打开中央模型预览器，双击固定；保留原材质或高斯外观，支持模型自带动画；
- 其它资源 → 通用 Asset Inspector。

材质 Inspector 从当前唯一 ProjectSession 授权读取作者正文，编辑基础 PBR、光学扩展、
Alpha、双面及纹理绑定。纹理选项由同版本的授权资产元数据生成，最多 256 个资产，
分别提供浮动引用和精确保存版本；选项、作者正文与视图租约变化拒绝旧请求。
字段编辑与取消只改变临时 Draft；完整定义确认将 `material.definition_set` 交给原会话的
`prepare_session_edit` / `apply_prepared_session_edit`，一次返回 `AcceptedInSession`，
保留未修改的扩展和绑定元数据。原基础 PBR 请求仍共用此队列和会话。
无变化不产生历史；显式保存才发布，保存和 Undo/Redo 沿用项目入口并使材质作者投影重新读取。
作者编辑不依赖渲染像素已经就绪，
不可预览时保留完整作者数据并说明原因。

Host 缓存完整作者版本、cursor、saved revision、dirty 状态和一次读取时计算的正文指纹，
绑定会话／视图租约与授权选项代次。确认前后复核完整基线；准备阶段短暂 Busy 最多
等待 8 次、每次 10ms，始终使用原冻结请求，权限或版本错误立即终止。实际 apply 只调用一次。
连续 Draft 不逐次读取、哈希或比较作者正文。无兴趣的作者面板不查询活动会话，
确认 worker 执行时显示投影使用缓存并禁止新写入。中央预览从独立授权作者闭包派生，区分保存、作者、Draft、提交等待与
不可用来源，取消恢复作者参数。参数超出渲染能力时明确报告不可用，不以旧保存闭包冒充作者。

内存作者提交异常、RecoveryRequired 或故障会话返回未知结果时，保留原会话、请求和命令，
保持提交状态并禁止重放，不伪造 durable ticket，也不允许通过发布恢复重置历史。
仅 PublishedOnly 分支在实际提交前保留 opaque prepared outcome ticket；
“核实材质写入结果”仅查询 Core 的实际
终态证据，确证后刷新真实 Project 状态，不把元数据伪造为完整 Diff。显式“恢复材质发布
（重置撤销历史）”沿原 writer 恢复，拒绝未保存作者修改和健康会话；已知恢复完成后即使
核实仍失败也刷新当前视图，并禁止重复恢复。跨会话迟到成功仍消费原回执，保留当前项目投影。
完整材质 Draft 通过独立只读 `material_draft_preview` 任务获取纹理依赖，Root 与视图基线、
原会话／缓存、选项和候选代次同时匹配后才安装。开始时有完整作者输入便冻结整个原对象，
开始时无像素来源则保持无来源，通过实际作者 Anchor 和当前候选依赖独立核实，不捕获后来
到达的作者对象。同贴图引用的首次派生复用封闭作者闭包；连续参数变化复用 Anchor、依赖
和原模型，不逐帧读取正文、像素或模型。换贴图引用才启动有预算的冷读取；同引用的在途
读取继续完成，再派生最新参数，旧候选不安装。取消或写入前协作取消并排空回执，已完成
的权限等待也沿纯排空通道退休，不能永久堵住确认。首次来源失败锁存到取消，不能通过
更新候选代次换对象补资格。模型只取开始时冻结的模型输入；UI、Agent、CLI的实际写入
仍共用一次 Project Command。
接入源码在 `ui/material_author.rs`、`ui/material_overlay.rs`、
`project_controller/material_author.rs` 与 `project_controller/material_author_preview.rs`；
完整 Draft 和输入租约归 `asset_preview::material_definition_inspector`，闭包与临时渲染来源
属于正式 Scene 资源证明及材质预览器。

切换编辑器不会重新打开项目、复制 Browser 状态或重建 Undo 历史。Blueprint、UI 和 Scene 的
正式工作流都通过此应用组合；领域模型分别由 `blueprint_editor`、`ui_editor` 和 `scene_editor` 提供。

文件菜单“导入 HDR 纹理…”只接受一个 HDR/EXR 来源，按原64 MiB单来源／128 MiB选择批预算读取。
公开 Controller 计划与 picker 共用稳定来源身份和一次命名政策，冻结目录、两输出路径与项目版本，
再由 `ProjectHdrTextureImport` 准备 Texture+真实来源记录。默认内存作者模式冻结原作者 cursor，
对同一准备计划调用 `accept_prepared_session_edit`，一次 `AcceptedInSession` 纳入项目作者状态与历史，
显式保存才发布。GUI 与无窗口 Controller 共用此路径；取消信号仍消费原任务，迟到成功不丢弃。
未知会话接受或清理失败保留原会话/暂存/命令证据，拒绝 HDR 盲重试。会话接受未知时，未推进
持久 Head 不代表未接受；核实不能因此退休暂存，也不能执行发布恢复来重置作者历史。

以下核实与发布恢复规则适用于 PublishedOnly 的发布结果。文件菜单“核实 HDR 导入结果”
及公开 `verify_hdr_import_result` 核对 prepare 时冻结的两个
Asset/Revision、当前授权 Catalog/Explorer 中的 kind/path、Texture/来源记录闭包和来源 SHA。
旧历史 blob 存在不作为发布证明；缺输出、权限失败、版本变化和未保存作者修改继续保留 owner。
缺输出时只能沿原 opaque ImportRun 请求 Project 核实：意图均 settled、完整当前 Head 等于
该 run 的原 Head，且再次复核成立，才能退休暂存、释放未知 owner。false/错误继续保留；
已发布后 Undo 或其它命令推进 Head 不能据此猜成“从未发布”，也不重放原导入。
原会话内核实成功刷新当前视图并释放 owner，不重放命令、不自动 reload，也不清除 Undo 历史。
非 Applied 回执带 RecoveryRequired/FaultedSession 时仍归未知结果，不能按 Rejected 自动取消。
Desktop 原会话故障时，可显式使用“只读重开 HDR 导入项目…”选择原项目，再核实；
该入口调用既有 provider ReadOnly 打开，检查 ProjectId，原会话未保存数据或查询失败时拒绝切换。
核实重新检查新会话的绑定权限；原 job 仅保留为证据，确证已发布后不取消已消费 seal。
若 Applying 意图尚未 settled，只读查看会被正式 Project preflight 拒绝，必须显式选择
“恢复 HDR 发布（重置撤销历史）”。公开 `recover_hdr_publication_and_reset_history` 使用原
writer、原 lease 与冻结 PR；Project 拒绝 dirty、健康会话或无 writer 权限。
恢复成功后重新读授权 exact 见证；核实失败仍保留 owner，并说明已保存 Undo/Redo 已重置。
不会自动触发恢复，也不会重放导入。原 writer 恢复回执到达后退役旧作者/预览投影并刷新真实状态。
只读查看不恢复写入权限；该显式重开产生新会话，不继承原 Undo 历史，文件选择器明确显示此影响。
完成核实释放原 owner 后，旧会话及其历史随生命周期退役；可使用既有“打开项目”重新取得可写会话。
核实读取共享取消信号，累计 128 MiB、来源容量 64 MiB、单块容量 4 MiB；来源 span 和输出块数量
以原请求冻结的 `max_output_blocks` 为上限（原工具最高4096），兼容合法的16字节小分块来源。
取消仍消费任务并保留 owner。Web 当前 provider 未提供此本机只读重开入口。
原 writer 恢复执行由正式端口完成；取消信号对其前后核实读取生效，已经完成的恢复回执仍须消费。
这一步尚未建立正式环境引用或 RenderRecipe 资产。

规范 RGBA16Float Texture 根显示从当前权限／Revision校验的原始半浮点块派生屏幕RGBA8，
固定0 EV、Reinhard→sRGB并显示来源Asset/Revision。原16F字节、保存版本与源SHA保持；
像素读取前按格式准入来源块、metadata容量、8B/像素解码及显示／缩放重叠峰值，实际容量再复核，
不提高原256 MiB／64M像素限制。RGBA8原显示字节路径保持。此CPU资格及构建不等于Native窗口/GPU验收。

文件菜单“保存项目”与 Cmd/Ctrl+S 通过正式 `SaveAll` 一次发布本会话全部已确认的 dirty 作者文档，
包括非活动及已关闭页签的 WorkingCopy。单个编辑器的保存按钮仍保存该文档。
“创建检查点”为独立命令，不代替作者文档保存；未确认的输入 Draft 不会被项目保存隐式确认。

文件菜单提供“将选中资源设为主入口”和“清空项目主入口”。选择当前项目的一份
Blueprint、UI 或 Scene 后，经确切项目版本的 `SetEntrypoint` 修改 `main`，与 Agent/CLI
共用类型政策、授权和全局历史。最新入口通过 Project 的版本绑定查询读取，不从打开时
缓存 Manifest 推断；三类运行入口共用冻结、编译、安装与停止生命周期，具体结果通过
运行面板和公开运行观察端口读取。

桌面文件选择器、启动路径和新建项目使用按文档打开的工程格式。打开时从同一保存版本核实 UI、
Blueprint 或 Scene 主入口，恢复后绑定其作者版本。空工程直接显示项目目录。旧工程由封存的旧程序
打开。目录按资产 ID 分页读取受权元数据，选择标签时才读取该文档的正文；关闭标签释放对应视图，
再次打开沿原 ProjectSession 恢复该文档的历史。场景层级及本地几何使用已验证的选中 Scene，外部
资源预览缺失时单独显示状态。
[首帧和恢复验收](../../docs/development/saved-entrypoint-open.md)记录计时口径、覆盖范围和故障用例。

TitleBar 中槽显示活动文档身份。UI 与 Blueprint 工具按运行、保存／撤销／重做、视图三组排列，
缩小与放大之间提供实际倍率输入框，支持 Enter／失焦确认及 Esc 取消，fit 使用正式图标资源。
UI 画幅默认全屏，跟随 Host 客户区，也保留固定画幅。Scene 显示正式运行／暂停／终止，局部动画使用“预演”措辞。
应用标题栏为 35px，窄窗口缩略文档名、辅助状态和按钮文字；保存与历史继续通过原 Project Command 入口。
标题栏控件（含禁用按钮）和阻挡弹层的最后布局区域同时用于窗口命中及原生双击遮挡快照；
系统窗口按钮区域保持原生行为，空白标题栏可拖窗，穿透 Tooltip 不阻挡。快照只含视图几何，不写作品。
呈现与目标复核位于 [`titlebar_toolbar`](src/titlebar_toolbar.rs) 和 [`ui/titlebar`](src/ui/titlebar.rs)，
领域状态仍在原 frontend／控制器中。规格、当前验证状态和平台验收要求见
[TitleBar 主工具栏实施说明](../../docs/architecture/editor-titlebar-toolbar.md)。

Project Browser 默认作为 Bottom Panel 的 `Project` View，初始高度约 280 logical px。左侧
Source Tree 与右侧 Asset View 可分别显隐；两者同显时 Tree 只显示目录，Asset View 显示当前目录
直接子项。面包屑和前进/后退维护目录导航，Tiles/List 共用选择。最大化由 Workbench 扩展同一个
Panel 内容实例到整个 Workbench bounds，其它区域变为零几何；还原后继续使用原 Browser、Session、
Selection、NavigationHistory 和 History。它不是操作系统窗口全屏。

最大化与 Panel 几何以 Workbench 状态为权威，Browser state 中的 `maximized` 只是按钮镜像；当前
应用只保证同一运行态还原原几何，尚未持久化跨启动的完整 `WorkbenchLayoutState` 或 Panel 高度。

当前 Asset View 使用由 CSS 固定的中等 Tile，也可切换 List；两种模式均使用资源自己的可用缩略图，
等待、失败或无可用预览时保留类型图标。图片使用实际内容，Material 与 Model 在空闲时生成材质球和
模型离屏预览。尚无搜索或面向用户的缩略图尺寸调节。Asset View 按可见范围绘制并支持键盘滚动定位；
两列模式通过 Session 查询当前目录资源和目录骨架，隐藏 Asset View 的全文件树模式使用完整投影。
目录查询还不是分页协议。

Image/Texture 和派生缩略图的只读完成携带明确的像素展示分类：Host 只同步 Browser 缩略图，
图片完成另同步已打开的图片画布，并对固定页脚状态作 Paint 更新。此类进度不重绑 UI/Blueprint
侧栏、不重建属性表单；源身份、权限、精确版本和迟到结果仍由原 Controller 完整检查。
项目模型／目录／命令错误或作者回执同时变化时继续走完整投影；作者回执始终先于展示分流消费。
纯图片／缩略图取消排空同样只更新像素消费者；混合其它读取，或本轮观察到来源、Revision、
授权 scope 改变时继续完整投影。取消分流复用现有标量／共享句柄，不新增目录扫描或元数据查询。

Browser 用户状态按项目与 state key 串行合并，150ms debounce，写失败显示非阻断提示；Native
析构最多等待两秒 flush。Web 写入保持串行，但浏览器强制终止页面不能保证最后一笔异步写入完成。
项目任务 Busy 门禁保持到完成事件被消费，因此打开新 Session 不会越过旧命令；剪切完成还会
检查剪贴板 generation。只读 Session 跳过写 Adapter 注册，并禁用 Browser 和应用菜单的修改能力。
Rejected / Unsupported 保留项目健康状态，只有明确的 Conflict 才显示项目冲突。

Primary Side Bar 回归当前编辑器的 Scene Hierarchy、UI Hierarchy 或 Blueprint Members/Palette，
Secondary Side Bar 用于 Inspector。三个 `SideBarHost` 仍组成统一的 Tool View 拖放域；Editor Area
的文档/View Group 属于独立拖放域，不能移入 Tool View Host。

Scene 单击或 Enter 打开后，层级、实体局部 TRS 与静态基础颜色视口来自同一授权 Scene 快照。
Inspector 的位置、XYZ 欧拉旋转（度）和缩放共享完整变换草稿，松开或 Enter 后提交一次 prepared 编辑。
XYZ 采用 qX × qY × qZ，极点显示选择确定分支；只改位置/缩放保留原始 f64 四元数，负缩放合法、零缩放拒绝。
属性区支持静态 Renderer / Prefab 实例的稳定材质槽，显示继承来源、当前效果，并可选择
继承、无材质或项目已保存 Material，以及固定精确版本。v1 显式启用后才开放覆盖，沿用
Project 备份与历史归档。选项按快照身份缓存，旧下拉菜单与旧帧不会重定向到新对象；
只读、忙碌与失败预览禁用写入。展开的材质下拉框支持方向键和 Home/End 移动高亮，
Enter 提交；失效鼠标手势释放后可直接恢复键盘操作。材质标签与字段分行以适应窄属性区。设计见[材质绑定属性区](../../design/products/cell-editor-family/screens/scene-material-bindings-v1.md)。
工具栏支持创建/删除实体、将 Browser 中选中的 Prefab 放置到原点、保存和有界自包含 GLB 导入。
Mac / Windows“导入模型”支持 `.gltf` 与包内相对 `.bin`/图片；来源根目录由已打开句柄绑定，
逐组件按目录句柄读取，拒绝目录外路径、符号链接、Windows 重解析点和非普通文件。Windows 在来源句柄有效期内禁止来源目录改名。
“取消导入”等待当前任务返回及清理，不丢弃已发布结果。
项目创建与验收生成共用 `ProjectLifecycleCommands`；已创建但未打开的工程保留明确回执。
可写项目的文件夹节点右键可选择“导入 3D 资源…”。Desktop 支持 `.gltf`（同目录依赖）与 `.glb`，Web 仅支持自包含 `.glb`；文件选择器保留选择时的项目与目标文件夹，返回后再次核对目标，不会在目录失效时改投项目根目录。导入复用场景的有界暂存、单次 Project Command 和撤销路径；取消不改工程，导入后只选中新 Prefab，不自动放入场景。
带节点 TRS 动画的来源自动使用动画导入配置；导入期间显示持续提示，完成或失败时以可关闭的消息展示结果，而不只占用状态栏。
Desktop 扩展导入配置将累计解码与生成资源量分别限制为 768 MiB；这些是累计计费上限，不是同时占用内存的承诺。来源文件仍最多 64 MiB，单次工作内存仍最多 128 MiB。零缩放的来源 Model 节点会在当前帧隐藏，动画缩放恢复后重新绘制；Scene 实体自身仍拒绝零缩放。

导入只选择新 Prefab；放置是独立的显式操作。Project Browser 的 Tiles/List 或全文件树可将单个
Prefab、`.celleffect` 或 Gaussian 资源拖入当前可见场景视口，创建世界原点实例；目录内拖动仍走资源移动。动画 GLB 的当前 Prefab 内置 Animator；放置按实际组件和精确资源引用处理，不恢复旧格式数据或按文件名猜测。Gaussian 实例使用当前 Scene 组件，多个实例合并后做全局透明排序，世界仿射变换会同步烘焙中心与协方差。拖入使用按下时的
资源身份，释放时重新检查项目、Scene、快照、可写状态与实际可见范围；取消、场景切换、忙碌、
只读、预览错误和 Browser 最大化不会把旧手势写入别的场景。浏览器或视口布局变化会取消
尚未完成的拖动，布局稳定后可重新拖入。观察相机使用左键旋转、Shift+右键平移和滚轮缩放；单独右键打开创建菜单。
位置输入在同一手势结束时提交完整 XYZ，以一次 Undo 恢复，保持旋转和缩放；切换实体、快照、
取消或失焦会丢弃未提交草稿，旧输入不会写入新选择。读取失败保留旧图像并停用旧属性。
目前为基础颜色预览，未提供材质属性编辑或精确鼠标落点。

可选 `scene-demo` feature 为验收窗口通过正式 Provider 创建并保存独立工程，包含两个共享同一
双色立方体 Model 的实例。Desktop 显式设置 `CELL_SCENE_DEMO_PATH` 为不存在的 `.cell` 路径；
Web 以 `trunk serve --features scene-demo` 启动并访问 `?cell-scene-demo=create`。
每次带该参数的 Web 启动都会新建工程；重开测试应移除参数，再从项目对话框选择已有工程。
普通构建不包含该启动入口；已有打开工程不会被替换，已存在 Desktop 路径不会被覆盖。

`three-d-acceptance` feature 的原生 `cell_3d_acceptance` 工具通过相同正式命令创建可重开的验收工程，
使用 `s1` 生成导入案例、`s5` 生成节点动画案例、`s7` 生成内燃机机械预演案例；入口、已验范围与证据见
[内燃机 3D 实施记录](../../docs/development/engine-courseware-3d-progress.md)。
`petrol-engine <输出目录> <动画 GLB>` 为真实四冲程 GLB 生成命名为 `Petrol_Engine` 的独立课件工程：
导入 Model/材质/贴图及五段动画，放置 Prefab 并绑定 Animator，保存 `Main.scene` 后检查周期姿态与重开。
Scene 工具栏的“片段”按钮按完整周期、进气、压缩、做功、排气切换；播放时维持连续重绘，
只读资源忙碌时有界重试快照。交付位置和人工验收见[课件交付检查](../../docs/development/petrol-engine-courseware-delivery.md)。

## 图片浏览与资源缩略图

V3 文档项目在后台分页读取已授权的资源目录。导入资源的精确版本、描述和附属块来自同一份 Saved 清单。
浏览器按可见项请求贴图、材质球和模型的缩略图；导入记录中的资产与版本对应关系用于查找模型动画片段。
打开模型会在主侧栏显示 Model Hierarchy。搜索节点时保留祖先路径；眼睛按钮可以在当前页签隐藏或恢复整个分支。可从活动栏或「视图 → 模型层级」再次打开。
双击预制体打开定义，可在「预览」与「逻辑」之间切换，在逻辑页创建就绪事件并编辑内嵌蓝图。
蓝图和预制体几何共用同一个资产、文档历史和保存入口。打开导入预制体只读取数据，首次有效编辑才生成作者页。

单击图片在中央工作区打开临时预览页签，再单击另一张图片替换该页签；双击或 Enter 将页签固定。
浏览器提供适应视图、100%、缩放、拖动平移、90° 旋转和棋盘格/深色/浅色背景。首次加载与窗口
变化时，适应模式保持整图可见。信息区显示来源尺寸、显示投影尺寸、格式、通道、缩放和必要的
降采样、首帧或 HDR 显示说明；加载、超预算和不支持的编码显示具体原因。

工具栏和键鼠操作汇入同一 `ImageViewIntent`；设备解释由窄 `ImageViewInput` 处理。
画布聚焦时 `F` / Home 适应、`1` 原始尺寸、`+` / `-` 缩放、方向键平移、`Q` / `E` 旋转、
`B` 切换背景；滚轮以指针为锚点缩放。拖动保留捕获，Escape、失焦或来源变化取消当前平移。
缩放、旋转、背景和未确认的平移均属于各页签的视图状态，不改变作品、项目 Revision 或 Undo。
100% 以一个原图像素对应一个逻辑显示像素定义。

来源图片支持 PNG、JPG/JPEG、BMP、TGA、WebP、GIF、TIFF、HDR/RGBE 和 OpenEXR；WebP/GIF/TIFF
预览静态首帧或首幅图。HDR/EXR 生成明确的显示映射，保留原始来源 bytes。DDS、KTX/KTX2 读取支持
编码的二维 base mip；array、cubemap、volume、BasisU 转码等变体显示明确限制，具体编码范围见
[图片资源浏览器规划](../../docs/development/image-resource-browser-plan.md)；实际测试与平台范围见
[验收记录](../../docs/development/image-resource-browser-validation.md)。Cell `.celltexture` 使用
`TextureAsset::decode_mip(0, ...)`，从授权的精确资源版本读取描述和相关像素块，不把描述当成图片文件。
新的来源图片统一导入为 Image；已有 Catalog 类型保持原样，不隐式迁移。

“文件 → 导入图片”（`file.import-images`）在 Desktop/Web 选择多张图片，最多 32 张，单文件
64 MiB、合计 128 MiB。Host 先检查整批大小再进行有界读取，结果保留选择时的项目和目标目录身份；
应用重新核对目标后一次执行 `ProjectCommand::ImportFiles`。与无窗口入口共用权限、事务和历史，
文件选择器本身不写工程。取消不导入，失效目标不改投其他目录。

图片缓存优先活动图片及可见资源；来源读取和解码串行，CPU 投影缓存有总字节与条目上限。
请求绑定项目、精确资源版本、ProjectRevision 和会话 generation，旧结果不能回填新项目或新版资源。
Material/Model 使用 `AssetResourceSnapshot` 读取授权依赖，空闲时一次只推进一个离屏任务；Material
在临时球体上使用自身参数和贴图，Model 使用自身几何、节点变换和默认材质，skinned Model 显示
rest pose。临时球体、GPU 设备、渲染目标、读回与缩略图均为可重建缓存，不创建作者 Scene 或项目资源。
缩略图启动只排队已授权快照；GPU 准备与绘制在窗口的正式 Host 帧中以低优先级推进，共用该帧的
CPU 打包与上传额度。Host 每帧统一 pump/submit，缩略图不另开 GPU worker、不自行提交或阻塞等待。
默认渲染资源初始化也先预留上传额度；当前帧余额不足保留请求延期，超过整帧额度则明确报错。
192×192 读回缓冲计入设备与 Thumbnail 消费方预算，并随提交保活；`map_buffer_on_submit` 完成后
由独立信号唤醒一次 UI，`poll` 取回像素。取消、未提交命令与换设备均保留原请求身份并排空迟到结果。
GPU 等待不触发持续重绘，CPU 读取回执和空闲候选仍正常调度。验证见
[Host 帧缩略图证据](../../docs/development/evidence/render-pipeline/r13-thumbnails-host.txt)。
通用图片的 straight RGBA8、GPU 容量、复用与失败合同见
[RGBA 图片预览与缩略图](../../render/docs/raster-images.md)。

材质来源读取先封闭真实作者根 `AuthorMaterialAnchor`，以显式 `AuthorParameters` 来源显示
该材质的基础 PBR 球；完整授权纹理闭包晚到后替换，不阻塞首个基础画面，也不把基础来源用于
完整 Inspector／Draft 资格。每次显示资格经窄授权检查完整 project／PR、权限与前后闭合的
作者 cursor，不重建整个 Explorer；资格查询 Busy 时暂不显示旧像素。完整读取 Busy 采用
可取消的 16–128ms 退避和任务完成唤醒，不因重试次数变为永久错误，不持续请求前台空帧。
非 Busy 失败保留明确诊断；来源、权限、作者身份或 View lease 退休仍清掉旧像素。

双击材质球缩略图打开[材质预览器](../../docs/development/material-previewer.md)。预览页使用
固定双灯、实际地面与材质自身贴图，支持旋转、缩放、适应、曝光和地面开关；可直接调用
已有导入模型入口，再从列表选择自定义模型。预览配置不写作品或历史，只读项目同样可浏览。

[模型预览器](../../docs/development/model-previewer.md)使用独立工作室视图，Mesh 保留导入的 PBR
材质和贴图，通过 HDR 环境贴图提供漫反射与粗糙度相关镜面反射；支持地面、灯光、环境旋转、
曝光和观察相机。有节点或骨骼动画时提供片段选择、播放/暂停、循环、倍速及时间定位。
“文件 → 导入高斯模型”导入 `.splat` / Gaussian `.ply` / `.ksplat`（0.0、0.1）；其透明高斯与球谐颜色使用独立渲染路径，
不套用 PBR 重照明。上述观察和播放状态均不产生作品修改。

可选 `image-browser-acceptance` feature 提供可重现验收生成器；两个输出位置必须不存在且彼此独立：

```bash
cargo run --locked -p cell_editor --features image-browser-acceptance --bin cell_image_browser_acceptance -- /tmp/ImageBrowserAcceptance.cell /tmp/ImageBrowserSources
```

生成器通过正式命令导入 29 张来源图片，并以资源图发布 Cell Texture、两种 PBR Material 和两种 Model，
包含大图、透明图、HDR/EXR 及 DDS/KTX 样本。来源目录的 `picker/` 另有两张未导入图片供实际文件对话框
操作，`acceptance.json` 列出身份、来源与重开核对结果。GPU 像素、实际应用和 Computer Use 交互仍需
按规划分别验收并记录，生成器不会将这些项目标记为通过。

场景视图的光照、工作室、曝光、环境与阴影控制见[Scene 显示设置](docs/scene-display-settings.md)。

## 文档编辑区与层级视图

Editor Area 直接使用 `WorkbenchViewGrid`。Scene、UI 和 Blueprint 各自作为真实文档 View
挂入当前组，标签显示资源名和资源图标，宽度最多 200 logical px，长名称以省略号显示，
无障碍名称保留完整文本。重复打开激活已有 View，支持标签排序、跨组移动、四边分屏和关闭；
关闭只移除视图，已确认的未保存修改仍留在同一 ProjectSession，重新打开可以恢复。
每个 Scene 拥有独立相机、外部图像和授权快照，UI 与 Blueprint 各有独立画布状态。
三种文档画布直接铺满各自 View 的内容范围，无额外容器描边和留白；UI 与 Blueprint 工具位于 TitleBar，
Scene 作者工具通过 `ViewportTools` 悬浮在视口上。
非活动文档保留最后一次授权快照，激活后刷新；持久内容及撤销历史不由 View 拥有。

左侧有三个独立入口：Scene Hierarchy、UI Hierarchy、Blueprint Hierarchy，分别使用设计图标，
内部均为真实 `TreeView`，保持稳定节点身份、选择和展开态。UI/Scene 支持拖动调整父子关系
及同级顺序，修改进入原有 ProjectSession 事务与全局历史；Scene 保留本地 Transform。
Blueprint 层级节点拖入当前画布只定位并选择已有节点，不创建新节点或改变执行关系。
打开文档会激活对应入口；“视图”菜单可以单独打开这些工具视图。UI Hierarchy 组内初始上下排列
层级树和组件库，组件库可作为独立工具视图拖走。组件库使用 `Collapse`，基础控件在上、布局
在下，默认展开；保持设计稿两列图标卡片，窄区域切换一列。Project Browser 也参与 Workbench 工具视图拖放，
文档分组与工具视图保持各自的拖放域。
项目浏览器的最大化沿用底部 Panel 能力；停靠到侧栏时保留正常停靠布局。

Blueprint 通过 ProjectSession 有预算地读取真实作者文档。节点库与 Blueprint Hierarchy 初始上下
同组停靠；节点库是可独立移动的 Tool View，使用真实 TextInput 搜索和 Collapse 分组，分类按
[蓝图视觉稿](https://mastergo.com/file/203945659843418?page_id=5%3A5457) 的常用、数据、数学、工具组织。
搜索同时匹配节点名称、描述和模板名，清空搜索恢复折叠状态；节点可拖入当前蓝图画布，或通过
节点库激活操作添加。拖放冻结完整文档身份与可见画布几何，旧修订、其他分屏文档及无效落点被拒绝。

蓝图执行引脚、节点及选中态、连线采样/线芯/渐变羽化由 `blueprint_paint` 绘制；
节点悬停显示细边缘高亮并在其后重绘未被前景节点遮住的引脚；选中态使用亮边和外发光；
网格直接复用同一个 `UiGridRenderer` 和 WGSL 的分级网格参数；绘制与命中共用引脚几何。
画布支持选择、节点移动、类型化 Pin 拖连、Alt 点击断线和 Delete 删除。Inspector 使用真实
TextInput 编辑名称、位置和文本属性；布尔值和启用/屏幕输出/日志输出开关使用直接复选框，
颜色等有限集合继续使用选择控件；包括 PrintString 的完整配置与 FormatText 参数数。
文字按 Enter 或字段失焦时确认，Escape／切换文档取消未提交草稿；连续手势结束才确认。
创建、移动、连线、断线、属性和删除经同一
ProjectSession 的准备/确认入口，一次操作对应一次全局历史，不另建本地 Undo 栈或存储目录。
保存校验完整作者格式、身份、类型与预算；允许尚未完成连线的图，编译／运行再报告缺失的
执行路径或必需输入。默认 Reference 项目中独立 Blueprint 的常量、节点参数与属性写入范围、
撤销重做及保存冷重开验收见[节点属性第四版](../../docs/development/blueprint-node-properties-v4.md)。
默认会话在作者交互结束且修改空闲 5 秒后自动保存，并保留撤销历史；因此未点击保存时也可能
从 Dirty 变为 Clean。后台保存只发布已接受的作者修改，不确认仍在输入中的属性 Draft。

TitleBar 提供执行／终止、保存／撤销／重做、缩小／倍率／放大／适应视图／蓝图全屏。触控板像素滚动和双指滑动平移画布，
捏合、按住 Cmd 双指上下滑动、鼠标滚轮均以指针为锚点缩放。触控板滑动按连续像素增量调整倍率，输入经过同一语义映射并抑制重复 Wheel。
Web 浏览器中的双指捏合由画布宿主识别为 `TouchpadPinch`，不会误入像素滚动平移。
画布聚焦时 Space 执行、0 适应视图，文本输入和模态框保留自己的输入范围。
大图节点移动使用短生命周期的静态网格缓存；缓存范围、失效条件和验收见[Blueprint Canvas Node-Move Performance](../../docs/development/blueprint-canvas-performance.md)。
画布平移的 200 节点根因分析与实现见[Blueprint 平移性能优化](../../docs/development/blueprint-pan-performance.md)，实测分布、基线与验收限制见[测试报告](../../docs/development/blueprint-pan-performance-report.md)。
节点数据输入浮层、类型校验及悬停/主选择反馈见[Blueprint 节点编辑体验](../../docs/development/blueprint-node-editing-ux.md)。
执行只编译当前授权快照；Delay 非阻塞推进，
PrintString 沿用屏幕消息、日志、颜色、持续时间和 key 更新语义。图修改、目标关闭或切换会取消旧
执行并清理消息，运行状态不会写回作者文档。所有上层组合都在 Cell Editor 内，模型与语义复用 `blueprint_editor`/`blueprint`，修改与恢复复用 ProjectSession。

## 左右面板离屏缓存

工作台的层级树和 Inspector 容器声明了 `render-surface="cached"`，宿主同时支持整层 UI 保留合成（`RetainedUiLayer`）。在系统设置打开「UI 离屏渲染」后，桌面与 Web 版本均会立即生效并保存到本地偏好。桌面性能诊断仍可在单次启动设 `CELL_UI_SURFACE_CACHE=1/0` 或 `CELL_UI_RETAINED_LAYER=1/0` 覆盖偏好。诊断与真实窗口的拖动配方见[二次函数课件基线](../../docs/development/ui-surface-splitter-baseline.md)。

## UI 作者与视口工具

原生实际制作记录及待开发的编辑能力／AI交互缺口见[Login 制作与 AI 操作报告](../../docs/development/login-authoring-gaps-2026-09-28.md)。
范围、源码映射、阶段与退出门禁见[编辑能力与 AI 接入补全实施计划](../../docs/development/editor-authoring-ai-access-implementation-plan-2026-09-28.md)。

UI 资源打开后使用同一 ProjectSession 的不可变作者快照，在现有 Workbench 中显示层级、
画布和属性区。Design 模式支持选择、多选、移动、尺寸调整与取消，Preview 模式交给真实 EUI
控件处理输入；画布平移缩放不修改文档，默认全屏跟随 Host 客户区，固定尺寸预设用于检查确定视口。
Inspector 编辑内容、尺寸、边距、限制和父级布局字段；锚点预设可保持矩形或重置偏移，
px/% 转换用当前几何租约验证，Auto 明确重置。缺少基准、过期几何或 Grow 冲突时拒绝转换。

UI 作者文档直接挂载 `UiAuthorCanvas` 并铺满编辑区，主工具全部由 TitleBar 呈现。设计态画布绘制深色背景网格，
并在顶部与左侧显示随平移、缩放同步的标尺刻度。当前新建 UI 文档的作者根节点为
`OverlayPanel`；其子项使用 `Overlay Slot` 的四边边距（对应 UMG Padding）以及水平/垂直对齐。

层级提供单选节点的复制、上移和下移操作；Grid/UniformGrid 的副本选择空单元，Dock 的
副本选择空区域，区域已满时拒绝整个操作。副本使用简短且唯一的名称，保留独立身份。
Inspector 的“父容器”按唯一名称定位目标，并明确重置父边布局；自己、后代、重名或
不支持内容的目标被拒绝。以上操作仍进入同一项目历史，支持撤销、重做和保存重开。

层级与属性区提供稳定无障碍条目和键盘导航。字段激活进入同一个真实 TextInput，
只读、忙碌和过期字段请求不能写入。设计拖动在同一手势内原位更新预览 Slot，保持
控件树与运行时 ID；释放后才发布文档事务。Grid 行列或 Dock 区域结构变化仍重建预览。

拖动只有释放时提交，批量修改/删除一次 Undo；只读与忙碌禁用写入。切换项目、资源或版本
会取消已失效的操作，保存与重开沿用同一校验。UI 文档只接受完整当前格式。
运行时预览、图像资源和几何缓存只在应用宿主中存在，不写入作者文档。

Scene 使用独立 `ViewportTools` 普通子树，工具拖动不发送相机操作；当前提供适应场景和重置位置。
工具偏好通过项目用户状态队列保存，只有提交/重置写入，预览移动不写入 Scene 历史。
恢复、缩窗和取消保留期望偏移；过期项目动作不会把偏好写到新项目。

Scene 默认显示 GPU 程序化天空与自适应 XZ 地面网格，视口仍铺满父容器。环境是临时观察设置，
不创建作者实体、不写入 Scene。左侧变换和右侧视图工具采用 AnchorPanel 固定工具区；
尚未接入的按钮明确禁用并提供说明。右上六轴导航切换标准正交视图，再次点击当前方向反向；
正交/透视切换保留观察中心和焦点平面尺度，自由旋转返回透视。每个 Scene 分屏独立保存相机暂态，
网格随标准视图选择 XZ/XY/YZ 参考平面；这些观察操作不产生作者历史。分阶段能力与实际验证见
[Scene 视口实施记录](../../docs/development/scene-viewport-implementation.md)。

Inspector 使用真实 TextInput；Preview 的剪贴板请求和完成按原会话转交窗口宿主，
失焦或重建后的旧请求不会改写新目标。光标与 IME 位置按画布变换转交，用户文档命令不解释为
宿主项目命令。Grid/Dock/Wrap 的作者持久 Slot 类型仍未开放。运行布局的完整 API 与限制见 [EUI Slot](../../eui/docs/slot-layout.md)。

## 应用图标

应用使用 [`cell_icons`](../../icons/README.md) 中的 Cell 品牌资源；桌面启动将内嵌 PNG
解码为 RGBA，交给 winit 设置 Windows/Linux 窗口图标。macOS 的 Dock/Finder 图标由
`.app` bundle 提供，Web 使用页面 favicon。

## Arena 能力提升规则

- Arena 可以保留各自独立的 XML/CSS 和快速试错界面；
- 可复用领域能力先进入 `blueprint_editor`、`ui_editor`、`scene_editor` 或 `cell_project`；
- 可复用 UI 能力先进入 `eui_components`，但不提升编辑器专属页面布局；
- `cell_editor` 只组合正式 crate，不依赖 `arena/*`；
- 能力至少通过领域事务/Undo 回归、Desktop 实际交互和 wasm32 编译后，才进入统一编辑器。

M8 增加 stale lease 恢复、checkpoint、Desktop 外部变化检测、Web generation channel，以及
会话层和 ProjectExplorer v1 的项目资源多选/批量 Move/Copy/Import 语义。v2 Browser 已有多选与
程序化资源 Action 辅助方法，现已接通内部目录移动与应用授权目标的指针拖放；操作系统文件拖入
尚未提供，Scene GLB 使用专用文件选择入口。dirty 会话遇到外部变化时进入
Conflict，不静默覆盖。

## 应用菜单

- macOS 使用系统全局菜单栏；
- Windows、Linux 和 Web 在 `TitleBar/LeadingSlot` 使用一个水平 `Menu`，其“文件 / 编辑 / 视图 /
  帮助”子菜单通过 EUI Popup Overlay 展开；
- macOS 只移除 Leading 菜单；TitleBar 的中央区域、Trailing Slot 和三个内建布局按钮保持一致；
- `BottomBar` 提供 Left/Center/Right Slot，当前未覆盖的区域继续显示 Workbench 默认状态文本；
- `CellEditorCommandRegistry` 是命令定义和执行的权威入口；菜单只提交 command ID；
- 两种菜单表现以及后续快捷键共享同一组命令，不直接包含项目业务逻辑。

“视图”菜单提供场景层级、UI 层级和蓝图层级，显示对应的主侧栏结构视图；
这些视图命令沿用 ActivityBar 和现有 Workbench，不创建新的窗口或项目会话。

“创建项目 / 打开项目”命令接受平台项目选择；Desktop 菜单通过原生 Save/Folder Dialog 补全路径，
再创建或打开真实 `.cell` 工作区。Web 使用 EUI 项目对话框和 IndexedDB 逻辑 `ProjectId`，通过
`WebProjectSessionRegistry` 创建、列举和重新打开项目，不把浏览器下载路径伪装成本地目录。
Web 的 IndexedDB 操作通过异步任务队列返回 UI，并在等待期间保持宿主帧更新；可写 Session 使用
Web Locks API 持有 `ProjectId` 级跨 Tab 写租约，并用 BroadcastChannel generation 拒绝陈旧写入。
项目元数据、事务和恢复状态以 IndexedDB 为权威；`Content/**` 由存储 Provider 镜像到 OPFS，
stamp 不一致时自动回退 IndexedDB，不向编辑器业务暴露后端差异。
“保存项目”创建持久
Checkpoint；“创建蓝图 / UI / 场景”
在 Browser CurrentLocation 创建对应类型资源；撤销/恢复进入项目级 History；剪切/复制/粘贴操作
当前 Browser 选择的项目资源。帮助菜单提供 Cell 文档位置和 Cell Editor 版本说明。

## Web Splash

Web Bootstrap 使用“万象星海 v7”作为启动背景，在 WASM 下载/启动、图形后端初始化和首个
Workspace Frame 准备期间显示真实阶段。Splash 属于 `index.html` 的 DOM Bootstrap 层，不进入
EUI Widget Tree 或 OverlayManager；首个可见 EUI Frame 提交后淡出并从 DOM 删除。

慢速网络下显示 `WASM / GRAPHICS / WORKSPACE` 阶段和不定长进度，不伪造百分比。启动失败时
保留背景并显示可复制诊断；`prefers-reduced-motion` 下停用进度位移动效。

常用快捷键遵循 Desktop 编辑器习惯：创建项目 `Cmd/Ctrl+Shift+N`、打开 `Cmd/Ctrl+O`、保存
`Cmd/Ctrl+S`、撤销 `Cmd/Ctrl+Z`、恢复 `Cmd+Shift+Z` 或 `Ctrl+Y`，以及剪切/复制/粘贴的
`Cmd/Ctrl+X/C/V`。Blueprint、UI、Scene 使用 `Cmd/Ctrl+Alt+B/U/S`。命令没有有效上下文时菜单项
显示为禁用；History 为空时撤销/恢复默认置灰，并在事务后实时刷新。

三类作者编辑器的 Delete/Backspace、Copy/Cut/Paste、Duplicate、Select All、Rename、
多选集合和片段身份/事务边界见[基础编辑审计](../../docs/development/editor-basic-editing-audit.md)
与[实施方案](../../docs/development/editor-basic-editing-plan.md)。

Project Browser 的 Source Tree 和 Asset View 共用项目投影。单击 Blueprint/UI/Scene 即由
EditorRegistry 打开对应文档，双击或 Enter 也复用同一入口；图片单击打开临时图片页签，其他通用资源
单击更新资源 Inspector。`cell_editor` 已
接通 Browser 内重命名输入、F2/菜单聚焦、取消与成功收起、一次触发的删除和实际右键菜单；Duplicate
以及程序化 Drop/Import Action 也可路由到 Controller。Tiles/List 与资源树的内部指针拖放、全局
DragPreview 和 Prefab 拖入 Scene 沿用现有入口；外部操作系统文件拖入尚未接通，图片使用“导入图片”
文件选择器。所有作品修改仍转换为 ProjectSession 命令。
Browser 滚动只更新有界的可见资源兴趣，不重新投影 Inspector、文档或整个 Workbench。
已授权的资源元数据用于匹配兴趣，复用像素前通过窄授权查询校验当前项目版本与读取权限；
不支持窄查询的 Provider 沿用完整查询路径，Busy／拒绝会退休旧像素并保留恢复需求。
只有像素 Arc／尺寸／保留集合真实变化才触发 Browser Paint。持续滚动期间延后磁盘缩略图
探测和生成，停止交互后恢复；已有内存像素即时复用。组件绘制只处理严格可见区域，
额外一行兴趣仅供预取。
Scene/Prefab 与 UI 的 Layout/Logic 组合层只汇总活动子树的失效，隐藏逻辑层保留身份和未绘制
更新，重新显示时再绘制；后台状态文字和 GPU 缩略图回执不会因此请求整窗布局。

`ProjectBrowser` 组件已有多 source、Library/Package origin 和只读 capabilities 模型；当前
`cell_editor` 仍只提供项目 source。未来 Library / Package 后端会把只读 source 挂载到同一个
Browser。将库资源拖入 Scene、UI 或 Blueprint 时只能提交目标项目的实例化、资源引用、依赖声明或
受控导入事务，不能修改库本身。Library 后端、包发布、版本解析和挂载协议目前尚未实现，
`cell_editor` 不把存储层已有的 Package 能力呈现为可用类库系统。

```bash
CELL_PROJECT_PATH=/tmp/ExplorerDemo.cell cargo run -p cell_editor
# 在已有写窗口之外启动一个只读窗口
CELL_PROJECT_PATH=/tmp/ExplorerDemo.cell CELL_PROJECT_ACCESS=read-only cargo run --locked -p cell_editor
python3 -B scripts/run_editor_native_tests.py --target-dir /Volumes/App/codex/cell-runtime/native-target --output /Volumes/App/codex/Cell-editor-regression/editor-native-01 --offline
cargo check -p cell_editor --target wasm32-unknown-unknown
cd app/cell_editor && trunk serve
```

VS Code 的“运行和调试”可选择 `Web: Serve Cell Editor` 启动同一 Trunk 开发服务，
访问 `http://127.0.0.1:8080`。服务持续监听源码变化；在启动终端按 `Ctrl+C` 停止。
该配置沿用 `Trunk.toml` 的 `web-dev` profile，并将 dist 和编译缓存放在
`/Volumes/App/codex/cell-editor-web/`。需要本机已安装 Trunk 和锁定工具链的 wasm32 target。
启动配置显式设置 `NO_COLOR=true`，避免继承某些终端的 `NO_COLOR=1` 导致 Trunk
在参数解析阶段报 `invalid value '1' for '--no-color'` 并退出。
监听配置不再额外忽略相对 `dist` 路径，避免使用外部 `--dist` 且本地 `dist` 不存在时
路径解析失败；构建输出由 Trunk 按实际 dist 路径排除。

上述 Native 库测试入口固定实际外部函数 helper 并使用全新独立运行目录。完整回归与
原 32 项问题的分阶段修复见 [R32 记录](../../docs/development/editor-regression-r32.md)；
编译/测试不能代替 GUI、Web 或声音验收。

Trunk 的 Web 开发默认使用继承 `dev` 的独立 `web-dev` profile，整体 `opt-level=2`，
`cell_blueprint_function_wasm` 与 `blueprint` 两包显式设为 3，保留 debug assertions
和 overflow checks，并继承既有 dev 包级配置。Native `dev` 配置不变，原调用预算与
Fresh 默认也不变。显式开发构建可用
`trunk build --locked --offline --cargo-profile web-dev`。Rust 入口的
`data-cargo-profile-release="release"` 在 release 模式中覆盖开发默认值，因此
`trunk build --release` 与 `TRUNK_BUILD_RELEASE=true trunk build` 均继续使用 release；
显式发布配方也可写为 `trunk build --release --cargo-profile release --locked`。
Trunk 的 release 专用 HTML 属性优先于配置和 CLI 的 profile 字段；release 模式按此入口
固定选择 release。自定义 profile 使用独立的 Web 产物目录，首次构建需准备依赖缓存，
后续版本沿该目录增量构建。

默认 feature `memory-first-authoring` 为生产 GUI 与无窗口 Command 共同启用真实
Blueprint/UI/Scene、Material、RenderRecipe 与 HDR 导入的内存接受、统一历史、独立保存发布与恢复。
`memory-authoring-test` 是现有集成调用方和 cfg 的兼容别名，不是运行时测试开关。
会话接受使用 `AcceptedInSession`，不得当作耐久发布的 `Applied`；保存与重开需单独验证。
Material/RenderRecipe 通过 `prepare_session_edit` / `apply_prepared_session_edit` 确认，
HDR 对正式准备计划使用 `accept_prepared_session_edit`；显式保存后才推进持久发布。
保存及 Undo/Redo 自动退休 Material/Recipe 的旧作者投影，由原授权读取通道刷新正文与来源。
未知会话结果保留原会话、命令和证明，不冒充 durable outcome ticket，不允许发布恢复重置或盲重试。
生产路径见[正式作者接入](production-authoring.md)，验证命令见
[内存优先施工记录](../../docs/development/editor-memory-first-implementation.md)。

Desktop 启动打开共用 `cell_project::DesktopProjectStartup`；`CELL_PROJECT_ACCESS` 仅接受
`writable`（缺省）或 `read-only`。非法值（包括空值）显示错误并阻止启动打开，不会静默变成可写。
该设置仅作用于启动时的 `CELL_PROJECT_PATH`，不改变之后的菜单打开或 Web 行为；写租约冲突不会
自动降级为只读。

Scene 平移、旋转、缩放与通用 Gizmo 由每文档 `SceneInteraction` 持有未发布草稿，轴/平面/环解算在 `scene_gizmo` 中进行。
工具选择按文档独立保存于会话内；切换工具取消未发布拖动。旋转连续累计角度，缩放保持原始符号，
通用工具按中心方块、轴端方块、平面、箭头、旋转环的顺序仲裁重叠命中。
一次指针手势冻结完整文档身份、Revision、对象、相机、布局与 DPR；拖动只覆盖渲染矩阵并显示
Inspector 草稿，松开经完整 TRS prepared 请求提交一次。Esc、失焦、选择/文档/版本、布局/DPR
变化和预览失败取消草稿。已命中 Gizmo 的旧相机动作被拦截；空白视口仍旋转/平移相机。
蓝图节点与 Scene Gizmo 松手后冻结最后显示位置，结束输入捕获，只提交一次项目命令。
命令忙碌与只读权限分别处理；提交及后续快照读取期间保留显示覆盖，安装新快照时再撤除，避免旧位置闪回。
明确的命令拒绝、失败或无变化结果会清理提交覆盖；普通状态警告不会误清理。切换对象或文档不携带旧覆盖，Undo 继续显示权威结果。
命令工具栏换行与变换工具条偏移使用同一帧的新尺寸，避免按钮在按下和松开之间移位。
几何和纹理沿用权威资源版本，不为草稿增加作者 Revision。渲染覆盖接口见
[静态场景预览](../../render/docs/static-scene-preview.md)。

### Sites 静态发布

保留正常 Trunk 开发流程；公开站点使用 `trunk build --release --locked --features scene-demo`
生成完整应用，再以 `python3 scripts/prepare_cell_editor_sites.py <dist绝对路径>`
`python3 scripts/build_cell_editor_site.py --site-id appgprj_6aa19c7f9e7c8191bbbe29417163d7dc`适配生成物。
该脚本对 wasm 做无损 gzip 传输，并让浏览器以 `DecompressionStream` 还原后初始化；下载带
SHA-384 完整性校验，文件均小于静态托管的单文件限制。脚本只处理可重新构建的 Trunk 输出，
不改变项目格式、渲染代码或权限。Site 自身的 Git 根与 `.openai/hosting.json` 位于独立发布目录，
避免把整个 Cell 源码树作为静态站点上传。发布验收与链接见
[Scene 视口实施记录](../../docs/development/scene-viewport-implementation.md)。

## Blueprint 连线融合

拖线预览的 Bezier 端点始终跟随鼠标，兼容候选不会提前替换线端。鼠标端圆与目标 Pin
使用距离驱动的 SDF smooth union：48 logical px 内开始反馈，接近时拉出融合颈部；
目标 Pin 的吸引反馈最多放大到 1.2 倍，重合时半径和 smooth-min 膨胀一并收敛至原始 Pin 大小。
在兼容感应范围内松开时提交一次现有连接 Command，同时保留独立的视觉收尾：220ms 融入目标，
60ms 完全重合停留，然后 80ms 淡出。收尾不拥有作者状态，也不重发 Command；新手势、
视图/文档失效会取消收尾，reduced-motion 跳过它。类型不符、范围外松开、取消均不提交。

完整 CellEditor Metal 离屏验收：

```bash
cargo test --locked -p cell_editor --lib capture_blueprint_fusion_drag_gpu -- --ignored --nocapture
```

输出拖动、释放、融入、重合和淡出后的画面到 `/tmp/cell-fusion-*.ppm`。

融合及收尾小球沿用拖线 Pin 的类型颜色。按住 Option（Alt）或 Control 会进入断线模式，
画布光标显示 `pin-disconnect` 图标；点击 Pin 断开它关联的全部连接，点击可见曲线只断开
该曲线（通过其唯一输入连接复用 `blueprint.pin_disconnect`），其他输出分支保持不变。
鼠标松开确认一次 Project Command，可撤销；退出修饰键、离开画布或进入遮挡区域恢复普通光标。

松开后的连线端点与融合小球共用同一个收尾位置。即使 Project 已发布连接快照，绘制层仍临时
覆盖这一条连接的端点；小球到达目标时才恢复最终线形，不重复绘制或重复提交。反向从输入 Pin
拖向输出 Pin 使用同样的过渡。

### Scene 物体边缘反馈

选中物体沿真实可见轮廓显示暖金色细边及柔和外发光；悬停物体显示较轻的浅蓝细边。
Prefab 高亮覆盖当前实例的投影子树，不点亮共享模型的其他实例。轮廓使用与当前场景相同的
几何和变换；旧 Gizmo 角框已移除。只读会话保留选中与悬停反馈，不依赖变换工具的写权限。
指针离开视口、进入浮动工具/菜单、失焦或开始拖动时清除悬停；选中状态保持独立。
渲染与预算合同见[静态场景预览](../../render/docs/static-scene-preview.md#悬停轮廓与选中外发光)。


## 课件特效

Project Browser 的 `.celleffect` 资源使用独立特效页：播放/停止、前后逐帧、时间定位、循环/倍速、
相机、地面/白底和路径辅助线。核心采用确定性的解析求值，暂停、倒退和重复编码不产生第二套粒子状态。
Scene 的机械、锚点与特效采样同一时间，并以完整 Renderer/Animator 实例身份隔离同一模型的多个实例。
特效资源可与 Prefab 一样拖入可编辑 Scene；一次 Project Command 创建实体、Transform 和完整特效绑定，
默认把文件声明的全部锚点绑定到新实体。运行 Scene 时，实例自动使用场景运行时钟播放。

每个打开的 Scene 文档保留自己的不可变资源快照与 GPU 预览。切换页签只改变活动文档，不卸载模型、
材质、贴图或特效资源；相同资源版本经共享 CPU/GPU 池复用。关闭 Scene 文档才释放该文档的强引用，
最后一个引用释放后资源才可被缓存回收。
Scene 页签同时保留资源加载计划；返回页签继续未完成的批次。显示预设仅改变绘制方式，首次启用
尚未加载的贴图通道时追加对应读取，降低质量保留已有资源。移动对象等作者修改重新授权新快照，
直接沿用版本及 descriptor 未变的模型/贴图；不会先发布空资源画面再逐批加载。

Scene 工具栏提供“导入特效”和“特效绑定”，Scene/Prefab 与 `.celleffect` 使用当前基线。
格式升级按钮、领域迁移入口与旧特效转换已移除。
导入界面接受引用当前项目资源的 `.celleffect`；来源 alias 必须通过正式候选图和明确映射处理，不能把 alias 当磁盘路径。
绑定弹窗位于应用 GlobalOverlays，表单是临时 Draft；确认才发一次检查基线的 Command，取消不改作者状态。
没有粒子节点编辑器，也不执行 Unity/UE/Blender 的原生特效图。

[验收生成器与说明](../../docs/development/courseware-effects-acceptance.md)提供新的 `.cell` 项目，
包含 Main、DualEngine、单项 Scene 和三种软件的真实烘焙图集。实现/性能/平台证据见
[施工记录](../../docs/development/courseware-effects-implementation.md)。

Web 启动排障、本地运行与发布命令见[Web 启动与 Sites 发布](../../docs/development/web-startup-and-sites.md)。

Web 文件菜单提供“导入项目…”：先显示“导入本机项目”对话框，点击“选择项目目录…”打开系统目录选择窗口。
选择完整的 `.cell` 文件夹（包含 `project.json`、`Content` 和隐藏的
`.cell` 目录），校验后保存到当前浏览器并自动打开，刷新后仍可从“打开项目”进入。先在桌面端保存
项目；导入保留项目及资源身份，同一身份已存在时拒绝覆盖。上限为 20000 个文件、合计 512 MiB、
单文件 256 MiB；桌面会话锁与心跳在读取前忽略。协议见[项目文件夹导入](../../project/docs/project-folder-import.md)。
各平台文件菜单均提供“导入 GLB…”，要求已打开可写项目；复用场景工具栏与目录右键的正式导入
流程，将模型、材质、贴图、动画和 Prefab 导入当前选中目录，不要求预先打开场景。
在 `cell-document-project` v2 工程中，场景编辑器与“运行项目”均从工程会话读取引用的
资源描述和二进制数据。复制完整的 `.cell` 目录即可在另一位置重开并播放已导入的动画。


参考图驱动的内燃机资源样板另提供 `cell_3d_acceptance effects-reference <output> <animated-glb>`，
使用连续流带、管外汇聚/扩散、分层云气与强化点火；原 `effects` 生成模式保留。
制作边界、运行证据与尚未通过的视觉项见[参考图样板记录](../../docs/development/engine-effects-reference-redesign.md)。


只读预览任务在项目/请求失效后传递协作取消到Scene、模型/动画、材质、图片和缩略图读取。
取消后仍保留任务槽直到消费回执，不把Cancelled缓存为资源损坏；已发出的Project Command不由此机制取消。
同步解码在预算内执行并于前后检查取消，尚不支持任意指令抢占。调度与渲染整合进度见
[施工记录](../../docs/development/render-pipeline-integration-progress.md)。

## 场景加载与属性提交

资源驻留批次只更新渲染输入与 BottomBar，不重绑 Inspector 或反复切换工具栏。
Inspector 提交保留未确认的显示值，并复用 Gizmo 的临时视觉覆盖；ProjectSession 仍是
唯一作者权威。写入期间输入保持焦点但暂时只读，最终快照到达后交接，失败明确回退。
变换未改变时不启动事务。详情与回归入口见
[场景加载与属性稳定性](docs/scene-inspector-stability.md)。

蓝图属性提交的即时反馈、后台快照交接和 Desktop 外改检测缓存见
[属性提交响应](docs/blueprint-property-latency.md)。

Blueprint 连接线的吸附动画、待确认线身与删除反馈边界见
[连线反馈与提交交接](docs/blueprint-wire-feedback.md)。

Blueprint 缓存/动态绘制的颜色契约与跨格式像素回归见
[蓝图颜色合成](docs/blueprint-color-composition.md)。

本轮作者编辑、Native / Web 及实际 MCP 验收见[编辑能力与 AI 接入验收](../../docs/development/editor-authoring-ai-access-acceptance-2026-09-28.md)。
运行中应用的默认只读端点、写委派、CLI / stdio MCP、预览操作及客户端配置见[自动化接口](docs/automation.md)。
独立 [cell_editor_cli](../cell_editor_cli/README.md) 已按批准的
[V2 计划](../../docs/development/cell-editor-cli-plan.md)完成 C1，实现连接 GUI 的只读查询与
原 operation 观察。C2 已完成同一 Session 的严格 context prepare/apply、保存和 Undo/Redo 接入，
最小共享出口、协议升级与实际结果见 [C2 记录](../../docs/development/cell-editor-cli-c2-evidence.md)。
完整历史见[CLI 实施记录](../../docs/development/cell-editor-cli-progress.md)。
C3 独立只读 Host 增加 author/saved 查询，经正式 Provider 和同一产品 Session 装配，不初始化
窗口/GPU；本轮验收状态见 [C3 记录](../../docs/development/cell-editor-cli-c3-evidence.md)。
独立可写会话仍属于 C4，继续共用 Command/ProjectSession 并复用
现有 Publish/Player；本项目不扩展为 GUI/运行器整体重构。历史设计和新源码差异分别见
[架构基线](../../docs/architecture/cell-editor-cli.md)与[重审记录](../../docs/development/cell-editor-cli-review-2026-10-19.md)。
Native 和 Web 共用工具层、现有入口走查与 WebMCP 的待审阅范围见
[共用工具与 WebMCP 实施方案](../../docs/development/native-web-tools-webmcp-plan-2026-10-12.md)；
方案不表示作品级 WebMCP 已接通。

## 字体显示准备故障

共享窗口Host拒绝无法完整准备的字体／图集候选，保留上一完整GPU帧并退休内容输入资格；
不会以部分mesh继续命中或发布新的AX／IME／剪贴板上下文。Editor继续通过原服务入口消费
项目任务、编辑接受和正式保存回执，原生菜单及关闭保护保持有效。

故障取消仅处理可证明尚未提交的局部作者Draft，复用Scene、UI、Blueprint、Material、Recipe、
资源与表单既有取消入口，不伪造窗口失焦或重放普通内容帧。已提交、Pending／Unknown及无法证明
提交状态的旧Behavior／Slot来源保留；ProjectSettings的dirty／writing／confirmation仍遵守原保护。
运行门按真实状态重新投影，不强制Ready，不新增写结果状态机或自动重试。
实现、针对性回归和实际验收边界见[性能实施记录](../../docs/development/cell-runtime-performance-progress.md)。

## UI 逻辑与独立应用运行

UI 作者文档的 Layout/Logic 独立于 Design/Preview。App 中 `UiEditorDocument` 组合
两份独立前端，Logic 使用所属 UI 的完整 Definition/Graph；属性事件入口使用正式
`behavior.event_handler_ensure` 一次事务，然后导航至返回的资源内图。布局/逻辑切换
取消未确认 Draft，已确认请求继续消费。普通画幅预览仍是原有布局交互；蓝图行为执行
通过“运行项目”的冻结 main 入口，支持 UI、Blueprint 与 Scene / Prefab 宿主。

“运行”菜单的项目 Start/Pause/Resume/Stop 由 App Control 管理。中央运行视图拥有独立
RunSession 与 RuntimeUiHost，作者页签切换或关闭不终止运行。停止项目/切换 Session
取消旧准备回执与运行对象，保留正在消费的作者写入。来源修改只标过期、不偷换版本；
同步资产授权查询在业务输入和 VM 前验证完整冻结闭包，Busy 暂时阻输入、明确拒绝终止运行。
该查询不 I/O/发布作者状态；磁盘/远端外部变更观察仍属于现有 provider。

运行 UI 保留自己的模型、Widget、输入/Focus/IME/Clipboard 租约与 main/left/right 单占区域。
UiCreate 准备、UiMount 成功才 Ready，挂载/关闭在 VM 安全点完成。基础模型 getter 不读 Widget；
程序回写不产生用户事件。共享 builder 在样式后包装真实 Visibility，静态停帧、真实模型变化
通过 paint_revision 与 invalidate bridge 重绘。默认值与覆盖不改变作者保存格式/历史。

当前 Native 内部 AX 代理、安全密码载荷宿主及退休后无 preedit 来源的 IME direct commit
兼容事项见[实施记录](../../docs/development/embedded-blueprint-implementation-progress-2026-09-29.md)。
运行区域明确声明这些限制，没有把外层 Group 观察冒充内部控件可操作能力。

## 共享蓝图库、资源组合与运行调试（M7）

当前 UI、Scene、Prefab 与 Blueprint 作者正文通过同一 Project Adapter 接入共享
`cell.blueprint_library`，代码来源与宿主 Slot、参数和局部绑定分开。来源提取、切换、声明、
类型与图局部变量、UI 资源组合均使用正式 Project Command；GUI、CLI 与 MCP 共用权限、
Revision、Diff、历史和保存路径；所有作者 envelope 都使用各自身份与当前基线 v1。

运行内核支持实例隔离、受控 Array / Struct / Enum、跨 Owner Task、公开 UI Slot 和
真实 VM 栈调试。暂停时的单步与异步安装使用完整任务租约和一次性许可，不临时全局恢复运行。
私有调试读取独立授权并隐藏文本、复合值和活对象；公开 run.observe 不返回私有变量。
回执 get / wait / ack 的读取故障保留原操作 ID，Unknown 不能据此重新提交写请求。

以下为 2026-09-29 M7 阶段的历史验收事实，不能作为新基线项目或本轮窗口验收证明。
该阶段完整 App 单测 593 通过、0 失败、22 忽略；Project 较早完整回归 287 通过、1 忽略。
后续窄修分别通过相关回归与 Native/wasm all-targets 检查。隔离 QA 使用公开 Command 导入
用户 GLB、迁移必要 Prefab、保存双 UI/双模型控制作品；源码未成为作者命令的构造依据。
目标节点输入租约保留完整身份及原 Owner 租约的严格兼容。Native 已实测 A/B 播放、
暂停、变速、定位、重置、四阶段文本和状态隔离；独立刷新运行超过 460 秒无诊断。
双模型经过公开尺度查询与场景平移，Native 视觉复核无重叠。保存、退出、重开后完整
身份和全部属性一致，重开后的 A 控制也通过；运行输入未改变作者历史。

公开调试已实测启动入口暂停、精确任务/调用选择、调用栈和变量脱敏、断点、步入、
异步步过、步出、继续、取消及旧租约拒绝；异步 UI 创建后左右 UI 均 Ready、诊断为空。
GUI 调试面板的 Run/Owner/Invocation 和控制已作 Native 视觉复核；较小 Dock 下的栈和
变量正文仍需用户手工查看。Web 完成 wasm 编译检查，未将浏览器实际运行视为通过。
隔离作品 `/tmp/cell-embedded-m0-qa.cell` 已保存为 ProjectRevision 595，当前原生包留有
双 UI 的普通 Run 供手工验收；真实用户 `wcr.cell` 未改写。
实际证据和仍未验收事项见[实施记录](../../docs/development/embedded-blueprint-implementation-progress-2026-09-29.md)。

## 本版蓝图走查修正

默认作者接入使用当前完整格式的事件输出与主事件画布，未配置行为的资源保持无行为。Inspector 提供创建/绑定/打开/解除事件，变量及 Scene 自有 Entity 引用和七项基础操作预设。默认节点属性隐藏位置、日志键与签名版本，通过“显示高级属性”查看。设置变换可选完整变换或只改位置/旋转/缩放，分量预设一次命令建立实体引用、运行读取、常量和设置节点，保留另两个运行分量。Shared 入口经正式来源读取，固定版本用独立只读画布展示。

Scene 的“预览资源”冻结当前 Scene 及依赖，沿用 ApplicationRun 执行所属行为及 UI；不改项目 main，拒绝预览中的全局 SceneLoad/SceneReplace。项目运行和场景行为预览使用标题栏下独占正文，准备、停止、失败保留正式任务租约并恢复编辑布局。Scene 显示设置支持独立浮动、隐藏、找回和个人偏好；这些操作不写作品历史。当前证据见[修正实施记录](../../docs/development/blueprint-correction-implementation-progress-2026-09-30.md)。

## UI 事件与宿主控件读取

当前作者 Adapter 直接使用完整 v1 的行为声明、主事件画布与事件输出。
UI 逻辑页保留 UI Hierarchy；拖入控件或使用
“添加到蓝图／获取值／获取文本”菜单，通过一次正式命令创建完整 Owner/Widget 引用。
引用节点右键提供相同读取入口，能力按实际控件和敏感值限制投影。旧 UI 宿主表单已在
三操作等价验证后移除；Scene/Prefab 的局部对象与操作表单继续使用原入口。
Inspector 事件以添加／跳转按钮呈现；参数事件直接输出 Value。`EventParameter` 是当前
类型化参数读取节点，按真实事件 Port 身份编译；不提供旧事件输出升级命令。

UI即时事件的消息在当前ApplicationRun tick之后分发，事件完成进入闲置时不会等待
下一次用户输入才显示。定向回归按实际needs_frame推进，校验数值Alert和作者不变。

## 当前蓝图变量

“视图 → 当前蓝图变量”或侧栏“当前蓝图变量”编辑实际资源的实例变量、图局部变量和函数参数。
草稿与确认、复杂默认值、兼容类型变更和引用保护见[变量作者契约](../../docs/architecture/blueprint-variable-authoring.md)。

## 控件引用与删除恢复

控件引用保存稳定 Binding 与所属 UI 的 Widget 身份，不按名称匹配或访问另一界面的私有控件。
删除或替换控件的同次 Command 清除对应目标映射，保留 Binding、蓝图节点、Pin、连线及 Handler；
未绑定作者状态仍可按当前格式保存，Undo 恢复原身份，运行需先恢复或重绑目标。
Handler 与 Shared 必需本地绑定的有效性由当前声明和宿主能力验证，不依赖历史程序版本。


## 共享输出控制台

“视图 → 输出控制台”切换进程内共享 LogView；隐藏仍采集，停止运行后保留历史。
结构化记录保存冻结宿主来源、原代码位置、Run/Owner/Asset 身份和单调序号，共享库输出
仍能定位实际 UI/Scene/Prefab 宿主。列表按可见行绘制，队列、记录、单条文本都有上限和
可观察计数。业务采集不读取 stdout，也不写入 Bridge 协议流。独占运行可显示所选控制台
辅助区域，其余作者树保持不可交互。阶段与实测数据见[复测记录](../../docs/development/ui-behavior-retest-implementation-2026-10-02.md)。


## UI 复测浮窗、单次事件与输出

当前 UI 的“测试界面”复用 EUI Window，挂在标题栏以下的有限遮罩上；不插入 Dock，
浮窗可在标题栏以下的完整区域移动、缩放，并覆盖输出页签。紧凑标题栏提供最大化／还原及关闭，
内容四周仅留 1px 外壳间距；最大化随工作区变化，还原恢复普通位置与尺寸，
运行实例和 Dock 保持不变。见[UI 测试浮窗](docs/ui-test-window.md)。重叠处由浮窗接收输入，
露出的作者工作区由遮罩阻断，输出面板是例外，其露出部分可只读操作；
顶部停止和 Layout/Logic 导航仍可达。窗口关闭与停止回收同一
ApplicationRun，运行模型不写回作者默认值。右键“触发此事件一次”使用真实临时 Host，
完成或达到 10 秒 / 100 万总步骤预算后清理，不打开测试窗口。Screen 消息由不抢焦点
的编辑器层保留至到期，零时长沿用常驻语义并限制最多 8 条。Esc 不停止会话。

“视图 → 输出控制台”切换共享结构化 LogView，隐藏时继续采集，停止后保留历史。
项目／场景独占运行视图允许指定的控制台辅助区域；其余作者子树仍不参与运行输入。
Screen 和 Log 分别按 PrintString 开关路由；来源使用冻结资源名与完整 Run/Owner 身份。
队列、记录和单条消息均有上界，业务采集不读取 stdout，也不写入 Bridge 协议流。

“视图 → 当前蓝图变量”或侧栏“当前变量”编辑实际资源的实例变量、图局部变量和函数参数。
草稿与确认、兼容类型变更和引用保护见[变量作者契约](../../docs/architecture/blueprint-variable-authoring.md)。
本轮 A–G 修改、实际验证和限制见[复测实施记录](../../docs/development/ui-behavior-retest-implementation-2026-10-02.md)。

## 音频第一、第二阶段

文件菜单的“导入声音”验证 WAV/MP3/OGG 后一次导入；声音资源可拖入 Scene，
创建带 clip 的 3D Source。Scene 创建菜单提供位置音效、环境声、背景音乐和解说预设。
Inspector 可选择声音及固定版本、编辑完整参数、添加 Listener 和指定主监听器；
数字拖动遵守 Draft/一次 Command，试听与项目运行互斥且不写作品历史。
选择、作者版本、项目或文档变化会退役试听。选中 3D Source 可查看内外半径；2D 无距离圈。

Run 使用授权冻结依赖，播放与实际 Owner 绑定；停止/替换/实例退役清理声音，
全局暂停保留游标。主 Listener 无效/禁用时只静音 3D；未指定时使用运行主相机或
已冻结后备视角。Web 音频需真实浏览器操作激活，锁定时不排队 one-shot，
自动播放只保留首次启动意图。Blueprint 提供十一项 `Audio*` typed Host operations，
`audio.ended` 参数为 serial/reason；serial 不是资源或运行授权句柄。
`AudioSeek` 输入 `time` 秒，定位持续声音或记住下次起点；`AudioGetPosition` 返回
`seconds`、`valid`、`playing`，只观察有效持续声音，单次声音不会冒充同步游标。
定位不恢复暂停，暂停后的观察仍可能保留最后输出位置，恢复后才更新；设备缓冲有实际延迟。
动画与音频的相位映射、周期及纠偏逻辑由项目蓝图配置，不写入引擎。

可选 `audio-demo` feature 的 `cell_audio_demo` 通过正式 Command 创建简单工程，
生成两段本地 WAV，展示 2D 背景音乐、3D 音效、Listener、就绪播放及结束事件。
内燃机时序/动画 marker 属于后续第三阶段，本轮未接入。

Demo 用法、实际验收与尚未验证项见[音频第一、第二阶段验收](docs/audio-stage12-acceptance.md)。

## Production authoring

- [Production session authoring](production-authoring.md): default features, provider activation, shared history, incremental boundaries, and frozen-prefix save leases.

Scene 读取区分同发布版本的新作者回执与旧 Head；同路径 Session 复用不得改变请求访问模式。
具体来源守卫、失败保留与验证范围见 [Scene 读取租约](docs/scene-read-leases.md)。

## 蓝图调用现场检查

运行调试页默认位于可移动的右侧栏，接入真实调用栈、分组变量、只读 Pin 监视、
有界执行轨迹与故障历史。当前格式新项目的成功输出、故障任务移除后检查与
作者状态不变已有 P4 阶段 Native 证据；后续 Web 实测与完整应用门禁见下述 P6 记录。
GUI 与 Agent 共享 Runtime 查询服务，源码定位使用当前 Run 的确切冻结定义。
身份、预算、默认脱敏和生命周期见
[蓝图调用现场与只读调试检查](../../docs/architecture/blueprint-debug-inspection.md)。
分阶段回归与 Native/Web 验收边界见
[调试实施记录](../../docs/development/blueprint-debugging-implementation-2026-10-11.md)。

## P5 跨实例调试（2026-10-12）

调试面板提供真实同步调用方、异步发起方和 Delay/Event/HostTask 等待来源，
共享现有授权服务和 Frames/History 查询。帧列表仍属于各自实际 Invocation；
跨 VM 来源单独展示，历史保存有界冻结来源，不制造帧或猜测共同执行预算。
Function 调用的 Into/Over/Out 保留返回现场与 Owner 同步段，实际作者实参依赖
仍是单步位置；目标初始化/FIFO 前驱不能在 StopWorld 中被擅自执行。
选择调用方后 Continue 恢复全部实际停放的 Core 暂停，不提前执行效果或时钟。

当前格式 Function、Task 与嵌套公开 Function 的正式导入、编译、执行及保存重开
回归通过，输出 `42`；相关自动化、运行集成、旧调试器与现场回归通过。
隔离 Native Function 已实际验收调用栈、参数、来源、Into/Over/Out 与缓存返回 `42`；
新版公开 Pin／Watch 显示 `argument/result`，读取缓存不增加轨迹。Task 已实际验收
独立异步来源、冻结 Delay、选择真实调用方后恢复、Host 创建节点断点、返回 `42`
及终态来源捕获。最终六个 P5 作者文件和两个完整项目 HEAD 与验收前完全一致。
P5 独立阶段交付；其后 P6 与浏览器交互验收见下节，不以 P5 的历史边界代替当前状态。
Native/wasm 全目标编译已通过，不代替浏览器交互、GPU 像素或 P6 完整应用门禁。
契约与当前证据见[跨实例调试](../../docs/architecture/blueprint-debug-calls.md)及
[阶段实施记录](../../docs/development/blueprint-debugging-implementation-2026-10-11.md)。

## P6 执行收敛与完整应用验收（2026-10-12）

项目运行、当前图试跑与 UI 测试统一使用正式 ApplicationRun。Core 的不可变准备目录
由 Runtime 按确切冻结程序共享，画布刷新不驱动 VM。调试列表按 task/scope/状态更新，
等数量替换和任务完成不再保留旧等待选择，历史终态保持只读；首次点击调试页即挂载控件。

声明表单以原请求的类型化接受/拒绝回执完成提交，不再猜测状态文字。接受后回显失败
只重读投影，不重放 Command；明确拒绝保留草稿并允许修改后重新确认。
蓝图 GPU 缓存仅在 atlas、mesh 与 viewport 完整准备后发布 ready，并通过真实提交完成回调恢复。

固定同一代码候选后，完整 App lib 974 通过、0 失败、25 默认忽略；workspace 与 wasm
全目标编译通过。Native/Web 的 Function、Task、嵌套、Shared、UI 按钮、Scene/Prefab、
旧等待自动清理、声明拒绝后恢复及保存冷重开通过。默认忽略项、环境 LFS 提示和
历史作者基线限制见[P6 验收记录](../../docs/development/blueprint-debugging-p6-acceptance-2026-10-12.md)，
运行与作者权威边界见[执行内核说明](../../docs/architecture/blueprint-execution-kernel.md)。

## 冻结行为绑定与统一运行

蓝图图试跑与正式运行统一由 `ApplicationRun` / `RunSession` 推进，前端只展示共享输出和消息，
没有独立的文档运行器或文档 toolbar 状态。TitleBar 是运行、停止和文档命令的呈现入口。
正式冻结输入中，每个行为程序必须具有同键的 `InstanceBindingPlan` 和匹配的精确代码来源；
缺失计划直接拒绝，不再回退到具体绑定登记。静态 UI/Scene/Prefab 没有行为程序时仍可准备、
绑定对象和公开 UI slots。构造公开属性只消费已登记的类型化签名；不猜测标量兼容类型。

M6C3b 显式外部 Host Task 进度接入原 Run 诊断授权、原 Runtime 观测许可与 completion FIFO。
Main 本版129项实际测试通过（合同21、平台19、App16、JS73，0 failed/ignored），
真正 Main Web r2 产品已构建；冻结 Native 产品经 Main 生产闭包等价及实际文件/签名复核后复用，
原实际首轮及正常 Quit 后新进程冷开均显示8390656、4096/4096 Accepted，作者Query、
history/cursor、Stop及空Save保持。真正Main r2已实际完成Web首轮与冷开：每轮8390656一次、4096/4096 Accepted、项目完成，
Stop/Save已做，冷开footer无更改。最新C4组合反馈与旧红仍单列，不扩写Web机器作者查询。协议见
[外部进度接入](docs/external-host-progress.md)，本轮来源、实际门、历史红与产品边界见
[本版证据](../../docs/evidence/blueprint-external-host-progress-c3b-2026-10-17/README.md)。

M6C3c 进一步将原公开Property Number接到独立外部Task profile，读取原公开变量、写入原
目标FIFO并等待typed ACK，包执行和读/写grant分别核验。源码、实际门与QA导出见
[公开Number外部Host](docs/external-public-number.md)。冻结候选Native/Web首轮和冷开已取得
各自原源实证。本轮Main已完成Node80、原HostQA真实guest接新Rust validator/生产JS链2项，
shared validator、bindgen及真正Web r2构建均通过。Native2870项完整输入经仅cfgtest模块
声明顺序正规化等价，保留原组件结果和1bba产物身份，不制造Main新App19。
真正Main r2现已实际完成首轮/冷开：同Run42.5/0与三按钮，每轮一次RootActivate；
第三新Run先撤write再首次Activate，确切写路径被拒，StopSave无更改。该负向不宣称guest已执行、
回滚/读取撤权/中途race或Web机器模型值。候选窗口和自动负向仍分源。见
[本版证据](../../docs/evidence/blueprint-external-public-number-c3c-2026-10-17/README.md)。

M6C3d 的[Scene Animator外部Task](docs/external-animator.md)沿原BindingId/Scene来源，由
Runtime owned身份许可在safe point重建短借用proof，读sample.seconds、严格seek并保持
原epoch与授权规则。Main现按最终同版80路径接入，Native2890与有效Wasm9059输入严格等价，
保留原30e产品及App19/Scene2/export/Console/Actor各自实际scope，不制造Main新App24。
本轮复用已修Host wrapper的固定Web产品及原JS87/Rust链2；其全局C4+fix身份保留，Native
C4代码不进入当时Main或Wasm。18135当时已切向该字节产品并核14HTTP资产，完成同ActorQA
first/cold及五值/StopSave实际收证：新Run79bd5a5cbd4b/0873d266f5dc，
同ActorQA两模型、各五Print、未授权拒绝与确切7cb授权、Stop/无更改Save。每轮仅一runtime帧，
不称时序运动或新Main构建。原Native诊断r03与普通cold均complete/
监督exit0、原作者/StopSave精确；旧02c68窗口与r02呈现异常保持原来源，未定因，不据后继
成功宣称修复。准确身份、组件scope和覆盖限制见
[本版证据](../../docs/evidence/blueprint-external-animator-c3d-2026-10-17/README.md)。

M6C4已最小接入可信Native helper资源策略：Job前降低并回读CORE/CPU/FD，macOS非root另限NPROC；原deadline、授权、FIFO和reap信用不变。原88产品经Native2891源码等价保留身份，原组件/controls及两轮Native实际首冷/StopSave/正常exit0分别继承；GUI父RLIMIT与失败71未实测，不称完整OS沙箱。Web按9059有效输入继承C3d同14产品及其新字节Actorfirst/cold，无变化不新Trunk。本阶段已独立提交`c3f5876d`；D/E后继结果分别按各阶段记录，不由C4结果推导。见[资源策略](../../blueprint_function_wasm/docs/native-process-resource-policy.md)和[C4证据](../../docs/evidence/blueprint-native-resource-policy-c4-2026-10-17/README.md)。


M6D3 [同步Number Function](docs/sync-number-functions.md)可用数据口计算Number结果，沿用包导入、
Inspector、Undo/Redo、保存和本次执行授权。r3受影响17项及Native/Web实际7/9/冷开、作者操作、
撤权流程已完成；同advance首次真实工作才开始2ms、不续期，空队列不计时、8192不变。
实际仍有一次saved0截止拒绝，唯一新Run输出1不抹掉原红，也不保证每次Run及时成功。
来源与限制见[本阶段证据](../../docs/evidence/blueprint-sync-number-d3-2026-10-17/README.md)。

M6D4 新增独立 `cell.sync-number-errors.v1` 与显式同步错误捕获；普通传播仍为纯数据，
只有用户选择 Capture Business 才出现同步成功/失败流。trap/预算/权限/取消不可捕获，
规则与本阶段验收状态见[同步业务错误](docs/sync-number-business-errors.md)。


M6D5 [同步Function调试](docs/sync-debug-budget.md)沿用现有暂停/步入/继续/停止，
同driver epoch共享原预算和完整调用身份，不因同帧两次normal推进或每Function续费。
旧Native r03完整Debug/13项与新r06普通7/父2项分别留源；Webr10规范高层4步单7/手动Stop、
独立Continue Run7、Save冷开普通7已取得实际证据。原Deadline与unknown3不改绿、不猜因果；
Web无机器clock/完整作者查询，原空白Runtime图不称可见7。见[本阶段证据](../../docs/evidence/blueprint-sync-debug-budget-d5-2026-10-17/README.md)。


M6E4 [App同步实例复用](docs/sync-instance-reuse.md)默认Fresh，显式qualified-one-slot按完整身份保留单槽。
Native r06两模式/保存冷开与Web r11v1首两模式七0、Save冷开/重授/撤权均已实际完成，内部1+5只引组件1。
共享Console修复保独立Output选择及Activity初始化，v2双端无作者页Output真实选择/Copy及唯一mount0已验，不改挂旧后端结果。
平台政策Native2ms/Web4ms跨builtin+sync共享advance，8192/poll256/epoch/onceanchor保持，无call续期或性能收益。
原Web2ms typed拒绝保历史；37为最初无Button导出，当前保存Button源61文件。见
[E4证据](../../docs/evidence/blueprint-app-instance-reuse-e4-2026-10-17/README.md)。

2026-10-18：上述已提交阶段已合并至 `15e7ad2c`。当前 E5a 修后产品各补最小 mount0/Stop、
项目 A→B 拒绝/精确授权、保存冷开/重授与 Output 选择/复制；原 A 按钮和 E4 撤权证据保留原来源。
18项相关回归按原来源分列，Native旧final的A/B与新ColdFix同B保存冷开、Webr02作用域和r03Copy均已通过；
两次Native初wait窗口错误保留，同原Open后继completed，无重发。见
[最终证据](../../docs/evidence/blueprint-merged-scope-e5a-2026-10-18/README.md)，E5a已独立提交`5693864b`。
E5b [App成本比较](docs/sync-instance-cost.md)的新Native/真实Chrome各十二行与严格pair已通过，
每模式warmup1+正式5；Fresh创建6、Qualified创建1/复用5。Native VM advance p95复用
0.276459ms高于Fresh0.191917ms，不能仅据backend中位数宣称稳定端到端或Release收益。
本次批准的M6五类受限方案实现与验证已完成，见[范围矩阵](../../docs/development/blueprint-function-library-m6-plan.md#2026-10-18-批准范围收口矩阵)与[E5b证据](../../docs/evidence/blueprint-app-instance-cost-e5b-2026-10-18/README.md)。
Fresh继续默认、Qualified保持显式，Native2ms/Web4ms共享advance政策不变；既有平台/作者证据限制保留。
