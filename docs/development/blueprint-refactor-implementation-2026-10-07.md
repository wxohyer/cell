# Blueprint 分层与增量编辑重构施工记录

## 阶段提交记录

2026-10-08 起按“一阶段一次提交”交付，不把工作区的全部重构改动打包为一次提交。

第一阶段已提交为 `15043135`：Project Core 类型化增量作者正文、资源命令接受、冻结保存、
独立文档保存、UndoSave、恢复核验与密封导入。包含必要的 `db` 历史支持及正文类型的
调用方适配；不包含节点显示/运行语义迁移、成员面板、图标或整个 App 的验收声明。

验证在仅包含该阶段暂存内容的独立源码快照中完成，而非依赖其余未提交重构改动：

- `cell_project` 与 `db` Native all-targets：354 通过、0 失败、1 忽略。
- 冻结 Scene 调用方：9 通过、0 失败；先前错误过滤器得到的 0 tests 不计作行为证据。
- Blueprint/UI/Scene/App 库编译及 Core `memory-first-authoring` Wasm 检查通过。
- 文档检查、定向格式及暂存 Diff 检查通过；日志位于生成物目录的 `logs/stage1-*`。

密封导入已在安装作者状态前按长度、摘要、引用与总预算将暂存辅助块提升到资源 CAS。
恢复只允许导入/复制的新资产父目录；无关目录新增和既有目录删除均有拒绝回归。

第二阶段已提交为 `c3d52b13`：Core 提供无正文读取/codec/存储操作的完整发布状态证明，
App 关闭及正式项目切换按原 provider 实例退休，并在消费恢复回执后复核释放。
未发布、Unsupported 或未知来源继续保留；复用同一来源重开时保留游标、作者状态和调度。
独立源码快照与独立缓存验证：Core 327 通过、0 失败、1 忽略；恢复调度 16 项通过，
真实 Native 清洁关闭/重开和未发布原实例复用 2 项通过；启用内存作者能力的 App Wasm 检查通过。
共享缓存曾出现不同快照的旧/新 Definition API 错配；本阶段未修改正确源码迁就旧产物。

第三阶段已提交为 `0c34a076`：Blueprint Loaded 绑定原 provider、完整目标、发布版本和
作者 cursor，安装前核对当前来源与可取得的文档 metadata；同发布版本的旧正文不能
覆盖后续作者编辑。Busy/冲突/取消最多自动重读三次，权限拒绝不回退正文或盲重试。
读取失败保留最后有效画面和选择，并暂停作者输入租约，不按写入拒绝丢弃提交姿态。
切回缓存蓝图时复核文档版本，Core Undo 后即使发布版本未变也会重新读取。
独立阶段验证：蓝图侧 26 项通过（含 9 个新读取租约回归），实际 UI Host 18 项通过；
App 内存作者 Wasm 与 Published-only 库编译、文档 468 项、格式及暂存 Diff 检查通过。
这些 Host 回归不是本轮真实窗口视觉验收，也不代表尚未提交的大重构默认启用已经验收。

后续阶段仍未完成：显示/运行语义与格式迁移、自动内存作者接入和右侧成员面板等仍未提交。
右侧函数/变量页签的 4 个 pointer focused 回归已有通过证据，但仍需整合门禁与窗口验收。
最近一次完整 App 门禁为 716 通过、102 失败、25 忽略，并非上述阶段提交的
整体 App 验收结果。环境预检还发现 48 个 arena/导出 LFS 资源未实体化；所需字体已实体化，
本轮未修改这些无关资源。

状态：实施中，未完成。记录始于 2026-10-07，最新验证状态为 2026-10-08。
最近一次完整 App all-targets 有 102 项失败，整体测试门禁未通过；既往 Native build 通过，GUI 运行与
Native/Web 视觉尚未验收。用户已授权整体实施，最终统一验收。

## 第四阶段已提交：场景作者来源与访问模式

提交 `be2add10` 只包含 Scene 回执来源守卫、同路径 Session 访问模式一致性、对应回归
和模块文档，不包含默认内存作者启用、schema 2、Agent 协议或整个 GUI 的完成声明。

正式 Scene Author 回执在安装前核对完整当前作者游标；相同 Published revision 不再
导致新的作者回执被误当作旧 Head 丢弃。过期或未证明的回执保留最后有效画面，不改
作者历史。registry 双向拒绝访问模式不匹配，不返回可写句柄满足只读请求，也不丢弃
未发布的原来源；错误文案已改为中性访问模式冲突。

该提交基于 `0c34a076`，仅加入本阶段暂存内容的独立源码快照为
`/Volumes/App/codex/cell-blueprint-refactor/stage4-lease-source.llOOTT`：

- Core Native all-targets：331 通过、0 失败、1 忽略。
- 三项 Scene 来源回归：全部通过，涵盖同发布版本的新作者安装、旧游标拒绝和未证明回执拒绝。
- App `memory-authoring-test` Wasm 库检查通过。
- 文档检查 464 个 Markdown 文件通过，定向格式与暂存 Diff 检查通过。

日志位于生成物目录 `logs/stage4-lease-*`。这些是独立阶段的编译与自动化证据，
不是当前完整工作树的全 App 或真实 Native/Web 窗口验收。

## 第五阶段已提交：资源包密封准备与作者接受

提交 `01626d37` 分离 `prepare_resource_package_import` 与现有 Published wrapper。
准备返回原 `ImportRun` 和 opaque plan，不安装作者 Root、不发布 Head；内存调用方按
原作者游标接受同一计划，保持 reviewed command/目的身份、其他 dirty 正文和一次历史。
该接口只用于既有 sealed import，不提供普通 command 的 reviewed-author API。

本阶段仅包含 Core helper/re-export、两项 Session 回归和模块文档；App package 接入、
默认内存模式、格式迁移及 GUI 验收不在此提交。回归临时目录遵循标准 `TMPDIR`，本机
门禁明确设置到统一生成物目录，不将本机绝对路径作为跨平台测试前提。

仅含该阶段暂存内容的独立快照为
`/Volumes/App/codex/cell-blueprint-refactor/stage5-package-source.a272z5`：

- Core Native all-targets：333 通过、0 失败、1 忽略，含新增两项 Session 资源包回归。
- Core `memory-first-authoring` Wasm 库检查通过。
- 文档检查 464 个 Markdown 文件、定向格式和暂存 Diff 检查通过。

日志位于生成物目录 `logs/stage5-package-*`。未知 transport 结果的故障注入、实际
文件选择/保存、App 默认模式与浏览器验收仍未完成；不把这些 Core 结果冒充 GUI 完成。

## 第六阶段已提交：Scene scalar 完整作者回显

提交 `7c41e74f` 接入 `with_scalar_author_image`：投影核对 image 的项目、Scene、发布版本、
domain 与原来源，保留完整作者 cursor、DocRev、dirty 和精确正文摘要；资源 Arc 与旧
快照保持不可变。App 接受回显与重同步均使用正式 Core image，不从 UI 拼造作者证明。

本阶段还包括必要的 Scene/Core feature 接线及被新 feature 暴露的字节 fixture 适配。
原 Scene/Prefab 操作总数断言过期，已用完整既有操作 ID 集合和五项已存在的共享作者
操作校验替代，仅匹配本阶段基线；未把后续 function_extract/organize 夹入此提交。

独立快照为 `/Volumes/App/codex/cell-blueprint-refactor/stage6-image-source.6vPRsL`：

- Scene Native all-targets：185 通过、0 失败。
- App scalar 编辑/保存、模型块保留与旧 cursor 重同步：3 项通过。
- App memory-authoring-test Wasm 库检查、文档、定向格式与暂存 Diff 检查通过。

仍明确保留完整 Scene decode 和累计 loader stats，不声称零全文 codec，也不将历史
非零传输值解释为本次新增 IO。实际端口请求探针已接入后续 App 回归并定向通过：
先经正式端口读取一个合法模型块验证身份、摘要和计数增长，再验证真实 scalar 命令
期间全部 blob/payload 请求与成功传输计数增量为零；累计 stats、资源 Arc 保持不变，
Published 不变，DocRev、完整作者 seq 与历史精确增加一次。
日志为 `logs/scene-scalar-real-read-probe-focused.log`；该测试支持补丁尚未纳入阶段提交。
日志为 `logs/stage6-image-*`，不替代完整工作树的 App/真实窗口/浏览器验收。

## 第七阶段已提交：普通作者命令 opaque 审阅与接受

提交 `d77b2278` 提供独立的 `ProjectPreparedSessionEdit` 及正式 Port prepare/apply。
计划不可 Clone/序列化，绑定原 Project、完整 EditSession cursor、Published revision、
Principal、Head、adapter/policy 配置和 ID 预留 epoch。准备不安装 Root、不改作者游标、
历史或 Head；apply 消费原计划，不重跑 reducer/factory、不重新分配 reviewed 身份。

普通计划不经过 sealed-import 或 durable apply；Save/History/Checkpoint 保留各自正式
能力。显式审阅允许有预算的冷物化，不改变 GUI 原有 warm typed accept 热路径。
完整正文限每项 64 MiB、working set 512 MiB，超预算的 prepare/apply 不编码、不 staging、
不安装 Root；来源描述符的既有预算继续复用。

独立快照为 `/Volumes/App/codex/cell-blueprint-refactor/stage7-review-source.ZVxIht`：

- Core Native all-targets：340 通过、0 失败、1 忽略。
- Core memory-first-authoring Wasm 库检查、464 Markdown 文档、定向格式与 Diff 检查通过。
- 覆盖原 sealed-import/save/history/recovery 调用方、review 身份一致、dirty 保留、
  旧 cursor/DocRev/Source/权限/配置/Save-ID 预留拒绝及恢复保存重开。

日志为 `logs/stage7-review-*`。App Engine 接线尚未完成，本提交不宣称 Agent GUI 全链路
或未知 transport 故障注入已验收。Controller 的真实 Accepted/Saved 消费 hook 已在
未提交工作树落盘，迟到原来源不更新替换 generation 的视图，仍待整合回归。

## 未提交重构的整合进展

大范围格式与接入改动尚未提交。以当前源码专用 `stage4-current-target` 验证 schema 2、显示/执行
分层及应用接入；不复用前三阶段独立源码快照的结果来声明当前源码通过。

| 当前源码验证范围 | 结果 | 日志（生成物目录下） |
| --- | --- | --- |
| Blueprint runtime / Definition Native | 97 通过、0 失败 | `logs/stage4-current-blueprint-native.log` |
| Blueprint frontend / icons Native | 274 通过、0 失败、1 忽略 | `logs/stage4-blueprint-frontend-icons-native-20261008.log` |
| UI / Scene / 3D Native all-targets | 525 通过、0 失败、3 忽略 | `logs/stage4-ui-scene-three-d-native-schema-fixed.log` |
| 完整 App all-targets | 716 通过、102 失败、25 忽略 | `logs/stage4-app-alltargets-20261008.log` |
| 蓝图 App helper 修复后六项 focused | 5 通过、1 失败（移动后切换选择的姿态保留） | `logs/stage4-blueprint-helper-visibility-focused-20261008.log` |
| workspace 依赖边界 | 通过 | `logs/stage4-dependency-boundaries-20261008.log` |

3D 的三个失败是旧 schema 测试字面量未同步；现已保留 schema 2 往返验证，并明确
拒绝 schema 1，重新运行三包门禁通过。未忽略用例或放宽旧格式拒绝合同。

App 等待辅助函数正在迁移到真实作者读取/投递完成，而非仅等待旧发布任务队列。
特效导入已添加原 Session 的 sealed-plan 接受路径：固定原作者 cursor，保留一次事务、
迟到回执及未知结果不自动清理/重试，不以隐式 SaveAll 清空未保存修改。该补丁尚待
App 回归通过，不能将源码接入声明为验收成功。

Wasm 下游仍出现旧/新 Definition API 错配，尚待定位与重新检查。格式边界注册表的
新边界审查、App 剩余失败收敛、当前原生窗口与保存重开验收仍未完成。完整 App 的
上述结果早于本轮导入和等待补丁。新增测试辅助函数的 Host 调用错误已修正，后续
focused 编译恢复通过，但没有重新运行完整 App 门禁，不能据定向结果声明整体通过。

Scene scalar 已新增 `with_scalar_author_image`，保留 Core 返回的完整作者 cursor；
专门回归 4 项与 App 模型块保留定向回归 1 项通过，改动留在后续接入阶段。
该路径仍完整解码 Scene，快照 stats 继承原 loader 生命周期；不把历史的 48 字节
统计当成新 payload IO，也不以清零统计声称零全文 codec。

特效绑定在 Scene 来源守卫修复后为 5 通过、2 失败、1 忽略；原统一的“正在更新”
失败已解除。剩余 Busy 与只读重开的 fixture/source 问题仍须收敛。
Agent 的普通作者命令尚缺正式 Core opaque review + apply 接口，不能将 sealed-import
接口套用于任意命令，或将 Accepted 伪装为 Applied。设置的 Accepted 与 Saved 也
不能混淆；在没有正确的独立发布能力前，仍保留失败与 Draft，不隐式保存其他 dirty。

## 范围与合同

2026-10-08 用户追加要求：蓝图程序文件后缀统一为 `.bp`，默认新建名称为
`New Blueprint.bp`。同步文件识别和测试/样例路径；内部 `cell.blueprint` domain、
Blueprint AssetKind、蓝图库后缀及作品 schema 不因后缀改名。用户工程不自动重命名，
历史验收证据保留当时原文；该后缀要求纳入最终验收。

逻辑节点不保存位置或尺寸。`GraphData.presentation` 通过稳定节点及 Pin 身份表达节点几何、注释、折叠组和线路由。
显示容器不创建运行作用域；抽取 Function/Task 是经过数据与控制流预检的正式作者事务。
GUI、Agent、CLI 共用 Project Command，连续交互先 Draft，确认一次事务。
Session 接受、恢复同步与正式发布分别报告，延续 [ADR-0030](../adr/0030-memory-first-editor-authoring.md)。

普通属性、节点移动、批量移动及声明标量使用 Session 托管的类型化状态、结构共享和可逆 Delta。
全文 codec、保存内容摘要与跨资源校验只在明确边界进行；不能用前端副本代替 Project 权威。

## 格式

Program、Library、UI、Scene、Prefab 使用 schema 2，代际仍为 `cell-baseline-1`。
正常 codec 拒绝旧作者信封。`blueprint_editor::presentation_migration::migrate_node_presentation`
仅返回迁移候选，不覆盖输入、原版本或历史。正式安装仍须走授权项目事务。
Prefab 及其内嵌 Scene 版本必须一致。

## 实现落点

| 工作 | 落点 |
| --- | --- |
| 分离显示数据与引用校验 | `blueprint_definition/src/presentation.rs`、`editor/blueprint/src/model.rs` |
| 可逆增量与延迟字节投影 | `project/src/working_document.rs`、`editor/blueprint/src/incremental_adapter.rs` |
| 会话接受与恢复历史 | `project/src/session_edit.rs`、`project/src/session_restore.rs` |
| 冻结前缀保存与后续编辑 | `project/src/session_save.rs`、Native/Web Session Port |
| Pure/Impure、Public/Private | Definition、Compiler、ProgramInvocation；Protected 等待继承合同 |
| 注释、排版、路由及折叠 | `editor/blueprint/src/organization.rs`、Blueprint frontend |
| 函数和任务抽取 | `editor/blueprint/src/extraction.rs` |
| 右侧成员面板 | `ui/blueprint_functions.rs`、`ui/blueprint_variables.rs` 与成员树/Inspector |
| 恢复候选确认 | `ui/session_recovery.rs`、`ui/recovery_integration.rs` |
| 统一图标 | [设计与映射](../../design/products/cell-blueprint-refactor/README.md)、正式 `cell_icons` 包 |

## 恢复分支接入状态

候选弹层通过 `RecoveryLayer` 接入正式 GlobalOverlays；只有实际候选或未知写结果需要
确认时显示 Modal。空发现、普通读取错误不阻断背景点击或焦点。恢复和核对均保留原
provider、ProjectId 和绑定 generation；迟到回执仍消费，不重放恢复，不删除原始日志。

`recovery_integration.rs` 已实现 `ReconcileRequested` 的有界只读任务状态机：完整分页授权
资源枚举、固定发布 revision/作者 cursor、物化作者图像、原 provider 注册 Adapter 的领域
及引用校验、前后状态复核，以及等待 controller 确认投影安装后才解除独立恢复门禁。
确定拒绝与发现错误分开处理；发现错误不触发作品投影重置。查询失败只结束本次查询，
允许再次明确请求核对，继续保留作者阻塞和原始数据。

未知恢复结果默认调用原 provider 的正式只读
`ProjectSessionQueryPort::reconcile_session_recovery(RecoveryReconciliationRequest)`，
严格绑定原 Project、发布 revision、恢复前及预期恢复 cursor、base Head、首序列、日志
分段和尾部元数据。Core 验证完整作者状态、Undo/Redo、恢复日志及真实前缀后返回实际
`RecoveryRestoreReport`；不会从历史计数或 UI proof 拼报告，也不以 cursor 未变证明写入被拒绝。
Native/Web 查询及 App 消费代码已接入；CellEditor 已持有独立核对任务宿主、初始化与
waker，恢复相关 guard 使用正式 `memory-first-authoring`，不依赖实验命名启用。

本轮定向证据：生产 feature 下 `cargo check --locked -p cell_editor --features
memory-first-authoring` 通过；实际 App 库内 `ui::recovery_integration::tests` 4 项通过、
`ui::session_recovery::tests` 24 项通过。日志分别为生成物目录下
`logs/recovery-reconciliation-check.log`、`logs/recovery-integration-focused-tests.log`、
`logs/recovery-reconciliation-integrated-tests.log`。这些证据覆盖定向身份、领域投影、
正式查询映射及失败不重放；不代表全 App、全部跨域恢复流程或原生视觉已验收。

此前实际原生 App 工具曾报告 macOS 锁屏。2026-10-08 主流程已确认 GUI 环境可用，
但尚未取得 GUI 运行验收结果；本分支 Native/Web 视觉仍未验收，不以既往组件测试、
源码接线或编译结果代替当前窗口证据。

## 2026-10-08 第四阶段前的收敛记录

以下 Core、App scope 与最终整合结果依据主流程已回传的验证状态记录；quiet timer 的
两个 Native focused 回归与 scoped fmt 已取得本任务的实际结果。App 最终 all-targets
未通过，定向通过与 Native build 成功不代表整体收敛。

两项已授权缺陷已解决：

- root UI quiet timer 在 `app/cell_editor/src/ui/recovery_integration.rs` 使用项目现有
  `web_time::Instant`：覆盖 `quiet_since`、`blocks()` 的 `now()`、`blocks_at()` 参数与
  focused 测试 import。保留 `std::time::Duration` 和原 quiet/idle 策略，不新增依赖。
  `held_draft_allows_recovery_but_release_waits_for_real_idle` 与
  `idle_frames_do_not_starve_due_publication` 两项 Native 回归均通过，scoped fmt 通过。
  最终日志为生成物目录下 `logs/quiet-timer-web-time-native-tests-final.log`，fmt 日志为
  `logs/quiet-timer-web-time-scoped-fmt.log`；timer 源码已冻结。
- 正式 DocSave 已修正为仅保存目标文档，保留其他文档已确认但未保存的作者修改
  （other dirty），不将无关文档的 dirty 状态一并清除；相关 App scope 回归已通过。

第四阶段前已确认的定向、Core 与 App 门禁结果：

| 验证范围 | 当前结果 |
| --- | --- |
| Core Native all-targets | 319 项通过、0 失败、1 忽略 |
| Core Wasm 检查 | 通过 |
| App scope 7 focused 回归 | 全部通过；此前 serde/接口编译阻断已解除 |
| App 最终 all-targets | 661 项通过、125 失败、25 忽略；整体测试门禁未通过 |
| recovery integration | 24 项通过；不抵消 App 最终 all-targets 的失败 |
| Native build | 通过；不代表 GUI 运行或视觉验收通过 |
| UI 投影 | 使用 `currentDocRev` 轻量 guard 复核当前文档 revision |
| typed History | 冷重开已验证；warm 路径无额外全文 encode |
| quiet timer Native focused / scoped fmt | 2 项回归通过；fmt 通过 |

App 最终 `all-targets` 的主流程日志为生成物目录下
`logs/final-app-alltargets-20261008.log`；Native build 通过的日志为
`logs/final-native-build-20261008.log`。该次门禁必须保留 125 项失败的历史事实，不将整体测试
门禁标为通过；失败明细以原始日志为准，本次文档更新不对失败原因作未经核实的归因。
本次 sidecar 不重复运行代码或测试门禁，也不修改代码。

GUI 环境已可用，但尚无 GUI 运行验收结果，实际 Native/Web 窗口交互与视觉仍为
**未验收**。后续失败收敛与实际运行、视觉证据仍待主流程补齐；Core Wasm 检查、
定向测试及 Native build 通过均不替代这些验收，整体任务继续保持**实施中、未完成**。

## 验证记录规则

构建、测试、运行与视觉证据分别记录。当前定向通过不代表整体收敛或正式生产启用。
生成物统一位于 `/Volumes/App/codex/cell-blueprint-refactor`，包括日志、构建缓存、临时目录及验收项目。
所有构建使用锁定工具链和 `--locked`，不升级第三方依赖。

已有定向证据包括函数语义、函数/任务抽取前后实际执行、正式 Command/Diff/Undo/Redo、
格式拒绝与显式迁移、恢复组件，以及图标注册和光栅测试。最终结果以整合后的验收记录为准。

性能必须报告实际样本和测量范围。仅 Session CPU 耗时不能冒充输入到可见结果；
少量样本不能估算 P99。零全文调用的边界探针与内部 codec 探针分别记录。

## 收敛门禁

- 保存不覆盖冻结前缀之后的编辑，保存和作者 Undo/Redo 顺序保持合同。
- 恢复后保留可撤销历史，未知恢复结果不盲目重试。
- 内存模式生产接入前完成跨域、生命周期、恢复与保存验证。
- 函数成员表单对未变读取集安全更新租约，保留无关字段的 Draft 和焦点。
- 普通编辑不全文编码、回读、计算内容哈希或比较完整作者快照。
- Native/Web 检查、实际窗口运行和视觉结果分别交付，不能以编译代替交互。

## 2026-10-08 已提交 Core 与原生成员复测检查点

本节补充后续实际证据，不覆盖上文各次失败的历史结果。整体重构仍在实施，模型迁移、
应用设置保存接入、完整 App 门禁、Web 运行与输入到可见帧性能均未完成验收。

### 已提交的独立边界

- `058d10f0`：密封历史与定向保存的作者计划。独立于模型迁移，Native Core
  all-targets 为 343 通过、0 失败、1 忽略；Wasm all-targets、fmt 与文档检查通过。
- `2db7267e`：定向保存项目设置并保留未发布恢复根。Settings scope 不用
  `asset=None` 表示，不隐式发布其它脏正文或目录变更。独立 Native Core all-targets
  为 351 通过、0 失败、1 忽略；Wasm all-targets 通过，无 writer 读取回归 2/2 通过。
  五个定向回归包含真实孤儿删除后的重开、Undo/Redo、恢复及原未知请求协调。
- 引用保护覆盖二进制 recovery log、冻结/未知保存任务及 pre-journal CAS 窗口。
  Session schema 1 的普通形态允许无 pointer；存在 pointer 时严格要求完整身份、摘要、
  长度和预算，拒绝未发布的两字段原型。没有旧二进制前向读取保证或隐式格式转换。

两阶段均未推送。完整日志位于统一生成物目录下的
`logs/core-reviewed-independent-native.log`、`logs/settings-retention-independent-native.log`
及对应 Wasm 日志；代码候选与提交范围分别核对，未借用模型迁移的组合门禁作为独立证明。

### 原生作者与运行证据

通过正式 GUI 创建隔离工程 `NativeAuthoring-20261008.cell` 与 `New Blueprint.bp`，
纯函数名称、Pure 标记和输入/输出经保存、退出进程、重新启动后恢复。主图两个节点的
折叠显示为区块，逻辑计数仍是 2 节点、0 连线；双击进入与返回上层已观察到。
未绑定函数返回输入被编译拒绝；实际拖线补齐后，主图进入独立运行区域，终止后恢复
作者工作台。上述结果不证明函数输出语义、折叠执行等价性或性能验收。

成员确认后残留 Draft 曾使列表不刷新、表单锁不退休；该缺陷已修复，尚未独立提交。
当前 Core 上六个 sidebar 回归通过，包含未保存立即可选、真实 Undo/Redo、partial Save、
拒绝及 unknown 保留。前端完整 Native 测试 232 通过、0 失败、1 忽略；最新 App Native
构建与默认 memory-first Wasm 编译通过。

修复后的独立 `Cell-Blueprint-MemberFix-20261008.app` 已实际复测：确认
`ImmediateVisible` 和 `ImmediateCounter=42` 后，Dirty 状态下成员立即出现，提交草稿清空，
Run 恢复，成员可直接选择；没有依赖手动保存、取消或重启来触发刷新。随后出现的
后台自动保存与即时列表更新分开记录，不将选择动作当成持久化原因。
生成物目录中的 `current-native-authoring-evidence.txt` 与 `memberfix-native-evidence.txt`
分别记录旧包观察、重开及修复后窗口证据；对话中的截图尚未导出为文件。

### 尚未关闭的门禁

- 模型分层与作者格式迁移仍在工作区；其完整候选 App 门禁有一个新增测试初始化错误，
  修复确认尚未取得，不能标为全通过。
- SettingsRoot Core 能力已经提交，App 正式保存与读取入口仍需接入原来源、完整作者
  cursor、真实 Applied/Noop 和原 unknown 请求，未接入时不能声称 GUI 设置保存已修复。
- 新成员修复不代表全 App 收敛；函数抽取、排版、注释、路由/隧道、全部保存重开、
  Web 实际运行及真实交互性能仍需逐项验收。

### 当前工作树集成收口：设置回执与组织完整回归

基线为 `2db7267e` 加保留的模型及应用 WIP。本轮结果不是独立阶段提交，也不是整个应用验收通过。

- 修复设置写入回执已经就绪但 UI 不再请求消费帧的问题；已就绪的回执必须被消费，未知结果仍等待原请求的显式核实，不通过空闲轮询重放作者命令。
- 两条外部 `project.json` 显式刷新及重复变化回归恢复通过，保留草稿、原版本和重新审阅要求。
- 重开夹具注册真实 Blueprint/UI 领域适配器。只读访问展示状态单独验证；保留目录身份、路径、父级、名称、类型、发布代数与全部脏文档及保存版本比较，不把只读展示状态误判为作品差异。
- 设置 GUI 与 Controller 合计 16 通过、0 失败、1 个 GPU 截图测试忽略；日志为 `/Volumes/App/codex/cell-blueprint-refactor/logs/app-settings-scope-final.log`。七个设置源文件 `rustfmt --check` 退出 0。
- 最新前端完整 `--all-targets` 为 238 通过、0 失败、1 忽略：unit 213/0/1、成员热刷新 integration 4/0/0、组织画布 integration 21/0/0。原始日志为 `/Volumes/App/codex/cell-blueprint-refactor/organization-context-fix-20261008.XUXxKK/full-native-wasm-validation.RMa4VG/native-all-targets.log`。
- 前端共享库 Wasm 检查退出 0。同一源码绑定 target 下的应用默认功能 Wasm 检查退出 0，日志为 `/Volumes/App/codex/cell-blueprint-refactor/logs/app-settings-current-wasm-bound.log`。旧 target 的图标符号缺失编译失败日志保留，不作为当前源码通过证据。
- 当前工作树应用完整回归已启动，已有 Agent 协议、文档切换、只读及保存场景失败，不能用上述局部绿色结果替代应用整体门禁；完整日志为 `/Volumes/App/codex/cell-blueprint-refactor/logs/app-current-settings-organization-full.log`，最终计数需待本轮终结。
- 本轮未执行实际窗口、Web runtime、帧延迟、视觉及应用退出重开验收；测试夹具重开不等于 GUI 退出重开。待授权的导航初始化测试修复未触碰。

### 应用完整失败基线与第一批契约迁移

- 上一完整应用二进制回归已终结：792 通过、63 失败、25 忽略，880 项全部执行，退出 101，耗时 666.52 秒。原始记录为 `logs/app-current-settings-organization-full.log`，生成的逐失败位置索引为 `logs/app-full-failure-index.txt`，均位于 `/Volumes/App/codex/cell-blueprint-refactor`。此基线早于下述测试迁移及 UI 复用修复，不能当作最新源码的完整计数。
- 两条 Agent 协议测试的最早失败来自将作者接受错误要求为耐久 `applied`。迁移后严格检查 `accepted_in_session`、同 session 游标仅前进一次、历史增加一次、无 diagnostics、Published 不变，以及作者文档 revision/dirty；实际运行已执行到 SaveAll。
- Agent 当前针对性测试为 1 通过、2 失败。SaveAll 实际返回 `{ command, saved_through }`，旧 Hosted 保存断言及本轮新增 M7 保存断言仍错误读取顶层 status。M7 是本轮新增测试错误，已明确告知用户并请求授权，尚未修复；导航初始化错误同样保留。日志为 `logs/agent-protocol-author-contract-migration.log`，不能报告 Agent 保存/重开已通过。
- 只读 Blueprint 夹具在销毁原会话前显式 Project Save，保留拒写及无变更断言；exact 测试 1/0/0，日志为 `app-native-two-failure-audit.Bpqv6a/readonly-fixture-fix.l23hsG/readonly-exact.log`。
- UI 正式读取允许已保存但未物化 working-set image 的正文。返回 retained UI 时，补充仅针对 Unsupported、同原始绑定、同 Published、同完整 author cursor、同可见 UI 资产身份的复用，不把 Busy/权限/身份错误当作复用许可。作者游标或来源变化仍不复用。
- author_surface 四条测试 4/0/0，其中 UI 增加 retained 对象指针、cursor、history 和 Published 不变断言；日志为 `logs/retained-ui-exact-lease-fix.log`。当前源码应用 Wasm 检查退出 0，日志为 `logs/retained-ui-current-wasm.log`。五个本轮涉及源文件最终 rustfmt 检查退出 0，原始失败格式日志亦保留。
- 正在单独审计关闭/SaveAll 后 writer lease 保留及重开失败；不删除 recovery roots、强制释放租约或放宽原来的重开与身份断言以求绿。另有三个明确 Published 变化的旧夹具待定向验证。本轮尚无新增提交及实际窗口/Web runtime/视觉验收。

### 发布夹具与关闭租约的后续证据

- 图片迟到读取与材质预览两个旧夹具已迁移：分别显式建立 Published 基线、以及明确证明 Rename 作者接受不发布后再正式保存；保持原来的迟到结果、缓存 revision、读取次数及预览来源断言。两条 exact 各 1/0/0，日志为 `/Volumes/App/codex/cell-blueprint-refactor/published-preview-fixture-audit.O8Jnun/cargo-images-exact.log` 和同目录 `cargo-material-exact.log`；格式及 diff 空白检查通过。
- Busy Published key 回归已确认原用例本就进行了真实发布，不能按缺 Save 处理。exact 仍 0/1/0；正在区分刷新锁存与合法作者 image 快路径，未修改生产或放宽断言。
- 三条 writer lease/保存重开失败已定向复现。成功 activation 后的 `AuthoringActivationRetry.binding` 独立强引用在关闭时未退役；其中 clean-native-close 原测试已取得 Core fully-published 证明，另一个三文档用例 recovery worker drain 后仍有一个固定引用。此问题不应通过清空 recovery authority、强制删除 lease 或忽略重开失败解决。
- 该激活缓存属于重构 WIP，暂纳入待用户授权的修复范围，仅准备未应用的最小方案；原始审计证据位于 `/Volumes/App/codex/cell-blueprint-refactor/app-lease-reopen-audit.xc5CjJ`。不宣称缓存释放或重开已经修复。
- 尚未重跑最新整合后的全应用，因此不从 63 手工扣减已修复数来报告新完整计数；无新增阶段提交，不推送。

### Busy 锁存诊断与冷开 Root 所有权审阅

- 原 Busy 用例仅增加状态日志，保留全部原断言。exact 0/1/0、退出 101；`logs/busy-published-key-state-diagnostic.log` 实际证明 Published 1 到 2，snapshot document revision 1、dirty true 到 false、同 session cursor seq 2，attempted 已搬到新 key；旧 Busy error、retry 3 和原 read lease 却未退休。无 root/background pending，refresh 返回 None。新增诊断没有引入正文读取，full queries 0。这是未修复的实际失败 bookkeeping 锁存，不是健康缓存命中的证明。
- 已存 `busy-published-key-diagnostic-conclusion.md`。修复必须验证完整当前投影身份后退休错误；未能验证时不能把失败的 attempted 状态标成新 Published 已完成。还必须分别保留真实读取预算与本地映像完成路径覆盖，不能强制无必要读取或直接删断言。
- T17 私有 UI 绑定/Runtime 隔离在明确 Published 基线后 exact 1/0/0；Spatial 四例 2/2/0，其中导航无作者修改及图命令 cold reopen bytes 通过。剩余 local/partial picker 仍在正式 GUI 作者流程中触发 unpublished durable Conflict，不能继续用隐式 Save 遮蔽；local exact caller backtrace 为 spatial_logic_tests.rs:405，保留于 `logs/spatial-local-target-backtrace.log`。三项结果均不等同于真实窗口验收。
- 六条现成 Native origin/unpublished 回归 6/0/0，原始日志为 `activation-rooting-audit.q1Bdvt/native-origin-unpublished-exact.log`。它们证明已登记来源、late receipt、局部 Document 保存保留另一脏文档的路径，不证明冷开 retained Root 的通用登记。
- activation 退役 proposal 只生成于任务生成物目录，未应用。常规 GUI/Agent 任务、完成回执与 unknown 来源已有独立持有者；但 Core 冷开 retained author Root 后、尚无新 accepted/explicit Restore 回执的 App 通用登记前提尚未证明。只有 pending Catalog/History、没有脏文档时，逐文档 clean 检查不足以证明 fully-published。需真实冷开回归并扩大原来源注册/保留审阅，不能仅清 activation cache 修租约泄漏。
- 本轮全部验证产物位于 `/Volumes/App/codex/cell-blueprint-refactor`。诊断测试及新夹具格式检查通过，完整应用基线仍为迁移前 792/63/25；不报告未执行的最新全量结果。自身引入错误的统一修复授权仍待用户答复，无新增提交、推送或窗口/Web runtime 验收。

### Spatial 正式作者入口的剩余接入缺口

主代理的 local picker 完整 backtrace 已定位实际失败调用：SpatialEnsure toolbar 后的 settle（spatial_logic_tests.rs:405），不是后面的 picker Add。定向源码审计确认 ensure_spatial_ready_handler 在初次无 handler 时仍直接执行 durable ApplySemanticAction / behavior.event_handler_ensure，故未发布 entity 编辑后的合法 GUI 用例被 durable gate 拒绝。

同一审阅另确认 behavior.local_reference_create 的 Add/_at 入口仍直接 durable，尚未执行到这一后续运行步骤；behavior.host_node_create 已经经 execute_blueprint_command 具有 Session 分流，不应把它错列为本次遗漏。不得在 GUI 操作前补隐式 Save 来掩盖入口问题。

SpatialEnsure 首次可能没有 inline graph/snapshot，不能机械调用要求现有 Blueprint graph context 的 helper。剩余迁移需冻结原 source pointer/generation、project/owner asset/kind、Published、完整 author cursor、正式 owner document revision；有 graph 时冻结完整 graph 身份。使用原 ApplySemanticAction 的正式 Session Command，接受一次事务并消费原 typed result；迟到接受保留原来源恢复事实，只在原展示仍当前时更新选择/表单。重复 Ensure 只定位，不新增历史。失败/unknown 不重规划或伪装为 Applied。

这些生产迁移未实施，未验证；当前 Spatial 2/2/0 不代表整个 GUI 作者接入完成。未应用 activation proposal，也未触碰等待用户授权的自身引入问题。

### Spatial 迁移实施中与标题栏保存通道契约

- SpatialEnsure 与 local-reference Add 两个原有 durable 入口已进入正式 Session 接入实施，范围限定 Blueprint Controller、必要 root-command 支路与 Spatial 回归；此记录不是功能已完成或验证已通过。不得修改等待人类授权的 rebase 错误退休、activation 缓存、导航/M7 新测试错误。
- 标题栏 UI Save 原回归仍检查旧通用任务队列。按配置迁移为严格检查 Session 的独立 publication lane；Published-only 配置继续检查旧操作队列，不泛化成功状态。保留后续同帧文档动作、原视图动作队列为空、保存后 clean 与重开字体值断言。exact 1/0/0、879 filtered、退出 0，日志为 `/Volumes/App/codex/cell-blueprint-refactor/logs/titlebar-save-publication-lane-contract.log`；格式及差异空白检查通过。
- 冷开 retained Catalog Root 的原来源所有权回归已授权仅新增测试及 cfg(test) 精确 source-owner 查询，禁止修改生产登记/退役或应用 activation proposal。正式流程必须以真实 CreateFolder/Settings scope receipt 生成只有 pending Catalog、没有脏文档的 Root，冷开前释放临时持有者，再通过正式 lifecycle source 切换验证独立 owner 和同 authority 重接。结果尚待实际 exact gate，不能把静态注册缺口虚称数据已丢失。
- 本轮未新增提交/推送，未重跑最新整合全量，未执行实际窗口与视觉验收。

### Spatial 接入第一轮实测及冷开回归未达阶段

- 两个旧 Spatial durable 入口已修改：graphless Ready 使用冻结原 source 的 sealed Session 计划及 typed completion；local-reference Add 使用现成 Session 分流。生产范围仅 blueprint_author.rs，未扩展 root helper 或 Core。
- 原 Native Spatial 四例 4/0/0（包括旧 form、单事务、作者隔离及 cold reopen bytes）；新增 source-scope 四例 3/1/0。三条通过覆盖 view 退休前取消、不重规划、真实 late Accepted 保存原 owner且不偷选择，以及同 pointer 已退役 generation 不安装新投影。日志位于 `spatial-session-entry.GYeW9R`，不能用这三条替代未通过的公开 graphless Ensure 回归。
- 新回归增加纯结果诊断后 exact 0/1/0；`logs/spatial-graphless-first-outcome-diagnostic.log` 显示首次 Ensure 返回 ReadOnly，随后才处理 owner graph 请求并返回没有内联定义的正常投影发现结果。新增 fixture 在 request_owned_blueprint_graph 后未等待；新增生产判断又把包含 busy 的 !can_modify_project() 错分类为 ReadOnly。两个问题均未修复，维持待统一人类授权状态。无内联 graph 不等于 owner 无法创建 Ready handler。
- 当前实际源码 App Wasm lib 检查退出 0，日志为 `logs/spatial-session-current-wasm.log`，绑定源码根的 target-origin 检查通过。五个本阶段源文件已只做格式整理，最终 rustfmt/diff 空白检查通过；格式通过不改变失败结论。
- 新增冷开 retained Catalog Root 回归编译成功，但 exact 0/1/0、退出 101，停在自身新增 drain helper。该 helper 用 RecoveryHost.has_work()==false 判断任务完成，而此 predicate 也可能包括未保存作者状态保留。真实 Settings receipt 已返回 Saved，但保存后的完整核对、第一 writer 释放、冷开、独立 owner 查询和 B 切换都尚未达到。此结果不是 owner=false 或数据丢失的复现。
- 冷开修改只新增 session_retirement_tests.rs 的测试及 session_recovery_host.rs 的 cfg(test) owns_source_for_test accessor，未修改生产登记/退役/activation。原始日志为 `activation-cold-retained-repro.OKcxE8/native-exact.log`。
- 本机 CUA 刚重新确认 Mac 仍锁屏，实际窗口验收无法进行。待授权的自身引入错误没有自行修复，activation proposal仍未应用；未新增阶段提交、推送或最新全量结果。

### UI 资源表单作者入口 Session 接入

- 已确认原 apply_ui_resource_author_request 的七个资源/公开槽/构造属性/内容槽操作仍走 prepare_command/apply_prepared durable，在未保存状态下无法正常接入。新增 Session sealed prepare/apply 与 typed source/result，原 operation whitelist、完整 SemanticRef、文档 revision、原 binding/view generation、source pointer 和完整 cursor 边界保留，PublishedOnly 保留 durable 分支，ReadOnly 明确拒写。
- 正式表单 dispatch 不再当作接受完成。提交 Draft 与原 source/request 关联，只有匹配真实 receipt 后退休；拒绝保留 Draft，unknown 保留原提交并禁止重复或取消丢弃。迟到成功登记原 source，当前展示只按原身份匹配更新。无 implicit Save、无第二作者正文/历史 reducer。
- 修改范围仅 project_controller/ui_author.rs 的资源提交支路，以及 ui/ui_resource_author.rs 的表单 receipt/Draft 和单个实际 Command 回归。Main 既有 retained-UI 复用及等待授权的 Spatial/activation/Nav/M7/ColdRoot 错误未修改。
- Native actual_command_tests 1/0/0、884 filtered、退出 0，实际 GUI 意图驱动的取消、公开槽声明、资源实例构造、一次 history/DocRev/cursor 增量、Published 不变及原保存重开断言通过。日志为 `/Volumes/App/codex/cell-blueprint-refactor/ui-resource-session-entry.33IIEq/native-actual-command.log`。
- 同次当前 App Wasm lib check 与 target-origin 各退出 0，日志为同目录 wasm-lib.log/wasm-target-origin.log。两文件随后仅格式整理，rustfmt/diff 空白检查通过。
- 该单例不证明全部七个操作的拒绝、unknown、late-source、PublishedOnly/ReadOnly故障覆盖完整；没有最新全应用、真实窗口/Web runtime 或视觉验收。未新增提交/推送，自身引入错误的统一修复授权仍待用户答复。
- 冷开错误等待条件修复说明仅存生成物 `activation-cold-retained-repro.OKcxE8/drain-condition-repair-note.md`：应等真实作者/保存/recovery task、原 pending token 和消费队列，不要求合法未发布 Root 成为 fully-published；未应用说明中的任何修复。

### 解锁后的当前原生版本验收启动

当前源码 Native desktop build 已通过（--locked -j2，27.45 秒，source-bound target）。旧 MemberFix 通过正常 GUI Quit 退出，exec 6611 最终 0；新包及独立 QA 副本位于 `/Volumes/App/codex/cell-blueprint-refactor/NativeIntegratedAcceptance.cD7lmw`，bundle ID dev.cell.blueprint-integrated-c03e，启动 exec 29255。原 NativeAuthoring 项目保留，未强制终止程序或删除 writer lease。

新窗口实际打开 .bp，Main 2 节点/0 连线；通过真实多选及工具栏 Fold 创建 NativeGroup。组单独选择时 Extract/Rename 等入口启用，双击可进入，Return启用；内部无显式节点选择可触发布局草稿，Confirm/Cancel 后续启用，预览显示组成员排列。Dirty 后看到 Clean 仅是 UI 状态，不当作保存重开证明。

窗口出现非助手发出的变量页签、缩放及选择变化，并有 CUA user-changed 提示；已刷新状态并询问用户操作权，暂停继续输入。尚未提交布局、执行组转函数/命名路由、测帧耗时、退出重开或 Web验收。不能将混合输入及局部可见证据记为全部通过。详细手工记录为该生成物目录的 native-organization-evidence.txt；截图仅内联展示，无已导出文件。

### 2026-10-09：当前集成局部门禁与完整暖编辑基准

当前记录仍是阶段性证据，不能据此宣布整个重构完成。以下日志和性能报告均位于 `/Volumes/App/codex/cell-blueprint-refactor`，未替代尚待重跑的完整 App 门禁。

- 当前集成局部门禁：39 通过、1 失败、1 忽略，844 个过滤；覆盖项目设置、Settings 保存、作者表面、蓝图成员侧栏、UI Resource 实际命令、Spatial 入口和标题栏保存重开。原始日志：`logs/current-integration-scope-gate.log`。
- 唯一失败是 `graphless_ready_is_one_unpublished_transaction_and_repeat_only_selects`。诊断已确认首次请求落到 ReadOnly；测试初始化仍有作者读取待处理，新入口把忙碌与无写权限混为同一判断。未修复、未取消该回归，等待已提出的缺陷修复授权。
- 当前领域门禁：显示/逻辑隔离、函数语义、函数抽取和组织编辑共 19 通过、0 失败。原始日志：`logs/current-domain-isolation-function-organization-gate.log`。该命令没有启用 `memory-first-authoring`，其中性能目标运行 0 个测试，不计为性能通过。
- 随后的完整 Release 性能基准显式启用 `memory-first-authoring`，运行 `warm_edit_acceptance_distributions`：1 通过、0 失败，基准耗时 17.94 秒。1000 与 4096 节点各 5 批、每批 10000 次，合计 100000 次已接受编辑；每个操作类别、每个节点规模均有 10000 个样本。日志：`logs/current-warm-edit-release-performance.log`；原始报告：`perf-current-integrated/report.json`；紧凑汇总：`perf-current-integrated/summary.json`。

下表是五批原始样本合并后的 nearest-rank P99，单位毫秒；不是各批 P99 的平均值。计时包含 `accept_in_session` 至受影响节点/成员的类型化 CPU 投影，不包含 UI 安装、输入分发、布局、绘制、GPU present 或帧调度。

| 操作 | 1000 节点 P99 | 4096 节点 P99 |
| --- | ---: | ---: |
| 单属性编辑 | 0.173250 | 0.123375 |
| 单节点移动 | 0.133166 | 0.077625 |
| 撤销 | 0.350208 | 0.317792 |
| 成员改名 | 0.055333 | 0.045792 |
| 16 节点批量移动 | 0.672459 | 0.575875 |

- 所有十批的公开探针：存储读取 0、写入 0；整文档 working-state open/encode、validate、apply、snapshot/source-requirements 查询、关系验证和 referenced-assets 调用均为 0。私有内部 codec 计数不可观测，报告保持 null，不把公开边界零调用扩大为私有内部全路径证明。
- P99 不是最大值；1000 节点移动的 accept-through-projection 最大观测为 9.419042 毫秒，16 节点批量移动最大为 5.656083 毫秒。不得由合并 P99 推导每次操作均小于 1 毫秒。
- 请求构造、预热、恢复 flush、断言与 teardown 不在 accept 计时内。`user_input_to_visible_ms` 仍为 null；输入至可见更新的端到端延迟、帧 P99、完整原生组织编辑/保存重开、Web 实际交互均未因此验收通过。
- 已报告的 SaveAll 回执断言、导航测试初始化、发布后 Busy 状态、激活缓存保留与冷恢复 drain、新 Spatial 初始化/错误分类仍未获修复授权。当前不得清除最后的作者源引用来绕开恢复根所有权问题。
- 原生窗口曾出现非本代理输入导致的选择/缩放/面板变化，已询问窗口操作权；获得答复前不继续发送验收输入。图形界面自动保存呈现 Clean 不作为文件重开证据。
- 本阶段只归档证据，未形成新的代码提交；后续提交仍按可解释的已验证边界执行，保留所有已有暂存和工作区修改，不推送。

### 2026-10-09：当前 Blueprint Editor 全目标门禁

- 基线：工作区分支 `blueprint-improve`，HEAD `2db7267e`，测试开始时有 206 个跟踪文件变化与 69 个未跟踪文件；保留原有暂存与工作区修改。状态记录：`/Volumes/App/codex/cell-blueprint-refactor/logs/current-domain-gate-worktree-status.txt`。
- 构建缓存已通过实际源码根来源验证，未借用隔离旧快照的测试结果。
- 命令：`cargo test --locked -j2 -p blueprint_editor --features memory-first-authoring --all-targets -- --test-threads=1`。
- 结果：22 个测试目标，199 通过、0 失败、3 忽略，进程正常退出 0。完整原始日志：`/Volumes/App/codex/cell-blueprint-refactor/logs/current-domain-all-targets.log`。
- 覆盖编译器、执行连接、嵌入行为、函数语义与抽取、格式基线、持久身份、图作用域、成员类型重绑定、复用作者命令、组织编辑和显示隔离；`project_session` 18 个测试包含事务、Diff、历史和保存重开，均通过。
- 折叠/展开保留真实节点与嵌套组身份，对齐/分布只改几何，组移动覆盖成员/标注/内部线路，折叠组函数抽取为一次原子命令，GUI 配对几何与 Agent 命令等价，以上具名回归均通过。
- 此处 3 个 ignored 不计为通过。两项独立性能测试默认 ignored，其中暖编辑完整 Release 基准已在上一记录单独执行；不能由该单独结果推导所有 ignored 都已执行。
- 本门禁仅证明当前 Blueprint Editor 范围，不宣布整个 App、Core 全量、Web 实际交互、原生窗口闭环或恢复根生命周期验收完成；未解除之前记录的失败与待修复项。

### 2026-10-09：当前集成 Project Core Native/Web 编译门禁

- 当前实际工作区、实际源码根绑定缓存，命令：`cargo test --locked -j2 -p cell_project --features memory-first-authoring --all-targets -- --test-threads=1`。
- Native 结果：52 个测试/示例目标，共 352 通过、0 失败、1 忽略，正常退出 0。包含作者读取、授权、身份、关系、桌面打开/编辑/审阅、外部变化、格式、导入、历史、设置、协议、资源读取与会话编辑目标。完整日志：`/Volumes/App/codex/cell-blueprint-refactor/logs/current-project-core-all-targets.log`。
- 52 个目标并非 52 组实际执行的非空测试；Web 专用测试及多个示例在 Native 下运行 0 个测试，不计为 Web 行为验证。
- 随后运行：`cargo check --locked -j2 -p cell_project --features memory-first-authoring --target wasm32-unknown-unknown --all-targets`，正常退出 0，14.75 秒；保留已有 dead-code 等 warning，未顺带清理。原始日志：`/Volumes/App/codex/cell-blueprint-refactor/logs/current-project-core-wasm-all-targets.log`。
- wasm 全目标编译通过只证明平台构建兼容，不证明浏览器内执行、故障恢复、存储权限或实际编辑交互通过。
- 本轮未修复已报告的问题、未操作原生验收窗口、未改动或替换用户已有源码修改、未新增提交。App 集成失败和冷恢复根生命周期验收仍是后续收口条件。

### 2026-10-09：已获授权的缺陷修复及冷开来源保留实证

- 用户回复“1”，授权修复此前已报告的问题；未授权验收窗口操作。本轮没有操作窗口，没有提交或推送。
- SaveAll 两处测试改为读取真实 `saved.command.status`；导航初始化改为先启用 Session 再走真实 open/settle；Spatial 入口分开真实写权限与 Busy，graphless fixture 等待真实 owner query。原断言目的保留。
- 第一轮修复门禁：`cargo test --locked -j2 -p cell_editor --lib -- m7 hosted_ navigation_late_result_rejects_new_author_revision_without_publishing_or_navigating spatial_session_scope_tests cold_retained_catalog_root_switch_keeps_original_source_and_reopens_same_authority --test-threads=1 --nocapture`，8 通过、1 失败、0 忽略，876 过滤；日志 `/Volumes/App/codex/cell-blueprint-refactor/logs/approved-fixes-first-native-gate.log`。
- 通过项为 Hosted/M7 三个测试、Spatial 四个来源/事务测试、导航一个晚结果测试。冷开测试已越过原错误 drain 条件，实际记录：Settings 完成后 cursor seq=2、fully_published=false、dirty_documents=false、owner=true；冷开同一作者会话 seq=2 后 owner=false；正式切换项目后 owner_after=false、weak refs=0，Head/manifest 均未改变。
- 该失败确认 App 对冷开未发布 Catalog Root 的原来源登记/保留缺失，不等同于磁盘数据丢失。失败和独立 owner 断言均保留。
- 随后在现有 RecoveryHost 新增可信绑定的引用根，并在能力探测前登记；不复制作者正文、不从冷游标猜 saved/synced 前缀，实际 accepted/restore 回执才转入现有调度记录；释放仍要求 Core 完整来源/游标的 fully-published 证明。该新增生产修改尚未通过运行门禁，不把实现意图写成完成证据。
- 冷根与 RecoveryHost 联合门禁进程 26043 正常结束 exit 101，编译被 Busy 修复期间 `blueprint_author.rs:1696` 新增的 unexpected closing delimiter 阻挡，未执行测试。日志 `/Volumes/App/codex/cell-blueprint-refactor/logs/approved-cold-root-owner-gate.log`。所测五份关键源码的前后 SHA-256 一致，门禁未标记 SOURCE_CHANGED_DURING_GATE；这不代表未交付的 Busy 编辑阶段已正确完成。
- 已要求 Busy 代理冻结并交回文件，不擅自回修新增括号错误；已向用户请求本次新引入缺陷的统一修复授权。激活缓存清理仍未 apply，必须先通过冷根保留验证。当前完整重构继续未完成。

### 2026-10-09：统一修复授权后的来源保留与缓存退休验证

- 用户明确授权“允许统一修复本次重构新引入的问题，继续”；仍不包含 GUI 窗口操作。
- 修正 Busy helper 多余括号，以及新增 RecoveryHost `bindings` 字段遗漏的旧测试构造器。没有更改断言预期。
- 冷恢复生产修复通过：原先 cold_open/after_switch 的 owner=false 已变为 true，正式项目切换后仍保留原来源；Head/manifest 不变。引用根只保留 Session，不复制正文、不能由冷游标猜 saved/synced 前缀；真实 accepted/restore 回执才进入既有时钟。
- 独立恢复/退休门禁第一次运行得到 22 通过、1 干净关闭失败；这确认最后剩余强引用仍是已报告的 activation cache。随后应用原来源指针、binding generation、deferred-open 身份限定的缓存退休，在现有 RecoveryHost.retire 后执行，不清理当前同源或外来延迟打开，不重放命令。
- 当前源根 48 项门禁全部通过：读取租约、Busy 发布键变更、恢复时钟、冷 Root、干净关闭立即释放、未发布关闭重开、能力 Busy 三次预算、嵌入 UI/Scene 重开、三个关闭文档统一保存。日志 `/Volumes/App/codex/cell-blueprint-refactor/logs/unified-fixes-root-busy-cache-gate.log`，11.97 秒，exit 0。
- 修正测试筛选范围：初次命令使用 `project_controller::blueprint_read_lease_tests` 没有覆盖该文件真实模块；后续正确使用 `project_controller::blueprint_author::read_lease_tests`，48 项结果包含真实 Busy 回归，不把零匹配算通过。
- 单独新增健康缓存回归 `healthy_publication_metadata_image_rebases_without_body_or_paged_reads`：真实 Float/Add/连线与 FormalSave；断言 Pub 推进、DocRev/cursor/绑定/逻辑身份不变、正文及作者定义 Arc 复用、立即可编辑，无异步完成、完整正文或公开 domain/paged 查询新增。1 通过、0 失败，885 过滤，0.82 秒；日志 `/Volumes/App/codex/cell-blueprint-refactor/logs/unified-healthy-publication-native.log`。仅公开读边界可观测，不宣称内部保存存储 IO 零。
- 当前 `cargo check --locked -j2 -p cell_editor --lib --target wasm32-unknown-unknown` 通过，exit 0，3.91 秒；日志 `/Volumes/App/codex/cell-blueprint-refactor/logs/unified-fixes-current-wasm.log`。仍非 Web 实际行为验收。
- 所有原 WIP/暂存保留。现有 136 个暂存文件固定为分层模型候选：HEAD `2db7267e` 加当前 index tree，独立源码 `/Volumes/App/codex/cell-blueprint-refactor/model-stage-current.hxGVHq/source`；实体化 simsun.ttf 10499104 字节，新 target 已通过源根绑定。该候选排除本轮未暂存 App 生命周期修改，不借当前工作区测试替代候选测试。候选独立门禁尚在运行，尚未提交。

### 2026-10-09：分层模型阶段正式提交，当前 App 全量仍有未完成项

- 正式中文提交 `3012c0717e79006a855642e9665910a68f0800d8`：重构蓝图逻辑与显示分层并统一领域适配。136 个已冻结暂存文件，17946 行新增、1031 行删除；提交树 `165c835760361e687aaafd0c36a45cc84af7b952` 精确对应独立被测 index tree，没有混入 App 生命周期/健康发布回归/其它未暂存修改，无推送。
- 独立候选 `/Volumes/App/codex/cell-blueprint-refactor/model-stage-current.hxGVHq`：117 个领域目标 1168 通过、0 失败、7 忽略；App 完整 Native 测试 726 通过、0 失败、25 忽略，1037.91 秒；App Native 全目标及八个领域/调用方 wasm 全目标编译通过；workspace fmt 通过；候选独立索引环境下 464 个 Markdown 检查通过。原始日志和源根/树基线保存在候选目录。
- 候选 docs 最初因 gitless checkout 的 `git ls-files` 返回128失败；仅为验证设置实际 Git dir、独立 index 和候选 work tree 后通过，没有改源码规避检查。
- 当前工作区含后续 App 重构的全量门禁为 822 通过、39 失败、25 忽略，775.79 秒，exit101；原始日志 `/Volumes/App/codex/cell-blueprint-refactor/logs/unified-current-app-full.log`。这是当前全量结果，不手工用局部通过数扣减失败。
- 当前相关组合曾 99/1/1，函数侧栏下拉未及时显示；加入不放宽断言的诊断后单独1次及三次重复通过，组合复跑100/0/1。没有生产修复或已证根因，保留原失败作为时序风险，不宣称该风险关闭。
- 39 项失败包括旧 Published-only fixture/断言迁移、Scene Busy/readonly 重开、读/显示隔离缓存、UI Clipboard、Scoped Save Arc复用、Inspector及恢复记录缺失、PBR demand 和浏览器预览。下一阶段按失败事实修复与独立验证，不扩大到无关代码，不把模型阶段的通过冒充整个重构收口。

### 2026-10-09：当前 Inspector 恢复段缺失单独复现

- 已有当前 App 测试二进制与当前生产源码一致（模型提交仅改变 HEAD/index 基线，没有改变工作区生产内容），直接运行 `ui::hierarchy_tests::declared_ui_inspector_fields_commit_once_and_survive_save_reopen`，启用 `RUST_BACKTRACE=1`。
- 原测试断言不变，进程 98611 正常终态 exit101：0 通过、1 失败，10.08 秒。原始日志 `/Volumes/App/codex/cell-blueprint-refactor/logs/current-hierarchy-recovery-repro.log`。
- 正式 UI document save 后释放 editor，再正式 open_project，在 hierarchy_tests.rs:279 的重开 settle 失败，缺失 `.cell/recovery/<session>/<epoch>/3-5.rec`，错误为 Store(StorageUnavailable)。相比全量的6-8.rec，确认不是单次全量偶发或只剩旧Pub断言。
- 源码已定位到 recovery preflight 逐段 metadata/read 和保存后的旧epoch cleanup 两条路径；尚未证明具体竞争点、旧epoch与当前Head关系或数据丢失，不能凭缺段消息推导磁盘作者正文已丢失。未改 Core 或用额外保存/清空恢复记录绕过。
- 两份独立下一阶段任务正在处理：Scene共用fixture（仅scene_tests.rs/scene_stability_tests.rs），控制器旧fixture（仅project_controller/tests/mod.rs）。旧代理句柄已返回not_found，按真实终态创建新代理，未因观察超时重启。

### 2026-10-09：等待边界诊断修正与 Scene 接受后回显读取退避

- 上轮控制器/Scene 局部门禁94915已终态exit101：73通过、15失败、1忽略，797过滤，233.50秒。失败索引 `logs/current-controller-scene-failure-index.txt`，不据此手工扣减全量39项。
- Inspector恢复段诊断先记录Head落盘字节hash，不能与epoch直接比较：落盘使用可读JSON，身份使用规范JSON。关于“旧epoch竞争”的推断已撤回为未证实；没有修改Core preflight、忽略缺段或放宽损坏校验。
- 保存通道诊断 `logs/current-hierarchy-save-lane-diagnostic.log` 实证：释放editor前author=false、publication=true、background=true。旧fixture只等待author通道，保存尚未完成就释放并重开；同一用例依时序出现缺rec、journal identity mismatch、LeaseBusy。
- 修复hierarchy fixture有界真实drain，等待既有author和publication回执，不追加保存，不等合法未发布根或策略backlog消失。`current-hierarchy-publication-drain-fix.log` 1/0/0通过，保存完成前author/publication/background均false，原正文/属性/Undo/Redo及重开断言保留，Core无修改。
- UI旧来源错误回执只在当前request key一致时退休选择并请求刷新，不再清掉新UI已请求的读；对应控制器取消/切换目的保留。
- Scene scalar baseline与已接受后metadata-image读取调用既有 `read_with_backoff`，保留原session、project/asset、Pub与完整cursor，只重试Busy读，不重放accept、不自动save；镜像域/身份及投影校验保留。
- 进程68748终态exit0：5通过、0失败，881过滤，17.01秒。覆盖Inspector重开、材质真实弹出选择、排队旋转/缩放、右键平移、预览故障恢复。日志 `logs/current-scene-accepted-image-backoff-gate.log`。这是相关门禁，不替代全量测试。
- Scene故障恢复专用fixture保留真实未保存编辑，先发布空catalog/Scene基线，再通过正式创建/坐标命令建立dirty状态；原dirty=true、失败取消、Undo/Redo恢复与旧输入退休断言未降低。
- 模型提交仍为3012c071，本阶段代码与fixture改动尚未独立提交；未推送、未操作验收窗口。

### 2026-10-09：Core 实测 Undo 版本与拒绝诊断，App 回显修复

- 当前四项实测诊断 `logs/current-controller-core-author-diagnostic.log`，进程88490 exit101，0/4，1.67秒。Blueprint Undo 后 Core与snapshot DocRev均恢复原1，Scene均恢复原0，完整edit cursor继续递增；因此原fixture的DocRev+2假设不是已证明的Core契约，不能改App缓存或Core版本来伪造单调版本。
- 诊断同时确认真实Blueprint脏位问题：已保存基线编辑再Undo，Core dirty=false，snapshot dirty=true。修复incremental delivery从匹配asset的实际WorkingCopyChanged读取dirty，不再固定true；缺证据时保持已有回退，不增加第二作者权威。
- Core非法目录自身移动返回Rejected、InvalidRequest、空changes、原cursor/history/Pub不变，Controller却统一映射RevisionConflict。修复apply_session_history的Rejected分支保留Core诊断代码/消息；Conflict路径和已接受回执消费不变。
- 进程41894 exit0：11通过、0失败，875过滤，3.03秒，日志 `logs/current-rejected-dirty-receipt-gate.log`。涵盖cut/paste、十项Blueprint read lease回归（真实Busy新键、有限重试、permission、不可信source、健康metadata-image、本体及分页零新增、Undo切回不复用陈旧正文）。
- Scene只读metadata读取退避及fixture publication drain后 wasm lib检查通过，exit0，3.31秒，日志 `logs/current-scene-read-backoff-wasm.log`。
- 全量822/39/25仍为最近全量事实；局部5项、11项结果不能手工替代它。三个isolated用例的历史状态版本恢复断言迁移仍待独立复测，Arc/读取计数/完整来源/cursor/history目的必须保留。

### 2026-10-09：当前隔离契约门禁与材质结构游标读取

- DocRev Undo契约迁移保留Core/视图完整Source与dirty一致、正常编辑+1、作者cursor/history+2、原标题/完整Scene正文恢复及不相关视图Arc/读取计数证据，不修改Core历史实际状态版本。
- 组合进程34162已终态exit101：77通过、4失败、1忽略，804过滤，237.16秒。四项为Effect只读重开、两项材质游标Busy、PBR demand；三个isolated及cutpaste已通过。原始日志 `logs/current-controller-scene-contract-gate.log`。该局部结果不能更新全量822/39/25为手算值。
- Scene结构命令入口从已经验证的视图冻结完整session_cursor，避免恢复IO占锁时同步edit_cursor读取Busy直接丢确认；原source的prepare/accept仍验证同一个完整cursor，不重放命令、不隐式保存。
- 两项材质门禁进程83116终态exit101：1通过、1失败，884过滤，11.63秒；旧entity/slot/option keys拒绝及第二slot保留通过，modern material仍有edit_cursor Busy，需要明确调用栈。日志 `logs/current-scene-structure-frozen-cursor-gate.log`，未称已修复所有Busy。
- 回执/dirty生产修复之后 wasm lib检查84668通过，exit0，3.63秒；日志 `logs/current-receipt-fixes-wasm.log`。冻结Scene结构游标的新改动不借用前一版本的wasm结果。
- UI Clipboard两个旧fixture已委派独立写集；Main继续处理remaining Scene生产路径与定位。模型提交3012c071不变，本阶段尚未提交，无推送、无GUI输入。

## 2026-10-09：发布边界、预览需求与结构准备收口

- UI 跨文档剪贴板门禁通过 2 项：`current-ui-clipboard-fixture-gate.log`。删除来源、批量历史、拒绝粘贴及迟到回执不抢选择的断言保留；明确等待独立发布 lane，不用编辑接受代替项目发布。
- PBR 冷缓存需求门禁通过 1 项：`current-pbr-cold-demand-gate.log`。相同显示需求仅在快照实际覆盖需求后短路；缺少需求时沿已有冷加载器请求刷新，不改作者状态或新增持久化入口。
- Effect 只读重开门禁通过 1 项：`current-effect-readonly-published-fixture-gate.log`。此前测试项目仅保存 Scene，而导入的其他资源仍未发布，Core `session_is_fully_published` 为 false。测试显式保存整个 fixture 后该证明为 true，原只读权限与过期 Draft 拒绝断言保持。
- 材质结构 Busy 的新堆栈见 `current-material-busy-callsite.log`：失败实际发生于第一次 Prefab 放置的只读准备，不是 Undo 入口。因此不依据猜测改动历史写路径。
- App Scene 结构准备新增有界 Busy 退避：每次准备均沿同一个 provider、项目、发布版本与完整作者游标验证，重试只读候选准备，不重试 `accept_session_edit`；目标 generation 在准备前后仍校验。结构准备允许有预算的 materialization，不扩张为 warm 标量零 codec 承诺。
- 当前全量 App 的最后完整实测仍为 822 通过、39 失败、25 忽略。以上定向通过不能按减法更新全量失败数；后续必须重新运行当前集成源的全量门禁。
- 环境检查发现仓库其他区域的 Arena atlas 与 exports/ui LFS 生成图片未实体化。EUI `simsun.ttf` 为 10499104 字节实体；未为本轮修复扩大范围补写无关图片。

本段日志统一位于 `/Volumes/App/codex/cell-blueprint-refactor/logs/`。GUI 最终操作、完整原生/Web 集成与阶段提交尚未由本段定向门禁证明完成。

### 扩大门禁后的新证据与候选修正

- Blueprint 前端全 targets 为 238 通过、0 失败、1 忽略（213 单元 + 4 成员热更新 + 21 组织交互），日志 `current-frontend-all-targets-final.log`。覆盖真实折叠成员、提取、排版 Draft/取消、双击线路、命名隧道及只读控制；不等同于原生窗口最终验收。
- 新 Scene 结构准备两项回归通过，日志 `current-scene-structural-read-backoff.log`。扩大 Scene/activation 门禁仍为 80 通过、4 失败、1 忽略，日志 `current-scene-read-backoff-integration.log`。不能依据单项通过宣称材质 Busy 已解决。
- 四项扩大失败暴露快照安装后的同步 cursor 校验 Busy。候选修正保留已读快照 Arc，在后台帧按有界退避重新校验来源指针、binding generation、目标 generation、完整作者游标与发布版本；不回读正文、blob 或重试写入。耗尽仍明确失败，原作者事实保留。新增恢复后原 Arc/零正文读取与耗尽回归，待集成门禁。
- 同步 Blueprint 快照游标的两条受证明路径同步推进既有匹配 read lease；不凭空创建缺失租约，避免保存时因为显示 lease 落后导致完整重读。
- UI Accepted 字体交付候选从原语义 Diff 构造 checked `LabelFontPatch` 回执，验证原/目标文档版本及完整游标后才关联已安装作者快照；不伪造 `Applied` 或第二次修改作品。
- Camera、运行 Scene、材质/模型预览、Inspector、生命周期及菜单 fixture 候选已统一等待原作者与发布回执，原一次 Undo、未保存与零作者写入断言保留。编译暴露的 Result/Option 判别及私有 helper 调用错误已修正；未用吞 Busy 的测试宽免替代生产修复。

以上候选需要新的当前源全量门禁，旧的 822/39/25 基线仍保留。

### 组织画布与统一图标阶段提交

- 提交 `aeae2d87`：`完善蓝图组织画布与统一编辑图标`，79 文件，9859 增行 / 155 删行。只提交 Blueprint 前端、统一图标及对应设计/产品说明；App 作者接入与当前修复继续保留，未推送。
- Blueprint 前端全 targets：238 通过、0 失败、1 忽略，`current-frontend-all-targets-final.log`。
- 图标启用 `builtin,test-fixtures` 的全 targets：43 通过、0 失败，`current-icons-all-targets-closeout.log`；不是之前只跑 lib 时的零测试结果。
- 当前 App Native all targets 编译通过，`current-app-final-compile.log`；`cell_editor` 与 `blueprint_editor_frontend` wasm32 all targets 编译通过，`current-closeout-wasm-all-targets.log`。这是编译证据，未宣称浏览器运行通过。
- 全仓 fmt 初次发现七个已有本轮修改文件的格式差异，定向 formatter 修正后通过，`current-closeout-fmt-fixed.log`；docs 469 通过、diff --check 通过。formatter 没有改变运行逻辑。
- App 当前集成全 targets 正在从上述当前编译产物运行，`current-app-final-all-targets.log`；待结束后记录完整实测计数，不能沿用旧计数或按定向门禁减法计算。

### 最新完整 App 门禁与后续收口

- 完整实测更新为 App lib 856 通过、9 失败、25 忽略，806.14 秒；恢复提示 integration 24 通过。日志 `current-app-final-all-targets.log`。这取代旧 822/39/25 基线，但不是最终通过门禁。
- 修正新增快照回归未打开 Scene 的准备步骤、重复显示需求的幂等性后，3 项定向回归通过，`current-closeout-followup-focused.log`。
- 修正完整 batch 在等待快照身份校验时丢失的 continuation：同时保留原快照、load plan、progress 与 notice；校验通过后沿原路径安装缓存并继续 payload 队列，不重新读取已完成数据。
- 只有独立创建/导入意图可在原绑定与冻结发布版本上等待首次 Busy cursor 读取；Undo/Redo 与已存在作者编辑仍保留输入时捕获游标。读元数据可退避，接受命令不重放。
- 最新定向联验 29 通过、2 失败，`current-residual-combined-gate.log`。跨编辑器 SaveAll cold reopen、关闭 Scene 保留确认变换、材质独立预览、T17 私有绑定及新 Busy/batch 回归通过；两个 Scene 材质 fixture 仍报实际 Busy，正在增加阶段诊断，未吞错误。
- 真实 Pan200.bp 暴露导入 working-copy 内部 `cell.import` domain 外泄。Core 只读作者映像候选根据真实 Catalog kind 与注册 Adapter 解析视图 domain，不改原 bytes、domain、dirty、历史、cursor 或 Head；完整作者读取已有 typed domain，新增边界在其路径上不额外变换。
- Core 候选接入后 Apple M4/Metal 离屏 Debug 冒烟通过，200 节点/199 连线，作者上下文、正文图及历史不变。报告 `current-pan-gpu-smoke/report.json`，截图在同目录 `captures/`。CPU P99 为 14.97 / 19.66 / 10.82 ms，输入到 GPU 完成 P99 为 25.27 / 24.55 / 20.14 ms；两种平移场景每个采样均有布局。未开启性能预算断言，不能称性能门禁通过，也不等同于窗口显示/vsync 或 GPU timestamp 时长。
- Core 新增窄回归初次因缺少 ID generator 扩展 trait 与 MemoryStorage clone API 编译失败，修正中；真实 Blueprint codec 的 GPU 冒烟通过不替代 Core 全量测试。

### 导入作者视图底层门禁

- Core all targets 修正 fixture 最小 `project.resource.create` grant 后通过：356 通过、0 失败，52 target results（包含 Native 上零测试的 Web-only target），`current-core-import-view-all-targets-ready.log`。其中新增四项 typed domain/身份授权/无 adapter/lazy body 回归通过；fixture grant 不影响负向 Principal。
- Core、App 与 Blueprint 前端 wasm32 all targets 编译通过，`current-import-view-wasm-final.log`。Core/README 同步记录内部 import marker 和只读视图解析边界。
- Scene 材质阶段诊断门禁 8 通过、0 失败，`current-scene-busy-phase-diagnostic.log`；此前组合门禁仍有两个 Busy 失败，不能据单次通过认定竞争条件已闭环。第二次 App 全量仍待结束。

### 导航容器性能与第二次完整门禁

- 第二次完整 App lib：864 通过、3 失败、25 忽略，746.86 秒；恢复提示 integration 24 通过。日志 `current-app-second-integrated-all-targets.log`。三项失败是 UI 宿主局部保存元数据瞬时缺失、运行准备回执尚未消费、Spatial owner 的 Busy 读取；两项独立重现通过，不据此关闭 full-suite 竞争。
- `CELL_BLUEPRINT_PAN_TRACE_LAYOUT` 实测定位 wheel 场景唯一 layout-dirty 到 `BlueprintNavigationView`；容器默认 invalidation 将子画布 paint dirty 误升为 Layout。
- 导航容器明确 Slot，并仅报告自身 Paint/Clean，子控件按现有遍历报告各自 invalidation。新增“canvas paint 不使导航 layout invalid”回归 1 通过，`current-navigation-paint-invalidation-gate.log`。
- 修改后真实 Metal Debug 离屏测试启用 CPU 预算断言通过。三个场景 layout pass / retained geometry rebuild / retained upload 均为 0；CPU P99 9.40 / 9.35 / 8.96 ms。GPU complete 端到端 P99 18.95 / 19.11 / 23.97 ms，未开启全端到端预算，不冒充 GPU timestamp、Release 或窗口帧率。报告 `current-pan-navigation-fixed/report.json`，日志 `current-pan-navigation-fixed-gpu.log`。
- GPU 截图同时发现左侧 Hierarchy 行穿出 section 边界。已证实内部 ScrollView 有 clip，不能简单归因于无 clip；剩余 slot 分配与旧 arrange 调用需要窄修及重新截取，尚未视觉关闭。
- 导入作者视图底层已独立提交 `76441c4d`，356 通过、0 失败、1 忽略；前端与统一图标提交 `aeae2d87`。App 作者接入/剩余修复仍保留未提交，未推送。

### 第三次完整 App 门禁通过

- 当前 App lib 868 通过、0 失败、25 忽略，740.66 秒；恢复提示 integration 24 通过、0 失败。第三次 all targets 所有执行 target exit 0，日志 `current-app-third-integrated-all-targets.log`。嵌套 socket 子进程的 1 项结果属于父用例，不重复累加。门禁采用测试产物对应的源码；随后仅增加显式 trace 的 slot 诊断，不改普通运行行为。
- 剩余三项 full-suite 竞争的最新定向联验连同导航容器为 4 通过、0 失败，`current-final-three-races-focused.log`。新 Scene 材质等待保留完整原 batch；Spatial 冷 owner image 的三个不可变元数据阶段有界退避，冻结目标与游标不变。
- Shared hierarchy 及 Blueprint frontend 全 targets 267 通过、0 失败、1 忽略，`current-hierarchy-slot-callers-all-targets.log`；真实 Hierarchy exact Slot 回归通过。
- Shared ScrollView exact Slot 修正后截图仍穿出，不能记作视觉通过。真实 metrics 明确 Hierarchy/viewport y=197.57..608.57，而节点库 section 标题约 y=523、palette viewport y=595..978，外层分配给 Hierarchy 的 slot 超出 section；模板剩余高度约束待窄修后重新截图。
- Native 窗口操作仍等待独占验收窗口许可。当前 Metal 离屏截图和真实输入/Command 自动化不能替代原生窗口最终操作，也未宣称 Web 浏览器运行通过。

## 2026-10-09：恢复推进后的最终层级布局验证

- 原生层级实际 slot 下边界从 y608.57 收回 y516，位于节点库标题之前。使用图目录 VBox 已有四边 padding 的精确 Slot 路径，Hierarchy 使用 grow=1/min-height=0/stretch 获取剩余高度，不裁掉节点列表或猜测固定标题坐标。
- 新 Metal 离屏截图 `resumed-layout-gpu/captures/fit_200_visible.png` 已查看：原 Print String 行不再覆盖节点库标题和搜索框。截图是实际 GPU 输出，不是原生窗口操控证据。
- 本次 CPU 预算实测失败，`resumed-layout-gpu/report.json` 与 `logs/resumed-layout-gpu.log` 保留：fit CPU P99 10.482 ms、one-to-one 9.915 ms、mouse drag 10.001 ms。三个场景 layout pass / cached geometry rebuild / retained mesh upload 都是零；不修改 10ms 阈值、不以以前一次通过覆盖这次失败。
- 源码未增加性能或布局旁路；后续 Release profile 需独立验证。最后模板改动不回写作品文档，未影响既有 Core/Command 状态合同。
- 继续保留原完整门禁 868/0/25 + 恢复提示24/0。新模板相关 GUI 调用方门禁、wasm/fmt/docs/diff 检查分别记录 `resumed-layout-callers.log`、`resumed-layout-wasm.log`、`resumed-fmt.log`、`resumed-docs.log`、`resumed-diff-check.log`，不冒充重新运行全量门禁。

### 正式优化 profile 与 App 阶段提交

- App 已提交 `72f7c8fd`：`统一编辑器内存作者接入并收敛蓝图交互与恢复`，91 文件；没有推送。提交保留完整作者接入、增量回执、独立发布与恢复及对应回归，不只提交测试期望修改。
- 最后布局相关调用方 62 通过、0 失败、5 忽略，`resumed-layout-callers.log`；Native/wasm 编译与 fmt/docs/diff 检查通过。此前完整 App 868/0/25 与恢复24/0为独立证据，不将定向通过按减法算全量。
- 正式 `perf` profile（inherits release）CPU预算门禁通过，360 samples/场景，`resumed-perf-profile/report.json` 与 `logs/resumed-perf-profile.log`：CPU P99 1.561 / 1.858 / 2.924 ms，布局次数均0；输入到GPU完成 P99 10.923 / 8.579 / 10.105 ms。未开启端到端10ms门禁，保留其两个超阈值事实，不声称窗口/vsync验收。
- 用户已授权独占原生验收窗口。旧验收实例通过正式菜单退出，原PID退出已确认；新验收包在 `NativeFinalAcceptance-20261009/Cell Editor.app`，bundle `dev.cell.blueprint-final-c03e`，build metadata HEAD=72f7c8fd、source_dirty=false、实际启动独立 NativeIntegrated.cell。当前新窗口已读取；后续折叠/提取/路由与冷重开仍需实际操作，不因成功启动宣布完成。

### 原生交互发现的自动保存历史问题（2026-10-09）

- 独立窗口接管获得用户明确批准。当前验收包基线为 `72f7c8fd`，正常退出旧实例后启动；实际完成布局预览取消、折叠组进入/退出、双击连线创建路由与拖动、从数据折叠组右键提取纯函数、函数树与签名/可见性查看。
- 原生路由拖动后 Undo 的 Redo 入口短暂出现又被自动保存清除；画布未恢复旧位置，未将其记录为通过。定位到自动保存插入 UndoSave 检查点，Undo 后自动保存又补回检查点。
- 用户批准策略：自动保存只发布版本、不占作者撤销步骤；手动保存保留原 UndoSave 检查点。新增类型化 `ProjectSessionSaveHistory::{Checkpoint, Preserve}`，共享 Core 与 Desktop/Web 使用同一冻结发布实现，后台保存明确选择 Preserve，不通过标签推断策略。
- 保存时同步既有历史中的保存元数据，保持 Command ID、原作者效果、映射、权限需求与 Undo/Redo 分支；不放宽 WorkingCopy/Revision 检查。恢复同一未知写结果同时核对原历史策略，不改策略重试。
- 初始定向复现用了手动 Save，不能按旧 UndoSave 合同断言一次撤销位置；随后改为真实 idle 自动保存。该回归先失败，元数据重基后通过：自动保存、一次撤销恢复位置、再次自动保存保留 Redo、重做恢复移动位置。日志分别保留在生成物根的 `logs/native-undo-publication-regression.log`、`logs/native-autosave-undo-diagnostic.log` 与 `logs/native-autosave-undo-rebased.log`。
- Core 全目标门禁：359 passed / 0 failed / 1 ignored；新增第四项后四项自动保存专题回归全部通过，覆盖 typed/byte-backed 正文、并发编辑尾部、未知结果原策略恢复和手动检查点可逆。日志为 `logs/core-autosave-all-targets.log` 与 `logs/core-autosave-final-regressions.log`，不把零测试的未启用 feature 运行当作覆盖。
- 原生 QA 新提取函数 `NativeExtracted` 为私有纯函数、0 输入/1 整数输出；原图保留 3 节点/2 连线，函数实现为 3 节点/2 连线。验收作品原有 `ImmediateVisible` 缺失返回数据连线，经实际 GUI 创建整数常量并连线补齐。主图随后能够进入运行区域并正常终止；这不代表提取函数返回值输出已经验收。
- 本阶段实际冷重开、新包 Undo/Redo、Web 浏览器交互和最终整合仍待完成，不宣称整体收口。全部可控日志、构建、独立作品及验收包继续位于 `/Volumes/App/codex/cell-blueprint-refactor`。

### 自动保存历史阶段复核与未关闭项

- 首次编辑前没有 WorkingCopy 时，直接 Undo 到 None 会错误地回读新发布的正文。首次领域编辑现将原始作者正文与最终修改一起保留在同一原子 Command/历史项中；自动发布重基后，Undo 保留确切原始正文，不分配新的历史身份、不复放命令，也不增加 GUI 独占写入路径。
- 真实默认事件节点回归先失败：author revision 已退回 0，但权威正文与投影位置仍为 `[64, 32]`；修复后两者都恢复 `[0, 0]`。新增节点与冷默认节点均覆盖自动保存、Undo、再次自动保存保留 Redo、Redo。原始诊断和修复日志为 `logs/autosave-cold-event-author-diagnostic.log`、`logs/autosave-cold-body-app.log`。
- 最新 Core all-targets：360 passed / 0 failed / 1 ignored；蓝图 App 调用方 46 passed / 0 failed / 5 ignored；三域 Session 作者调用方 14 passed / 0 failed。Native 编译、wasm all-targets 与锁定依赖的 Web 实际资源打包通过。对应 `logs/autosave-cold-body-core-all-targets.log`、`logs/autosave-cold-body-blueprint-callers.log`、`logs/autosave-cold-body-session-callers.log`、`logs/autosave-cold-body-wasm.log`、`logs/web-cold-body-final-tools-ready.log`。
- 原生窗口：旧 QA 正常退出、冷重开后仍有 4 张图；提取的私有纯函数、原 main 折叠组及 QA 修补连线保留。节点与路由的自动保存后单次 Undo、Redo 已观察到位置恢复；持久 `.bp` 逻辑内容比较保持一致，只有 presentation 变化。原始快照与比较位于生成物根的 `native-before-autosave-fix-cold-reopen.bp`、`native-history-fix-semantic-isolation.json`。
- Web 实际窗口：本机 origin `http://127.0.0.1:18761`，独立项目 `project:01a11eb7-27e1-7e93-b8d2-b499f4b7152a`（显示名称 `W`）。正式菜单创建 `.bp`、节点拖动、双节点参照下 Undo、框选折叠、显式保存、页面重载并重新打开通过；重开仍显示 WebGroup 与 2 个逻辑节点。初始化工具返回 ready=true/error=null，运行日志只有已分类的 ResizeObserver 通知。
- 全量 App 仍不得记为通过：默认并发运行 858 passed / 11 failed / 25 ignored，串行运行 866 passed / 3 failed / 25 ignored。串行剩余的 Effect binding、Spatial local target picker、UI control reference 三项隔离复测均通过，但隔离结果不替代失败的整合门禁；日志全部保留。
- 新发现的 Web 卡片/引脚绘制刷新不一致仍待独立显示层阶段处理；权威正文修复不能冒充视觉问题已解决。纯函数实际返回值输出、最终稳定整合门禁与完整 Web 组织编辑闭环尚未全部关闭，整体重构仍未收口。

### 展示层绘制回执阶段（2026-10-09）

- 自动保存历史阶段已提交为 `6f552975`，13 文件、683 插入/29 删除。未推送。
- Web 实际窗口曾出现移动后引脚位置已更新、卡片仍留旧位，清除选择后才更新。新增回归复现：CPU paint 后作者 epoch 更新，随后 mark_clean 错把新 epoch 视作已绘制，返回 Clean 而不是 Paint。
- Blueprint View 现仅在 render 中记录实际绘制的 epoch，mark_clean 不再确认未绘制的作者刷新；新增晚到 epoch、下一次绘制变为 Clean 的回归。改动局限于 Blueprint 展示层，不修改 Project、Undo、正文、GUI Command 或通用 EUI 布局。
- frontend/shared all-targets 268 passed / 0 failed / 1 ignored；App 蓝图调用方 46 passed / 0 failed / 5 ignored；wasm all-targets 通过。日志 `logs/late-blueprint-paint-epoch-before.log` 保留失败，`logs/late-blueprint-paint-epoch-after.log`、`logs/paint-epoch-frontend-all-targets.log`、`logs/paint-epoch-app-callers.log`、`logs/paint-epoch-wasm.log` 保留修复与调用方结果。
- 最新原生包与 Web 实际构建完成后，Web 单节点移动不再需要额外清除选择，卡片、标题、引脚一起移动；单次 Undo 同步恢复，原生移动及撤销也保持一致。重开 WebGroup 已观察到名称和 2 名成员保留。
- 正式 perf profile、200 节点/199 连线、360 样本/120 warmup，CPU 预算开启后 1 passed。三场景 CPU P99 为 2.537/2.807292/6.000917 ms；layout_passes、cached_geometry_rebuilds、retained_mesh_uploads 均为 0，作者上下文、文档、图和历史投影不变。报告 `paint-epoch-perf/report.json`，日志 `logs/paint-epoch-perf.log`。
- 本次 input-to-GPU-complete P99 为 17.183667/10.627875/14.543167 ms，未开启端到端 10 ms 门禁，也未满足该目标；不能以 CPU 通过宣称实际显示/vsync 或端到端延迟通过。旧 Debug 和两轮 App 全量红色记录继续保留。
- 整体仍需关闭最终 App 稳定整合门禁及剩余运行输出验收，当前不标记重构全部完成。

### 最终读取边界与验收收口（2026-10-09）

- 多轮全量门禁暴露的 Busy 不是权限失败或作者冲突，不能据隔离通过直接忽略。修复 Blueprint/Spatial Ready/Scene scalar 的原基线只读校验退避；Scene author 正文前后的游标校验使用共享 Project 读取重试，App 原工具委托同一实现。成功的正文不因末尾游标 Busy 而重读。
- Undo/Redo 在恢复读取暂占资源门时保留已确认作者视图的原游标，Worker 仍在原来源、原发布基线下准备和接受；没有等待后悄悄换游标，也没有重试未知写结果。初始确认缺少作者租约时仍拒绝。
- 验证装置同步正式协议：嵌入式 Logic 等待作者就绪，控件引用的纯游标查询有界等待；关闭重开消费正式关闭流程；提交姿态测试使用写者屏障，不依赖异步写入快慢。权限/冲突/历史/正文断言保留。末尾游标回归明确校验 3 次游标查询、1 次正文读取。
- 最终 App all-targets 成功：lib 869 passed / 0 failed / 25 ignored，恢复提示 integration 24 passed / 0 failed；Bridge/Main 空目标为 0。嵌套 socket 子测试包含在 lib 内，不再额外计数。日志 `logs/read-finish-app-all-targets.log`，lib 890.21 秒、integration 7.85 秒，完整命令退出 0。
- 共享读取阶段 Project all-targets 362 passed / 0 failed / 1 ignored，Scene all-targets 191 passed / 0 failed；wasm all-targets 通过。日志 `logs/shared-read-project-all-targets.log`、`logs/shared-read-scene-all-targets.log`、`logs/shared-read-wasm.log`。前述并发 11 失败、串行 3/5/2 失败及所有专题原始记录均保留，不改写成通过。
- 原生完整人机作者闭环：正式菜单建 `.bp`，默认节点首次移动、自动保存、Undo/Redo；区块折叠与边界数据连线；双击路由、拖动、Undo/Redo；函数/变量声明树与属性；保存和冷重开。新文本区块 RuntimeMessage 经右键提取为私有纯函数，并以其返回值连接 Print String。实际运行显示 `ExtractedFunctionOK`，停止后输出面板保留；正常退出、冷重开同一文件再次运行，仍显示该值。主图 3 节点/2 连线、函数实现与签名保留，保存文件字节比较不变。快照 `native-function-output-before-reopen.bp`/`.json` 位于生成物根。
- Web 实际人机闭环：已建独立 IndexedDB/OPFS 项目，正式创建/打开 `.bp`、移动、Undo/Redo、框选/折叠、显式保存、reload 后重新选项目打开；WebGroup 2 名成员保留。最新绘制修复后，移动卡片、标题、引脚同步刷新，无需清除选择；晚到绘制回执不修改作者事实或布局权威。
- 实施与上述回归/窗口检查完成，交付用户统一验收；不把忽略的 GPU 测试、未做的全平台设备验证或端到端 10 ms 延迟目标冒充通过。CPU 门禁与实际窗口证据分别记录，端到 GPU 完成的 P99 尚未满足 10 ms，作为后续性能专项而非隐瞒。未推送，按阶段独立提交。

## 函数接口节点与原生验收收口（2026-10-10）

本次函数子图工作已完成代码实施、编译和独立原生运行验收；用户最终验收仍独立于内部验证。

- 新建／抽取函数统一为一个 FunctionEntry 和一个 Return；输入参数是入口输出，返回值是返回节点输入，引用同一函数声明和稳定 PortId。
- 入口／返回由函数声明管理，普通新增、删除、复制、禁用与独立签名改写不能破坏接口结构；位置仍属于表现编辑。
- 图试跑先计算当前事件入口的执行／数据依赖闭包，再纳入实际本地函数调用；未调用的不完整函数不阻止主图。完整编译保留全图检查。
- 必需数据输入缺失的运行诊断显示资源、函数／图、节点与引脚名称，不再只显示内部 ID。
- 用户明确不保留旧蓝图兼容：阶段 1／2 的升级命令、参数节点迁移及升级按钮已在阶段 3 移除，旧事件入口不作为函数入口编译。未自动删除旧文件。
- 修复参数行空白布局，以及新增参数／返回值忽略所选类型的问题；多参数接口高度使用画布实际引脚间距。

### 提交与自动化证据

- `53a823b1`：函数接口作者结构与可达试跑编译。
- `432e919e`：函数面板与接口节点保护。
- `c09cb53c`：移除旧函数兼容及升级路径，修复参数行布局；原生验收执行代码基线。
- 当前领域 all-targets：219 passed / 0 failed / 3 ignored；前端 all-targets：242 passed / 0 failed / 1 ignored；宿主函数用例：2 passed。
- 旧入口拒绝与函数结构专项：4 passed；可达试跑专项验证了未调用函数排除、实际调用后的具名缺失引脚错误。
- 原生打包、wasm all-targets check、fmt 和 docs 检查通过。没有重跑整个 App 的全量测试，也未将 wasm 检查视作浏览器运行验收。

### 独立原生操作与保存重开

通过真实界面创建 `New Blueprint 3.bp` 与公开纯函数 `EchoText`，一个文本输入、一个文本返回值。
函数体只有入口／返回两个节点，保留执行线并将入口参数直接连接到返回值；没有内部常量或独立参数读取节点。
主图包含 Event BeginPlay、Print String、函数调用、文本常量四个节点及三条连线。

QA 窗口操作期间出现外部编辑，主图连线和测试文本被修改。经用户明确确认，沿用当前内容继续验收，没有覆盖这些编辑。
文本参数为 `Hello Cell  你你你你你`，打印节点默认文本仍为 `Hello Cell`。
实际试跑以及正常退出应用、冷重开后的再次试跑均输出完整参数文本，证明实际参数经过入口和返回节点，而非默认值假通过。
冷重开后主图保持 4 节点／3 连线，函数体保持 2 节点／2 连线，文件为 Clean。

重开前快照与重开后文件 `cmp` 成功，SHA-256 均为：

```text
51be2319828a10b314aefcf8a8f0eebb5949a4a1e92429d302ed1e4cce0fa25b
```

生成物统一位于 `/Volumes/App/codex/cell-blueprint-refactor/function-interface-20261010`：
原生包、阶段日志、`new-function-before-reopen.bp`、函数体截图及冷重开输出截图。
最终窗口停在函数体、签名面板与运行输出同时可见的状态。没有改动用户的 QA3 项目。
更新应用签名引起的 macOS 外置卷授权阻挡曾出现，用户授权后完成了最终冷重开验收；没有修改系统安全策略。

### 折叠区块输入／输出接口验收（2026-10-10）

本阶段为折叠区块增加两个固定的边界显示节点，不新增运行模板、函数或第二套连接。
输入／输出均映射真实 NodeId、PinId；执行与数据 Pin 保留原类型，输出允许零到多个。
已有跨边界连接自动纳入接口，主动暴露通过原 `blueprint.organize` 的 `SetGroupPin`
命令执行，成员、Pin 身份和预算原子校验。取消主动暴露不删除已有逻辑连接。

- `GraphPresentation.group_pins` 持久保存稳定引用；展开、删除成员／Pin、抽取和整文档
  身份重映射分别清理或转移引用，不将边界显示节点写入执行图。
- 内部选择真实节点后，右键菜单可添加／取消输入与输出 Pin；父图卡片接口命中和接线
  复用普通 Connect Command。未连接参数通过菜单绑定内部真实 Pin，不支持独立于真实
  Pin 的任意参数声明，也不通过内部边界卡片的新建运行节点改写图。
- 绘制、父图 Pin 命中、内部跨边界 wire 与自动适应视图共享投影；跨边界路径不沿用
  父图路由点。接口几何变化使线缓存失效，标量属性更新仍复用原缓存规则。

自动化与构建证据位于 `/Volumes/App/codex/cell-blueprint-refactor/collapse-interface-20261010/logs`：

| 门禁 | 本次结果 | 日志 |
| --- | --- | --- |
| 三个受影响包全部目标，启用 `blueprint_editor/memory-first-authoring` | 471 通过，0 失败，4 忽略 | `affected-all-targets-fixed.log` |
| 混合三个数据／执行输出专项 | 1 通过；只增加测试，不再修改执行代码 | `multiple-outputs-fixed.log` |
| App 组拖动、Busy、删除与撤销回归 | 1 通过，893 筛除 | `app-host-group.log` |
| Blueprint Editor／frontend wasm 全部目标检查 | 通过；非浏览器运行验收 | `wasm-check.log` |
| 原生验收包构建 | 通过 | `native-package.log` |

初次编译缺少 `GroupPin` 的 editor 导出、共享测试模块类型路径与多输出测试的类型限定，
均已修正并保留原失败日志；最初 frontend 筛选匹配零用例，不计为通过证据。
环境检查确认正式 EUI 字体实体化；无关 Arena／export LFS 资源缺失未在本阶段修改。
本阶段没有重跑完整 App／workspace 测试，也没有进行浏览器、Windows 或 Linux 运行验收。

原生验收沿用独立 `NativeAuthoring-20261008` QA 项目，新建 `Content/New Blueprint 4.bp`，
未操作 QA3。实际 GUI 完成以下行为：

- 从正式节点库创建节点、连接执行线并折叠 Print String；内部显示一个执行输入与零输出。
- 主动暴露 In String 数据输入和 then 执行输出；内部显示两个输入与一个输出。
- 一次撤销只移除最新暴露的输出，输入及原连接不变；重做恢复输出。
- 从父图字符串常量连接卡片输入，再将卡片执行输出连接到下游 Print String。
  原图最终只有四个真实节点、三条真实连接，接口保存两个真实 Pin 引用。
- 实际运行和冷重开后运行均按顺序记录 `Collapsed Interface OK`、`After Group`，
  区块内部 Print String 的默认文本仍为 Hello Cell，证明数据由父图真实连线传入。
- 第一次冷重开字节不同来自用户调整排版，用户已明确确认沿用，不覆盖这些编辑。
  以该排版建立新基线再次正常退出、冷启动、打开资源，文件字节逐一相同。
  前后 SHA-256 均为 `4fa87061eb3347ed8689fc7428e2b176f7539ceca12f7783409cc30359861ca2`。

截图与字节快照同在本阶段生成物目录：`interface-after-redo.png`、
`parent-execution-log.png`、`cold-reopen-interface-and-log.png`、
`user-layout-before-reopen.bp`、`user-layout-after-reopen.bp`。
验收包继续使用 `function-interface-20261010/native/Cell Editor.app`，是提交前同一执行代码
构建的包；后续仅补测试与本文记录，不将包的旧基线／dirty 元数据冒充提交后的干净构建。

已观察到父图卡片标题／Pin 标签拥挤、执行 Pin 标签为空，以及 Print String 底部 Key
与内联文本重叠；这些视觉项未在本阶段扩大修复，不将功能与持久化通过表述为全视觉收口。
本阶段保留用户当前排版，原生窗口停止运行并打开该 QA 蓝图，供用户继续检查。
