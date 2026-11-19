# 二次函数课件对照配方 v1

配方为[工程格式 A/B 验收](packed-project-format-plan.md)重建两份独立的 `Reader.cell`。
它来自[正式命令课件重建](parabola-command-rebuild-validation.md)和
[课件回收验收](post-save-object-collection-validation.md)的实际命令收据。对照组 A 使用
`f84f424be4de92306fbc0957eb0cf042e09fc0f9`，B 使用验收时固定的新格式候选。

## 固定输入与比较点

| 内容 | 固定标识或设置 |
| --- | --- |
| 配方文件 | `parabola-command-recipe-v1.jsonl.gz`，SHA-256 `0e8644294edba4565e2fd9320166d6f5481d10be2351613e85a6a5bc161c2c93` |
| 最终课件意图 | `full-intents-05-delivery.json`，SHA-256 `6bf86617a43f37e93f280f4e4e4d994e928de2b79e1fbac0d7dd48bdc7cdfe46` |
| 封存来源的精确 `Main.eui` | SHA-256 `346568339266e137db4bbe358fb03a085fd5dcad651e05a619d532bc4c68222c` |
| 请求与资源 | 3,670 条正式已接受请求，其中 90 条无作者变化。逻辑作者游标最终为 3580。工程名、内置库和具体调用规范取自冻结请求。工程不依赖额外导入文件。 |
| 选定的 Preserve Save | 200（UI 树）、443（Plot）、453（冷继续前锚点）、3580（最终）。发布修订依次为 2、3、4、5。 |
| 继续作者工作前的进程边界 | 游标 453 先同步并重开完成 Preserve Save，再由新进程继续。游标 2873 同步后重开，继续尚未接受的节点构造。 |
| 比较点后的恢复尾部 | 最终比较点执行 Undo、同步、Redo、同步，保留已发布修订 5、Saved 游标 3580，恢复到作者游标 3582。Undo 后 999/1 与脏状态，Redo 后 1000/0 与恢复到 Saved 内容。 |
| 权限和资源预算 | 原生本机用户以正式 `Writable` Session 执行，冷核对使用 `ReadOnly`。Provider 使用其默认权限、历史保留、工作与冷恢复预算。 |

历史作者在 453 遇到签名来源测量拒绝、在 2873 遇到 `NeedsCold`。两份拒绝均有原始收据，
没有产生接受游标或 Diff。本配方在相同的已同步前缀显式重开，每条已接受的请求只分派一次。
回放遇到新的拒绝或回执不明即停止，保留原请求与全部已取得的结果。

## 生成和执行

工具为[配方冻结与回放](../../scripts/packed_course_recipe.py)和
[公开 Project Session 客户端](../../scripts/packed_course_session.rs)。它们是本机验收工具。
记录文件内的旧回执和完整正文只作只读核对。项目先由对应版本 `cell_editor_cli project create`
创建，再通过同版本产品公开的 Project Session Command/Save 路径逐条执行。回执里的 Asset、
控件、图、节点、Pin 及其它领域身份逐项绑定，后续请求携带已确认的完整引用。
新增多条记录时，Diff 的中间定位步骤可随生成 ID 的排序变化。本工具先从原完整 Diff 重组
邻接关系，核对前后记录内容、图节点顺序及连接。协议比较保留 UI 子级顺序和未受影响的
既有邻居。
最终正文的顶层 `nodes` 由 `LayoutDocument.nodes` 的 `UiNodeId` 键顺序编码。身份映射后，
工具重新编码这一张键表的顺序，要求完整正文逐字段相等。控件内部的 `children`、蓝图图层
和节点顺序、线、曲线、声明及其它数组均保持原有比较顺序。

从工作区根目录执行以下冻结步骤。两个产品版本使用同一个输出文件。

```sh
qa=/Volumes/App/codex/cell-packed-rollout/recipe
source=/Volumes/App/codex/cell-postsave-gc-20261119/real-parabola/candidate/new-course-gc01
intent=/Volumes/App/codex/cell-parabola-initial-20261106/inputs/full-intents-05-delivery.json
python3 scripts/packed_course_recipe.py freeze "$source" "$intent" "$qa/parabola-command-recipe-v1.jsonl.gz"
```

各自构建 `cargo build --locked --offline --target-dir "$target" -p cell_editor_cli --message-format=json`，
将 `$target` 设在本机生成物目录，保存 Cargo 产物、锁文件与 CLI 二进制摘要。用相同构建
返回的 `.rlib` 链接 QA 客户端。两个重建的
目标目录都必须尚未创建。以下用对应版本命名的命令文件和产物记录示例。

```sh
python3 scripts/packed_course_recipe.py build "$qa/A-cargo.jsonl" "$qa/A-session"
python3 scripts/packed_course_recipe.py replay "$qa/parabola-command-recipe-v1.jsonl.gz" \
  "$qa/A-cell_editor_cli" "$qa/A-session" "$qa/A" \
  0e8644294edba4565e2fd9320166d6f5481d10be2351613e85a6a5bc161c2c93
```

用 `reference` 子命令只读打开从归档解出的独立副本，核对精确保存正文、最新恢复正文和主入口身份。
若写入已全部完成而量具在终态查询停止，`finish` 使用与 `replay` 相同的参数打开已有目标目录。
它复核已发出的全部命令、接受回执、四次保存和最终 `RecoverySynced`，由独立只读进程确认
正式 Saved 游标与正文后，才执行尚未开始的 Undo／Redo。原始回放及收尾分别记录。
若正式 RecoverySynced 已到 2873，而后一作者进程在冷开阶段停止，先用 `audit-cut` 离线复核
原轨迹、每次同步、三次保存、关闭和失败收据。原 `replay.jsonl` 保留在原位置。
获得已验证的修复构建后，用 `resume` 续跑同一工程。它先只读冷开，核对 HEAD、同步游标、
脏 Author 和精确 Saved 的完整正文，再让新 writer 核对相同来源，从下一条尚未发出的命令继续。
两份切点正文源记录分别来自原正式拒绝前的已接受诊断和游标 453 的 Plot 保存收据，摘要由工具校验。

```sh
digest=0e8644294edba4565e2fd9320166d6f5481d10be2351613e85a6a5bc161c2c93
python3 scripts/packed_course_recipe.py audit-cut "$qa/parabola-command-recipe-v1.jsonl.gz" \
  "$qa/B-cell_editor_cli" "$qa/B-session" "$qa/B" "$digest"
python3 scripts/packed_course_recipe.py resume "$qa/parabola-command-recipe-v1.jsonl.gz" \
  "$qa/B2-cell_editor_cli" "$qa/B2-session" "$qa/B" "$digest" \
  --previous-cli "$qa/B-cell_editor_cli" --previous-session "$qa/B-session" \
  --prefix-author "$qa/sealed-cut-2873/Author.json" --prefix-saved "$qa/sealed-cut-2873/Saved.json"
```

`continuations/` 中的收据记录两次构建的摘要、原轨迹及失败摘要和新冷开正文。全部作者命令完成后，
`replay-complete.jsonl` 合并两段已核轨迹，可用它逐项核对持久双栈。中途已发出作者命令的续跑会留下
原来源及派发证据，避免对未知结果重复发出请求。

运行收据保存在同一个本机目录。若重放完整，逐步收据还会提供所有正式命令、Save、同步、
每步历史和终态冷开的证据。关闭收据分别记录释放会话和等待原生维护的时间。回放累计用时与
普通打开性能分开统计。运行时交互和可见性仍需
按[实施计划](packed-project-format-plan.md)使用实际应用和可独立验证的运行包验收。

## 2026-11-19 归档复核

在分离工作树以 Rust 1.99.0、`--locked --offline` 构建 `f84f424be` 的 CLI，Cargo 用时
3 分 54 秒。冻结的 CLI SHA-256 为 `a75eb180f2d08d4bcc7c5a90ecec8733040e0b2761a58209af883c4ab4726695`。
独立进程只读打开归档的解包副本，确认 `Main.eui` 的精确 Saved 和最新 Author 字节摘要均为
`346568339266e137db4bbe358fb03a085fd5dcad651e05a619d532bc4c68222c`。主入口指向该资产，
无外部资产引用。发布修订为 5，作者游标为 3582，正文修订为 3578，Undo/Redo 为 1000/0。
归档和解包 HEAD 的摘要在核对前后相同。原始返回保存在本机任务目录下
`frozen-reference/frozen-reference.json`，构建及摘要记录为 `A-source.txt`、`A-build.sha256`。
内容寻址核对确认 checkpoint 覆盖 3674，之后连续提交 3675 的 Undo 与 3676 的 Redo。
逐项比对 Saved、Undo 和 Redo 的双栈顺序、命令 ID、标签及游标，均与冻结轨迹一致。
独立物理核对见 `frozen-reference/wal-tail.json` 和 `frozen-reference/history.json`。

首次 A 回放完成 200 的 Preserve Save，正式接受第 237 个游标推进。核对器原先把
同一函数入口／返回节点的不同 Diff 插入步骤当作作者顺序差异。改为重组邻接链后，封存的
3,670 条收据和首次 A 的 238 条实收据全部复核通过。保留 `A` 的首跑收据，另从空工程启动
`A2`，两次使用相同的冻结配方及旧可执行文件。

## A2 重建收据

`A2` 从独立空工程接受全部 3,670 条请求，逐项核对完整 Diff，绑定 7,203 个对应身份。
四次 Preserve Save 全部 Applied。后两次冷开按原游标继续，最终 Saved 游标为 3580、发布修订
为 5。命令回放至该保存的最后同步约用时 59 分 21 秒，最终作者会话释放后另等待原生维护
88.37 秒。其他关闭和维护时间见各自 `*.close.json`。

最初的终态量具将旧 `nodes` 按旧 ID 排序的数组直接与新 ID 的编码顺序比较。实际唯一差异是
顶层控件键表的物理顺序。核实所有条目、引用和嵌套作者顺序后，修正量具。收尾重新核对全部
发出命令、接受结果及保存，独立冷开确认 Saved 全文等价，继续执行 Undo／Redo，两次各取得
原会话的 RecoverySynced。最终新进程恢复到游标 3582、正文修订 3578、Undo/Redo 为 1000/0，
最新 Author 与精确 Saved 字节相同，`Main.eui` 无外部资源引用。100 个控件、8 条曲线、19 张图、
908 个图节点与 1,013 条连线全部一致。

物理盘点确认 A2 的 checkpoint 覆盖 3674，WAL 3675 为 Undo，3676 为 Redo，三个状态的
完整有序双栈与实际收据匹配。原始收据为 `A2/replay.jsonl`、`A2/terminal-check.jsonl`、
`A2/saved-cold-resumed.json`、`A2/final-cold.json`、`A2/history.json`、`A2/summary.json`。
冻结归档、CLI、QA 程序和配方摘要再次核对通过。

## B2 续跑收据

B 的原候选在游标 2873 已 RecoverySynced 后停止。独立冷开达到了原 100 万对象访问上限，
源 HEAD 保留。`B-cut-verified.json` 逐项复核了原前缀，包括三次 Preserve Save、所有同步、
原关闭与失败收据。`sealed-cut-2873/SHA256SUMS` 固定了同期的脏 Author 与精确 Saved 源。

修复构建 B2 在同一 HEAD 重新通过完整冷恢复。`B/continuations/` 保留前后构建摘要和独立
只读文件证据。只读进程确认切点 Author、Saved 全文及相同 HEAD 后，writer 从相同 Project、
游标 2873、发布修订 4、1000 Undo／0 Redo 继续。其后 707 个作者游标和最后一次 Preserve Save
通过；`B/replay-complete.jsonl` 重新复核累计 3,670 条已接受请求，绑定 7,203 个对应身份。

最终公开查询核对 100 个控件、8 条曲线、19 张图、908 个图节点和 1,013 条连线的完整正文。
Undo 3581、Redo 3582 分别达到 RecoverySynced。新进程恢复发布修订 5、正文修订 3578，
1000 Undo／0 Redo，最新 Author 字节等于精确 Saved。收据见 `B/summary.json`、
`B/terminal-check.jsonl`、`B/final-cold.json`。用于此续跑的 CLI SHA-256 为
`6b8e34d7e15afa937e3b3cc39c50ca1f11d0a8b4837bc99c483ccc1960ed257f`。

整理完成后的选中 HEAD 为 `46a9fae390c3d7b9b7430bed95cd8f44e8f5845b8148f37375991f115d363ae5`。
只读审计从该 HEAD 的分页索引定位包内记录，验证原字节摘要、角色和项目身份，逐条核对保存后、
Undo 后和 Redo 后的完整有序双栈。持久命令 ID、标签和源游标均与 `B/replay-complete.jsonl`
对应。checkpoint 覆盖至 3674，WAL 3675 为 Undo，3676 为 Redo，三态依次为 1000/0、999/1、
1000/0，与 A2 一致。`B/history.json` 的 SHA-256 为
`cfa42783e13d8195fe4148c4ff1b9a01326fcdc683afcb020992c480c17d6cf8`。审计前后 HEAD 字节相同。
