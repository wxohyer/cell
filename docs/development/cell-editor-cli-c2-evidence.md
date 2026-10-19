# Cell Editor CLI C2 接入与验收记录

## 范围与基线

2026-10-19，分支 `codex/cell-editor-cli-c2`，起点 `4f7ff218`（C1 已提交）。
**C2 已完成最小 D1–D3 接入及下列实际验收**；C1 的只读产品验收保留在[实施记录](cell-editor-cli-progress.md)，
本记录不将 C1 的历史编译、测试或 GUI 现场当作 C2 验收。

C2 实施范围为[批准计划](cell-editor-cli-plan.md#4-c2最小共享接入与完整前置条件)的最小 D1/D2/D3
接入：原产品 Session 装配出口、Host 原子来源校验、请求分类准入与原 automation engine 的窄传输。
连接写命令使用原 ProjectSession/Command、opaque prepared plan、operation registry、保存与历史。
`--project`、`--session`、`session serve`、独立 HeadlessHost 与独立编辑仍属于 C3/C4。

实现/文档按 GPT-6.1 Sol 高推理分工，专属构建与测试执行者按用户要求使用低推理；模型分工
不构成任何门禁通过证据。主代理负责整合、最终证据复核与中文阶段提交。

## 实施映射

| 前置 | 最小变更与权威归属 | 当前状态 |
| --- | --- | --- |
| D1 产品会话出口 | `session_api` 共享原十个 Adapter 和 main policy；GUI 原入口薄委托；Provider/Session 继续拥有作者模式、权限与恢复 | 最小 API 与 GUI 薄委托通过定向回归 |
| D2 严格作者来源与分类 | 读取结果附完整 AuthorContext；checked 包装 Prepare/Apply/Save/History；Host 校验原 Session 与 cursor，旧弱写 fail closed | 协议/Host/公共 codec 已接线，来源与 schema/Bridge/MCP 回归通过 |
| D3 传输与原 engine | `AutomationTransport` 与有界 in-process ingress；Unix adapter 继续使用原 engine/operation/plan 逻辑 | 原 engine 的真实 Session/operation 无窗口回归通过 |
| CLI 接入 | checked prepare/apply/project save/document save/Undo/Redo；原 C1 读命令保留 | 32 个回归、真实 GUI 与最终候选 smoke 通过 |

这些出口不打开第二个可写 Session，不生成新的作者 codec，不改变当前格式基线 1。
会话装配本身不等于生命周期、恢复 flush、serve 或关闭流程完成。

## 协议与兼容边界

`AuthorContext` 包含 `host_startup`、`session_generation`、`project`、`published_revision`、
`author_cursor`。领域 query 仍返回真实 document revision 与完整 SemanticRef。
上下文来自一次读取前后的同源复核，客户端必须完整保留；不能用当前 revision/cursor 补旧请求。
真实 GUI 暴露查询复核与短暂锁争用；worker 仅对 immutable Busy 复核做有界重查，复用原
OperationContext/30 秒截止及既有有界 read backoff。不重跑已成功的数据查询、不换原 context、
不重放写。GUI delivery 复核仍 Busy 时明确失败，不能跳过验证。最终新增回归与实际 Catalog 均通过。

严格写使用单层 `Request::Checked { expected_context, request }`，内层为原 Prepare、Apply、
SaveAll、SaveDocument 或 History。读取请求不能包入 checked，checked 也不能嵌套。
缺少 context 的旧作者写必须明确拒绝；旧 Bridge/MCP 的工具名与输出信封保留，作者输入合同
随严格 context 升级，具体 schema 与错误分类以[自动化接口](../../app/cell_editor/docs/automation.md)为准。

CLI 每次发送作者请求前先要求 Host 声明 `strict_author_context:true` 和
`checked_request_method:"checked"`，旧 Host 返回不支持；不退回弱写。
查询、prepare 不改变作者权威，apply 消费原 Host 的 opaque plan 一次，并使用原计划的操作分类。
作者冻结只接入已有 Run Start/TestUi 的 admission/preflight；没有新增 CLI runtime，
SavedPublication 仍是 HostAdmission 预留字段，没有新增发布入口。
`AcceptedInSession`、正式保存、Pending/Unknown 分别保留原意义，超时与断连不触发重放或 ack。

## 验证结果

以下为本轮最终证据；仅将实际覆盖范围记为通过：

| 门禁 | 状态 | 证据位置 |
| --- | --- | --- |
| 原产品注册/作者激活与恢复 gate | 4 个定向回归通过；实际 GUI 另列 | `logs/test-session-api-3.log` |
| 原 GUI Controller 相关调用方 | 29 passed、1 ignored；忽略项未计通过 | `logs/test-controller.log` |
| query→prepare / prepare→apply 来源、权限与分类 | automation 141 个回归通过；真实 GUI 另列 | `logs/test-automation-final.log` |
| 原 engine 的无窗口 in-process 使用 | 原 engine 的真实 Session/plan/receipt 回归通过 | `logs/test-automation-final.log` |
| CLI binary 输入、能力协商、等待与原 C1 兼容 | 32 个回归通过：9 单元、8 进程、15 receipt/transport | `logs/test-cli-final.log` |
| Native / wasm 编译 | 最终 GUI 验收包、CLI/Bridge 构建与 wasm 检查通过 | `logs/package-final.log`、`logs/build-cli-bridge-final.log`、`logs/check-wasm-2.log` |
| GUI Draft、确认、取消、Undo/保存与 CLI 对照 | 实际请求、展开后 UI/Inspector 对照、最终新进程重开通过 | 下节运行证据 |
| 文档、格式登记、依赖图 | 通过 | 本机 `static/` |
| fmt、diff | 通过 | 本机 `static/` |

已执行的定向命令：

```bash
CARGO_TARGET_DIR=/Volumes/App/codex/cell-runtime/native-target cargo test --locked --offline -p cell_editor_cli --all-targets
CARGO_TARGET_DIR=/Volumes/App/codex/cell-runtime/native-target cargo test --locked --offline -p cell_editor --lib session_api::
CARGO_TARGET_DIR=/Volumes/App/codex/cell-runtime/native-target cargo test --locked --offline -p cell_editor --lib automation::
```

CLI 覆盖分组/扁平/checked 输入、严格 unknown/context schema、旧弱写与未开放命令拒绝、
Host 双能力标记、回执/等待/断连/Unknown 和不 replay/ack。D1 覆盖唯一十个 Adapter 注册与
重复配置、只读 Unsupported、作者模式和 cursor 分歧、Busy/权限/恢复错误不降级、精确退休 gate。
这些测试不构造 Widget；真实 GUI 验收仍独立记录。

Controller 回归使用本轮已编译 test harness，filters 为 `cli_author_admission`、
`session_retirement`、`entrypoints`、`render_recipe_registration`、`production_authoring`。
29 passed、1 ignored；忽略的 `native_entrypoint_acceptance_fixture` 要求单独提供
`CELL_EMBEDDED_M0_FIXTURE`，本轮未提供，不能计为通过。

首轮 `test-cli.log` 与 `test-session-api*.log` 保留接线编译错误，最终通过日志不覆盖失败历史。
automation 首轮 `logs/test-automation.log` 为 138 passed、2 failed；两项为新增 strict wrapper/原认证
的测试适配预期遗漏，修正后的 `logs/test-automation-2.log` 为 140 passed、0 failed。最终增加 Busy 来源复核回归后，
`logs/test-automation-final.log` 为 141 passed、0 failed。

automation 回归覆盖 context 的显式 nullable cursor/嵌套严格输入、旧弱写 fail closed、
query→prepare 与 prepare→apply 旧 cursor/同 ProjectId 换 Session、只读/权限/Draft 与计划类别、
重复消费/过期/capacity/Unknown/迟到结果/ack/tombstone。无窗口测试将 `InProcessTransport`
接入原 Automation engine，使用真实 ProjectSession 的 prepare/apply/save/Undo；无 grant 仍拒绝，
丢弃 delivery 后原已交接操作仍完成并能按原 operation 观察。它不证明独立 Host 产品已经实现。

本机所有可控日志、请求/回执、QA、截图和验收包位于
`/Volumes/App/codex/Cell-editor-cli/c2/`；构建缓存复用
`/Volumes/App/codex/cell-runtime/native-target/`。不将环境无法完成的门禁写为通过。

静态检查最终结果：`check_docs` 818 个 Markdown；格式基线 85 格式族、89 信封/codec 头类型；
依赖政策与生成图一致。C2 没有新增跨 crate 边，原 CLI→Editor 理由同步为 checked 作者接入。
格式登记移除了已委托公共 codec 的 Bridge/MCP/CLI 重复反序列化边界，登记共享
`checked_request_value` 与读取 context 投影；AuthorContext 为现有协议的嵌套 DTO，
不创建新格式族，也不改变 author 文件或 reply v1。

## 实际 GUI 与 CLI 运行

本轮使用 `/Volumes/App/codex/Cell-editor-cli/c2/QA.cell` 副本和本轮构建的验收 bundle。
实际 CLI 创建 UI 资产、创建 Button 和修改 text 字段，均取得原 Session 的
`accepted_in_session`；没有将 prepare 或 Pending 当作已完成编辑。

- `draft-refusal.json` 记录真实 Inspector 文本输入中的 Draft：同时查询的 snapshot 与 context
  保持不变，apply 返回 `draft_active`、CLI 退出码 1。截图 `screenshots/inspector-draft.png`
  记录实际输入现场，作为 Draft 门禁证据。
- Esc 取消 Draft 后，同一个 opaque plan 经 apply 成功；即时查询的 published revision 不变、
  author cursor 推进。旧 context 再 prepare 返回冲突、退出码 4。见 `draft-success.json`。
- CLI 显式 save→Undo→Redo→save 通过；`runtime-history-summary.json` 中
  `redo_restored_exact_nodes:true`、`clean_after_save:true`。此步已保存基线为 ProjectRevision 12、
  document revision 3、作者 cursor seq 6，完整节点与身份保存在 `reopen-baseline.json`。
  后续 GUI 确认与保存后的最终基线另见下文。

调查中最初未在已开 UI 层级看见 Button；复核发现 root 处于折叠状态。实际展开后，
Button 与 Inspector 文本精确对应 CLI 已确认内容，未发现外部修改未同步的投影缺陷。
截图 `screenshots/gui-cli-shared-field.png` 记录展开后的实际 UI/Inspector。
进一步由 GUI 确认字段后，CLI 查询取得同值，旧 prepared apply 被拒；
`gui-stale-refusal.json` 记录 published revision 保持 12、作者 cursor 推进，证明 GUI 确认的
未保存修改也使旧计划失效。该次折叠观察保留于调查记录，不能作为未修复产品问题。
原生菜单正常退出后 `instances` 为空。最终验收 bundle 经 `logs/package-final.log` 重建后，
使用显式 Startup 环境启动新进程。`runtime-reopen.json` 记录新 startup
`becf6e21-6aa3-4b6a-a2cc-c6bdb8c9cf2c`、PID 98795，ProjectRevision 13、document revision 4、
clean，完整保存节点与保存版本相同，Catalog 读取成功；新 Session 的 cursor seq 为 0，
不能拿旧 Session cursor 当重开身份。实际新窗口打开同一资产并选中 Button，Inspector 文本为
`C2 GUI confirmed`，截图 `screenshots/gui-reopened-final.png` 与查询相符。
随后在最终 Host 上再做一次严格 apply，Catalog/query 的 context 与已接受作者来源一致；
显式 save 后 clean，见 `runtime-final-catalog.json`。再正常关闭/新进程重开，
`runtime-final-reopen.json` 中 `same_nodes:true`、`same_project_revision:true`、`clean:true`。
最终 startup 为 `04beccc6-cb4a-46fc-b23e-0824d19368fb`、PID 99204，ProjectRevision 14、
document revision 5；这是最后候选对照基线。

直接由 LaunchServices 启动时曾停留 Startup Pending；保留现场日志/采样，使用显式
Startup 环境启动同一 bundle 后能正常工作。这是本轮观察到的启动环境差异，
没有将显式环境重启记作启动产品缺陷已修复。

首轮 wasm `logs/check-wasm.log` 发现 Web Envelope 中 Rc::Weak 不满足 Native transport Send；
修正将具体内存传输限制为 Native，保留 Send trait/opaque Incoming 的纯合同。
`logs/check-wasm-2.log` 随后通过，未通过放宽 Native Send 约束规避问题。
全仓环境检查仍报告 812 个未实体化 LFS 资源；本轮所需五字体已逐一校验长度/SHA，见
`fonts-verification.json`，不能记为全仓环境通过。

## 最终候选与源码身份

CLI 候选为 `/Volumes/App/codex/Cell-editor-cli/c2/candidate/bin/cell_editor_cli`，13,110,880 bytes，
SHA-256 `d64c80fb37d617baa3df139dc7c55357bb2133aba4d1214d71391e41966676bb`；
Bridge 候选为同目录 `cell_editor_bridge`，13,874,848 bytes，
SHA-256 `c0f9baede3e94296a0cdea455e117b390af1ed1d66d848d4c7004eb1be9c91a7`。
`binary-identities.json` 证明复制品与受测 target 文件一致；`candidate-smoke.json`
记录复制品 help/instances/同项目 query 均通过。

`source-identities.json` 记录起点 HEAD、关键源码 SHA 与包内构建 metadata；包为含本轮未提交
源码的 debug/ad-hoc 签名候选。Cargo desktop 原文件与包内签名文件摘要分别登记，二者因
签名不同不能直接要求 SHA 相同；metadata 的 `source_binary_sha256` 与对应 Cargo artifact 一致。
原始构建 HEAD 不能冒充阶段提交身份，中文阶段提交由整合者另行完成。
最终自启进程已通过原生退出清理，`post-cleanup-instances.json` 为 `instances:[]`。
总览为本机 `validation-summary.json`，静态门命令与日志见 `static/summary.json`。

## 后续边界

C3 才提供独立只读 Host；C4 才完成双模式长会话、恢复/关闭、batch 与独立编辑闭环。
C2 的内存传输出口仅 Native 提供；`AutomationTransport: Send` 与 opaque Incoming 的纯合同
可参与 wasm 编译。具体 transport/client/pending/factory 在 wasm 下不提供，保留 Web Envelope
内部非 Send 身份与 Native Send 边界。这些出口不自动提供跨进程服务、Windows/Web IPC 或完整 MCP CLI runner。
本轮真实运行与视觉为 macOS Native；wasm 仅编译检查，未执行浏览器端 GUI 验收。
未执行 Linux/Windows 运行、全工作区 all-targets 或完整 LFS 环境验收。
Native/Web 编译、自动测试、真实运行与视觉分别报告；没有新增 GPU 或音频能力。
