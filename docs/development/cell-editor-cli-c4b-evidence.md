# Cell Editor CLI C4b 关闭、恢复与失败结果记录

## 范围与基线

2026-10-20，分支 `codex/cell-editor-cli-c4b`，起点
`6d9cfa7e4afc0d520a5ed8e5f3caf52917736673`（C4a 已提交，开始时工作树干净）。
**C4b 实现、自动回归、本轮 macOS 实际运行及最终静态门禁已完成。**
用户已授权 C4a→C4b→C4c 连续推进，每阶段独立实现、测试、运行、文档与提交，无阶段间确认。
已完成 C4a 的事实保留在 [C4a 记录](cell-editor-cli-c4a-evidence.md)，不能计为本阶段新验收。

本阶段按[批准计划 C4b](cell-editor-cli-plan.md#c4b-关闭恢复与失败结果)接入完整的状态、
关闭选择、显式项目级放弃、恢复候选与明确选择恢复/原请求 reconciliation，并处理保存和
未知结果。ProjectSession 继续拥有唯一作者权威；Host/CLI 不删除或改写恢复文件来模拟放弃。
batch 与 Blueprint/UI/Scene 端到端 GUI/Headless 等价仍在 C4c 单独验收。

本机生成物位于 `/Volumes/App/codex/Cell-editor-cli/c4/c4b/`，包括日志、请求/回执、QA 工程、
服务端点、失败材料与候选。构建缓存继续使用 `/Volumes/App/codex/cell-runtime/native-target/`。
最终运行须匹配本阶段最终源码及 binary 哈希；不能把 C4a 候选或生产源码变更前的现场
自动归到本阶段最终验收。

## 权威边界与本阶段合同

| 能力 | 权威与要求 | 不能据此宣称 |
| --- | --- | --- |
| 状态 | Core 给出同一 Session/cursor 的实际 accepted、recovery-synced、saved prefix 和完整发布判据 | apply 成功、经过固定时间或 dirty 文档为空即可释放 |
| 保存 | 原冻结 SaveFlight、显式 Project/Document/Settings scope、saved-through、Checkpoint/Preserve/UndoSave | 局部保存发布所有 dirty；保存前缀包含保存期间后续编辑 |
| 关闭 | 先停新作者工作、排空已交接结果/恢复 I/O，按原完整发布判据决定释放 | 断连或停止信号可直接 drop 写 future |
| 显式放弃 | Core 冻结实际已保存根，项目级恢复已 Published 内容；成功后退役旧 author epoch/历史 | 把未保存目录/设置留作第二份作者权威，或靠 CLI 删除 sidecar |
| 未知发布/放弃 | 保留原 Session、冻结请求、原 SaveFlight/来源，先 reconcile 原结果 | 对未知非幂等请求换 ID 重放、假装已失败或强制释放 |
| 恢复候选与 restore | 原正式发现/校验，调用者明确选择确切候选；保留损坏/外改诊断 | 打开项目时任意选“最新”覆盖作者状态 |
| Native ingress | 完整 frame 的绝对期限与暂停读取消，原已准入队列继续排空 | 取消已经交接的作者操作或丢失 late Applied |

Document save 的 `saved_through` 可以等于冻结 cursor，同时其它 active 或 archived/tombstone
dirty 作者正文仍被 retained root 持久保留；该 prefix 表示耐久的冻结作者根，不表示所有字段
都有 saved AssetRevision。Settings scope 可能保留较旧 prefix。完整关闭独立要求所有 active/
tombstone copies clean、无 unpublished root、无 Pending/Unknown 屏障，不能从
`saved_through == cursor` 推导。C4b 修复完整关闭/no-op/retained root 对 archived dirty 的
判断，不改变现有 Document save prefix 合同。
若 Project save 后只剩 archived dirty 正文，没有其它 Catalog/Settings/active 正文工作，
再保存明确 Unsupported，需项目级 discard 或还原删除资产后保存；不得产生假的 Validated clean。
discard 的完整 typed 回执在发布前按 8 MiB 上限校验（Diff 先计费，不截断，保留诊断余量）；
即使正文/投影符合 512 MiB 来源预算，过大的完整 Diff/result 仍须在任何 Head/作者变更前拒绝。

C4a 已记录 Native 5 秒单次 read timeout 不能限制持续缓慢的未解码帧；该历史事实不回写。
C4b 将修复此 liveness 缺口，并分别验证 predecode 连接取消与已准入作者操作排空。
一个连接被取消不代表对应非幂等请求确定未执行；是否交接须根据原 operation/回执判断。

新状态/放弃接口应落在现有 Project authority 和 Provider/Session Port；Desktop/Web 共用
Core 行为，未实现 Provider 明确 Unsupported。对外状态只投影有界 DTO，不序列化内部 Catalog、
权限数据库、SaveFlight 或恢复日志；所有作者/保存/恢复选择保留严格 context 与完整身份。
Core 新增 `query_session_lifecycle` 与显式 `discard_all_session_edits` /
`reconcile_discard_all_session_edits`，详细合同见
[AcceptedRoot API](../../project/docs/accepted-root-commands.md#exact-lifecycle-status-and-explicit-project-wide-discard)。
CLI 的 C4b 语法、strict body 与 lifecycle JSONL 见
[CLI README](../../app/cell_editor_cli/README.md#关闭状态与恢复选择c4b)；本轮最终行为、候选与范围见下文。

显式 close 的确定 `unpublished_state` 映射退出码 4；unknown/recovery_required 仍为 7
并保留原 operation。Signal close-refused 只输出服务事件且继续运行，不能混同新的进程退出码。
已知 typed Core 结果若完整 wire body 无法交付，保留已知结果证明并标明 body omitted /
result-body-unavailable、`complete_diff:false`、`retry_safe:false`，CLI 返回 1；它不是完整
Diff 成功，也不能伪造为未知执行或成为重放依据。真正 Unknown/RecoveryRequired 继续返回 7。
ack/tombstone 摘要保留上述不完整标记。恢复后的正式 proof 若暂时 Busy，只对原不可变 proof
查询作有界重试，保留原恢复回执和来源，不重新执行 restore。

## 验收门禁

| 门禁 | 当前状态 | 所需证据 |
| --- | --- | --- |
| Core status、真实 prefix 与完整发布判据 | 通过已覆盖范围 | Core 327 含 lifecycle 18；实际 saved/recovery/accepted 分离与 full-published 状态 |
| 显式 project-wide discard | 通过下列范围 | 完整 typed Diff/8 MiB 发布前回执预算；局部 Document/Settings retained-root、active/tombstone dirty、no-version initial、冷重开、新 epoch/历史清除 |
| Project/Document/Settings save 与冻结前缀 | 通过回归与局部保存现场 | 原 scoped save、saved-through 合同保留；手动/自动/UndoSave 与 suffix 来源回归；其它 dirty 未隐式发布 |
| 关闭与未知结果 reconciliation | 通过回归，真实故障场景单列 | 原 save/discard/restore 结果保留；原冻结请求重查；未知 Head/后置权限失败由注入回归验证，真实 I/O 拒绝为确定失败 |
| 恢复候选/明确 restore/损坏与外改 | 通过下列范围 | 真实恢复已同步后 SIGKILL、显式选择恢复/冷重开；陈旧候选拒绝；损坏/外改由 Core/Host 回归覆盖 |
| Native frame deadline / pause-read cancellation | 通过真实 socket 与回归 | 58 次持续进度仍 5.017 秒拒绝；pause partial reader 0.063 秒返回 Busy、服务退出 0；原已交接结果继续消费 |
| CLI 参数/strict context/输入预算/JSON | 通过 | CLI 59；候选身份/路径预算在连接前校验，raw/分组同合同，已知 body omitted 不冒充完整成功 |
| 编译与自动回归 | 通过下列必需范围；额外 Editor no-default 基线失败单列 | Default Native CLI、共享 wasm；各套测试范围见下文 |
| 实际进程与保存/恢复重开 | 四组最终现场通过 | recovery / partial discard / save I/O failure / ingress，最终候选及源码哈希匹配 |
| 文档、格式、依赖、fmt、diff | 全部通过 | docs 821、格式 85/89、依赖/fmt/diff；精确新边界登记 |
| 阶段提交 | 随 C4b 实现与本文同批独立提交 | 实际身份以 Git 历史与本机 post-commit 记录为准 |

## 当前限制

本页只报告下列最终源码与已执行范围，初轮现场不替代最终候选。C4c batch/三域等价、C5 发布/
导入/配方、C6 运行控制、完整 MCP、其它平台实际运行均按各自阶段报告。
本阶段任何故障现场都须区分已接受、恢复已同步、已 Published 和结果未知，不能以统一
“失败”掩盖已经确认成功但尚未保存的修改。

额外的 Editor no-default/PublishedOnly 编译检查被基线源码 profile 阻塞，未通过，也不是环境
失败：`ui/recovery_integration.rs:369` 引用未启用 feature 的 `session_autosave`，`ui.rs:4060`
调用该 profile 下不存在的 `poll_async_without_publication`。测试代理已在 C4a `6d9cfa7e`
核实这两处相同代码/错误，原始日志为 `logs/check-editor-published-only.log`；本阶段不顺带
扩大修复。Default CLI Native 与受影响 Project/Editor wasm 门禁独立报告，不能用它们
替代或美化这次额外 profile 的源码错误。
`published-only-baseline-failure.json` 登记上述两个文件的 HEAD/current SHA 对照，证明该
失败来自未改动的基线源码，不是本阶段修改后才出现的环境诊断。


## 自动回归与编译

验证使用锁定工具链 `1.99.0` 和 `--locked`，构建/TMPDIR/端点均在本阶段约定目录，实际
命令与环境见 `candidate-manifest.json`。CLI Native 候选没有设置函数 helper build pin；
本阶段不执行外部 guest，也不从作者 Host 推导运行能力。生产源码冻结后完成以下最终门禁，
合计 **856 次测试执行通过、0 failed**，汇总见 `validation-summary.json`；Project 默认与
memory-first profile 的用例存在重叠，这不是 856 个互不重复的测试定义。

| 范围 | 最终结果 | 本机日志 |
| --- | --- | --- |
| `cargo test --locked -p cell_editor_cli` | 59 passed：21 lib + 11 真实 binary process + 27 receipt | `logs/test-cli-final.log` |
| Editor `automation::` | 155 passed，包含新增已知 typed outcome body 不可交付/授权回归 | `logs/test-editor-automation-final.log` |
| Editor HeadlessHost | 5 passed | `logs/test-editor-headless-final.log` |
| 共享恢复调度 | 24 passed | `logs/test-editor-recovery-final.log` |
| GUI origin/source retirement | 10 passed | `logs/test-editor-origin-final.log` |
| UI automation 集成定向 suite | 9 passed；此前单项 1 不重复计入最终 suite | `logs/test-editor-ui-automation-final.log` |
| 共享 delegation | 10 passed | `logs/test-editor-delegation-final.log` |
| session_api | 4 passed | `logs/test-editor-session-api-final.log` |
| Project `memory-first-authoring` lib | 327 passed，含本阶段 lifecycle 18 回归；不重复相加 | `logs/test-project-lib-final.log`、`logs/test-project-lifecycle-final18.log` |
| Project 集成 asset_query / author_read / desktop_open / domain_relations / entrypoint / resource_read | 38 passed（1+6+11+12+1+7） | `logs/test-project-integration-final.log` |
| Project 默认 feature lib | 215 passed | `logs/test-project-default-final.log` |
| Native CLI build | 通过，最终复制候选 | `logs/build-cli-final.log` |
| Project/Editor wasm check | 通过，共享调用方编译 | `logs/check-wasm-final.log` |
| 额外 Editor no-default check | **失败：两处未修改的基线源码 profile 错误**，详见上文 | `logs/check-editor-published-only.log` |

Core lifecycle 回归覆盖准确 status、已完整发布 no-op、Project/Document/Settings 部分保存、
仅 archived dirty 状态、完整 active/archived 语义 Diff、no-version initial 身份、冷重开、
权限撤销、外改/损坏保存来源、预算失败、后置 Head 已发布但安装失败、原不确定请求一次
reconciliation claim、清理失败后的陈旧材料与旧 opaque plan 拒绝。完整回执超过 8 MiB 的
无损 Diff 在发布前拒绝；旧/新 Head 未确定时不丢失原作者状态。

上述未知发布、原请求 reconciliation 与权限/config 竞态使用可注入 Core/Host fixture，
没有写成真实 filesystem unknown-publication 现场。真实文件权限故障另列为确定拒绝，保存
结果已知后才发起后续正常 save。GUI origin/UI integration 是原调用方测试，不等于真实 GUI
窗口与 headless 新作品的视觉/三域等价；该产品门禁留给 C4c。

## 最终候选、源码与格式身份

最终候选为 `candidate/bin/cell_editor_cli`，165,146,512 字节，SHA-256
`a2027e04a0ee29d35e454d7524f4a04d01987ab1262467eef0bddd81af43ecca`。
`candidate-manifest.json` 登记所有变更 Rust、Cargo manifests/lock、toolchain 的摘要；文档
复核时当前源码全部匹配。格式 registry 也被 `app/cell_editor/src/format_registry.rs` 的
`include_str!` 编译进 Editor：该编译输入 SHA-256 为
`2131d495825235089f7f5189302b8e640dfd5ed9efc2ac2bf834389d68110777`，先于最终 binary
生成且与当前文件一致。不能只更新磁盘 registry 而拿旧编译输入的候选作为同一源码验收。

所有最终运行由 `run_runtime_final.py` 启动，四组均退出 0，总览
`runtime-final-results.json`；QA 由 C3 `qa/Saved.cell` 独立复制，本阶段脚本创建 `Recovery.cell`、
`PartialDiscard.cell`、`SaveFailure.cell`、`SlowIngress.cell`、`UnknownClose.cell` 等独立故障
fixture，来源见 `fixture-preparation.json`，未修改原 C3 工程。

| 最终现场 | 已证明的范围 | 记录 |
| --- | --- | --- |
| recovery：26 个 CLI 客户端 | 已接受但未保存，正式 status 观测 recovery-synced seq 1 / saved seq 0 后 SIGKILL（-9）；新进程未隐式恢复，显式 list/选择，陈旧选择拒绝，restore 恢复原作者 cursor/正文；Undo/Redo、保存后冷重开保持 | `recovery-records.json`、`recovery-summary.json`、`logs/runtime-recovery-final.log` |
| partial save/discard：38 个客户端 | 保存一个 Document 后另一正文 dirty 保留；Settings 保存 main 后 prefix 仍为 1、cursor/recovery 为 3；close 确定拒绝，stale discard 不改状态；明确 discard 后 PR 18、新 epoch seq 0/fully-published、保存的正文/main 保留、未保存正文回到保存根、历史清空、冷重开一致 | `partial-discard-records.json`、`partial-discard-summary.json`、`logs/runtime-partial-discard-final.log` |
| save I/O failure：17 个客户端 | 实际 publication objects 目录权限 0755→0500，保存确定 Rejected/OperationFailed；Head 摘要不变、先前 accepted/历史仍可 Undo/Redo；恢复 0755 后明确新 save 成功、clean 并正常 close | `save-failure-records.json`、`save-failure-summary.json`、`logs/runtime-save-failure-final.log` |
| ingress：2 个 CLI 客户端及 raw socket 探针 | 原未解码帧持续 58 次进度写入，5.017 秒按绝对 frame deadline 拒绝；另一 partial reader 在暂停后 0.063 秒收到 Busy，服务退出 0/输出 stopped；不丢失已交接作者操作的证明由 automation/Host 队列回归另给 | `ingress-records.json`、`ingress-summary.json`、`logs/runtime-ingress-final.log` |

这四组共 83 个 CLI 客户端与 8 个前台服务：7 个正常关闭、1 个仅在正式 recovery-synced
证明之后故意 SIGKILL。raw socket 探针不计为额外 CLI 客户端。验收自启进程已全部清理，
`validation-summary.json` 的 live-owned 列表为空。Recovery 的 SIGKILL 是专门的持久恢复
现场，不能记为正常关闭；其它 clean 服务
停止具有原终态/`session_stopped` 和退出证据。C4a 的 read-timeout 限制保留历史，本阶段的
绝对 deadline/pause cancellation 由新的真实 socket 现场独立证明。

初轮/临时 binary、provisional 和 first-pass 日志保留用于追溯；只有上述最终候选及四组
final 现场计入本阶段完成门禁。没有 Linux/Windows/browser GUI、全工作区 all-targets、
声音或渲染视觉验收，wasm 结果只表示共享编译。完整 LFS 环境的原错与所需字体实体化
证据分别保存在 `logs/environment.log`、`fonts-verification.json`；812 个无关 LFS pointer
仍未实体化，所需五个字体已核实。不能将局部构建成功称为全仓资源准备完毕。

## 最终静态门禁

最终静态检查全部通过，见 `final-static-results.json`：

| 检查 | 结果 | 日志 |
| --- | --- | --- |
| `python3 scripts/check_docs.py` | 通过，821 Markdown | `logs/check-docs-final.log` |
| `python3 scripts/check_format_baseline.py --check` | 通过，85 格式族 / 89 codec 头类型 | `logs/check-format-final.log` |
| `python3 scripts/workspace_dependencies.py --check` | 通过 | `logs/check-dependencies-final.log` |
| `cargo fmt --all -- --check` | 通过 | `logs/fmt-final.log` |
| `git diff --check` | 通过 | `logs/diff-check-final.log` |

新序列化只登记原 Head/Catalog 的精确来源比较/指纹、lifecycle DTO 和 typed outcome 的有界
已知结果证明；没有新增文件格式族/版本、平行 journal、CLI 历史或恢复日志。
