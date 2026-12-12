# 项目函数包与本次执行授权

第一次使用请先看[蓝图函数库快速上手](blueprint-function-library-quickstart.md)，从内置函数的连线与试跑开始。

函数节点共用 Blueprint 的作者 Command、参数 Draft、编译器和运行时 continuation。
内置 Function 在正式 Rust 目录中注册；外部 `.cellfn` 的 scalar/buffer/typed 函数作为 Task 运行，
提供 `exec` 和 `completed` 执行引脚。`cell.sync-number.v1` 则是单Number输入/结果的同步Function，
只有数据口，用法见[同步Number Function](sync-number-functions.md)。外部目录来自项目中保存的
精确包描述，节点不会按库名称或最新版本寻找替代代码。

## 导入与使用

1. 在“文件”菜单选择“导入函数包…”，选择 `.cellfn`。单包最多 16 MiB；静态校验失败
   不创建作品资源。正式文档项目通过一次资源导入命令将 `.cellfunclib` 描述和原包分块
   同时登记到作者目录和已保存目录，其他文档的未保存修改保持原状。只准备或取消不会写入资源。
   使用暂存导入的会话需要先保存，取得精确版本后才能授权执行。
2. 节点库包含内置及当前项目函数。创建节点会同时保存声明、精确 callable 和包来源；
   Inspector 的输入与独立属性继续使用临时 Draft，确认后才形成 Command。
3. 在“运行”菜单打开“函数包执行授权…”，核对包名、路径、版本、摘要和函数，选择
   “允许本次执行”。导入、浏览、创建节点和运行准备均不隐含此权限。授权只属于当前应用
   会话、项目和精确 digest，不写作者正文、Undo 或发行作品。
4. Task 将事件执行输出接到 `exec`、将 `completed` 接到后续流程，再连接结果数据口；
   同步Function只将结果数据口接到消费节点，由事件驱动该消费节点，不接Task执行线。
   运行准备从同一冻结依赖闭包读取包和 WASM，核对每个 blob、模块和入口，
   未授权、错误摘要或缺实现会明确拒绝。
5. 保存、关闭应用或页面后重新打开。来源、Pin、参数及连线由 Project 恢复；
   执行权限需要重新授予，旧会话的授权 proof 不能转移。

“撤销执行授权”使尚未接纳的工作或成功结果失效。暂停期间仍可收集 guest 的有界完成结果
到 Runtime FIFO，VM 和 active clock 保持暂停；恢复后消费并继续 VM 一次。已进入该 FIFO 的结果
已经完成接纳，后续撤销不改写其既有结果，后续调用需要新的有效授权。
停止 Run、关闭 Owner 或切换项目会退役原工作和 ticket，迟到结果不能恢复旧图。
Task 完成后由窗口所属的后台通知接续原运行；窗口暂时不绘制时也能接纳结果和执行
后续即时流程。通知不增加运行时钟，Delay、动画和场景采样仍按正常帧时间推进。
运行准备只安装并排队，后台通知不会提前启动新 Run 的蓝图。

## Task 编译与执行的完整来源

同一 `.cellfn` 可以按不同 Project Asset / 精确 Revision 导入，原归档摘要、模块摘要、入口和
CallableSpec 可以完全相同。编译器核验当前节点的实际 `LibraryImport.package_source` 后，
将原 Project/Asset/Revision 保留到只读运行期 `CompiledLibraryCall.package_source`；Builtin 为
`None`，external 为 `Some`。这不是新的作品字段、文件版本或授权凭据。

运行准备的 required set 同时包含原 package digest、module digest、entry key 和完整来源。
只读取该来源的冻结描述与分块，完整验证原归档；相同发布在不同 Asset/Revision 的调用不能
因相同摘要而被去重。Task resolver 再按完整来源、ExactCallableRef 和 CallableSpec 匹配，
只检查命中项的原执行租约；缺来源、外来来源、歧义重复或已撤权分别明确拒绝，不回退到
另一份同摘要资源。只读 `ValidatedModule` 缓存仍可按模块内容摘要共享，缓存不提供授权。

本轮源码审计确认旧链曾在标量 `CompiledLibraryCall::new` 丢失编译来源，旧 required set 和
resolver 只保留实现摘要/入口，Native launch 会继承第一项 Prepared entry 的来源。因此实际
可见的风险是错误 Asset/Revision 被选为执行来源。当前正式 `FunctionExecutionApprovals` 按
`(Project, package_digest)` 授权，同项目内相同包本来共享租约；本轮没有证明该正式路径存在
不同资源间的独立授权提升，也没有改变现有授权政策。内部不同租约回归只验证解析器防线。

回归入口包括 `program_compiler::library_error_tests::c3_same_digest_external_tasks_compile_their_exact_package_source`
及 `project_controller::blueprint_edit_tests::function_library_source_tests`。前者验证真实包描述经
正式 Compiler 后保留两份来源；后者使用正式 Project 导入和作者 Command，验证双来源准备、
反序目录选择、同模块缓存复用、来源缺失/交叉、歧义和指定租约撤销。手写运行 fixture 同步
携带原 Prepared entry 来源，并独立覆盖三项来源字段。测试源码已提交时不代表 Cargo、
helper 实跑或 Native/Web 窗口验收完成，执行结果由中心门禁单独记录。

## 显式捕获业务错误

具有声明业务错误的 compute Task 在 Inspector 中提供“业务错误”设置。
默认“传播错误”保持原行为；选择“捕获业务错误”时先保留本地 Draft，点击“确认模式”
才提交一次正式作者命令，点击“取消”不改变节点、端口、连线或历史。
按钮支持鼠标释放、键盘和辅助功能激活；鼠标按下不提交。Escape 取消未确认的模式草稿，
当前属性行立即恢复作者值；已经派发的命令仍消费原回执，不因取消而丢弃结果。

确认捕获模式后，原成功执行口和成功输出保持，并增加失败执行口及三个错误文本输出：
code、message、field。没有具体字段时 field 为空字符串。成功只进入成功分支并提供
成功结果，已声明业务错误只进入失败分支并提供错误文本。错误数据与外部函数的成功
输出合同分开，不改变原包或 callable 的精确身份。

把失败执行口连接到错误处理流程，再把错误文本连接到该流程的消费节点。成功数据
只能在成功分支使用，错误数据只能在失败分支使用；编译器检查传递数据依赖与全部
入口，不能在合流后直接读取任一分支专属结果。包含捕获调用且有返回值的函数/任务使用显式 Return，
不能把错误文本隐式当作成功返回值。

捕获仅接受实际合同中声明且经过 code/field 核验的业务错误。权限、trap、超时、取消、
预算、非法输出和协议错误仍走原失败路径，未声明的业务码不会被捕获。系统不自动
重试算法，也不承诺回滚已经发生的效果。切回默认模式前，先断开新增失败/错误端口
上的连线；命令会明确拒绝静默丢线。模式和新增稳定 Pin 身份沿原保存、复制和历史路径保留。

无窗口入口为 `blueprint.library_error_mode`，目标使用当前完整节点 SemanticRef，
参数 `blueprint.error_mode` 为 `propagate` 或 `capture_business`。GUI/Agent/CLI 共用
同一 Command，仍需当前 Revision 和作者权限。compute Task 的捕获沿上述成功／失败分支使用；
当前支持声明错误的同步 Number Function 也已接入显式捕获，会增加同步 `exec/then/failed`
执行口，仍不创建 Task 或等待异步完成，见[同步 Number 显式错误捕获](sync-number-business-errors.md)。

## 缺失来源与显式恢复

跨项目复制且没有明确资源映射时，外部节点保留声明、精确实现、参数、Pin 和布局，
仅将 Project 包来源清为未绑定占位。该占位可保存和编辑，运行拒绝。先导入正确包，
选中一个函数节点，再打开函数库窗口，使用对应包的“用此包恢复选中函数库”。
恢复要求完整 ExactCallableRef 相同，不能用同名的新实现替代旧实现。

“将选中函数库升级到此包”显式切换该节点所属 LibraryImport 的所有使用节点。
目标库 ID/namespace 以及全部已用 CallableSpec 必须一致；它可更换实现发布和来源，
但不改变默认值、类型、端口或效果。接口改变需要独立迁移计划，当前操作原子拒绝。
两种操作保留原作者基线，一次事务并支持 Undo/Redo；窗口打开后作者状态改变时旧请求拒绝。

已绑定资源被作品引用时删除会由 Project 拒绝。若原 Catalog、content descriptor 或 blob
真的缺失、损坏，应使用 Project 的完整资源恢复边界；来源重绑不能掩盖持久完整性损坏。
当前 GUI 目录展示现行项目包，历史 pin 的精确授权可通过下述无窗口入口请求。

## GUI 与 Native 无窗口入口

本机 Bridge 使用原运行窗口的 Session。调用者须有显式 `automation-write` 和对应 operation
授权；项目及会话身份从 Host 取得，不能自报 Principal 或注入 candidate。Native 文件路径读取
在获得原 source lease 后进行，逐级拒绝软链接与特殊文件，读取最多 16 MiB。

| CLI | 正式操作 | 输入 |
| --- | --- | --- |
| `function-package-prepare` | `resource.function_package.prepare` | `path, destination, resource_path, display_name, expected_revision` |
| `function-package-cancel` | `resource.function_package.cancel` | 原 `prepared` |
| `function-package-catalog` | `function_package.catalog` | `project, expected_revision` |
| `function-package-grant` | `function_package.execution.grant` | `project, session_generation, expected_revision, source, package_digest` |
| `function-package-revoke` | `function_package.execution.revoke` | 同上 |

Prepare 返回 operation，读取终态中的完整 review 和 opaque prepared 后再调用 `command.apply`。
Session 模式的 `AcceptedInSession` 和 durable 模式的 `Applied` 分别保留正式含义；Unknown
保留原 staging、预算和回执，不取消、重试或重新准备。完整协议及 stdin JSON 约定见
[本机自动化](automation.md)。Web 使用有界文件选择器，共用同一导入 helper；没有新增
传输大文件的远程协议。

执行权限请求先读取指定 Project/asset/revision 的授权描述，核对 kind、内容摘要、合同和
package digest，再交给 GUI/Host 安全点。Proof 不可反序列化，必须仍属于原 Session 指针、
generation 和作者游标；GUI 和 Automation 在同一个本地授权服务中应用。

## 所有权与预算

`FunctionPackageProjectAdapter` 属于 `blueprint_editor`，拥有不可变包描述和 sealed import
聚合校验；Project Core 只提供领域无关的 blob 流式校验接口。定义与作品中只有声明和
来源身份。平台执行器由 `cell_editor` 按 Native/Web 目标组合，纯定义和 Editor 静态校验
不链接 Wasmtime 执行后端。

函数包提供正式项目语义查询：严格验证描述后投影单个只读摘要节点，根身份包含真实
Project/Asset，沿用原 document revision。查询不读取归档、不执行 guest、不授予运行权限，
也不改变不可变写入规则；已物化的函数包仍须经过正式恢复核对。

当前应用目录最多 32 包、描述累计 16 MiB；冻结准备最多 4096 个外部 callable，
归档及模块各累计 64 MiB。每个 Run 的应用桥最多保留 8 个 Task，提交前各预留 1 MiB
逻辑完成空间；它涵盖请求、Wire、Scalar 映射及接纳复制，不能当作引擎或浏览器 RSS 上限。
Native 后端继续使用 M2 的编译、队列、fuel、截止和缓存限额。
Web runner 与 Worker 作为同源静态资源随应用分发；动态 import、静态准备共享同一次
10 秒准备期限，取消及迟到 import 不会重新启动 guest。运行截止和暂停相互独立。

开发构建对 Cranelift 编译器相关依赖开启优化，使真实 Rust guest 冷编译能在既定准备期限内
完成；该配置不放宽期限、profile 或 fuel。阶段验证、实际运行、视觉与发行能力分别以
[函数库进展](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/blueprint-function-library-progress.md)和对应证据为准。

## 数值边界

内置“Cell 数值边界”提供 6 种窄整数范围检查和“32 位浮点舍入”，使用独立库身份与
精确发行注册，不更改标准库已有函数的合同。整数越界拒绝，不 clamp 或回绕。
32 位浮点字段仍为数值 Pin，Inspector 使用最短 f32 文本，例如输入 0.3 后显示 0.3；
作者值与运行值仍保留规范 f32 舍入值（binary64 表示为 0.30000001192092896）。
普通 binary64 与 Vector 不使用 f32 显示舍入。
外部 `number32` Task 使用相同静态、Wire 与宿主验证。

## 有限字节流

显式 `cell.buffer.v1` 包支持 Bytes 输入和输出。Bytes 只经数据引脚传递，Inspector 显示
长度上限与“仅连线输入”，不提供正文默认值或可序列化的 Runtime 句柄。示例包包含
文本转字节、gzip、gunzip、字节转文本与 byte_info；中文文本经压缩和解压可连接到
Print String。算法位于实际 WASM 模块中，Native/Web 共用同一个封口模块与精确合同。

应用在原安全点取得真实挂起 ticket、Runtime permit 和完整信用后才启动任务。普通暂停
不会启动待执行任务；已开始的任务可以结算并进入原 FIFO，恢复后才推进 VM。有限结果
只冻结一次完整候选，FIFO 满时保留同一候选重试，不再次执行 guest。

输入 pin、guest memory、模块提交副本、输出 transport、终态控制和输出复制分别计费。
Native 取消后等待真实 Store/job 退出；Web 等待标准 Worker 终止及 owned buffers 明确 detach。
结果持有的正文与控制信用一直保留到完整 Runtime staging/seal 或失败处置结束，Task drop
仅请求取消。运行中撤销授权归因 Permission，无法容纳失败回执时终止原 Run，避免永久挂起。

Runtime 的每块 8 MiB、实体/staging 各 32 MiB、peak 64 MiB 仍生效；SDK 输入/输出各
16 MiB 不代表应用允许每一种组合都启动。应用按冻结输出声明预留容量，超出当前 Run
预算会在 guest 启动前拒绝。完整所有权契约见
[Runtime Bytes](../../../docs/architecture/runtime-bytes.md)，双端作者运行与重开见
[M3D 验收](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-function-library-m3d-2026-10-14/README.md)。


## 复合类型与来源

Record、List 和带标签 Enum 使用库声明的稳定成员身份；类型来源包含完整库发布及
WASM provenance。同形结构不能替代不同来源的类型，库类型也不会导航到伪 Blueprint
资源。运行准备冻结实际 LibrarySpec、类型表与精确包；接收方仍需核对自己的实际来源，
运行值自身不能授予类型来源资格。

默认值、独立参数和未连线输入覆盖共用 AuthorValue。Blueprint/函数库 AuthorValue 信封的
i64 使用十进制字符串 codec；UI 构造值沿 UI codec 保留精确 JSON 整数。f32 按声明归一；
Color 支持合同允许的 HDR 分量，Vector 保持实际维数与数值规则。
旧 scalar/buffer 包仍通过窄适配器调用，不能用任意 JSON 绕过类型、来源或预算检查。

## Typed Task 执行与预算

`cell.typed.v1` 沿正式package/catalog/完整WASM provenance与本次session执行grant接入，
导入不授执行。App先记录typed意图，在drain通过真实Runtime悬挂ticket取得一次输入
permit；完整actual LibrarySpec参与SDK Wire，不构造伪library或接入第二份类型表。
Native沿[专用helper](native-function-helper.md)复用唯一进程监督器，Web保持原Worker；
两端沿原FunctionTaskHost、原Runtime ticket/FIFO完成，
暂停drain仅做有界接纳，不能推进VM或延长guest deadline。

Core候选投影不授Source，Runtime从接收方实际binding/table/manifest接纳。Native Store
和Web Worker都在候选解析前退出，caller peak池覆盖先执行后解析的两个阶段。Native
caller费用为36MiB加4MiB有界Wire/IPC、原始模块和128KiB帧预算，Web另计owned envelope/模块拷贝；完整output与credit保持到最终
接纳或丢弃，cancel/close不能提前退正在后台执行的费用。默认64MiB Run不能保证同时
保留两个约36MiB typed调用，容量不足以结构化Budget拒绝，不隐式增大默认额度。

完整guest结果只stage一次，FIFO满保原permit而不重跑/大clone；撤销grant会丢弃staged
success，沿原ticket交Permission，不写成功变量。字段保留stable ID，numeric/f32/+0、
i64字符串、Color/Vector与Record/List/tag Enum遵守同一合同。

## 复合参数编辑与公开 UI 构造参数

选中函数节点后，Inspector 按同一合同展开 Record 字段、List 元素和 Enum 分支。
编辑期间只更新表单 Draft；确认后通过原 Project Command 一次提交，取消不改正文、
dirty 或历史。连线输入优先，保留的未连线覆盖仍按完整所属 Definition 和库来源校验。
撤销/重做、复制和保存重开沿原作者路径，不建立表单自己的持久状态。

UI 资源实例的公开构造参数使用实际组件来源及转发关系重建合同。公开操作合同不受
16 KiB 展示摘要截断影响，仍受 Project 查询总预算约束；超预算或不完整合同明确报错。
可编辑的复合字段沿同一 AuthorValue 归一和正式 Command 路径提交。

函数 Inspector 的 Native/Web 实际创作、运行和重开证据见
[M4D4 GUI](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-function-library-m4d4d-gui-2026-10-15/README.md)；
UI 构造参数的 Native 实际表单、取消、一次提交、Undo/Redo、完整保存冷重开和界面测试见
[M4D4F](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-function-library-m4d4f-constructor-gui-2026-10-15/README.md)。
公开构造合同的共享 Native/Chrome 回归见
[M4D4E](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-function-library-m4d4e-constructor-query-2026-10-15/README.md)。
这些证据分列共享测试与实际窗口覆盖，不宣称已做 Web 构造参数全部表单的窗口验收。

## 发布项目与资源交换

先设置项目入口并保存，再使用“文件 → 发布已保存项目（Native）…”生成 `.cellapp`，
由独立 Cell 运行器打开。“发布已保存项目（Web 目标）…”生成 Web 目标数据，实际网页运行器
嵌入属于 P6。发布沿最后保存基线核验精确依赖、函数实现与许可，不自动保存 Draft，
也不携带本次执行授权。新流程的实际验收见[共享运行实施记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-player-implementation-progress.md)。

需要在另一项目中继续编辑时，使用资源浏览器的“导出资源包”生成 `.cellpack`，通过 Project
导入后核对来源，并为新项目重新授权。`.cellpack` 与 `.cellapp` 的用途和内容不同。

既有 Web 编辑器的函数发行需要完整静态目录及同源 HTTP 服务，包含 Worker/runner 和所需响应头。
本地回环服务可用于离线分发；不能以 `file://` 打开，全面阻断回环网络也无法重载 Worker。
旧交换格式的精确核验、Native 隔离冷缓存和 Web 实际导入/编辑/重载/下载见
[M5C](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-function-library-m5c-gui-release-2026-10-15/README.md)，
该证据不代表新 Cell Web 播放器已经验收。
