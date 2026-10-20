# Cell Editor CLI 实施记录

## 当前范围

2026-10-19：用户已批准[阶段计划 V2](cell-editor-cli-plan.md)，要求每阶段完成实现、测试、
实际运行与文档同步后独立提交。**C1：独立 CLI 与 attach 只读查询已完成**。
C2 已完成最小接入：产品会话出口、严格作者 context 与共享 transport；状态和证据单列于
[C2 记录](cell-editor-cli-c2-evidence.md)。C3 独立只读实现与本轮 macOS 验收已完成，证据单列于
[C3 记录](cell-editor-cli-c3-evidence.md)。C4a 长寿命可写会话已完成本轮 macOS 验收，当前结果见
[C4a 记录](cell-editor-cli-c4a-evidence.md)；C4b 关闭/恢复已完成本轮 macOS 验收，
各阶段独立验证与提交。C4b 实现、验收与限制见 [C4b 记录](cell-editor-cli-c4b-evidence.md)；
C4c 本轮macOS作者等价与Inspector重开门已完成：完整parity、解锁后五图、新受控GUI
冷开/正常exit0及端点退休均已核；UI Canvas/空Scene/旧exit未知限制见
[C4c记录](cell-editor-cli-c4c-evidence.md)，已提交f75fe4ba；
C5a在独立隔离source已完成本轮macOS Saved-main发布交付范围：原非视觉门、正确资源
App真实GUI空闲交付/连接Checked/LocalSaved同字节与受控退出均已核，见
[C5a记录](cell-editor-cli-c5a-evidence.md)。旧失败/计数/未知exit保留，Canvas文字/Web/听觉
不计通过；代码与记录同批独立提交，实际身份见Git。C4c已提交f75fe4ba，私有snapshot
非验收commit；后续范围独立整合，不由前序结果提前标完成。
C5a实际提交为e3556a20。
C5b生命周期/Settings与glTF、函数包、资源包接入已有九组Native、完整版本证明和
GUI导入保存冷开证据；Busy修后完整两来源交付、原GUI退出0、82项目文件镜像及正式冷开后态已核，本轮macOS范围验收完成，旧FailedBusy/live读取限制保留，代码与本轮验收记录纳入同一个独立提交，见[C5b记录](cell-editor-cli-c5b-evidence.md)。
C5b实际提交为f45a2ad9。
C5c自身CLI adapter测试、运行与效果门已完成：旧候选完成双ABI Metal PNG/EXR矩阵，
最新2507/82/f9d候选完成inspect、Compact4 PNG与不覆盖复验，Root已查看对应PNG。
gui=false/未执行GUI，实际新增范围未改GUI作者、输入或renderer，不追加GUI renderer门；
OIDN SDK/完整RSS限制保留，见[C5c记录](cell-editor-cli-c5c-evidence.md)。代码与本轮验收
记录按同一C5c独立阶段提交交付。
C5c实际提交为858c093d。
C6本轮macOS原Runtime控制、无窗口logic/UI/Scene/显式函数、Trial/UI/Debug及机器观察范围
验收完成。最终7d3诊断候选的真实VM exact1/0/0与新GUI同Run物理click、暂停恢复停止、
作者查询/20文件纯度及原Popen退出0已核；旧Native矩阵、旧GUI与夹具失败分窗保留，见
[C6记录](cell-editor-cli-c6-evidence.md)。Native CancelStart未观察sequence/未发送、有限guest
不证明Stop当刻kill等限制保留；代码与记录按同一C6独立阶段提交交付。C6实际提交为7aafe089。
C7本轮macOS限定交付范围也已验收：最终包安装/受影响Native/三typed负例与helper成功、
final payload update及installed GUI同Run物理输入/暂停恢复停止、作者纯度/正常退出已核，
见[C7记录](cell-editor-cli-c7-evidence.md)。旧OS14/Recipe原窗口与未验X1/X2、公证、SDK、
Native Pending Cancel、完整RSS等后续项保持；代码与文档按同一C7独立阶段提交交付。

本轮起点为分支 `codex/cell-editor-cli-c1`、HEAD
`1b8795070bdf881076a7d85a5a5ebf85ba46d056`。开始时保留已有 V2 plan、重审记录和导航改动。
[架构页](../architecture/cell-editor-cli.md)保留 V1 的源码基线走查，本轮只补已批准 V2/C1
衔接；不将历史 API/迁移目标改写为当前验收事实。

用户在本轮将参与 C1 的子代理统一切换为 GPT-6.1 Sol 高推理；实现复核、测试与文档/静态
检查按新分工继续。切换前已有代码、文档和构建准备被保留，旧准备结果与切换后实际复核
分别记录，不因模型切换推导门禁已通过。

## C1：已完成

主实现范围为独立 `app/cell_editor_cli` package，复用现有公开 `cell_editor::automation`
Request/schema、实例发现和传输。产品用法见[CLI README](../../app/cell_editor_cli/README.md)。
原 GUI/Bridge/MCP、ProjectSession 和 Player 的执行实现不在本阶段改造。

本阶段接入 `instances`、`attach`、`project info`、`capabilities`、`asset list`、
`document query/discover`、`project entrypoint`、`operation get/wait` 及受白名单限制的
raw `request`。作者写入、完整 MCP、`--project`、`--session` 与 `session serve` 明确拒绝。
本阶段实现与下列范围的验收已完成。本记录随 C1 实现同一阶段提交，具体身份以 Git 历史为准。

| 门禁 | 当前状态 | 证据 |
| --- | --- | --- |
| 独立 package / binary 与真实依赖 | 通过 | workspace/锁文件已登记；真实候选与受测 binary SHA-256 一致；依赖范围见下文 |
| 参数、输入预算、只读白名单 | 通过 | 4 参数单元 + 7 真实 binary 进程 + 12 receipt/transport 回归；见 `test-cli.log` |
| binary 输出与退出码 | 通过已覆盖类别 | 进程回归和真实 GUI 请求记录验证 JSON、stderr、输入/不支持/连接/未确定结果；receipt 回归验证语义失败分类 |
| 连接真实 GUI 与 Bridge 对照 | 通过已记录场景 | 同一实例/项目的状态、能力、Catalog、query/discover、entrypoint；40 请求记录和窗口截图 |
| 作者状态保持 | 通过已记录场景 | dirty/Revision/正文/文件保持；旧 Bridge Undo/Redo 精确还原 GUI Button 与稳定 ID，证明 CLI 查询未插作者历史 |
| 文档与依赖检查 | 通过 | check_docs（817 Markdown）、格式基线、声明依赖政策/图、fmt、diff --check；见静态记录 |
| 阶段提交 | 随 C1 实现同一阶段提交 | 所需实现、测试、运行、文档门已通过；具体身份以 Git 历史为准 |

## C1 产品验收清单

1. 实际运行 CLI 的 help/version/instances；只有一个实例可自动选择，零个、多实例与失效 ID
   返回明确错误。显式 attach 确认原启动身份，不打开新窗口或项目。
2. 同一 GUI 下比较 CLI 与旧 Bridge 的状态、能力、Catalog、领域查询/发现和入口查询；
   文件输入与 stdin 使用同一 typed schema，不拼接猜测的资源身份或 revision。
3. 普通命令与 raw request 都拒绝 prepare/apply/save/history/project lifecycle/runtime/view/ack；
   MCP、独立项目参数与 serve 同样拒绝。核实请求未改变作者正文、dirty、历史和项目文件。
4. 验证 4 MiB 输入预算、重复键/未知字段/坏 JSON、文件读取失败和参数上下界；
   stdout JSON 不混日志，退出码与错误类别对应。
5. 原 operation 的 get/wait、默认等待、`--no-wait`、0/30,000 ms 及越界输入分别验证；
   Pending/Unknown 保原 ID，不自动 ack 或重发。断连后只能查询既有 operation。
6. 构建、自动测试、真实 GUI 连接和作者状态保持分别给证据；窗口现场不足时单列限制，
   不能以 mock Host、编译或源码审查替代。

## 自动测试

本轮最终 CLI 命令为：

```bash
CARGO_TARGET_DIR=/Volumes/App/codex/cell-runtime/native-target cargo test --locked --offline -p cell_editor_cli --all-targets
```

结果为 **23 passed、0 failed**：4 个参数单元测试、7 个真实 binary 进程测试、12 个
receipt/transport 合同测试。`test-cli.log` 保留完整结果。覆盖 stdin/文件一致性、非 UTF-8
路径、4 MiB/嵌套预算、重复/未知字段、typed codec shape、分组 method 注入、只读白名单、
禁止模式、原 operation 等待/超时/Unknown/断连、不 ack/replay、真实回执形状与语义退出码。
自动回归中的断连和回执边界使用可替换 transport；真实 GUI 运行另见下节。

首轮生产编译错误、随后未知字段和 ack 参数拒绝分类失败均已修复；对应失败日志
`test-cli-initial-failure.log`、`test-cli-schema-failure.log`、`test-cli-ack-failure.log`
保留用于追溯，最终通过结果不覆盖这些记录。既有依赖 warnings 没有当作本阶段新改动修复。

旧 Bridge 定向回归同样通过：

```bash
CARGO_TARGET_DIR=/Volumes/App/codex/cell-runtime/native-target cargo test --locked --offline -p cell_editor --lib automation::engine::
```

结果为 **62 passed、0 failed、1350 filtered out**，见 `test-bridge-engine.log`。
它覆盖受影响的既有 automation engine，不代表全工作区测试已执行。

## 已取得的实际运行证据

QA 使用 `/Volumes/App/codex/Cell-editor-cli/c1/QA.cell` 副本，源副本登记见本机
`README.txt`；项目自身名称仍为 `RecentMenuQA`。没有修改源 QA 项目。
本轮实际 GUI 为 `app-bundles/Cell Editor.app`，经 CUA 启动并 Raise，
`gui-initial.png` 可见项目根和资源目录列表，窗口正常渲染。
该现场证明 Editor 窗口和项目投影已出现，不作为所有领域编辑器的视觉验收。

- 实例：`e8dd43ab-e824-477d-821b-c8898ec9567c`，PID `91095`。
- 项目：`project:01a13a2a-0917-75e0-9d36-729bae92ca15`。
- 旧 Bridge 创建的验收资产：`asset:01a15496-5648-73e1-9ebf-3291003dc772`。
- `runtime-records.json` 记录 40 次实际请求及输入、stdout/stderr、退出码；
  `runtime-summary.json` 汇总结果。CLI 与旧 Bridge 的 state/capabilities、Catalog、
  document query/discover 和 main entrypoint 在同一实例/项目上结果一致。
- 旧 Bridge 执行 prepare/apply，结果为 `accepted_in_session`；CLI 立即观察到 dirty
  作者状态，ProjectRevision 仍为 4。查询前后 document revision、dirty、返回正文和项目
  文件摘要保持不变。随后旧 Bridge 保存，CLI 观察 dirty 为 false、ProjectRevision 为 5。
  创建/应用/保存由旧 Bridge 完成，不计为新 CLI 写入能力。
- 实际输入文件与 stdin 查询一致；`--no-wait`、0 ms 与既有 operation wait 使用原 ID，
  未知 operation 保留原 ID 并返回 Unknown/退出码 7；失效 instance 返回退出码 6。

随后 `runtime-history-records.json` 的 13 次请求与 `runtime-history-summary.json`
补验：GUI 创建 Button 后，旧 Bridge Undo 精确移除该节点，Redo 恢复完整节点快照和稳定 ID，
中间的 CLI 查询未插入作者历史；旧 Bridge 显式 ack 后，CLI 能读取真实 acknowledged
tombstone 及 `accepted_in_session` 摘要。`screenshots/gui-edited-button.png` 显示 UI 层级
中的 Button 和验收资产，CLI 查询含同一节点/正文；画布未呈现可见按钮外观，不记为按钮
外观视觉通过。此时自动保存已 Clean，不能将该截图当作未保存状态证据。

实际 CLI/Bridge 位于 `/Volumes/App/codex/cell-runtime/native-target/debug/`；GUI 可执行文件
位于上述 bundle 的 `Contents/MacOS/cell_editor_desktop`。`binary-identities.json` 登记三者
长度与 SHA-256；`processes.json` 区分已停止的旧裸进程 `89055` 和实际 bundle 进程。

真实关闭、重开与实例选择还分别补验：

| 场景 | 实际结果 | 证据 |
| --- | --- | --- |
| 关闭 GUI 后零实例 | `instances=[]`；help/version 为 0；attach 为 6 | `runtime-disconnected.json` |
| 原 operation 在 Host 退出后查询 | 显式旧 instance 与隐式选择均保原 ID、退出码 7，不把结果视为确定失败 | `runtime-disconnected.json` |
| 保存后重新启动同一 bundle | 新启动 ID `6654ae0c-f443-4ee9-8ce3-8ddbf164a069`、PID `93325`；dirty=false、ProjectRevision=7，全部 3 个节点的身份与内容相同 | `runtime-reopen.json`、`screenshots/gui-reopened-button.png` |
| 两个真实 GUI 同时运行 | 默认 attach 为 6；分别按两个 startup ID 精确 attach 均为 0 | `runtime-multiple-instances.json` |
| 复制后候选 binary | 复制品 help、instances、QA query 均通过；与受测 target binary 摘要相同 | `candidate-smoke.json` |
| 清理自启 GUI | 全部自启窗口通过 CUA 正常退出，最终 `instances=[]` | `post-cleanup-instances.json`、`processes.json` |

等待中途 transport 丢失、替换/畸形回执仍使用注入式 Transport 测试；真实 Host 退出后的原 ID
查询已经实测。两者分开记录，不把注入测试写成真实 IPC 中断现场。

独立 CLI 当前仅依赖 `cell_editor` 与 `serde_json` 两条直接依赖，均从 workspace 继承。
由于复用公开 automation，传递闭包仍包括 GUI/渲染；独立 package 不表示轻量依赖已完成。
本阶段未修改旧 GUI/Bridge/MCP 或 ProjectSession/Player 的生产实现。

EUI 构建前的完整环境检查曾报告多处不相关 LFS 缺失，见 `environment.log`，不能记为全仓
环境通过。实际所需五个字体已实体化且 SHA-256/长度匹配原 LFS pointer，见
`fonts-verification.json`。图标实体化造成的工作树状态不纳入本阶段提交。

## 静态检查记录

在当前源码工作树执行只读门禁，日志位于本机生成物的 `static/`：

| 检查 | 当前结果 | 日志 |
| --- | --- | --- |
| `python3 scripts/check_docs.py` | 通过，817 Markdown | `static/check-docs.log` |
| `cargo fmt --all -- --check` | 通过 | `static/cargo-fmt-check.log` |
| `git diff --check` | 通过 | `static/diff-check.log` |
| `python3 scripts/check_format_baseline.py --check` | 通过，85 格式族、89 个信封/codec 头类型；原 reply v1 新增 CLI producer 审计 | `static/format-baseline.log` |
| `python3 scripts/workspace_dependencies.py --check` | 通过，新 package/依赖边理由和生成图一致 | `static/workspace-dependencies.log` |

这些检查分别证明文档结构、格式、格式登记与声明依赖边，不替代 CLI/GUI 的行为验收。

## 本机生成物与范围限制

本阶段日志、请求/回执、QA 项目、验收 bundle、截图和可交付候选位于
`/Volumes/App/codex/Cell-editor-cli/c1/`，总览为 `validation-summary.json`。
构建缓存复用 `/Volumes/App/codex/cell-runtime/native-target/`，仍在本机约定生成物根内。
最终候选为 `/Volumes/App/codex/Cell-editor-cli/c1/bin/cell_editor_cli`，12,775,808 字节，
SHA-256 为 `fb49fc7ee9849489c6aaf3972325d8c9d1fb8b8c2d52546aa2cf3d3767752967`，
与受测 binary 一致；文档复核时再次计算摘要确认。

本轮实际平台为 macOS Native Unix transport；未执行 Linux/Windows 运行、wasm 构建、
全工作区 all-targets 或完整 LFS 环境验收。C1 没有修改共享模块或 GUI/Player 行为，
采用 CLI 全目标测试与既有 automation engine 定向回归；没有把这些结果扩大为后续阶段通过。
没有新增 GPU/声音能力，也没有宣称按钮画布外观验收通过。

## 后续阶段

- C2 已完成最小 D1–D3 接入，见 [C2 记录](cell-editor-cli-c2-evidence.md)；其结果不回写 C1 历史。
- C3 已完成独立 ReadOnly Host、author/saved 来源与受当前权限过滤的查询；本轮 macOS 实施与验收见 [C3 记录](cell-editor-cli-c3-evidence.md)。
- C4a 已完成：长期可写 Session、统一 Command、保存与 Undo/Redo；实施/验收见 [C4a 记录](cell-editor-cli-c4a-evidence.md)。
- C4b 已完成本轮范围：完整关闭/恢复与失败结果，见 [C4b 记录](cell-editor-cli-c4b-evidence.md)；C4c已完成本轮batch/三域作者等价、五图Inspector重开与受控正常退出，见 [C4c记录](cell-editor-cli-c4c-evidence.md)。
- C5a：本轮macOS Saved来源/GUI空闲与Connected/LocalSaved交付验收完成，旧失败及Canvas/Web/听觉限制见 [C5a记录](cell-editor-cli-c5a-evidence.md)；代码与记录独立提交，C5b/C6不因此完成。
- C5b：本轮macOS范围验收完成；九组Native/1065检查/14 canaries、GUI三类导入保存冷开、Busy修后两来源交付与原GUI Quit0/82项目文件/正式cold补后态已核，旧失败和live读取限制保留；代码与本轮验收记录纳入同一个独立提交。
- C5c：自身CLI adapter测试、运行与效果门已完成；旧候选双ABI PNG/EXR与最新父修候选inspect/Compact4 PNG/不覆盖分窗记录。gui=false且未改GUI，不追加GUI renderer门；OIDN SDK/完整RSS未验，代码与验收记录按同一独立阶段提交交付，见[C5c记录](cell-editor-cli-c5c-evidence.md)。
- C6：本轮macOS限定运行控制/四profile/Trial/UI/Debug与诊断范围验收完成；旧矩阵、新诊断exact和最终GUI窗口独立记录，Native CancelStart/实际kill等限制保持，代码与记录同一独立阶段交付，见[C6记录](cell-editor-cli-c6-evidence.md)。
- C7：本轮macOS限定发行/安装、Native与helper正负例、managed update、installed GUI同Run交互/作者纯度/正常退出范围验收完成；旧OS14/Recipe与final2244分窗，X1/X2/公证/OIDNSDK/Native Pending Cancel/RSS等未验项另列，代码与记录按同一独立阶段提交交付，见[C7记录](cell-editor-cli-c7-evidence.md)。

原共享编译器、Publish、Player 的已有实现仅是依赖基础，未计入本阶段新 CLI 验收结果。
