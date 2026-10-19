# Cell Editor CLI C4a 长寿命可写会话与统一作者命令记录

## 范围与基线

2026-10-19 开始、2026-10-20 收口，分支 `codex/cell-editor-cli-c4a`，起点 `a158cd89`（C3 已提交）。
**C4a 实现、自动回归、本轮 macOS 实际运行与最终静态门禁已完成。** 用户已批准依次完成
C4a、C4b、C4c，每阶段实现、测试、实际运行和文档同步后独立提交，不在阶段之间等待确认。
C1–C3 的历史结果仍以[实施记录](cell-editor-cli-progress.md)、
[C2 记录](cell-editor-cli-c2-evidence.md)和[C3 记录](cell-editor-cli-c3-evidence.md)为准。

本阶段按[批准计划 C4a](cell-editor-cli-plan.md#c4a-长寿命会话与统一作者命令)接入前台
`session serve --project PATH --write` 与精确 `--session ID` 连接：长期持有正式可写
ProjectSession、原 prepared/operation、共享 Command、保存和 Undo/Redo。GUI 已占写租约时
独立 writer 必须失败；连接 GUI 继续使用原会话，不能转成独立 writer。

C4a 的最小停止保护为排空已交接结果，并对完整 Session/cursor 执行 fully-published
检查；有未发布修改、未知结果或无法证实已完整发布时保留 Host。完整关闭选择、显式放弃、
恢复候选选择、故障结果和恢复同步投影留到 C4b；batch 与三域端到端等价留到 C4c。
不得把本阶段的安全停止保护计为完整关闭/恢复验收。

本机请求、日志、QA 项目、进程记录和候选统一位于
`/Volumes/App/codex/Cell-editor-cli/c4/c4a/`；共享专用构建缓存继续位于
`/Volumes/App/codex/cell-runtime/native-target/`。最终构建、源码与候选身份登记在 `candidate-manifest.json`；
本轮最终运行使用该复制候选，生产源码哈希已复核一致。

## 作品权威与结果边界

无窗口 Host 只承担 Provider、共享产品装配、transport 与调度；ProjectSession/ProjectCommand
继续拥有正文、权限、租约、Revision、历史、发布和恢复。不得构造 GUI Controller，也不得
直接读写 Content、Head、恢复日志或复制领域 reducer。当前 CLI 的传递依赖仍可能含 GUI/渲染，
运行时无窗口与依赖轻量化分别判断。

| 阶段 | 必须保留的含义 | 不能据此宣称 |
| --- | --- | --- |
| prepared | 原 opaque plan 绑定原读取 context，prepare 不改作品权威 | 已接受、已保存或可跨 Host 重用 |
| accepted_in_session | 原 Session 已确认作者修改，返回原 Diff/cursor/history 结果 | 恢复材料已同步或已 Published |
| recovery synced | 只有原正式恢复屏障和确切 cursor 的完成回执才能证明；C4b 单列投影 | 固定 sleep、进程存活或 apply 成功足以证明 |
| saved / Published | 显式 save 的正式冻结发布及 saved-through 范围 | 保存期间后续修改也已保存，或仅凭 dirty=false 可关闭 |
| Pending / Unknown | 保留原 operation 和原 Session，继续读取/恢复确定结果 | 非幂等重放安全、断连即确定失败、可以释放 writer |

查询返回的 `expected_context`、ProjectRevision、完整 SemanticRef 与领域 revision 原样贯穿
prepare/apply；不能刷新旧请求的基线来避开冲突。客户端断开不能丢弃已交接写 future 或自动
重放；服务端必须继续消费原结果。停止准入与完整发布判据均须由当前源码和回归复核。

## 验收门禁

| 门禁 | 当前状态 | 所需证据 |
| --- | --- | --- |
| selector / serve / 有界输入 / 精确启动身份 | 通过已覆盖范围 | CLI 48 回归与真实 binary；GUI/headless selector 不交叉选择 |
| 正式 writer lease 与无窗口装配 | 通过 | 正式 Provider/共享产品装配；第二 writer 与已有 GUI lease holder 现场拒绝 |
| 共用 engine、prepared/operation 与严格 context | 通过已覆盖范围 | 同一长会话跨客户端 prepare/apply；旧 context 拒绝；已交接 Pending 断连后查询原 ID |
| save / Undo/Redo | 通过本轮现场 | accepted/Published 分离，Undo/Redo 恢复原资产与身份，保存后新进程重开 |
| 停止保护 | 通过 C4a 范围，缓慢未解码连接限制见下文 | 已准入队列排空；dirty/完整 Session 发布门禁；未知写阻止释放；显式保存后正常退出 |
| 自动测试与 Native/共享 Web 编译 | 通过下列范围 | CLI 48、automation 148、delegation 10、headless 3、恢复 22、session_api 4、Project 309+38；Native/wasm 编译 |
| 真实进程运行 | 通过下列现场 | 主体 25 客户端；租约 5 客户端；断连 8 客户端与原 socket 交接；最终候选身份一致 |
| GUI / 视觉 | 未由 C4a 宣称通过 | C4c 的真实 GUI 打开与三域作品核对单列；无窗口 stdout 不代替视觉 |
| 文档、格式基线、依赖图和 diff | 通过 | docs 820、格式 85 格式族/89 codec、依赖/fmt/diff；新边界精确登记 |
| 阶段提交 | 随 C4a 实现与本文同批独立提交 | 具体身份以 Git 历史与本机 post-commit 记录为准 |

## 当前限制

C4b 的关闭/放弃/恢复与失败测试、C4c 的 batch 与 Blueprint/UI/Scene 完整等价尚未完成。
C5 发布/导入/配方、C6 运行控制与完整 MCP 不因存在可写 Host 而开放。平台、GUI、视觉、
声音和全工作区测试只报告本阶段实际执行的范围；待验收项不得从 C1–C3 结果推导通过。

Native socket 的 5 秒读取 timeout 当前作用于单次 read，尚不是整帧的绝对期限。同用户客户端
若在请求完整解码前持续缓慢发送，active handler 可以延迟安全停止；原 Session 留存，不丢弃
已接受的写结果。C4a 只证明正常停止和已准入队列排空，不宣称此情形下的整帧/关闭时间上限。
C4b 补绝对 frame deadline 与暂停读取消；该后续须继续保留所有已交接结果。

## 自动回归与编译

所有 Cargo 验证使用仓库锁定工具链 `1.99.0`、`--locked`；专用构建输出与 TMPDIR 位于
上述本机生成物根。未升级第三方依赖；Cargo.lock 只登记 CLI 新增直接依赖。实际原命令、
环境与源码哈希见 `candidate-manifest.json`，日志保留各轮失败与最终结果。
自动回归合计 **582 passed、0 failed**；总览见 `validation-summary.json`，各套范围如下。

| 验证范围 | 结果 | 日志 |
| --- | --- | --- |
| `cargo test --locked -p cell_editor_cli` | 48 passed：18 lib + 10 真实 binary process + 20 receipt | `logs/test-cli-final.log` |
| `cargo test --locked -p cell_editor --lib automation::` | 148 passed | `logs/test-editor-automation-final.log` |
| 共享 delegation 定向回归 | 10 passed | `logs/test-editor-delegation-final.log` |
| HeadlessHost 定向回归 | 3 passed | `logs/test-editor-headless-final.log` |
| 共享 SessionRecoveryHost 定向回归 | 22 passed | `logs/test-editor-recovery.log` |
| 共享 session_api 定向回归 | 4 passed | `logs/test-editor-session-api.log` |
| `cargo test --locked -p cell_project --lib --features memory-first-authoring` | 309 passed | `logs/test-project-lib.log` |
| Project 集成 asset_query / author_read / desktop_open / domain_relations / entrypoint / resource_read | 38 passed（1+6+11+12+1+7） | `logs/test-project-integration.log` |
| `cargo build --locked -p cell_editor_cli` | 通过，最终 Native 候选 | `logs/build-cli-final.log` |
| `cargo check --locked -p cell_project -p cell_editor --target wasm32-unknown-unknown` | 通过，共享调用方编译 | `logs/check-wasm-final.log` |

HeadlessHost 回归包括严格 context、客户端断开后原 apply 消费、未发布状态拒绝释放、显式
保存后可关闭和已准入队列停止屏障。automation 回归覆盖原 engine/回执/Host 来源；共享
恢复与 Project suites 验证其原权威协议。受影响的 GUI 授权适配提取由共享 delegation 回归
覆盖；本轮没有把这些无窗口测试写成 GUI 新构建或真实 GUI 编辑验收。

最终 HeadlessHost 3 回归在 queue-drain 修复后通过，随后只发生格式化；最终 CLI、automation
及 Native 候选在稳定生产源码上重验。构建无函数 helper pin；本阶段不执行外部 guest，不能
把可写作者 Host 当成 runtime/helper 验收。既有编译 warnings 没有纳入本阶段无关修复。

## 最终候选与实际进程现场

最终候选为 `candidate/bin/cell_editor_cli`，163,408,352 字节，SHA-256 为
`84f00aedab9dbd17c24d61168945f3f7fe41ea29c9dcbf9cf446445ad27add43`。
文档复核时对 manifest 中全部 Rust/manifests/lock/toolchain 文件重新计算摘要，均匹配。
运行记录使用此复制候选；文档更新与源码构建身份分别登记，不把同一路径的后续 binary
默认视为原受测 executable。

QA 来自 C3 `qa/Saved.cell` 的副本，原 Published Revision 为 14；来源及副本见
`fixture-preparation.json`。没有修改原 C3 工程。最终运行分为三组：

| 现场 | 结果与边界 | 证据 |
| --- | --- | --- |
| 主体 25 次独立 CLI 客户端、原服务及新进程重开服务 | query/prepare 不改作者基线；创建 UI 资产 apply 返回 accepted；后续同路径冲突失败保留此前成功前缀；Undo/Redo 恢复原身份；dirty close 拒绝；显式 save 至 Revision 15/saved-through seq 3 后正常停止；新进程读取同一正文与身份，旧 context 被拒绝 | `runtime-main-records.json`、`runtime-summary.json`、`logs/runtime-acceptance-final.log` |
| writer/selector 5 次 CLI 客户端 | 第二 headless writer 和已有 GUI lease holder 均令独立 open 返回 lease_busy；原 writer 保持存活；GUI/headless selector 不交叉选择 | `lease-records.json`、`lease-summary.json`、`logs/runtime-leases-final.log` |
| 原 socket Pending 交接后断连，8 次后续 CLI 客户端 | 先获得原 Pending/operation，再关闭该客户端连接；新进程查询同一 operation 得到原 accepted_in_session，不重发 apply；显式保存、查询 clean 后正常停止 | `disconnect-records.json`、`disconnect-summary.json`、`logs/runtime-disconnect-final.log` |

主体 Host startup 为 `a1c6248b-124f-4305-8016-dd7f12822e05`，重开 Host 为
`462e7e01-0f0c-4211-932f-6cc80bf47ac9`；新建资产为
`asset:01a154e2-a690-7412-9109-db6b0b53f763`。完整输入、stdout/stderr、退出码与实际
进程身份留在上述机器记录，不以本页摘录替代原证据。
共计 38 个 CLI 客户端进程、4 个成功前台服务进程，另有 1 个旧 GUI 租约对照与 2 次原 socket
RPC（attach/apply）；这些类别分别计数，没有把服务端或 raw RPC 算成新 CLI 客户端。
验收自启进程已全部清理，见 `validation-summary.json`。

租约对照 GUI 为 C2 已有 bundle，仅作为已有 writer：`lease-summary.json` 中 PID 7795、
startup `f2dedbf5-c933-4906-afa5-b9b88ca0906a`。其清理为 SIGTERM（-15），不能当作
本阶段新 GUI 构建、正常关闭或 C4 生命周期验收。Headless 的正常停止另有明确
`session_stopped` 事件与退出证据。

初轮 socket 探针在读到 Pending 前直接断开，得到 Unknown，不能称为服务端已接受；原错
保留在 `logs/runtime-disconnect.log` / `logs/runtime-disconnect-diagnostic.log`。最终补验先取
Pending 交接再断连，二者分开。旧候选、初轮现场和 queue-barrier 修复前的测试日志保留，
只有上述最终候选/最终现场计为本阶段运行门禁。

## 静态门禁与环境

最终静态检查全部通过，结果登记在 `final-static-results.json`：

| 检查 | 结果 | 日志 |
| --- | --- | --- |
| `python3 scripts/check_docs.py` | 通过，820 Markdown | `logs/check-docs-final.log` |
| `python3 scripts/check_format_baseline.py --check` | 通过，85 格式族、89 codec 头类型 | `logs/check-format-final.log` |
| `python3 scripts/workspace_dependencies.py --check` | 通过 | `logs/check-dependencies-final.log` |
| `cargo fmt --all -- --check` | 通过 | `logs/fmt-final.log` |
| `git diff --check` | 通过 | `logs/diff-check-final.log` |

序列化审计精确登记原 Instance v1 的 headless 元数据、精确 attach 比较、原 Store 错误码投影
及原 CLI reply v1 的多行 serve 事件；未增加格式族/版本。dependency policy 与生成图同步
更新 CLI→Editor/Project 的实际理由，不新增正式模块到 app 的反向依赖。

EUI 环境检查报告 812 个未实体化 LFS 资源，原始状态保留在 `logs/environment.log`。
所需五个嵌入字体已重新核长度/摘要且与 C3 一致，见 `fonts-verification.json`，实际构建
通过另行报告。CLI 传递依赖仍包含 Editor GUI/渲染，运行时不创建窗口/设备不代表依赖轻量化。
本轮没有 Linux/Windows 实际运行、浏览器 GUI、全工作区 all-targets、声音或渲染视觉验收；
wasm 检查只证明受影响共享调用方编译。Blueprint/Scene 与 GUI 成品打开的真实核对留到 C4c。
