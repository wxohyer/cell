# P1 独立验收记录

P1 的本轮独立 runtime 门与主代理联合复核已完成，交付源码为 `p1-source-freeze-20261024-r3`；新原子迁移 guard 的受影响测试、正式 Native/CLI/Web 构建、真实旧 P0 reader 矩阵及 Native 闭项目升级已通过。最终新 Web 已完成闭项目升级、Draft Cancel、纯三动作历史/冷开与严格完整 canonical 等价；普通内容和计数已取得独立窗口。Native 解锁后也已完成独立纯作者链、严格等价、保存后普通编辑计数与安全 Blueprint 内容冷开。跨 fallback 历史与真实旧 reader 的补充闭合见本页对应记录；基线限制与未执行的扩展验收仍明确保留。

基线 `ee81cc359db4dff2e45909e47424f526a9924f47`，分支 `codex/large-document-p1`；生成物根 `/Volumes/App/codex/cell-large-document-p1/`。只在隔离副本和临时项目写入。原始 Parabola 28 文件及 r11 ZIP 的 29 项 SHA-256 均与 P0 基线一致，见生成物 `original-integrity-start.json`。保留的真实 P0 reader 原包未重建，executable SHA-256 `c404e2d1c1e34592ba57d3fc7f92956729f495232858628191d19f3df067da67`，135,920,848 字节，七文件清单 `p0-old-reader-manifest.json`。

Native profile 固定 release opt-level 3、debug 0、strip none、LTO false、codegen-units 16。专用缓存可复用 P0 缓存，但 P1 的日志、源窗口与证据单独保存，不覆盖 P0 历史指纹。

## 当前 r3 候选与已完成门

r2 的真实旧 reader 检查发现：仅有独立 migration intent、Manifest/Head 都仍为 v1 时，保留的 P0 可以正常打开并写入 Head。`p0-reader-half20-r7-result.json` 与截图保留这个真实失败，原始 SIGKILL 半态未被修改。r3 将权威 intent 与旧 P0 已严格读取的 publication journal guard 合成同一个原子写入，并为清理缺席增加 Storage parent confirmation；不把两个文件之间的窗口解释为已经安全。

最终冻结 `root-coordination/p1-source-freeze-20261024-r3.json` 包含 134 个 source/validation 文件，digest 为 `cb0c38717371dea1c8f24f77411d1e4c74ba6c85b75ec807017f6af448b3b915`。构建前、测试后与 Native 构建后均复核一致；root 还核对 Git 实际改动集合没有遗漏的新源码。文档可以继续更新，生产源码不再编辑。

| r3 实际门 | 已观察结果与原始证据 |
| --- | --- |
| 环境、LFS 与源闭包 | `logs/environment-guard-r3.log` exit 0；`guard-r3-precheck-source.json`、`guard-r3-after-tests-source.json` 与 `root-coordination/r3-source-check-after-native-build.json` 均为 134 文件相同 |
| 迁移 guard 定向回归 | `logs/migration-guard-project-r1.log` exit 0，14 passed / 1 ignored；包含原子 guard、Complete/RollBack、proof/terminal、unlink/parent confirmation、故障与真实 Native SIGKILL。ignored 为受父测试控制的 child 入口，不冒称单独执行通过 |
| Project 完整受影响包 | `logs/migration-guard-project-all-targets-r1.log` exit 0；59 个 harness 窗口合计 511 passed 记录 / 0 failed / 4 ignored，含隔离子进程，不作为唯一用例总数。命令为 `cargo test --locked -p cell_project --features memory-first-authoring --all-targets`；汇总 `migration-guard-project-all-targets-r1-summary.json` |
| Storage Native | `logs/migration-guard-storage-r1.log` exit 0，17 unit + 3 integration passed。Native 下 `web_storage` 为 0 tests，不能把它计作浏览器测试 |
| Storage 真实浏览器 | `logs/migration-guard-web-storage-r1.log` exit 0，headless Chrome 7/7，包含新增 `parent_confirmation_preserves_absence_across_indexeddb_and_hybrid_reopen`。官方预编译 runner 0.2.128 与 Cargo.lock 一致，ChromeDriver 155.0.8059.86 与本机专用 Chrome 一致；工具、profile、下载 SHA 仅保存在生成物 `tools/` |
| App / CLI 受影响调用方 | `logs/migration-guard-callers-r1.log` exit 0，正式 `p1_` 定向范围 App 8 passed、CLI 3 passed；不替代 GUI 作者输入 |
| wasm 编译 | `logs/guard-r3-wasm-check-r1.log` exit 0，正式 App wasm32 check 1m50s；阶段命令与 exit 见 `guard-r3-web-build-stages.json` |
| 正式 Native 包 | `logs/native-guard-r3-build-r1.log` exit 0，官方 packager release 13m37s，`codesign --verify --deep --strict` exit 0。独立输出 `native-guard-r3-package/Cell Editor.app`，bundle `dev.cell.large-document-p1.guard-r3`。`native-guard-r3-package-manifest.json` 固定 profile 与七文件；签名后 executable 为 137,217,392 B、SHA-256 `d782e824f21e8beea089fd320c922d7293ed40bdeff8e2ca42e284bc03f4eb56` |
| 正式 CLI / Web | `logs/cli-guard-r3-build-r1.log` exit 0，CLI release 2m43s，独立 `cli-guard-r3-package-manifest.json`；`logs/guard-r3-web-build-r1.log` exit 0，正式 Trunk `--locked --release` 完成，`web-guard-r3-dist-manifest.json` 固定 15 文件，wasm 78,117,172 B。新包不覆盖 r2 或保留 P0 包 |
| 真实旧 P0 reader 矩阵 | 先按新源码语义边界捕获 16 个真实 child/SIGKILL 状态，逐 raw hash 核对 Manifest/Head/guard/proof/terminal，不调用 recover；`reader-halfstate-r3/` 保留原始半态。再复制给 exact P0 reader，仅在副本补齐正式 locator 所需空目录并固定 baseline。`reader-matrix-r3/reader-results.json` 的 16 项及各 PNG 已实际观察：14 项前置拒绝、全文件字节不变、无 lease；Rollback guard 已 unlink 与缺席确认后的两个 v1 正例正常打开并取得自己的 lease。正例正常 bootstrap 写单列，不宣称零写 |
| 旧 P0 后来 Head 与新 P1 原 CID Query | Rollback v1 正例由保留 P0 的正常 bootstrap 产生后来 Head generation 1。新 r3 CLI Query 原 CID exit 0，返回 proof 与原 attempt proof 完全相同；后来 Head 确实不同于旧 proof Head，Query 后 Manifest/Head/catalog 和所有作者/控制文件字节均未被覆盖。见 `rollback-later-head-query-r3-result.json`、`reader-matrix-r3/rollback-later-head-{before,after}-query.json` 与原始 CLI JSON。不是用户 rename；Query 可以取得租约并 flush，字节不变不等于零 I/O |
| 最终 Native 真实 Plan / Cancel / Complete | 新包从无打开项目启动，只选择 fresh v1 `fixtures/native-final-r3.cell`。真实计划明确 1→2、28 文件、38,191,833 B；Cancel 后 28/28 字节完全相同且无 lease，见 `native-guard-r3-plan-cancel-result.json` 与 `native-guard-r3-plan.png`。重新计划后只确认一次，已成功升级并重开；Manifest 2 / Head 2 / 一个原 proof、publication journal 已清空。见 `native-guard-r3-migration-proof.json` 与 `native-guard-r3-migration-complete.png` |

最终 Native 的迁移实例 51538 / startup `67c5168c-d0c3-4d2e-96d0-efc9ba323669` 在用户解锁后先只读核对：author cursor 0、原正文，字段 buffer 仍为 `P1-DRAFT-CANCEL`。明确 Escape 后字段恢复原文，connected 读回仍 cursor 0 / dirty=false / saved/recovery 0；见 `native-guard-r3-unlocked-checkpoint-*`、`native-guard-r3-draft-cancel-final-*`。没有盲重发或撤销未知作者动作。

随后纯 ONE→安全蓝图层级首行/Inspector X120→TWO 接受为 cursor 1/2/3；真实项目 Undo2/Redo2 依次 cursor 4/5/6/7，后像 ONE/X120→ONE/X0→ONE/X120→TWO/X120。逐步 `native-guard-r3-{one,move,two,undo1,undo2,redo1,redo2}-summary.json` 保留 connected 作者事实。正式 Save、正常退出后新进程 60830 / startup `604a785b-ffc5-4c46-87e2-4eb2f7504e73` 真正打开 Main：revision 5、TWO/X120、fully published。完整冷开字节相等，当前 r3 companion 严格 1 passed / exit 0，见 `final-native-r3-mixed-and-hot-result.json`、`logs/final-native-r3-equivalence-r1.log` 与 `native-guard-r3-cold-main.png`。

新 cold 进程独立于跨锁屏窗口，先普通 UI text warm、Save，再下一条普通 UI text HOT。正常退出导出 `native-authoring-guard-r3-cold.jsonl`：两个完整 endpoint，第二条 start→end 的 Definition/BP/UI 全文工作均为 0，仅 property prepare 1 / local validation 2；Core/observer dropped 0、pending 空。root 另外按完整时窗核 Core 16 records 无 materialize/request/clone/Save；`root-coordination/native-r3-hot-core-window-review.json` 的 dispatch→update-complete 为 10.913625 ms，仅单条观察。整个启动/Save 汇总有全文工作，不能称全局零；host frames dropped 3,101 / detail incomplete，全部排除帧统计。实例已正常退出。

## 最终 r3 Chrome 实际作者与计数窗口

最终正式 Web 使用独立 origin `127.0.0.1:18533`、profile、1280×720 / DPR 1。真实闭项目 Plan Cancel 的 IndexedDB 28 文件完全相同；重新计划只确认一次 Complete，Manifest/Head 均为 2、proof/terminal 正确且 guard 清理。`playwright/final-r3-migration-result.json` 与相邻计划/完成截图保留入口证据。文字 Draft Esc 后 62 个权威文件全字节不变、作者 records/endpoints 为零，见 `final-r3-draft-cancel-result.json`。

真实 ONE→固定节点 Inspector X120→TWO 三次确认后，通过正式 Edit 菜单 Undo2/Redo2，持久后像依次为 ONE/X120、ONE/X0、ONE/X120、TWO/X120，再 Save/reload 冷开。初始 Meta-Z 被文本焦点消费，未计为项目历史动作；每次菜单后均以完全发布状态核定。`final-web-r3-mixed-cold-result.json` 和 `playwright/final-r3-mixed-final-author.eui` 固定完整 2,173,824 B canonical；冷开后全字节相同。当前 r3 源码独立 companion binary 的严格 oracle 为 1 passed / exit 0，见 `logs/final-web-r3-equivalence-r1.log`、`companion-r3-binary-manifest.json`；没有调整 oracle。

正式层级选择主图第 10 个 Float 节点，ID `bpnode:01a15d3a-8801-73a2-ae02-9bd277e1f691`，依次确认 Title、literal 和 Enabled off/on。`playwright/final-r3-safe-content-diff.json` 对混合链最终完整正文比较，仅有该节点 title「数值」→「P1 QA Float」和 float 10→11，Enabled 恢复为 true；截图保留正式 Inspector。之后的独立计数操作没有覆盖混合链 oracle 文件。

`playwright/final-r3-quiet-float-r2.json` 是 literal 12→13 的 1.8 秒完整窗口：23 records、dropped 0、完整 observer/host detail、一个 UI update-complete，pending 空；Definition full-clone/full-validate、Blueprint codec/projection clone 和 UI 全文轴均为 0，没有 Save。Recovery 真实写入 4,546 B 并 ACK，不能称全部物理写为零。输入 dispatch 到 update-complete 24.16 ms、roundtrip 4.13 ms 仅为单条观察。该窗口停止谓词曾把空数组当 truthy，实际跑满有界上限；保存了完整末像后正常 stop，没有声称即时停止。

`final-r3-save-window-r2.json` 单独记录真实 Save，包含 materialize、save publish/complete，UI materializations 1/full encodes 1/full decodes 5，明确允许保存全文工作。随后第一条普通 literal 15→16 的 `final-r3-after-save-ordinary-r1.json` 及 Title「P1 QA Float 2」的 `final-r3-quiet-title-r1.json` 均以修正的 pending.length 判定完成：各一条真实 CID/cursor、一个 update-complete、全文工作轴为 0。首轮仅 console、首轮仅返回 void 的编排没有取得 capture 结果，原 raw 保留并排除，不计测量通过。

同一 Float 的下一次 Enabled OFF（seq 11）实际进入 `fallback_plot_sensitive=2`、全文 encode 2/decode 9/materialize 1，1.8 秒内尚无 endpoint；`final-r3-quiet-enabled-r1.json` 完整保留该超时窗口，不能把该节点 Enabled 冒算安全子集或零热门。稍后正式 Inspector 与已发布正文均确认 disabled，随后只输入一次 ON 恢复。这个 Plot UI 的 gate 覆盖整个 Inline definition；没有“同一 UI 换另一图即可安全”的特例。下面独立普通 Blueprint 验证安全 Enabled。

## r2 实际运行、排除窗口与平台限制

- r2 Chrome 通过独立 headed Chrome/profile、实际目录导入与新 origin 完成闭项目 Plan→Cancel→重新 Plan→Complete；Cancel 前后 IndexedDB 权威文件库的 28 文件 SHA/bytes 全同，OPFS 仅为投影。见 `playwright/web-plan-cancel-{before,after,result}-r7.json` 与 `web-plan-r7.png`。
- r2 Web 在 1280×720、DPR 1 的实际运行中，通过「视图→蓝图层级」第一行安全选择固定节点，再用 Inspector 位置 X 确认 120；完整 ONE→move→TWO、项目级键盘 Undo2/Redo2、保存与 reload 冷开均执行。各持久后像依次为 ONE/X120→ONE/X0→ONE/X120→TWO/X120。`web-equivalence-companion-r8-result.json` 固定旧 r2 test executable SHA；`logs/web-equivalence-companion-r8.log` 为严格完整 canonical oracle 1 passed，未降断言。`web-cold-persistence-r8-result.json` 验证冷开前后完整字节相等，`playwright/web-cold-two-r8.png` 显示 Revision 11 已保存。此运行不替代最终新 guard 的 Chrome 入口验收。
- r2 Web 的文字 Draft 更新期间只有字段缓冲改变，画布仍是 ONE；Esc 后恢复。`playwright/web-draft-cancel-diagnostics-r7.json` 的 records/totals 为空、UI observer 没有作者 endpoint、UI author work 为零；活动与取消截图保留。这不构成完整 GUI 全局工作轴均为零的性能结论。
- r2 Native 第一轮虽然已实际混合编辑、Undo2/Redo2、保存和新进程冷开，但 5% 画布试探误发了两条真实「连接蓝图引脚」Command，将相同 connection retain+push 到数组末尾。严格三动作 companion 正确拒绝全字节不等；连接集合相同不能替代 canonical 相等。`native-order-diagnosis-r1.md/json` 证明此结构 Connect 行为在 `ee81cc35` 已存在，本 P1 不扩结构修复。该轮不计为纯三动作等价通过。后来 r7 的额外 Connect/move 已用真实 Undo2 完整恢复 ONE baseline，`native-clean-restored-one-r7.eui` 与原 ONE 全字节相等；再后的用户手工拖动窗口排除受控验收，保留于 `fixtures/native-user-preserved-r8.cell`、原 `native-migration-r2.cell` 与 `native-user-window-closed-r8.json`，未撤销用户修改。
- 1920×1080、DPR 1 时，P1 正式 Web 的 UI→根 Logic 两次出现 `UI candidate rejected; content input suspended: font glyph atlas dimensions or limits are invalid`。随后保留 P0 原 Web dist、独立 origin/profile、同 Chrome/输入/视口也实际重现完全相同故障；原 P0 dist 15 文件 hash 未变。证据为 `web-font-p0-p1-comparison-r8.json`、`playwright/web-font-repro1920-r8.png`、`p0-logic1920-r8.png`、两版本 console 与 environment 文件。它是已复现的基线平台限制；generic AtlasDimensions 尚未定位具体分支，不能改称 GPU 或 AtlasCapacity 根因。1280 重载恢复仅证明恢复，不宣称修复了大视口故障。

## 跨 fallback 历史与旧 reader 补充闭合

联合复核发现，前述 16 项旧 reader 矩阵与各平台独立 fallback/历史门没有同一条交错链的明确 artifact，因而没有用旧结果推断通过。另建全新 `fixtures/native-cross-fallback-r3.cell`，从已迁移的干净 CLI v2 副本开始，经正式 GUI Label text「P1-CROSS-FALLBACK」新 UI delta（seq 1），再 Main Plot UI 的第 10 个 Float Enabled OFF 全文 fallback（seq 2），真实 GUI Undo2/Redo2 为 seq 3/4/5/6。Undo1 恢复启用但保留新文字；Undo2 的完整 canonical 字节与初始完全相同；Redo2 的完整正文仅改变课题文字及固定 Float enabled=false。正式 Save、正常退出后，新独立 CLI `--source saved document query` 冷读 exit 0，全部最终正文与冷读后字节相同。

`cross-fallback-r3-result.json` 保留原 CID、逐步作者/保存/recovery cursor 与完整后像比较；`native-authoring-cross-fallback-r3.jsonl` 中两个实际作者 link 分别为 seq 1/2，Plot fallback 计数非零。期间 AX 读超时后先 connected 只读 reconcile；一次 Agent edit plan 因完整 review 超预算而失败，无 Apply/作者序列变化，恢复后的全部实际作者与 Undo/Redo 仍走 GUI，没有提高预算或重发未知写。

再复制该真实 saved/retained-history 项目给保留 P0 原包实际打开，界面明确 `unsupported project format version 2; expected 1`。`reader-matrix-r3/cross-fallback-result.json` 为全文件字节不变、无 lease；稳定截图 `cross-fallback-p0-r2.png` 保留明确拒绝，首张白屏过渡截图不作为结论。旧 P0 正常退出。这个补充门与原 16 项矩阵分别留档，没有重跑其他通过门或改变生产源码。

## 安全 Blueprint、收尾与测量边界

两平台均通过正式「文件→创建蓝图」建立独立 `New Blueprint.bp`，Palette 搜索 `float` 添加「浮点常量」，与含 Plot 的 Main UI 分离。Native 在结构创建/保存后确认 Title「P1 Native Float」、literal 2、Enabled OFF/ON，再项目 Undo(off)/Redo(on)、Save，正常退出并新进程实际冷开 Inspector 核 title/value/on。`final-r3-safe-bp-result.json` 对初始/最终完整 canonical 只允许该节点 title 与 literal 两处变化，结果相等；最终/冷开字节完全相同。截图 `native-guard-r3-safe-bp-{final,cold}.png`；原始计数 `native-authoring-guard-r3-safe-bp.jsonl` 的结构、首条 typed cold Title 单列，后续 literal 与 Enabled OFF/ON endpoint 全文轴均 0，Core/observer dropped 0、pending 空。Title 那次 AX 超时后先核真实字段已经接受，未重发。所有 Native 验收实例均正常退出。

Web 同样在独立普通 Blueprint 的 Float 完成 Title 预热、保存后 Enabled OFF/ON；`playwright/final-r3-standalone-enabled-{off,on}.json` 各一个完整 update-complete、全文轴均 0、无 Plot fallback。保存、reload、正式打开项目及该 .bp 后，`final-r3-standalone-bp-{final,cold}.bp` 全字节相同，`final-r3-standalone-cold-inspector.png` 保留可见值；不能把包含 Plot 的 Main Float Enabled 计入此安全子集。

当前生产没有 AutoSave 开关；默认 idle 保存 5,000 ms、Recovery flush 250 ms。真实验收未使用仅 `cfg(test)` 的 publication hold，也没有另开 Draft 压住 AutoSave。Web 正式 warm/Save/recovery settle 后以单次浏览器驱动包围真实输入和官方 capture；超时、缺结果编排完整保留并排除，Save 独立测量，不剪掉保存片段强称零。Native 使用每条正式 endpoint 的 process-work start/end，并核重叠 Core records；启动、结构、冷建、保存和恢复维护不混成全零热门。没有有效 P0 baseline，不报告倍率、p95、presented frame、GPU 执行或显示扫描完成。单条计数不能替代扩展的规模/读取热点 A/B/C 对照；该建议仍是未执行验收。

最终 `final-r3-runtime-integrity.json` 再核原件 29 项、保留 P0 Native 包七文件、r3 source/validation 134 文件全部完全相同。容量保持现行合同，不声称 5k/10k；保存/导出允许 O(B)。最终 Chrome 应用门与 Native 作者门分别已有实际证据；1920 大视口的已复现 P0 字体基线限制、Native 帧记录不完整及上述测量范围保留，不扩大通过结论。

## r2 冻结窗口的历史自动化记录

以下保留原始 r2 自动化与当时锁屏交接记录，不能把其中「待验」状态覆盖到上述已更新的 r3 当前结论，也不能把历史通过项冒充 r3 最终平台门。

| 实际门 | 结果、范围与原始日志（相对于生成物根） |
| --- | --- |
| 环境与 LFS | `logs/environment-start.log` exit 0 |
| Core/db 最终受影响包 | `logs/core-db-all-targets-r5.log` exit 0；默认并行，日志含 539 passed 记录 / 0 failed / 4 ignored，60 个 harness 窗口（含隔离子进程），不作为 539 个唯一测试计数。命令含 `--locked --features cell_project/memory-first-authoring --all-targets`。汇总 `core-db-all-targets-r5-summary.json`，187 源文件窗口 `core-db-r5-source-window.json`。包括最新共享 restore、来源正文重建、Provider 与能力门 |
| 根身份/物化/结果分页 | `logs/root-qa-r1.log` 1/1、`logs/receipt-qa-r2.log` 1/1，后续 Core 完整门再次覆盖。显式预算、memo 请求计数、完整字节页/冻结接受根/撤权；64 MiB 旧结果根强引用上限用不编码的 fake bound 验证 |
| canonical borrowed codec | `logs/ui-codec-r2.log` 4/4；旧 ResourceDocument oracle、未知属性/Unicode/控制符、精确长度/溢出/边界 |
| 普通 UI 属性与预算 | ordinary name/visible/attributes 完整双向 Diff 与 canonical bytes；两个 Label name swap 191,305 字节，独立 batch 1 MiB 后 typed。`logs/ui-batch-boundary-r1.log` 956,141 字节 typed、1,147,377 字节完整 fallback。scalar 128 KiB、effect 64 KiB、正文 8 MiB 保持 |
| pure 热工作与观测 | `logs/ui-hot-capture-r1.log` 2/2：property→move→property→Undo/Redo，实际 Definition/UI/BP 全文轴为 0；跨线程 capture/default-off/新旧 epoch 与真实 Clone 入口计数。此门属于 pure 根，不冒称 App |
| 真实 Parabola mixed oracle | `logs/ui-real-mixed-r4.log` 1/1。UI 属性严格 full Diff；move 对独立 P0 sparse reducer、完整 canonical bytes、exact Option presentation 重放与完整 mirror 子树映射。未用 query prune 作为权威 oracle |
| 显式迁移/故障/kill | `logs/migration-fault-qa-r3.log` 5/5；全部 write/flush 前后注入、fencing、可见 proof 耐久确认与 RollBack→新 CID。Native SIGKILL 单轮实际 20 子进程/10 边界 before/after；最终 Core 完整门再次执行。累积目录计数不当作单轮数量 |
| 迁移终态与合法后续 Save | `logs/migration-direction-qa-r1.log`、`logs/migration-native-direction-r1.log`、`logs/migration-rollback-save-qa-r1.log`、`logs/ui-postsave-proof-r3.log` 各 1/1。方向与双信封不符拒绝；合法编辑/Save/冷开后旧 CID 精确 proof 仍可查 |
| before-cap 来源合法性 | `logs/ui-beforecap-r6.log` 两个新 UI/真实 Plot 门及旧 mixed 正例共 3/3。分别覆盖 live operations、recovery history、first-frame redo seed、CAS object payload、真正 Head→Session→retained_author。只有目标容器含新 effect；真实 registry 下先有合法旧日志成功控制，缺 original capability 在 intent 前拒绝、全目录字节不变、v1 restore 拒绝。合法 CRC/CAS 的恢复后非法正文必须命中真实 Adapter 完整诊断。旧 Blueprint delta + byte fallback 经迁移/恢复/Undo/Redo 继续通过 |
| Plot 安全 scalar | `logs/ui-plot-diff-r6.log` 1/1。Title、Float、Integer、-0→+0 严格 wrapper；同完整 Definition 的独立 standalone reducer 完整正反 sparse Diff/inner delta 相等，放回原完整 UI 后 canonical bytes/inverse 相等；全文与 graph Clone 热轴全部 0；raw legacy 非 move、错 scope/字段拒绝，敏感 Enabled fallback。signed-zero 非 noop、精确同值 noop |
| Function endpoint 不变量 | `logs/ui-plot-enabled-r2.log` 中 Entry/Return 回归 1/1。完整 validator、prepare、raw forward/reverse 均拒绝 disabled，旧 root 编码原像不变。此前确实复现漏洞并保留失败日志 |
| Native 两种真实 component lease | `logs/blueprint-component-leases-r1.log` 2/2。Program EmbeddedWorking 与 Library Working 正式接受后读 component、错 schema、预算、旧 lease 值/身份、新根与关闭生命周期 |
| Frontend/Player | `logs/frontend-player-qa-r2.log` 2/2；UI retained WidgetID/Slot/CSS/text/font/visible 与 Player author visibility。`logs/bp-content-geometry-r2.log` 3/3；最新 source/cursor/root 的双视图 geometry/content、连续 UI-only 回图、Undo/Redo、旧快照与迟到拒绝，实际 graph Clone 0。`logs/frontend-public-guards-r4.log` 最新受影响三包共 7/7，包括有效 attachment 的 malformed/duplicate ID 拒绝、原 revision/cursor 下一合法 edge 仍能消费 |
| App 已通过范围 | `logs/app-cli-p1-r9.log`/`r12.log` 的 App 自动保存→源重绑定→下一真实 property receipt/frontend 热轴 0、完整结果分页故障、五正式 schema 接受真实旧 Blueprint delta 的 smoke 均通过。五 hook smoke 不等同五套磁盘/GUI流程 |
| CLI typed proof | `logs/cli-format-proof-r9.log` 3/3；原 result 保留，Plan/Inspect 只读，Pending/Unknown/坏 schema/错 CID 不伪称发布，Complete/RollBack typed proof 精确分类 |
| 最终 CLI 真实项目链 | `cli-final-package-r2-manifest.json` 固定最终 release binary；真实隔离 Parabola 副本 Plan exit 0/read/not_applicable，28 文件全字节不变；同精确 Plan Apply 一次 published，原 CID Query proof 精确相等，`--source saved project info` 冷开 exit 0。`cli-real-format-r2-summary.json` 与 `logs/cli-real-{plan,apply,query,cold-open}-r2.json`；不作性能结论，不替代 GUI Cancel |

App Functions 的 r12 记录必须保留冷/热相位：结构 Create 后首个 literal 的 typed 冷打开实际为 Definition clone 1/validate 9、BP document decode 4/typed decode 1/typed encode 1、graph Clone 0、UI 全文 0。逐 edge trace 证实该 literal 的 content classification 已接受；两个拒绝来自前面的结构 Create 与后面的新函数 Create。此冷窗口不能称全零。旧 Draft 保留、force/中央/Apply 拒绝写、Cancel 无写、显式新读后新 pure function 恰一次提交已经执行到通过；最终 `logs/app-cli-p1-r16.log` exit 0，App 4/4 与 CLI 3/3。正式 post-Create warmup 在 Draft 与测量前完成，并等待产品 metadata source readiness；随后三个 literal、Title、Enabled false/true 共六条实际接受/显示边保持 Definition/UI/codec/graph 全文轴严格 0。global capture 由 exact-filter 子进程隔离。旧 Draft 的完整负例与 Cancel→一次菜单异步重新读取→新 pure function 恰一次提交正例全部通过。

既有领域库完整回归 `logs/domain-existing-lib-final-r1.log` exit 0：Blueprint 108/108，UI 96 passed / 2 ignored。既有 sidebar 正式接受凭据迁移后 `logs/sidebar-existing-regression-r2.log` 15/15，通过 RequestId、Accepted 原 context/cursor 与已安装 snapshot cursor，保留原投影暂停、历史及 no-replay 断言。既有 Blueprint host 19 项先为 18 passed / 1 failed：强持旧图时 cold 投影丢失局部已接受连续 edge，导致 busy 分组 Draft 取消；诊断 `logs/group-drag-diagnostic-r3.log`，未放宽原事务/历史断言。App 窄修候选在 `logs/blueprint-existing-r31.log` 完整 19/19 通过，原四种 busy/release 组合与事务/Undo/Redo/Delete 断言保留；读取关闭组 `logs/read-lease-existing-r31.log` 22/22 通过。正式 Native 包已构建，GUI 与 Chrome 运行仍待验。

瞬时 root lease Busy 的旧行为已用真实 Native Port 确定性复现：`logs/app-busy-projection-r2.log` 中接受 1 次、legacy accept 0、Busy 1、cursor/history 各增加 1，但 legacy image 读取 2 次，Definition clone 2/validate 3、BP decode 1/typed encode 1、Core 物化请求 2 次且实际物化 1 次。测量前正式 typed warmup、恢复精确 ACK；typed cold open 为 0。新有界局部投影重试候选 `logs/app-busy-projection-r4.log` 1/1：真实 matching schema/component 资格确认后立即释放 lease，仍仅接受 1 次且 Busy 1；image/full read 与 Definition/UI/BP/graph/Core 全文轴严格为 0。原始子日志 `logs/busy-projection-child-23554.log`、汇总 `busy-projection-r4-summary.json`。同候选 Functions `logs/functions-final-r31.log` 1/1，保留六条 warm、独立 Save 与 Save 后下一普通热门，以及完整 Draft 负/正例。`logs/app-busy-projection-boundaries-r1.log` 三个分支共 3/3；`logs/busy-exhaust-direct-r1.log` 验证 initial + 3 共四次后明确 cold、接受/历史仅一次；`logs/busy-newer-cursor-direct-r1.log` 验证另一真实 Command 前移 cursor 后旧 pending 退休、旧 after 从未安装、新 snapshot 保持且无重发。

历史回执随后复用同一有界局部投影槽。`logs/app-busy-history-r1.log` 四个分支 4/4，通过真实 Controller Undo/Redo 各一次 Busy，分别接受 1 次、legacy accept 0、cursor 增加 1，Undo/Redo 历史长度精确变化；Core/Definition/UI/BP/graph 全文轴严格为 0。原始每 edge JSON 为 `busy-projection/history-evidence/Undo-25974.json` 与 `Redo-25974.json`，候选源码窗口 `busy-history-r1-source.json`。

最终历史重试候选的 App check `logs/app-check-final-r5.log` 与 wasm check `logs/wasm-check-final-r3.log` 均 exit 0；`logs/fmt-final-r3.log`、`logs/docs-final-r2.log`、`logs/dependencies-final-r2.log` 与 `logs/diff-final-r2.log` 均 exit 0。最终源码及库存已冻结为 `p1-source-freeze-20261024-r2`；正式 Native、CLI 与 Web 均已构建。GUI/CLI 同 Command 等价、真实 Chrome、保存冷开、真实旧 P0 reader 在 lease 前拒绝与最终性能窗口仍待验。

正式 Native 首次构建窗口 `logs/native-final-build-r2.log` 已排除并停止自有进程，尚未生成应用包或运行：runbook 漏显式覆盖，官方打包默认 thin LTO/codegen 1/strip symbols，与保留 P0 包的 none/false/16 不符。`native-build-r2-excluded-profile.json` 保留排除原因；修正后同时为 helper/主程序显式设置 opt 3/debug 0/strip none/LTO false/codegen 16，经官方 `build_environment` 断言与实际 rustc 参数核对。正确配方 `logs/native-final-build-r3.log` 已 exit 0：helper 3m29、主程序 19m01，官方打包与签名通过；包内 `cell-dev-build.json` 再核四项覆盖一致。`native-final-package-r3-manifest.json` 固定可执行文件哈希与字节数，运行状态仍待验。

正式 Web `logs/web-final-build-r3.log` exit 0（Rust release 8m47，后处理完成），`web-final-dist-r3-manifest.json` 固定 15 个文件，wasm 78,020,009 字节。本地服务 `127.0.0.1:18531` 已启动。此前 `web-final-build-r2.log` 仅因继承 `NO_COLOR=1` 在 Trunk 参数解析前 exit 2；runbook 改为 `NO_COLOR=true`，没有生产修改。

同根 Native writer 的实际 CLI 拒绝已验证：正式 Native PID 32425 持有隔离 v1 副本 writer，CLI 计划只读成功；精确 Apply 一次返回 exit 4 / `lease_busy` / effect unknown / `observe_original`，未重发；原 CID Query 为 `not_started`、effect none、exit 0。无 migration intent，所有非 heartbeat 项目文件相等；唯一变化为 Native 正常 lease-heartbeat，未声称整个活跃目录零 I/O。见 `cli-native-writer-no-author-write-r2.json` 与 `logs/cli-native-writer-{plan,apply,query}-r2.json`。这不替代闭合项目真实 GUI Plan→Cancel 门。

r2 当时的窗口阻断原文为：`The Mac is locked and automatic unlock could not unlock it. Ask the user to unlock the Mac manually before continuing.` 当时未收到用户解锁确认，未绕锁，未发送 GUI 作者 Command，也未创建 Chrome 应用页。Native PID 32425 与 Web server PID 32416 当时保留；`locked-handoff-processes-r2.json` 记录该历史进程窗口。当时未完成的 Native/Chrome 门已由本文前面的最终 r3 证据更新。

保留 P0 exact reader 的后台非交互尝试仅得到进程存活、62 文件字节不变与无 session lease；stdout 为空，无法证明已到打开/Unsupported 路径，因此实际旧 reader 门仍待验。已停止仅自有 P0 PID 32550，见 `p0-old-reader-noninteractive-r2-observation.json`，不将后台窗口计为视觉或兼容通过。

锁屏交接时再次核对：`original-integrity-locked-handoff-r2.json` 的原始 Parabola 28 文件与 r11 ZIP 共 29 项 SHA/bytes 全相等；`p0-package-integrity-locked-handoff-r2.json` 的原包 7 文件全相等；`r2-source-integrity-locked-handoff.json` 的 126 个 source/validation 文件与正式 r2 冻结完全相等。GUI 完成后仍需再次做最终完整性核对。最终 CLI 对正式 saved UI 的只读 schema 投影成功，`cli-runtime-schema-scope-r2.json` 明确当前权限下 operations exact set 为空，不冒称整个产品没有写操作；完整产品静态集仍见 Inventory r2。

P0 同条件性能尝试 `p0-comparable` 已明确排除：文本批次 CUA 超时、后续 AX 绑定超时，窗口期间有外部 Cargo；未重发未知文本命令，只对自有隔离进程 SIGTERM。`p0-comparable-excluded.json` 与 `logs/p0-comparable-hang-sample.txt` 保留原证据。sample 多数位于 Metal nextDrawable 等待，不据此归因 P1。尚无可信 P0/P1 性能倍率。

P1 保持当前正式容量，不声称 5k/10k 节点支持。全文保存/导出仍允许 O(B)，不冒充增量持久化或磁盘稳态验收。该 r2 历史窗口当时未提交代码。
