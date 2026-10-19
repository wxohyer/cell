# Cell Editor CLI C4c batch 与三域端到端等价记录

## 范围与基线

2026-10-20，分支 `codex/cell-editor-cli-c4c`，起点
`79f7f198fc13e6ad4806efb96c5e243082cf9ffe`（C4b 已提交，开始时工作树干净）。
**C4c 已完成本轮 macOS 作者等价与 Inspector 重开验收：实现、85 次自动测试、双模式三域
流程、完整 parity 独立复核、五视图原图、同签名新 GUI 冷重开与受控正常 exit0、静态门
均已取得证据。UI Canvas 文字、RuntimeUI/mesh/声音不在本轮通过结论内。代码与本记录
按同一 C4c 独立提交交付，实际提交身份以 Git 历史为准。**
用户已授权 C4a→C4b→C4c 连续推进，每阶段完成实现、测试、运行、文档后独立提交。
[C4a 记录](cell-editor-cli-c4a-evidence.md)与[C4b 记录](cell-editor-cli-c4b-evidence.md)保留
各自历史结果，不计为本阶段的新源码/GUI/等价验收。

本阶段按[批准计划 C4c](cell-editor-cli-plan.md#c4c-批处理与端到端等价)增加 batch 前端编排，
只连接已有 GUI 或 headless Host，复用同一严格 Request codec、transport、原 operation 与
ProjectSession/Command。不得新建领域 reducer、作者历史、持久化或整批事务。

本机生成物统一位于 `/Volumes/App/codex/Cell-editor-cli/c4/c4c/`，包括批准的 batch 合同、
三域配方、请求/回执、QA 基线/双模式副本、日志、截图、候选和 identity。专用构建缓存继续
位于 `/Volumes/App/codex/cell-runtime/native-target/`。最终 CLI 与 GUI 均须匹配本阶段稳定
源码及编译 registry；旧 C4a/C4b GUI 不能作为新源码三域等价或视觉证据。

## batch 编排合同

| 边界 | 要求 |
| --- | --- |
| 目标 | `batch --file PATH|-` 只选择一次已有 Instance；`--project` 在 Provider open 前 Unsupported，默认仍只发现 GUI |
| 项目绑定 | 由第一个正式结果 context 或第一个 literal expected_context 固定 ProjectId/session_generation，后续不得换项目或重开 Session |
| 作者 epoch | 不把 author cursor/edit-session epoch 当固定目标；显式 discard/restore 可合法改变 epoch，后续新请求仍需自己的完整来源 |
| 依赖 | 只引用更早、完整成功步骤的原 `CliOutcome.value`，显式 JSON Pointer；只填现有父对象中缺失的字段，不能覆盖旧 context/Revision/method |
| context | 只允许复制完整 expected_context，禁止逐字段拼装或刷新旧计划的基线；opaque prepared 与其 context 来自同一次原 prepare |
| 执行 | 串行、每步一次，原 operation 等待与语义退出码；首错停止，报告成功前缀，不自动 Undo/discard/save/replay/ack |
| 保存与关闭 | 文件中的显式 typed Request 决定保存、放弃或恢复；无整批原子承诺，SessionClose 只能为最后一步 |
| 预算 | 4 MiB 输入/构造后请求、1..64 步、总 256 bindings；结果按 compact JSON 计费，64 MiB 预算在下一步前预留完整最大原结果，保留完整已收回执 |
| 确定性 | 非零步骤也可能已 Applied/Accepted；known proof、原 operation 与完整 Diff 是否交付必须保留，不伪装 NotApplied 或授权重放 |

实际三域现场达到原 128 个完整 receipt 上限，根代理已批准在 C4c 增加必要的窄范围接入：
`operation ack ID` 与 raw/batch 显式 `operation_ack` 只调用原 Request/engine acknowledge。
不增加容量、不自动确认/重放，不改变作者状态；Pending/Unknown 仍由原 engine 拒绝。
客户端先归档完整结果再明确 ack，后续 tombstone 仅是原摘要，不是完整 Diff 或重试授权。
C3 继续在 Provider open 前拒绝；C1–C4b 当时未开放 ack 的历史事实不回写。
该源变更后须重验 CLI 并重新构建最终 CLI/GUI，不能继续使用扩展前候选当同一源码验收。

“无隐式保存”指 batch 不发出文件中未声明的 save，不改变 Host 已明确配置的既有自动保存
策略。双模式现场须记录实际 Host 策略与发布回执，不能从 batch 没有 save 步骤推断 GUI
自动保存也被禁用；headless 默认只显式保存仍由它的 startup policy 声明。

现有源码在 `app/cell_editor_cli/src/batch.rs` 登记严格输入 envelope
`cell.automation_cli_batch` v1，手动 `parse_batch_value` 要求明确 schema_id/schema_version，
共享 `read_input` 拒重复键并执行输入/深度预算，batch 字段校验拒未知字段；输出继续使用原
`cell.automation_cli_reply` v1。
完整 literal Request 在连接前使用原 codec 预检，含 bindings 的模板只预检独立 method/引用
结构，构造后再过原 codec，不复制领域 schema。本轮自动/进程与真实五视图、冷重开/退出分别见下文，不以自动测试代替实际GUI来源核对。

64 MiB 包含 `--json` 的外层 reply/envelope 预留；batch human 模式也以 compact JSON
输出同一 value，使两种展示的实际 stdout 均遵守上限。普通单命令仍使用原 pretty 展示；
不能为凑输出上限截断 Diff 或建立第二执行器。

格式 registry 必须在最终 CLI/GUI build 之前冻结，不能只更新磁盘文件而使用旧编译输入候选。
初轮格式检查发现缺少新格式的 codec-entrypoint 审计，以及 examples 被生产 scanner 明确
排除导致手加 QA writer 行成为 stale review；已补确切 batch 审计并移除不属于生产 inventory
的 example 行，没有放宽 checker 或新建豁免。最终静态与编译输入 SHA 分别登记。

## 三域与内嵌 Blueprint 验收合同

从同一个完整已保存基线建立受控 GUI/headless 两份作品，使用同一产品 Adapter、真实授权
与原 Checked→Prepare→Apply 路径。每一域各执行结构与字段操作；内嵌 Blueprint 使用实际
UI/Scene owning asset，不能写入另一独立 Blueprint 文件。

| 领域 | 配方目标 | 必须核对 |
| --- | --- | --- |
| Blueprint | 正式主图创建 Float，再设置数值 | graph/node/pin 全身份与完整 Diff，真实 GUI 节点/Inspector |
| UI | root 下创建 Label，再修改文本 | 完整 Widget/Slot、正文、历史及真实层级/选中/Inspector 文本；Canvas 文字渲染限制单列 |
| Scene | 创建 Entity，再修改完整 Transform | Entity/Component 关系及完整字段，真实层级/Inspector；空实体不冒充 mesh 渲染 |
| UI/Scene 内嵌 Blueprint | 原 owning asset 的 attachment/graph 与节点/字段 | owner、GraphTarget、完整 refs，真实 GUI Logic 页；其它 owner 内容不被覆盖 |

所有查询遍历 `next_cursor` 至 null，同一次比较保持同源 context/ProjectRevision/document
revision；不能把首个 4096 节点页当完整结果。对 `ui.omitted=true` 等投影省略明确失败或补
正式完整作者读取，不能删除 marker 后声称全量相同。比较完整语义结果、Diff、错误与历史，
新分配 ID 使用按类型/创建关系/生命周期证明的双射，不用全局 UUID 替换抹平不同对象。

query/prepare 不改作者权威；apply 一次确认/事务，失败保留已接受前缀。Undo/Redo 后身份
与正文精确恢复；显式 Project save 后关闭、新进程读取 saved，并由本阶段新构建 GUI 打开
headless 制作结果。自动回归、CLI 进程、真实 GUI 输入和视觉截图分别给证据。

QA example `app/cell_editor_cli/examples/c4c_baseline.rs` 只用正式 Provider/Command 建立
已保存三域基线；inspect 分支要求 ReadOnly、完整 fully-published，遍历全部 saved 页后经
`read_author_document` 读取同一 clean saved revision 的完整正文与引用，首尾核 lifecycle/
history 不变。报告在释放原 Session 后输出 stdout，不写作者 JSON 或旁路文件；example
属于 scanner 明确排除的 QA 入口，不新增生产格式。本轮正式基线与 inspect 已实际运行，结果见下文。

## 验收门禁

| 门禁 | 当前状态 | 所需证据 |
| --- | --- | --- |
| batch strict envelope/绑定/预算/一次目标选择 | 自动/实际已覆盖范围通过 | post-ack CLI 84；真实 4 MiB 拒绝、原 Host pin、typed 依赖与无覆盖 |
| 共用执行/首错停止/成功前缀 | 自动与真实失败 arm 通过 | 同 batch 3 步成功后第 4 步 stale 冲突、save 未发；Pending 7 后等原 ID，不重放 |
| ProjectId/session_generation pin 与合法 epoch 变化 | 自动回归与真实 cross-Host 拒绝通过 | 原逻辑 binding、合法 epoch 不固定；错误 startup exit 6 且未派发 |
| 三域结构+字段、内嵌 owner | 本轮完整语义等价通过 | 每臂 23 逻辑步/22 Accepted；152 项完整比较、139 UUID 双射（15 作者 ID）、3 saved body/DTO、24 canary 与独立 review 通过 |
| Undo/Redo、失败前缀、保存关闭重开 | 下列实际范围通过，首轮关闭记录异常单列 | 5 组 Undo/Redo；显式 save PR 2→3；新进程 full/clean 读取与正确 close 0；不回填原未捕获退出码 |
| 实际新 GUI 打开 headless 成品 | 本轮作者/Inspector 五视图及受控冷开/正常退出通过 | 三个Float canvas/Inspector42.5、UI文本Inspector、Scene TRS；新PID56681 wait0/endpoint退休；UI Canvas无文字、旧exit未知单列 |
| Native/共享 wasm 与自动回归 | 通过已记录范围 | post-ack CLI 84 + Editor purity 1 = 85；Native CLI/Bridge/签名 GUI 与共享 wasm |
| 新输入格式与静态检查 | 通过已记录静态轮次 | docs 822、格式 86/89、deps/fmt/diff；冻结 registry 8e17… 先于构建且当前源码匹配 |
| 阶段交付 | 本轮验收完成，代码与本记录同批独立提交 | 不预填未产生的commit；实际身份见Git历史，不混C5以后隔离变更 |

## 当前限制

本轮完成的是作者结构/字段/内嵌owner等价、保存重开与真实Inspector投影。UI Label的
文本在Inspector正确，Layout Canvas仍只有蓝色outline、没有绘出文字，不能称RuntimeUI
渲染通过。Scene是空Entity、没有mesh；Inspector旋转显示Euler0，精确quaternion由正式
saved DTO佐证，不冒充Inspector直接显示。旧PID21438虽正常CmdQ且PID/endpoint退休，
原exit无法捕获，保留unknown；只有新受控Popen PID56681取得实际wait0。
C4b 额外 Editor no-default profile 的两处基线源码错误保留在其记录，本阶段不顺带扩大修复，
也不把 default Native/共享 wasm 编译通过扩写为该 profile 已通过。
C5 发布/导入/配方、C6 runtime、完整 MCP、其它平台实际运行和声音/mesh 渲染按各自范围报告。


## 自动测试、正式构建与源码身份

本轮 post-ack `cargo test --locked -p cell_editor_cli` 为 **84 passed、0 failed**：29 lib、
9 batch contract、15 binary process、31 receipt，日志为 `logs/test-cli-after-ack.log`。
先前 `logs/test-cli-initial.log` 的 77 passed 属于显式 ack 扩展前，不并入最终计数，也不为
了文件名重跑/改名。测试覆盖 strict batch/绑定、缺失/陈旧来源、目标 pin、完整结果预算、
首错停止、Pending/Unknown/断连/已知不完整 wire proof，以及显式 ack 的原 ID、完整回复、
C3 打开前拒绝与 batch 中保留之前完整结果；不自动 ack 或增加原容量。

Editor 定向纯度回归
`automation::engine::tests::reviewed_author_completion_keeps_original_source_cursor_and_unpublished_root`
为 **1 passed**，见 `logs/test-engine-prepare-history-purity.log`，证明原 source/cursor/
未发布根在 prepare/原完成边界保持；不把该单项当作全 Editor 或新 Draft 输入现场。

显式 ack 源码冻结后，CLI、Bridge 和 GUI 均重新构建。机器身份以 `candidate-manifest.json`
与 root 独立复核 `root-candidate-review.json` 为准；后者的 pending 是复核时点状态，后续
失败 arm/视觉/完整 parity 由各自实际记录补充，不反向覆盖该快照。

| 候选 | 字节 / SHA-256 | 构建与签名边界 |
| --- | --- | --- |
| `candidate/bin/cell_editor_cli` | 165,607,936 / `34c830f57c7062d2c47e2930b8349367ea9b70f11d6e9bb51f2ce599f2a6ec41` | post-ack Native CLI；`logs/build-cli-after-ack.log` |
| `candidate/bin/cell_editor_bridge` | 14,382,288 / `4923404bcf7e5431d7a9b3e7142b70019d9b434b36531261fb2c51c6637d1dfc` | 用于既有 GUI 导航，不开放新 CLI view；`logs/build-bridge-after-ack.log` |
| `app-bundles/Cell Editor.app/Contents/MacOS/cell_editor_desktop` | 392,475,728 / `1e94bbba36984a4bf2cab95d54d942a5ab20714f8886c820cbdb52698d4c60cd` | bundle ID `dev.cell.cli.c4c.qa`，主包/Helper strict codesign 均通过；`logs/package-gui-after-ack.log` |

GUI 已签名 Helper SHA 为 `a2cb4e48046a6b1d9bff4b3abfe9150761d924a4374c307c44d168d14e7003d4`。
包 metadata 的 `source_binary_sha256` 是签名前 Cargo 产物，不能与签后 app main 误判为摘要
不一致。build metadata 记录基线 HEAD `79f7f198` 与 source_dirty=true；实际待提交源码由
逐文件 hash 固定，不能仅凭该基线 HEAD 将它认作旧 C4b GUI。

CLI、GUI 的编译 registry 均为
`8e17bd1a92153bc59e8391076c59d1506dd5c9e62a7d1659f96eb37cc8cf32f4`，在正式构建前已冻结；
本轮文档收口不修改该输入。Default Native CLI/Bridge/GUI 和共享 wasm 构建通过，wasm
本次约 3.17 秒（`logs/check-wasm.log`），只代表共享编译，不代表浏览器运行。没有改工具链/
依赖版本或宣称外部 guest、声音、运行场景通过。

## 双模式三域实际作者流程

`baseline.json` / `baseline-inspect.json` 由正式 Provider、三个 CreateAsset prepare/apply、
显式 SaveAll 和受权完整只读 inspect 产生，Project 从 PR 1 发布至 PR 2；没有手写作者 JSON。
`baseline-copy-proof.json` 核对独立 GUI/headless 副本的完整保存基线；两臂不同时抢占同一
writer。Project 为 `project:01a1551f-77e2-7480-b7af-649dc4d75ba4`，三份基线资产相同：
Blueprint `asset:01a1551f-7990-7be0-a4bd-53afdf91581d`、UI
`asset:01a1551f-79a3-7b40-a9ef-7a3dcb8653d8`、Scene
`asset:01a1551f-79af-7ef2-937c-5836625ae938`。

每臂完成相同 **23 个逻辑步骤**，其中 **12 个作者操作、5 组 Undo/Redo（10 次接受）**，
另有一个非法 Scene Transform negative；总共 22 个 Accepted、cursor 0→22。作者操作包括
Blueprint Float create/value、UI Label create/text、Scene Entity create/Transform，以及 UI/
Scene 两个 owner 的 behavior.ensure 和各自 embedded Float create/value。内嵌图的 owning
asset 始终是原 UI/Scene，不新建独立 Blueprint 资产。非法 Transform 不改变之前成功的
正文/cursor/history。

两臂均从 clean/full PR 2 开始，在所记作者步骤中保留真实 PR 与 context；最终明确 Save
发布到 PR 3，saved-through/recovery/cursor 均为 22、fully-published=true。GUI 既有 autosave
策略没有被 batch 改写；这里记录实际 PR 2→3 的结果，不通过重写基线来抹平自动保存差异。
原始完整步骤、输入/回执与查询分别留在 `headless-steps.json`、`headless-records.json` /
`.jsonl`、`headless-summary.json` 和对应 `gui-*` 文件；保存根完整正文由
`headless-saved-inspect.json` / `gui-saved-inspect.json` 读取。完整分页/字节/ID 等价最终复核见下一节。

主 headless startup 为 `2f2cba95-15c5-4ab6-ae5f-fd426c1539f6`，GUI arm 为
`d337c6bc-13ab-4066-8b46-b9dc28ccb99c`；GUI 运行 PID 20795、实际 executable 摘要与上表
相同，记录在 `gui-lifecycle.json`，没有用旧 C4a/C4b app 替代。该 GUI arm 后来正常 Quit；
实际五图验收另以相同新 app 冷开 Headless 成品，不把这次等价作者 arm 当成截图通过。

### 首轮 headless close 与独立冷重开证明

首次 headless 作者流程已经取得原 `close_accepted` completed/退出码 0 回复；harness 随后
错误地在 Host 退休后追加 ack，得到投递失败/7。原异常保存在 `logs/headless-driver-final.log`
等记录。该首次服务的真实进程退出码没有捕获，**不回填为 0**；`headless-lifecycle.json` 的
子脚本 arm_exit 也不能冒充原服务退出码。

随后新进程明确打开同一已保存成品，`headless-reopen-proof.json` 核全部三域 full nodes、
PR 3、clean、cursor 0/full-published，再取得正确 `close_accepted`、`session_stopped` 与
实际进程 exit 0。这是独立的冷重开/正常关闭证据，不覆盖首次多余 ack 的异常。

## 真实 batch 失败前缀与等待/选择/预算

独立 Failure arm 的同一个 batch 依次 observe→prepare→apply，3 步完整成功后，第四步
使用原 stale context 返回冲突/4，第五步 save **未派发**。原 Accepted 保留 cursor 1、
Undo 1、PR 2 和正文；随后单独明确 save 发布 PR 3，不自动回滚或保存。记录为
`failure-summary.json`、`failure-steps.json`、`failure-records.json` / `.jsonl`。

同一真实现场另覆盖：

- `--no-wait` 的 Pending batch 返回 7 并保留原 operation；后续 wait 同一 ID 完成，没有重发。
- 原 literal context 绑定其它 Host startup，返回 6、dispatched=false，无跨 Host 回退。
- 超过 4 MiB 的实际输入返回 2/rejected、target=null、steps=[]，没有连接/派发。
- 显式 ack batch 使用原 engine，完整结果记录之后才确认；不自动扩大容量或重放。

Failure arm 最后取得 close_accepted/stopped 与 exit 0，保存后新进程复核见
`failure-reopen-proof.json`。输入错误、确定冲突、Pending 与 Host 投递失败分别归类，不把
结果未知写成确定未执行，也不把已接受的前缀从失败报告中丢弃。

## 完整语义 parity 的最终独立复核

`parity-summary.json` 与 `independent-semantic-review.json` 已由独立 Core owner 在实际
同基线 GUI/headless 语料上完成复核：**23 个逻辑步骤、152 项完整比较、139 个非基线 UUID
双射（其中 15 个新增作者 ID）、3 份完整保存正文/DTO 证明、24 个 canary 全部通过**。
该结论限于本轮三域/embedded fixture，不是所有未来领域 schema 的一般定理。

比较包括 literal arguments/完整目标、完整 prepared review、prepare 后完整查询、完整前后
snapshot、Accepted 的所有 Diff/history/cursor、整份 batch outcomes/errors/diagnostics/
prefix/steps、三份完整 saved author JSON、三份完整 SavedDocumentDTO、Save 结果、生命周期
status 与保存后 Catalog。所有查询实际遍历全部页，未发现 `ui.omitted`；ProjectChange 与
作者列表顺序保留，session_generation 实值 1 精确比较，未被归一掉。

归一只处理白名单类型及已证明创建关系，映射双向且拒绝逆向/规范化 key 碰撞。声明的
SemanticChange::PropertyChanged `behavior.graph_record` / `behavior.attachment_record` /
`behavior.declaration` / `behavior.node_order` 使用 typed 规则；其它 SemanticValue::Text
默认是作者 literal，名字/文本/样式/用户属性优先保持原值。只有三份完整正文与原 SHA 验证
通过后，才对完整 SavedDocumentDTO 的 body Blob/AssetRevision 建立相应关系；没有全局
UUID/Blob/时间戳/Revision/history 替换或删除字段。

24 个 canary 核对 UUID-looking literal、未知 prefix、Blob literal、逆向双射与 key 碰撞，
以及真实数值/文本/Transform/node_order、Project/document revision、semantic kind、作者
格式版本、保存 domain role 与 owner 的变异不能被归一消去。唯一显式分类的模式差异为
batch.target.host_kind 的 headless_session/gui，不丢任何作者或错误字段。原始负输入另由
`negative-input-independent-proof.json` 独立比对，包含相同的缺少必填 Transform 参数、
owner/target/operation/arguments/bindings 与禁止的后续 Save。

主代理进一步直接复核比较器与原失败前缀/关闭/冷重开记录，结果为
`root-gate-review.json`。其接受本轮非视觉语义结论，并再次核 13 份候选 code/registry hash
仍一致、当时UI原图仅证明层级/Inspector，并明确 `phase_complete:false`。这是解锁前的
非视觉复核时点，原快照不回填；后续root视觉复核和新受控退出证明才补齐本阶段作者/
Inspector重开范围，不把C5以后独立隔离快照当C4验收提交。

## 解锁后的五视图、只读重开与真实退出

初轮确曾被macOS锁屏阻塞，唯一已归档的 `screenshots/visual-ui-label.png` 仅证明层级/
选中/Inspector。用户随后手动解锁，沿同一个final签名App、既有Bridge/正式GUI Input
补齐五视图。CLI view/runtime白名单没有为QA放宽，未写作者状态，也未使用旧App或旧图。
Root逐张 `view_image` 独立复核原图，见 `root-visual-review.json`；五张当前文件SHA均与
该记录相同：

| 原图（screenshots/） | 直接可见的作者重开证据 | 严格限制 |
| --- | --- | --- |
| `visual-reopen-blueprint.png` | 独立Blueprint Float在canvas和Inspector均42.5，BeginPlay可见 | 不作为运行输出证明 |
| `visual-reopen-ui-blueprint.png` | owning UI embedded图的Float canvas/Inspector均42.5，UI hierarchy保c4c_label | 仍为原UI owner，不新建独立Blueprint |
| `visual-reopen-ui-label.png` | Inspector名称c4c_label、文本 `C4C 已保存 / saved 42.5`、visible=true | Layout Canvas仅蓝色水平outline，无文字；不称RuntimeUI渲染通过 |
| `visual-reopen-scene-trs.png` | C4C Entity选中；position1.25/2.5/−3.75，Euler三个轴0°，scale三个轴1.5 | 空Entity的grid无mesh；quaternion来自正式saved DTO，非Inspector直显 |
| `visual-reopen-scene-blueprint.png` | owning Scene embedded图的Float canvas/Inspector均42.5 | 不扩为Scene mesh或声音验收 |

原只读GUI PID21438在正常CUA CmdQ后PID与endpoint已退休。它的parent已不在可wait链，
实际exitcode保持null/unknown，不能从procNotFound或端点消失回填exit0。此前作者GuiArm
的writer正常Quit与 `gui-lease-release-proof.json` 也保持自己的来源，不替代此旧退出码。

随后唯一验证路径以受控Popen再冷开**同exact签名App**，PID56681/startup
`14f0688a-d6ce-4cc2-807d-0327675c7424`。`final-reopen-gui-ready.json` 核实际executable
SHA `1e94bbba36984a4bf2cab95d54d942a5ab20714f8886c820cbdb52698d4c60cd`、read-only/
write_enabled=false、PR3/fully_published=true/cursor0，且实际再次看到Float42.5；原图为
`screenshots/visual-final-cold-reopen-blueprint.png`。再由CUA CmdQ，验证路径对自己持有的
Popen取得**实际exit0**并核endpoint退休，记录 `final-reopen-gui-close.json`。这是独立
新进程的正常退出证明，不把它套给旧PID21438或首次headless服务。

GUI退出后同C4c final CLI经正式ReadOnly Provider读取HeadlessArmFinal成品，
`final-reopen-local-reader.json` 为exit0、host_kind=headless_read_only/access=read_only、
read_only=true、dirty=false、PR3、cursor0。正式查询的source是author，此时clean/full保存
根一致，不把它误标为另一个saved投影。它补证GUI退出后来源仍可正常只读打开。

`root-visual-review.json` 的normal_quit pending/phase false是新Popen关闭前的复核时点，
与旧非视觉snapshot一样保留；之后由ready/close/local-reader原始证明和Root确认收口。
本轮五图证明作者持久化与GUI Inspector投影，UI Canvas无文字、Scene空实体、旧exit未知
等限制没有被删除或扩写成RuntimeUI/mesh/声音通过。

## 实际调用、历史异常与静态范围

`validation-summary.json` 在解锁前的非视觉快照汇总 645 条当前候选调用记录（包含显式 ACK 与拒绝，不是 645 个
作者事务）：headless 295、GUI 293、failure 30、headless-reopen 9、failure-reopen 10、
GUI lease release 3、GUI startup 1、headless control 4。两臂均已明确保存；上述完整语义
结论与文件来源不包含初轮未完成fixture。解锁后视觉/新冷开/关闭/只读补证保留在上述
独立文件，不回填旧645快照或杜撰新的去重调用总数。

`pre-history-expectation-fix/` 保留 harness 把 document revision 误认为单调增加的旧失败；
后改为按正式 Undo/Redo 精确恢复版本核对，没有改产品来迎合旧预期。`pre-explicit-ack/`
保留到达原 128 回执容量时的输入/回执/项目；旧 endpoint 后来不可用，退出原因未经观察，
不能推断为产品 crash 或正常关闭，也不重放旧未知写。post-close 多余 ack 的 delivery 7
与独立 fresh-writer 正确关闭证明已在上文分别说明。

本轮已执行静态轮次全部通过：

| 检查 | 结果 | 日志 |
| --- | --- | --- |
| check_docs | 822 Markdown；含最终解锁/重开收口 | `logs/check-docs-final.log`、`logs/check-docs-visual-closeout.log` |
| check_format_baseline | 86 格式族 / 89 实际 version-bearing header；batch 为手动严格 codec，不伪造 BatchSpec header | `logs/check-format-final.log` |
| workspace_dependencies --check | 通过，无新增依赖边 | `logs/check-dependencies-final.log` |
| cargo fmt --all -- --check | 通过 | `logs/fmt-final.log` |
| git diff --check | 通过；含最终文档收口 | `logs/diff-check-final.log`、`logs/diff-check-visual-closeout.log` |

源码/候选当前hash复核mismatch为空，registry SHA未再变动；解锁补图/冷开/退出没有
Rust或Cargo变更。本轮文档收口docs822/diff已通过上述visual-closeout日志，随C4c独立
提交交付，身份见Git；不把
历史未知exit回填或继承C5以后隔离source。字体五项已验证，
完整环境检查仍有 812 个无关 LFS pointer；未执行 Linux/Windows/browser runtime 或全工作区
扩展测试。C4b 的 Core 故障/恢复证据保留在该阶段，不重复并入本轮 85 次测试计数。
