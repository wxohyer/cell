# Cell Editor CLI 与 GUI 共用架构

原稿日期：2026-10-18。状态：**V1 架构基线；V2 已完成 C1/C2/C3 的已记录范围，C4a/C4b 已完成本轮 macOS 验收；C4c 已完成本轮macOS作者等价与Inspector重开范围（提交f75fe4ba）；C5a本轮macOS Saved/D5/GUI发布交付验收完成；C5b本轮macOS生命周期/Settings/资源交换与GUI正常退出、镜像/正式冷开后态验收完成，旧live状态读取限制保留，代码与本轮验收记录纳入同一个独立提交**。
用户已确定两种模式都要支持，并要求 CLI 和 GUI 共用 Command 与项目会话能力。
当前实施边界以[阶段计划 V2](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-editor-cli-plan.md)为准，
实际实现和验证见[阶段记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-editor-cli-progress.md)。

2026-10-20 新增[Agent 接入设计草案](cell-editor-cli-agent.md)与
[独立实施计划](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-editor-cli-agent-plan.md)，用于下一轮能力增强；
不改变下文历史阶段与当前已实现接口的边界。

2026-10-19 衔接：用户已批准独立 Cargo package `app/cell_editor_cli`；C1 仅接已有 GUI
的只读查询与 operation 观察，不开放作者写入、MCP 或独立项目 Session。
新基线已具备共享 Publish/Player/纯编译器，差异见[源码重审](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-editor-cli-review-2026-10-19.md)。
下文保留 V1 源码审计及目标合同；其中全面抽取 application service、再次拆运行内核等旧路线
不作为本轮任务。C2 的实际 API 与协议升级单列如下，后续仍按现行计划逐阶段验收。

源码基线：`9649448fbc84302b27eb46522d8642b95018fe01`，工作树
`/Volumes/App/worktrees/05de/Cell`，审计开始时 detached HEAD、工作树干净。
本文历史基线部分的“现有”来自当时源码走查，不代表当前构建或运行验收。
独立只读 Host 的实际边界见下文 C3，长寿命独立作者接入见 C4a，完整关闭/恢复见 C4b；当前命令以
[CLI README](../../app/cell_editor_cli/README.md)及阶段记录为准。

## C2 当前最小接入（2026-10-19）

本节描述 C2 实现边界，验证状态见 [C2 记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-editor-cli-c2-evidence.md)，
不将后文 V1 全面拆分方案当成当前目录或已验收能力。

- `cell_editor::session_api::configure_product_session(&dyn ProjectSessionPort)` 共享唯一的十个
  Adapter 和 main entrypoint policy；GUI 原注册点薄委托。`main_entrypoint_policy()` 同供 GUI
  入口选择使用。Session/Provider 继续拥有权限、正文、作者模式、恢复与租约。
- 默认 `memory-first-authoring`（包含 `memory-authoring-test`）下的 `inspect_authoring_capability` 返回 Session/PublishedOnly/ReadOnly
  与真实 cursor；只有显式 Unsupported 且无 author cursor 才降为 PublishedOnly。
  Busy、权限、恢复和未知错误保留原 Session，由原 Host 调度处理。`check_session_fully_published`
  对确切 ProjectId/cursor 查询，只有确定 fully published 才允许原退休流程继续。
- automation `AuthorContext` 公开 `host_startup, session_generation, project, published_revision,
  author_cursor`；作者读取在相同 SourceLease 前后复核后将 context 放入原结果对象。
  Prepare/Apply/SaveAll/SaveDocument/History 必须使用单层 `Request::Checked`，原 engine
  原子校验 context 与 Session 对象、原 opaque plan 和授权。旧弱写 fail closed。
- Host 的分类准入区分 author query、author write、save/history 与 author freeze。
  apply 按原 opaque plan 的操作分类，Undo 等计划不额外叠加通用 AuthorWrite gate；
  原 Run Start/TestUi 在 admission 与 preflight 完成时复核 author freeze。SavedPublication
  仅为 HostAdmission 预留字段，本阶段没有新增发布入口。GUI 把原 Draft/未决操作条件
  传入共享门禁，CLI 不读取 Widget、不强制结束 Draft。
- `automation::transport::AutomationTransport: Send` 只提供 instance 与非阻塞接收；Unix Server
  实现该 trait。trait/opaque Incoming 可参与 wasm 编译；具体 InProcessTransport/Client/
  PendingResponse 和工厂仅 Native 提供，避免 Web Envelope 的 Rc::Weak 被误当跨线程 Send。
  可信 Native Host 可将有界 `InProcessTransport` 注入 `Automation::with_transport`，
  使用同一个 engine、prepared/operation registry、回执消费与预算，不复制执行器。
  进程内 client 不提供远程认证；组合根须先认证，再允许入队。
- 独立 CLI 保留 C1 读命令，增加能力协商后的 checked prepare/apply/save/history。
  原 Bridge/MCP 名称和 reply v1 保留，作者输入新增 expected_context；旧脚本需按
  [自动化接口](../../app/cell_editor/docs/automation.md)升级。当前格式基线仍为 1。

这些变化没有新增跨 crate 依赖边，没有完整搬迁 Controller，没有建立 `application/` 或
`headless/` 全套服务。in-process 证明的是原 engine 可换传输；本阶段 engine 的 Unix cfg
继续保留，Windows/Web IPC、独立打开项目和 serve 在 C2 均未交付；后续 C3 接入见下节。

## C3 独立只读接入（2026-10-19）

本节描述 C3 已实现的独立只读范围；本轮 macOS 测试、真实运行与限制见
[C3 记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-editor-cli-c3-evidence.md)，不代表独立可写会话或所有平台已完成。

独立 CLI 使用 `--project PATH [--source author|saved]`，默认 author，与 `--instance` 互斥。
Native `LocalTransport` 延迟经 `DesktopProjectStoreProvider` 打开 ReadOnly Session，再调用
原 `session_api::configure_product_session`；不构造 ProjectController、Browser、Widget 或
Workbench，也不初始化窗口、GPU/音频设备。CLI 仍继承 Editor 的 GUI/渲染依赖闭包。
查询调用原 Session ports 与领域 Adapter，不复制正文、目录、权限、Revision 或历史权威。

Host 成功对象标明 `host_kind=headless_read_only`、`access=read_only`、
`author_mode=read_only`、实际 `source` 和完整同形 AuthorContext。只读访问与作者数据来源
分别表述：author 可见正式 Provider 打开时保留/恢复的 retained author root，不能看到另一
GUI 尚未落盘的内存尾部；saved 从最后 Published 根读取，不混入未保存 metadata/main。
新进程的 context 只属于该 Host/Session，不能把它当作下一进程仍持有的 prepared/operation 来源。
本地领域 DTO 清除作者 operations/affordances；实际只读能力不因底层 Adapter 具有写 schema 而扩大。

D4 在 `ProjectSessionQueryPort` 增加窄 `query_saved_assets`、`query_saved_domain` 与
`query_saved_entrypoint`，返回已有有界 DTO。Desktop/Web 显式实现，Remote/未实现 Provider
默认 Unsupported。保存根提供内容，当前 Principal/策略提供授权；不序列化内部 Catalog。
资产分页绑定来源、访问模式、Principal、当前策略、筛选条件和 ProjectRevision；ReadOnly
绑定已核验的不可变 Head，可跨新进程继续分页，可写 Session 另绑定 epoch。领域正文和依赖
选确切保存版本；首尾核验 Published Revision/Head 和作者游标，来源变化失败，不拼接跨根结果。
ReadOnly 从打开到读取均校验实际加载的确切 Head 字节，保证权威映像一致；同一
ProjectRevision 下 retained author root 变化仍返回冲突并要求重开，不能用旧 Session 配新 Head。

C3 只开放状态/能力/资产/领域/入口查询；原 document query 在读取所选文档时，沿
Adapter 执行正文、引用、领域关系和存储对象完整性校验，不提供整个项目/发布包验证结论。
checked 作者写、保存/历史、operation、runtime、view 与生命周期不在独立模式开放；CLI
在打开项目前拒绝它们。`--session` 和 `session serve` 仍属于 C4，长期 writer、恢复 flush、
关闭与双模式编辑等价尚未由本阶段实现。连接 GUI 的 C2 checked 合同保持原路径。

## C4a 长寿命 writer 接入（2026-10-19–20）

本节描述 C4a 当前接入，实际门禁和候选身份见
[C4a 记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-editor-cli-c4a-evidence.md)；完整关闭/恢复及 batch/三域等价
分别归 C4b/C4c，不能由本节说明推导验收完成。

`cell_editor::headless::HeadlessHost` 经正式 Desktop Provider 打开 Writable Session，调用
同一 `session_api` 产品装配与 authoring capability 检查；不构造 ProjectController、Browser、
Widget、runtime、GPU 或音频 Host。无窗口 loop 泵入原 Automation engine，使用原 prepared/
operation registry、完整 context 和原 Command/Session save/history。GUI/Headless 的本地
delegation 规则共用窄 `automation::authorization`，Session 仍独立核对授权和来源。

Native 原 Instance v1 增加明确 headless 元数据：`host_kind:"headless_session"`、ProjectId
与 writable；GUI 默认字段省略，保留原序列化形状。`instances`/默认选择只枚举 GUI，
`session list` 只枚举 headless，`--session` 选择确切启动 ID 并复核 attach 回来的同一
Instance。项目路径、PID 或旧启动 ID 均不能代替活跃 Host 身份或正式 writer lease。

原 Controller 的恢复调度器提升为共享 `session_recovery_host`，GUI 与 Headless 继续使用
同一调度协议；恢复帧、cursor、ack 和发布权威仍由 ProjectSession 管理。Headless 逐项消费
原 completed receipt，用实际接受/发布回执推进同一恢复调度，不从冷 cursor 猜测保存前缀。
默认显式 save 发布、后台恢复 flush；这两者不能合并成“apply 已耐久”的结论。

SIGINT/SIGTERM 只请求停止，Host 先关新作者准入、排空原写结果和恢复 I/O，再核
`check_session_fully_published` 的确切项目与 cursor。未发布目录/设置、未知写结果或失败
保留原 Session 和 endpoint，允许客户端继续查询/保存；不直接 drop 写 future，不以 dirty
文档列表代替完整发布证明。C4a 只包含该保护，C4b 才验收完整 close/save/discard/recovery。

## C4b lifecycle 与恢复接入（2026-10-20）

本节记录当前源码接入；测试、实际运行、最终候选与限制见
[C4b 记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-editor-cli-c4b-evidence.md)，不回写 C4a 历史验收。

Core `query_session_lifecycle` 按当前 Principal 与精确 project/revision/edit cursor 返回
accepted cursor、实际 saved-through/recovery-synced 和 unpublished/fully-published/
in-flight/uncertain/recovery-required。Host 只投影这些真实值，不用 elapsed time、局部
Document save 或 dirty 文档列表建立新的完整发布判据。
Document save 的 saved-through 等于冻结 cursor 也可能只是已耐久作者根，仍包含其它 active/
tombstone dirty 正文；不表示全部字段都有 saved AssetRevision。Settings scope 可保留旧 prefix。
完整发布另外核所有 active/tombstone copies 与未知屏障，不改已有 Document save prefix 语义。

显式项目级 discard 是原 `DiscardAllSessionEdits` Command，在原冻结 SaveFlight lane
准备/发布/确认结果；保存基线选确切 Published Catalog 与 saved AssetRevision，局部保存
retained 的其它 dirty bytes 仍是作者状态。真实成功后清除整个作者历史并创建新 epoch；
fully-published no-op 保留历史/cursor。未确定发布保留原冻结请求、候选和 Session，由
existing-flight-only reconciliation 查询确切旧/新 Head，不能换 ID 重新发布或删除 sidecar。
Core 完整合同见 [AcceptedRoot API](../../project/docs/accepted-root-commands.md#exact-lifecycle-status-and-explicit-project-wide-discard)。

原 automation 增加 Session status、Settings save、discard、close、正式恢复候选及明确
restore/reconcile。生命周期写使用单层 Checked 与原 context；restore 的候选原样保留
epoch/Head/path/sequence 身份。reconcile 指向原 operation 与原 context，建立自己的回执
并在确定结果时更新原未知 save/discard/restore 回执，不再执行一次原写入。`session close` 只在完整 Published
且原操作已排空时确认，Host 在该终态交付后才释放；该能力没有自动 save/discard 语义。

Native ingress 使用 5 秒绝对 frame deadline、100 ms 有界 read slice，在读取前后复核
pause generation；关闭暂停后重新恢复准入也不能让旧未解码帧入队。已准入队列与原作者
future 仍排空。此修复对应 C4a 已记录的 predecode trickle 限制，本轮 C4b 的测试与真实 socket
现场已独立验证，范围和测量见本阶段记录。

## C4c batch 编排（本轮macOS作者验收完成，2026-10-20）

C4c 当前仅在 CLI 前端编排原 Request/回执与显式结果依赖，不新增领域或作者权威。
batch 目标一次固定原 Instance 与逻辑 ProjectId/session_generation；discard/restore 的合法
作者 epoch 变化不误判为换 Session，但后续请求仍要保留其真实新来源。首错停止、完整成功
前缀、完整 Diff/分页、新 ID 双射、保存重开及新构建 GUI 打开 headless 作品均单独验收，
本轮已核门禁见 [C4c记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-editor-cli-c4c-evidence.md)。实际152项完整比较、
139个非基线ID双射与三份saved-body/DTO独立复核通过；解锁后五张作者/Inspector原图、
同签名App新受控冷开及wait0/端点退休均已取得证据。UI Canvas未显示Label文字，Scene
为空Entity，旧PID21438的exit保持unknown；不把作者重开验收扩为RuntimeUI/mesh/声音。

`batch.rs` 拥有严格 `cell.automation_cli_batch` v1 输入、显式引用更早步骤的结果与字节预算。
共享 `read_input` 保留 JSON 大小/重复键/深度检查；完整 literal Request 连接前预检，动态
模板只预检与结果无关的 method/引用结构，构造后走原 `decode_request_value`。不新增领域
schema。普通单命令与 batch 经同一 `execute_request` 能力协商、transport 和原 operation
等待；绑定只填缺失对象字段，不刷新旧 context、不构造或重发 opaque plan。

结果空间在下一步之前预留完整最大原结果，保留每步原 `CliOutcome.value`、完整 Diff 与
未知/已知 body-omitted 证明；首个非零退出码停止，先前成功不会自动撤销或保存。64 MiB
包含原 reply 信封预留；显式解析出的 Batch command 选择 compact human 展示，使两种
batch stdout 都遵守预算，普通单命令显示不由作者 payload 改变。batch 自己不发文件外
save，目标 Host 已配置的自动保存策略独立运行，不能混同作者 Accepted 和 Published。

C4c 的实际长会话达到原完整 receipt 容量后，CLI 另窄接显式 OperationAck：命名/raw/batch
入口均交给原 engine acknowledge，原 tombstone、容量与 Pending/Unknown 拒绝不变。
该请求属于回执生命周期，不是作者 Command，不自动确认或重放；完整结果归档与显式确认
分开，后续摘要不能作为完整语义比较或重试授权。C3 单次只读入口仍在 Provider open 前拒绝。

## C5a 保存制作与交付接入（本轮macOS验收完成，2026-10-20）

本节记录隔离实现与本轮macOS验收；正确资源新App真实菜单空闲交付、连接Checked与
LocalSaved完整包相等及受控退出见 [C5a记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-editor-cli-c5a-evidence.md)。
C4c已真实提交f75fe4ba；本私有snapshot不作为验收commit，不回填任何旧exit/失败。

App `publication_service` 统一 GUI、连接 Host 与单次 CurrentSaved 的 profile/真实 EUI/
builtin/Player 函数合同，调用唯一 `cell_publish::build::publish_saved_main`。Native/Web
raster 标签只选择制作目标，不启动运行或创建授权。标题也来自同 PR Saved Catalog，绑定
开始 cursor 与 builder evidence cursor，不能从 dirty Settings 或 cached Manifest 补值。

`RuntimePublication.source` 是 actual Frozen Saved closure 的 private non-wire metadata。
短同步 `verify_current` 不走阻塞 Explorer snapshot，经当前 manifest/cursor 与 Project
Saved 专用同步验权口，先核 project.view、再核 Saved 存在性及当前 asset.view/PR/recovery；
旧 CurrentAuthor 口不放宽。异步 `verify_saved_head` 只核原 Saved snapshot/Head 与 exact
pinned metadata/blob inventory，不读正文、不重新 freeze/compile。构造 Evidence 不是
grant，也不要求所有旧 builder caller 默认具有延迟交付能力；真正交付必须显式 fail-closed。

连接模式 ValidateSaved/PublishSaved 沿原 Checked context、SourceLease 与 operation；大包
字节不经 JSON，worker build/stage/sync 后由原 Host 安全点检查 pointer/generation/来源与
当前权限并安装，Busy 保原 candidate/Pending。原 source token 换绑取消与 close drain
继续消费已交接任务，CLI timeout 不当取消，没有第二回执 registry 或重放路径。

可信 `--project validate/publish` 只捕获该次 ReadOnly CurrentSaved，不接受客户端旧context/
body，仍委托相同 D5/交付，不新增 wire CurrentSaved。Native no-clobber 用原子安装保证，
显式 overwrite 才替换；result 保留 build report 与独立 delivery code/error/receipt，已安装
后 cleanup/fsync 失败不能写成未交付。GUI Web 下载不获得 Native filesystem 保证。

PublicationProfile、NativeOutput、DeliveryError/Receipt 与 phase result 都是原协议内部
DTO，原 PublicationReport 的 family/version 不变；SourceEvidence/新同步 Rust Port 不登记
为wire格式。本轮编译/自动/Native实际/GUI保存交付已分别取得证据；Canvas文字、
Web浏览器与声音未计通过。旧17产物/862调用/192测试保持旧窗口，不借新GUI证明回填。

## C5b 项目生命周期与资源交换（本轮macOS验收完成，2026-10-20）

本节记录已实现接入与本轮macOS有界验收，实际入口、证据和限制见
[C5b 记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-editor-cli-c5b-evidence.md)。共享 lifecycle service 只委托原
Provider/Create 与新 Session Adapter 初始化，GUI 继续原 ProjectIntent/sequence/generation，
headless 保持固定 binding；独立 open 只作原前台 serve --write 别名，不增 rebind。

glTF、`.cellfn`、`.cellpack` 沿原 Checked SourceLease、密封计划、ImportRun cleanup、
opaque prepared 和原 Apply/完整作者回执。prepare 不推进作者 cursor；Unknown 必须核原
Core 完整 edit_receipts，不能凭已发布 Head 清理或重放。 exact close 若仅排了原 Prepared
cleanup，Completed result 明确 failed/close_accepted:false/cleanup_queued:true（CLI1），
原 context 保留，排空后须显式第二次 close。ProjectIntent 在授权后、Provider callback
前拒绝 Unknown 或先清理 Known Prepared 并 Busy；换绑不是未知 import 的解决方式。资源包导出的 actual closure
证据由同次 Core 导出产生且非 wire；Saved 正文配同次当前 Catalog metadata，不能改称
C5a Saved-main 的历史 metadata 根。新 `.cellpack` 与原 `.cellapp` 各保严格输出 wrapper，
共用私有 Native 文件交付后端仍须复核原来源，包字节不进 JSON。

Settings 读取经正式 query_project_settings 返回原 whole context/manifest_hash，不在
App 重构项目设置或作者历史。以上是本轮已实现的边界，编译、自动/实际、GUI与commit
均以本阶段证据单列。C5b九组Native/全版本与GUI导入保存冷开、Busy修后两来源whole-export、原GUI Quit0和82项目文件/正式cold后态已核；原export/status FailedBusy保留，未取得live-after full status不被改写；前序C4c/C5a以独立提交完成，不由C5b源码替代验收。

## C5c 保存配方检查与渲染（本轮CLI自身范围完成，2026-10-20）

Native独立 `recipe inspect|render` 在 main 构造 LocalTransport 之前调原 Recipe Options/
inspect_recipe/render_recipe API，原 helper 管唯一只读 Provider、来源资格、预算、GPU/
OIDN与输出，不增加NativeRPC或作者写路径。仅Saved/明确项目与新output目录；job秒
参数独立于transport毫秒，原ABI/容器/依赖selector不变，不接作者参数覆盖。

RecipeExecution 将原 RenderFailure 保到 main 输出/退出；库调用者取得同取消token和原
owner，取消后继续await，不丢future/重启job/造Pending。机器结果只投影原report_path/
warnings/失败getter，正式report codec与partial/report完成标记仍原helper拥有。新
optional CLI→Storage 边只取typedCancellationToken，CLIdefault[]没有消除既有Editor
默认feature。已知≤512MiB子集与Missing限制保持；当前源码与验收门禁见
[C5c记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-editor-cli-c5c-evidence.md)。C5c自身CLI adapter测试/运行/效果门已核：
最终同源Metal双ABI/PNG/EXR与Root实际看图。Shared GUI作者/输入/preview/renderer未改，
gui=false如实保留，不追加未改GUI renderer门。最新2507/82/f9d候选完成inspect、Compact4 PNG与不覆盖，
旧双ABI/EXR矩阵保留原窗口；父C5b已提交f45a2ad9，C5c代码与验收记录按同一独立阶段提交交付；
OIDN SDK与完整RSS未证，C6运行对照/C7安装GUI链路门保持。

## C6 原运行控制与无窗口作者试跑（本轮macOS限定范围完成，2026-10-20）

共享author_run_service是原GUI作者准备closure的薄工厂：同Main/Asset/UiTest/中立
TrialSelection、freezer/compiler、显式函数grant、Scene/cache、真实EUIregistry与完整
player_input验证，不提第二VM/loader/Project权威。CLI可选runtime转Editorheadless-runtime，
默认作者查询/编辑不初始化RunUi/GPU/audio；原ApplicationRun/Player drive_frame唯一推进，
service/observe/poll为0，可消费原完成/ready续接；serve约60Hz normal固定step，不以RPC
观察增加normal模拟时间。

普通Runtime/Debug/UI/FunctionPackageExecution原plain协议保run/owner/object/grant/调试
lease，不接受AuthorContext/Checked；来源变stale仍能按原lease停止。唯一
headless_graph_trial以完整AuthorContext Checked+map-only strict7 selection接中立试跑，
GUI/MCP不advertise、内部RuntimeIntent不反序列化。实际profiles只logic/UI/Scene模型与
显式批准函数，无GPU呈现/physical audio或新helper/声音算法；privateDebug缺口明确拒绝。

机器结果保typed fault/partialtick/明确丢弃输出数及原screen/console channel，保原两效果
与顺序、不按文本去重；accepted start清队列/rejected不清，累计observe不是新delivery；原NativeSupervisor与Player只读
DrainObservation观察jobs+原execution/output credits，NoInit读取不初始化/清stickyq。
Stop/failure/failed-start保原owner到真实退休，pendinglen0不是child/reap证明，新Run不能
清隔离。原observation另投影diagnostics_total与bounded4096窗，保RuntimeError.kind、
完整typed scope/source及可空library_error.kind/code（≤256），message/field/path/reference/
private值脱敏；不改变VM阈值或debug授权。本轮macOS限定范围已验收，见
[C6记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-editor-cli-c6-evidence.md)：CLI121/132与定向CPU/helper、
旧channel四profile/Trial/UIpause/Debug、sameRun stale与shared wasm分窗记录；latched准备
revision_conflict终态保原cause、Engine成功观察瞬态策略不变。最终7d3诊断exact1/0/0及
新GUI同Run物理click/Pause/Resume/Stop、author query/20文件纯度与原Popen退出0另列，
不回填旧binary。Native CancelStart未发送及Stop当刻kill未证等限制保持；代码与记录同阶段独立提交。

## 1. 结论与范围

`cell_editor_cli` 是同一个编辑器产品的命令行前端，支持：

1. **连接 GUI**：连接明确选定的正在运行的 Editor，使用它持有的原 Session、
   未保存作者状态、Undo/Redo 和运行实例。
2. **独立无窗口**：由 HeadlessHost 经同一 Provider 打开项目、注册同一组领域 Adapter，
   持有正式 Session 并执行相同用例；无需构造 Workbench、文档 Tab 或隐藏窗口。

两种模式共用命令定义、领域校验、准备与应用、发布、历史和恢复。对同一逻辑项目，
连接模式共享同一个活动 Session；独立模式仅在正式租约允许时建立自己的会话，
不能与 GUI 同时各持一个可写权威。

V2 已批准从 C1 建立独立 `app/cell_editor_cli` package/binary，初期复用公开
`cell_editor::automation`。私有产品工厂按实际命令补最小共享出口，不全面迁移 GUI Controller，
不新建通用 Editor Core，也不再次开发 Player。独立 package 的真实依赖重量单独记录。
第一条完整交付链是“查询 → 准备 → 应用 → Undo/Redo → 保存 → 新进程重开”。
无窗口运行、导入导出和渲染随后按能力接入。

## 2. V1 源码基线的可复用能力与缺口

本节保留 `9649448f` 的历史走查；新共享模块和私有接入点的现状以 V2 计划与重审记录为准。

| 当前源码 | 已有能力 | 本次设计需要处理的部分 |
| --- | --- | --- |
| [Cargo.toml](../../app/cell_editor/Cargo.toml)、[Bridge binary](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/app/cell_editor/src/bin/cell_editor_bridge.rs) | GUI、Bridge、可选配方 CLI；Bridge 从 stdin 读 JSON，连接运行中 Editor | 没有 `cell_editor_cli`，Bridge 不打开独立 Session；现有 app 依赖包含前端、窗口与渲染 |
| [Session ports](../../project/src/session_port.rs)、[Command](../../project/src/command.rs) | 查询、Command、Adapter、外改端口以及明确错误码 | 复用正式端口，不按 CLI 再造资源规则或直接改 Content |
| [Project lifecycle](../../project/src/lifecycle.rs)、[Provider](../../project/src/store.rs) | Create/Import 的受信任 Host 命令入口；Provider 打开和发现项目 | 共享生命周期编排；保留 CreatedNeedsOpen/Unknown 等确定性差异 |
| [Controller](../../app/cell_editor/src/project_controller.rs) 的 `register_session_adapters` | 10 个 Adapter 和 main entrypoint policy 的现有产品装配 | 提取这一处注册表；Controller 还混合 Browser、选择、预览及文档状态，不整体搬进 headless |
| [Automation engine](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/app/cell_editor/src/automation/engine/mod.rs) | 原 Session 来源检查、prepare/apply、操作回执、tombstone、迟到结果消费 | 引擎持有 Unix Server、线程和 GUI Host 上下文；须拆分传输与共享用例 |
| [Automation protocol](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/app/cell_editor/src/automation/protocol.rs)、[schema](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/app/cell_editor/src/automation/schema.rs) | 统一请求与 schema，操作有容量和输入输出预算 | prepare/save/history 只公开 published revision；需要补查询时 author cursor 前置条件 |
| [run_input](../../app/cell_editor/src/run_input.rs)、[ApplicationRun](../../app/cell_editor/src/application_run.rs) | 授权冻结依赖闭包、ConfirmedAuthor/SavedPublished、共享 RunSession 驱动 | `run_compile` 的 trial context 和具体 UI/Scene Host 仍有 frontend 依赖，完整 headless runtime 需要独立阶段 |
| [配方 CLI](../../app/cell_editor/src/recipe_render_cli.rs)、[出图 Job](../../app/cell_editor/src/recipe_render_job_cli.rs) | 只读 Session、已保存配方检查、无窗口 GPU 渲染与受控输出 | 复用现有 Job；无窗口出图仍可能需要 GPU，不等于 CPU-only |

当前默认 feature 已启用 `memory-first-authoring`，Bridge 使用正式
`prepare_session_edit` / `apply_prepared_session_edit` 和 session save 路径。
实际会话模式仍以 Provider 能力和激活结果为准，不能仅靠编译 feature 推断。

[强制契约](architecture-contract.md) 和
[ADR-0030](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0030-memory-first-editor-authoring.md) 中“生产仍逐命令发布”的历史时态，
以及[早期施工记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/editor-memory-first-implementation.md)的默认关闭描述，
与当前 manifest/调用链有差异。实现以当前源和正式回执为准；新 CLI 不据旧文档强制切回耐久编辑。
本提案记录这项漂移，不重写历史验收记录。

[Native/Web 共用工具提案](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/native-web-tools-webmcp-plan-2026-10-12.md)
已经提出 tools/codec、共享执行和 Host Port。本方案沿用同一拆分；CLI、MCP、后续 WebMCP
使用同一个能力目录和执行层。该旧提案中的工具数量、作者格式数字和缺口状态须按当前源码重核。
WebMCP 外部接入不在本轮 CLI 实施范围内。

## 3. 目标调用关系

```mermaid
flowchart TB
    G["GUI：Input → 意图 / Draft"] --> GH["GUI Host"]
    C["cell_editor_cli"] --> A["连接适配：选定 GUI / headless session"]
    A --> GH
    A --> HH["HeadlessHost"]
    C --> O["独立启动：查询 / session serve"]
    O --> HH
    GH --> S["共用应用服务：用例、来源、调度、回执"]
    HH --> S
    S --> P["既有 ProjectSession ports / 生命周期命令"]
    P --> D["既有领域 Adapter"]
    P --> K["Project / db：作者状态、权限、历史、发布、恢复"]
    K --> ST["Storage ports"]
    S --> R["运行准备 / ApplicationRun + 按能力注入的 Host"]
```

图表示调用关系。GUI 与 HeadlessHost 是两种部署宿主；连接 GUI 时只走 GUI Host
持有的那一个服务实例和 Session，不在 CLI 客户端创建另一份服务权威。

### 职责与代码落点

| 层 | 拟议落点或保留位置 | 所有权 |
| --- | --- | --- |
| CLI 前端 | 独立 `app/cell_editor_cli/`（V2 已批准落点） | 参数、帮助、JSON/人类输出、退出码；不拥有作品状态 |
| 工具协议 | 重组现有 `src/automation/` 中的 tools、codec、schema | CLI/MCP 共用名称与 schema；解析后进入类型化用例 |
| 应用服务 | 新 `src/application/`，由现有 Controller/engine 提取 | 持有 Session 引用、来源绑定、调度和操作句柄；不拥有第二份文档、Revision、Undo 或 Publisher |
| 产品装配 | `application/composition` | 唯一领域注册、入口政策、内置函数目录及服务配置；GUI/headless 调用同一个 factory |
| GUI Host | 现有 `ui/`、Controller 的展示部分、frontend | Input、Draft、选择、Tab、Widget、窗口、安全点与投影刷新 |
| 无窗口 Host | 新 `src/headless/` | Provider、任务驱动、会话生命周期、关闭/信号处理和能力装配；不构造虚假 Widget 或视图 |
| 平台适配 | 现有 native transport，后续明确的平台 adapter | 实例发现、IPC、凭据、文件来源、时间/唤醒；共享 use case 不直接依赖 Unix/DOM |
| 领域与 Project | 现有 `editor/*`、`cell_project`、`db`、`cell_storage` | 原 Command、正文、身份、权限、事务、Diff、存储和恢复权威 |

共享应用服务使用 async 用例与类型化完成事件。沿用 `ProjectTaskHost` 的 Native/Web
执行模型，平台负责唤醒；GUI 安全点安装投影，headless 服务循环排空任务。
同步阻塞、socket 和信号处理留在 Native adapter，不放进可编译到 wasm32 的共享模块。

GUI 的 `CellEditorCommand` 含打开对话框、切视图、显示面板等菜单意图，不适合作为统一作品
命令格式。它和 CLI 参数都归一到现有 ProjectCommand、领域 SemanticAction 或生命周期命令。
运行控制进入原 Runtime 用例，视图操作进入 GUI Host，不能把所有操作塞进 ProjectCommand。

同一作品用例只有一条执行实现。迁移一个用例时同时切换 GUI 与 Bridge 调用方；旧入口只允许
薄委托。先从 CreateAsset、领域字段修改、Save、Undo/Redo 纵切，再逐项扩展。

### 构建边界

V2 从 C1 使用独立 CLI package，初期依赖公开 `cell_editor::automation`，仍继承 Editor
的 GUI/渲染依赖闭包；“运行时不创建窗口”不代表已实现轻量编译。
`ui_editor` 本身也依赖 EUI 的模型能力，不能用“依赖图没有任何 eui”作为粗略验收条件。
共享服务 API 不接收 Widget/Workbench/窗口对象；headless 查询和编辑不初始化窗口、音频或 GPU。

功能收敛后再按实际依赖闭包收窄 feature 或共享库。若抽独立共享库，GUI/CLI 都向下依赖它，
正式模块不得反向依赖 `app/*`；新增边要有理由并进入依赖政策。CLI 进程缩小不是另建领域模型的理由。

## 4. 会话、基线与结果合同

### 三类版本保持独立

查询结果拟增加 `context`，包含 Host 启动身份、session generation、ProjectId、
published ProjectRevision、可空 ProjectEditCursor；领域正文另带真实 document revision
和完整 SemanticRef。Host 内部继续核同一 Session 对象身份。

修改请求携带读取时的 `expected_context`。查询前后复核同一个上下文；分页期间上下文变化
应返回冲突或要求重新查询，不能拼接跨版本结果。prepare 必须检查这份读取基线，apply
再检查原 opaque plan 的来源、权限、影响范围和有效期。缺失必要游标不能被“当前最新游标”补齐。

现有 `SourceLease` 已保护 prepare→apply，但捕获的是处理 prepare 时的 author cursor。
只补 CLI 输出字段而不修公共请求和 Host 校验，仍无法保护 query→prepare 的并发窗口。
该缺口必须在独立可写模式开放前修复，并由 GUI/CLI/MCP 共用。

`prepare` 只产生候选和完整 Diff；不会新增作者历史。未使用的计划按预算/寿命释放。
Opaque plan 留在原 Host 中，不能保存成可编辑 JSON，再跨进程当授权凭据使用。
只读模式若无法取得正式准备能力，应报告 Unsupported/ReadOnly，不临时提权执行 dry-run。

### 回执与保存

| 结果 | CLI/GUI 的共同含义 |
| --- | --- |
| Prepared / Validated | 校验或审阅完成，尚未应用作品修改 |
| AcceptedInSession | 原会话已接受；返回真实 EditCursor、Diff、History，仍可能未保存 |
| RecoverySynced（能力可用时） | 恢复材料已同步；不等于正式发布 |
| 正式保存成功 | 保留底层实际结果、published revision 和 saved_through；不能覆盖其后续 dirty 状态 |
| Rejected / Conflict / Unsupported | 具体操作未获相应成功回执，不自动换基线重试 |
| Pending / Unknown | 保留原 operation 和来源；先查回执/恢复，不重放原写请求 |

应用服务共用操作调度和回执状态机，Project 保留命令执行结果权威；transport 可以有受权限
限制的回执投影，但不维护另一套作品成功状态。关联 ID 不等于跨重启幂等保证。
复用现有有界回执、ack 和 tombstone；Unknown、不确定保存和在途写不因超时、断线或 UI 切页丢弃。
CLI 默认在有界期限内等待确定结果，显式异步模式才以“已交接”输出 operation ID。
期限结束时返回原 operation 和实际 Pending，使用未确定退出码，不自动 ack 或重发；
pending 不能显示成编辑完成。当前单次 operation.wait 上限为 30,000 ms，较长客户端总期限
只能继续读取同一 operation，不扩大服务端单次预算。

保存沿原 `ProjectSessionSaveScope` 区分 Project、Document(asset) 与 Settings。
单文档/设置保存不能顺带发布其他未保存正文；回执须表达实际保存范围与真实未保存前缀。
手动保存使用现有 Checkpoint 历史策略，自动保存使用 Preserve；UndoSave 和普通作者 Undo
保持各自现行语义，不能将 `CommitWorkingCopy`、SaveAll 和 Settings save 相互替换。

一次语义 Command 可以有多个对象修改并形成一次事务。批处理多条 Command 按实际条数进入
历史；整批原子操作需要 Project/领域提供正式复合能力，CLI 不通过循环 apply 伪称原子提交。
历史持续性沿现有 Project 规则，跨进程 opaque plan 和 GUI 临时 Draft 不持久化。

## 5. 两种模式的生命周期

### 连接现有 GUI

- 明确选择实例启动 ID；不根据 PID 或路径猜测目标，也不在连接失败后自动切为离线写入。
- 从原 GUI Session 查询 confirmed author 状态；未确认的 Inspector/Gizmo Draft 不属于查询正文。
- GUI 和外部命令共享作者操作门禁。存在冲突 Draft 时返回有原因的 Busy/Conflict；确认或取消
  Draft 仍由原交互处理器执行，CLI 不强行提交、清除或补偿回滚用户输入。
- 成功结果由原 Host 消费并刷新 Browser、文档、dirty、历史等投影；迟到回执归原项目。
- 保留当前同用户 IPC 校验和明确写委派。CLI 参数不能扩大 Host 已授予的权限。

### 独立无窗口

支持两种调用寿命，均属于独立模式：

| 形态 | 用途 | 会话寿命 |
| --- | --- | --- |
| `--project PATH` 单次查询 | 查询、能力发现、校验，以及明确来源的只读导出/渲染 | 经 Provider 只读打开，消费完整结果后释放 |
| `session serve --project PATH [--write]` | 多步编辑、prepare/apply、历史、保存、运行 | 前台无窗口服务进程持有 Session；后续命令通过明确的 `--session ID` 连接 |

首版不提供执行一次未保存编辑便销毁会话的短进程写入口。`batch --file` 连接明确选定的
GUI 或 headless session，复用同一会话顺序执行，按每条原回执推进。默认遇错停止；报告已成功
前缀和未知项，既不回滚已确认修改，也不重放整个文件。

headless serve 默认只读；`--write` 表示请求本机可写能力，仍受正式 Provider、Principal、
权限和租约约束。服务保持在前台，不自动安装常驻后台服务。客户端断开不结束会话、不丢弃在途写。

写租约被 GUI 或另一 host 占用时返回 LeaseBusy。可提示已验证的可连接实例，但不自动接管、
抢锁或回退成无锁写入。独立只读会话不共享 GUI 未落盘的内存尾部；正式读取可能恢复
Head 绑定的 retained author root，不能笼统声称“只读打开总是只见 saved”。查询需标明
author/saved 来源，所需 saved 查询若无正式端口则明确不支持，不能直接读 Content 补洞。
详见[retained-root 合同](../../project/docs/accepted-root-commands.md)。

服务复用现有恢复与自动保存调度器，由 Host 注入时间/唤醒，按实际接受、恢复同步和保存回执
推进各自前缀；恢复 flush 不冒充 save。headless 启动明确报告自动保存策略，不从 GUI 的交互
安静期推断终端调用方已经授权发布，默认仅显式保存；恢复材料调度独立保持。

关闭先消费原在途和迟到回执，再用完整 Session/cursor 的 `session_is_fully_published`
等正式证明判断能否释放；只看文档 dirty 不足以发现待发布目录/设置根或未知保存。
有未发布状态时必须明确选择保存或放弃，并通过正式 Session 合同处理，普通 close 被拒绝；
保存失败/结果未知时保持原 session、操作和恢复材料可查询。首次终止信号请求协作取消并
排空任务，不能把取消请求当作取消完成；强杀只能依赖原恢复合同，不承诺未同步尾部无损。
HeadlessHost 必须复用恢复候选发现、校验、明确恢复/放弃与外改处理，不能自动覆盖候选。

后续若增加“一次调用修改并保存”，需要单独证明失败/Unknown 时仍有可恢复的原会话与结果。
它只能是显式编排编辑和保存两步，不是把 AcceptedInSession 改名为 Published。

## 6. CLI 产品接口与能力范围

拟议命令族：`instances`、`session`、`project`、`asset`、`document`、`command`、
`history`、`operation`、`batch`、`run`、`export`、`render`、`mcp`。
领域编辑先使用 `command` 与正式能力发现，不重复硬编码整套节点/控件/实体 schema。
`--instance`、`--session`、`--project` 互斥；所需 selector 缺失或有歧义时明确失败。

以下仅为拟议使用方式，不能当作现有命令运行：

```bash
# 原 GUI 会话
cell_editor_cli instances --json
cell_editor_cli --instance <startup-id> project info --json

# 独立只读查询；显式请求已保存来源
cell_editor_cli --project <project.cell> asset list --state saved --json

# 独立可写会话，在前台保持运行
cell_editor_cli session serve --project <project.cell> --write

# 另一个终端连接刚返回的 session ID；文件内带原 expected_context
cell_editor_cli --session <session-id> command prepare --file request.json --json
cell_editor_cli --session <session-id> operation wait <operation-id> --json
cell_editor_cli --session <session-id> command apply <prepared-id> --file context.json --json
cell_editor_cli --session <session-id> project save --file save.json --json
```

JSON 模式 stdout 只输出有版本的结构化结果，日志和进度走 stderr。保留底层类型化结果，
并报告 operation、原上下文、实际完成状态、诊断及重试是否安全。退出码稳定区分成功、
输入错误、拒绝、冲突/租约、能力缺失、未确定结果、运行失败；具体数值在首阶段冻结。
帮助、工具 schema 和 MCP 目录来自同一登记，不能维护三份独立命令表。

| 能力 | 连接 GUI | 独立无窗口目标 |
| --- | --- | --- |
| 项目/资产/领域查询 | 原活动 Session | 原 Provider + Session，明确 author/saved 来源 |
| 作者修改、保存、历史 | 原窗口唯一会话 | 长寿命 headless 唯一写会话，同 Command/Adapter |
| 领域能力发现与输入校验 | 同一 schema/affordance | 同一 schema/affordance，权限/来源不同可导致可用性不同 |
| 项目创建、打开、恢复 | 原 GUI 生命周期与切换门禁 | 同用例，无文件选择器，以显式 locator/参数提供来源 |
| 导入、导出 | 已有正式用例与 Host 来源 | 同用例，文件来源通过 Native adapter 授权读取；派生输出与作品写入分开 |
| 运行/调试 | 原 ApplicationRun 和真实 Host | 先纯逻辑 profile，再接有真实实现的 UI/Scene/音频 Host |
| 配方检查与渲染 | 先保留现有已保存来源语义 | 复用既有 recipe job；GPU/OIDN 能力显式声明 |
| 选择 Tab、Inspector 输入、画布 fit | GUI 专属视图能力 | Unsupported，不伪造窗口；作品编辑仍可通过语义 Command 完成 |

capabilities 分别说明 supported、authorized、available 与原因。UI/Scene 无窗口运行没有
真实 Host 时在开始前拒绝，不用空实现吞掉效果；运行权限、函数包批准、预算和 helper
隔离继续沿原合同。Headless 编辑能力不以完整 GUI 行为模拟为前置条件。

## 7. 迁移、兼容和范围边界

- 保留 `cell_editor_bridge` 可执行入口；收敛后它是同一个 CLI/协议 adapter 的薄入口。
  入口整理保持旧参数语法、`cell.automation_cli_reply` 信封、MCP server/tool 名称以及
  原 Pending 交接/退出行为；新 CLI 的默认等待不顺带改变旧入口。公共基线合同变更另阶段交付。
- expected_context 严格化可能改变写协议。迁移必须明确 schema/协商策略，更新机器登记和
  全部调用方；旧客户端缺少必要基线时明确拒绝，不静默补最新值。保留 binary 名称不等于
  承诺旧写协议永远兼容，也不引入旧作品格式转换。
- `cell_render_recipe` 继续作为专用入口；统一 CLI 接入时调用共享 preparation/job，
  保留原来源资格、资源预算、取消、输出不覆盖和成功报告语义。
- 当前 Native Bridge 仅 Unix 非 wasm 可用。首轮真实运行以 macOS 为基准；共享模块要过
  wasm 检查，Linux/Windows 的运行和 IPC 支持分别列门禁。缺少 Windows transport 时
  明确不支持连接模式，不能由 headless 可编译推断 IPC 已可用。
- 本轮不扩展公网协作服务、远程部署、通用脚本语言、任意 Shell、整批作者事务或全 GUI 无窗口模拟。
  后续 WebMCP 使用同一共用层，具体接入按其独立计划评审。

C7 部署层只负责原 CLI/helper 字节、固定相对路径、编译 pin 和安装事务，不能成为 Project/Run/函数 grant 的权威。实际 managed_by/schema_version manifest 及 Python/Rust 自动格式覆盖范围见[发行合同](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-editor-cli-distribution.md)；最终macOS两包/受影响Native、final payload managed update与G0/G1 installed GUI同Run闭环已验收；旧OS14/Recipe不回填新包，X1/X2/公证/SDK/Native Pending Cancel/RSS等后续限制保留，见[C7记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-editor-cli-c7-evidence.md)。本次仅build-after prose，不改原source receipt或父阶段完成事实。

## 8. 完成判据

两种模式必须用真实项目完成同一套领域操作、Diff、身份、错误、Undo/Redo、保存与新进程重开。
对齐同一基线/权限/参数，随机分配 ID 按关系映射比较。GUI 连续 Draft 的 Update、取消和无变化
不改权威；确认一次事务。测试覆盖 query→prepare、prepare→apply、保存期间的来源变化、
写租约、权限撤销、断连、Unknown、恢复候选和迟到成功结果。

必须分别提供代码测试、Native/Web 编译、实际 GUI/CLI 操作与视觉证据；依赖图通过不代表
作品边界通过，纯 headless 回归也不能代替 GUI 可见更新。各阶段的具体出口见实施计划。
