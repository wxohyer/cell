# 按文档加载存储的旧版基线

新版同一端点的时间及无关正文读取量见[文档格式桌面首编实测](new-format-first-edit.md)。

2026-11-21，仓库审核点 `5a8a4965b`。本次只读复核了封存物、样本和 2026-11-19 的原始桌面收据。样本和配方身份已冻结。B4 补采了即时首编，直接读取及摘要计数仍待采集。阶段门禁见[按文档加载设计](../../architecture/document-scoped-project-storage.md)。

## 固定输入

下表摘要均为 SHA-256。本机收据路径以 `/Volumes/App/codex/cell-packed-rollout/` 为根，归档另存于 `/Volumes/App/codex/cell-packed-format-baseline-f84f424be/`。

| 实物 | 路径与摘要 |
| --- | --- |
| 旧版应用归档 | `editor-baseline.zip` · `f43129fd7c6bf287fdb319da78c97e595c11de4a94895e69ba9db2f4a9d6ad53` |
| 旧版工程归档 | `course-baseline.zip` · `36d042a409a34dda982882f29519443296119d6b48f5771077ed80e246fac3c6` |
| 旧版 A2 实测桌面程序 | `baseline/app/Cell Editor.app/Contents/MacOS/cell_editor_desktop` · `639fe58c02db1d198fe8d53db8e510866187ea74945dde807ba8d019638a1359` |
| 旧版 A2 正式 CLI | `recipe/A-cell_editor_cli` · `a75eb180f2d08d4bcc7c5a90ecec8733040e0b2761a58209af883c4ab4726695` |
| 上一轮最终签名 B4 桌面程序 | `candidate/desktop-validated/Cell Editor.app/Contents/MacOS/cell_editor_desktop` · `bd4cc1e9ddbd9613dd361ba57c79b876344f2b1c4a510c0e6cfa401f8881c479` |
| 用户指定原样本 HEAD | `baseline/Picker3/Reader.cell/.cell/HEAD.json` · `0432d969c5d062352338bd41cbec35b79ad02a0b48ae5bc14cbc20e3bf14fd7a` |
| A2 选择器实际副本初始 HEAD | `baseline/PkCourseA2/events.jsonl` 的 `final_disk.initial_head_sha256` · `b2488b5b7b3ef526f3cdd6228d8b3b19d3ddcd2f9d1b6b8612c02a01343f2473` |
| B4 正式选择器副本初始 HEAD | `recipe/B/Reader.cell/.cell/HEAD.json` · `46a9fae390c3d7b9b7430bed95cd8f44e8f5845b8148f37375991f115d363ae5` |
| 冻结的正式命令配方 | `recipe/parabola-command-recipe-v1.jsonl.gz` · `0e8644294edba4565e2fd9320166d6f5481d10be2351613e85a6a5bc161c2c93` |
| 最终课件意图 | 同生成物根目录下 `cell-parabola-initial-20261106/inputs/full-intents-05-delivery.json` · `6bf86617a43f37e93f280f4e4e4d994e928de2b79e1fbac0d7dd48bdc7cdfe46` |

两份归档通过 `shasum -a 256 -c SHA256SUMS`。对原样本做了第二次逐文件验证，归档和 Picker3 各 27,324 个文件，路径及内容全部相同。按相对路径排序，每行写入文件 SHA-256、两个 ASCII 空格、UTF-8 路径及 LF，所得序列的 SHA-256 为 `ad687f6dce3d9f32f87422ef3091b75ba02856eacb93f26543aecca0ee00e5d1`。验证过程从 ZIP 和实际目录直接读取，无需解包或写入。A2 桌面程序以封存实物摘要定位。旧版源码比较点 `f84f424be4de92306fbc0957eb0cf042e09fc0f9` 对应 CLI 重建，封存桌面包的构建登记为带未提交修改的 `b2664b6fb454f02102bbc40316b1f74ceb56ab04`。正式配方、保存点和历史尾部见[配方记录](../../development/packed-course-recipe.md)。

## 同一观察时钟上的桌面记录

现有收据使用 Mac16,13、arm64、16 GiB 和 macOS 27.2.1（26B131），在接电时从 USB SSD APFS 卷的副本以独立 PID 打开，系统页缓存保留。选择起点为驱动发出文件面板回车前的 `selection_input`。首帧取观察者读到正确项目、Main.eui 及修订的 `SAVED_PREVIEW_PRESENTED`。可写取同一项目与文档 `pending=false`、`write_enabled=true` 和实际写租约匹配后的 `handoff`。

| 选择器记录 | 确认至首帧 | 首帧至可写 | 发起首编至 Accepted | Accepted 至 RecoverySynced | 打开峰值 / 稳态 RSS |
| --- | ---: | ---: | ---: | ---: | ---: |
| A2，PID 10192 | 1.014 s | 17.321 s | 0.507 s | 0.926 s | 366,528 / 365,312 KiB |
| B4，PID 12820 | 1.047 s | 17.354 s | — | — | 359,168 / 359,296 KiB |

A2 首次作者操作是对同一桌面 Session 正式应用 `ui.text`，目标为 Main.eui 的「二次函数实验」按钮，确认前后文本分别是「二次函数实验」和「二次函数实验 · 基线」，作者游标从 3582 增至 3583。正式命令回执和会话同步状态分别对应 Accepted 与 RecoverySynced。该轮实测选择器确认至收到第一笔 Accepted 为 **29.670 s**，至观察 RecoverySynced 为 **30.596 s**。可写至分派的 **10.827 s** 包含量具在交接后为 RSS 稳态刻意等待的 10 秒及命令准备，当轮端点只适用于原协议。后续对照应在可写后立即查询、准备、分派同一目标和文本，记录真实回执，再完成单独的稳态采样。A2 的即时首编端点仍缺测。

A2 的后续 Undo、Redo 和 Save 沿用同一 Session。观察 Saved 用时 1.874 s，作者游标至 3585、发布修订至 6。A2 初始物理副本 27,322 个文件、58,675,931 逻辑字节、122,589,184 分配字节。作者操作窗口观测到 125,493,248 分配字节峰值，保存后静止盘点为 27,464 个文件、61,141,916 逻辑字节、125,485,056 分配字节。整理报告 `BudgetExceeded` 后延期。B4 这一轮只做选择器打开，物理副本维持 4,416 个文件、43,811,027 逻辑字节和 59,392,000 分配字节，HEAD 前后一致。用户指定的 Picker3 初始量另记为 27,324 个文件、58,692,517 逻辑字节和 122,609,664 分配字节。[原样本桌面基线](../../development/packed-project-format-baseline.md)

原始收据为 `baseline/PkCourseA2/{events,rpc,rss,disk}.jsonl`、`baseline/PkCourseB4/{events,rss}.jsonl`、同目录的 `summary.json` 和 `gui.stderr`。两个 `events.jsonl` 的 SHA-256 分别为 `a63aada74a6ba85c379e9f447a089aada14fa3ea2aa80284cc5045e909990f91` 与 `e70bbf77eef707c65cc70e4a12204e1bc4b100c75444e1221263c58bd59eab22`。各一次桌面样本，当前只能保留逐轮观测值。[上一轮最终复测](../../development/packed-project-format-plan.md#日常保存后的冷恢复与最终桌面复测)

## B4 即时首编补测

2026-11-21，使用上表签名 B4 和单独课件副本，从初始 HEAD `46a9fae390c3d7b9b7430bed95cd8f44e8f5845b8148f37375991f115d363ae5` 启动新桌面进程 31727。取消交接后的 10 秒稳态等待与编辑前截图，交接后即通过正式 CLI 取得项目上下文、准备和应用同一 Main.eui 标题变更。选择器确认至首帧 **0.905 s**，首帧至可写 **16.541 s**，可写至分派 **1.094 s**，分派至 Accepted **0.427 s**，Accepted 至 RecoverySynced **2.133 s**。

确认起点至第一笔 Accepted 为 **18.968 s**，至 RecoverySynced 为 **21.102 s**。正式回执和随后状态均确认作者游标 3583，正式查询确认新标题，发布修订保持 5。93 次采样覆盖选择至编辑同步区间，峰值 **376,144 KiB**。本轮未采稳态。副本从 4,416 个文件、43,811,027 逻辑字节、59,392,000 分配字节增至 4,530 个文件、43,902,783 逻辑字节和 59,883,520 分配字节。样本只覆盖一次打开和第一笔编辑。本轮补测没有直接 I/O 或摘要计数。

原始收据为 `/Volumes/App/codex/b4-first-edit/FirstB4/` 下的 `events.jsonl`、`rpc.jsonl`、`gui.stderr`、`rss.jsonl` 和 `summary.json`。`events.jsonl` SHA-256 为 `83a1d3c421a54bb9a9713980f053f6fad3c576dcdf1d91e370d50da958e8c81b`。A2 旧协议的首编总时间含额外等待，两次总时间目前只用于各自的时间审计。

仓内[选择器首编量具](../../../scripts/measure_document_first_edit.py)在另一副本复跑，PID 32313，选择至首帧 0.927 秒、至开放写入 18.027 秒、至 Accepted 18.996 秒、至 RecoverySynced 20.662 秒。原始记录在 `/Volumes/App/codex/b4-first-edit/RepoB4/`。两轮均未清系统页缓存。

新版选择器的 `--document-gate` 仍以同一观察者收到正式 Accepted 为端点。
计时后运行[读区间核对](../../../scripts/document_read_audit.py)，分别从冻结副本和编辑后副本的
HEAD 遍历目录及文档索引，按每个不可变段内的实际区间归属统计。验收夹具须同时有
Main.eui 和另一份未打开的文档。整段读取即使从 Main.eui 页开头起读，覆盖邻近文档的
部分也会单独计入。无归属区间、无当前正文读数、读取无关正文或首帧/首编超过 2 秒
都会令该轮失败。计量范围是 Native Storage Port 请求的文件正文，不含 OS 块预读。

阶段二使用[独立 UI 夹具创建器](../../../editor/ui/examples/document_first_edit_fixture.rs)
把只读导出的 Saved UI 交给正式项目创建入口，并加入第二份 UI。实测夹具为
`/Volumes/App/codex/cell-document-storage-stage2/ui/PickFixture.cell`。初始 5 个文件
共 894,024 逻辑字节、909,312 分配字节，3 个不可变段有 29 个可独立归属的区间。
此入口冻结第一笔编辑的内容与身份。阶段四的 8 MiB 验收另用冻结配方从空工程重建，
执行编辑、保存、恢复及整理后再统计全部文件和目录。

## 读取诊断和缺测项

B4 独立桌面副本的 LLDB 分段从 Provider 恢复到 Main.eui 交接共 17.576 s，其中 checkpoint 9.568 s，保存证明及首帧 WAL 准备 5.891 s，两帧 WAL 验证 1.005 s。含调试停顿，另以启动路径打开。`compare/edit-gate-profile/phases.log` SHA-256 为 `26ae83975cf12fa8983eceecbf139fc2d056fc41a0db8edc2dcdd316e79fa57a`。

另一次独立正式只读会话的主线程有 2,808 个栈样本，其中 766 个栈顶在打开文件，219 个在读取路径元数据。样本命中可定位成本，直接的读取调用数、字节数及摘要校验数均缺失。文件分配量和包大小也无法给出累计读取字节。`compare/edit-gate-sample/sample.txt` SHA-256 为 `d0b464e814638150bae29d0e9eddd078c654a7caaa1ff8de3ece69bbf1469123`。

补测需要将选择至首帧、首帧至可写、可写至 Accepted、Accepted 至 RecoverySynced 分窗。为每窗单列 Storage Port 的全读、范围读、实际返回字节和失败次数，并在逻辑对象完整性验证处采集实际摘要次数及输入字节。路径元数据操作和包缓存命中另记。记录量具、采样范围、构建摘要及额外观测开销。冻结程序的计时仍使用原签名构建；若计数依赖另编诊断构建，应另登记其构建、项目副本和追踪口径。当前证据覆盖已冻结的实物、两侧桌面开放与实际编辑端点、B4 即时首编、RSS、磁盘和调用栈诊断。A2 即时首编及读量化门保持待验证。

文档独立历史、多文档保存及新进程恢复见[文档会话定向验收](document-history.md)。

完整课件重建、进程退出及文件实盘占用见[课件重建与整理](course-compaction.md)。

## 补测的旧版发布构建

用封存源码 `5a8a4965b`、原 Cargo.lock 和 release 配置重建签名桌面与匹配的 CLI。三轮以同一 B4 完整工程的独立副本经系统选择器打开，确认标题编辑的正式 Accepted 回执及随后的可靠同步。起点为向已核实完整目录路径的系统“打开”按钮发出 AXPress。每次启动新进程，系统文件缓存沿用本机正常状态。

| 轮次 | 选择至首帧 | 选择至可写 | 选择至首笔 Accepted | 选择至 RecoverySynced | 选择至 Accepted 峰值 RSS |
| --- | ---: | ---: | ---: | ---: | ---: |
| ReleaseOld06 | 0.469 s | 21.487 s | 23.893 s | 26.381 s | 285,456 KiB |
| ReleaseOld07 | 0.302 s | 15.656 s | 16.279 s | 18.044 s | 327,488 KiB |
| ReleaseOld08 | 0.245 s | 14.389 s | 14.993 s | 16.887 s | 327,968 KiB |

另一次使用带 I/O 及 `BlobId::for_bytes` 观测的旧版 Debug 进程。从选择至可写，桌面存储端收到 281,570 次读取请求，请求量 249,133,168 字节。桌面进程调用该摘要入口 294,432 次，输入 277,361,035 字节。延伸至首笔 Accepted，分别是 281,856 次、249,288,669 字节，以及 295,157 次、277,822,932 字节。读取统计含重复和缓存请求，设备实际读取量及旧版的文档级归属缺测。签名、量具、初始 HEAD、逐阶段回执及诊断原始记录的 SHA-256 收录于本机 `/Volumes/App/codex/cell-document-storage-stage2/ReleaseOld-comparison.json`。
