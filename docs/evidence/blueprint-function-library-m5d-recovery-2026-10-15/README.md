# M5D 兼容重绑定与缺少来源恢复验收

日期2026-10-15，源码提交上下文 `e14b7e94cb01d977f8e02546827d94ee6c7e459d`。状态：**本阶段验收完成**。`phase_commit: null` 表示证据在本目录的后续提交产生前采集，Root统一提交；不是源码未提交。仅新建本目录，已提交M5B/C证据保持不动，阶段进度/里程碑由Root统一确认更新。

当前已独立核对：兼容重绑定只改变LibraryImport的来源与package实现digest、Undo/Redo完整snapshot相等，延迟截图也已显示其实际成功输出；最终Web构建重载后重新授权运行成功。Missing已完成真实拒绝、完整result冷重开全等、正式导入、仅source变化的GUI restore，以及重新授权后实际运行/停止且作者完整result不变。本目录完成这一阶段验收；不将范围扩大为算法升级、OS断网或完整Web作者snapshot验收。

## 同模块、同合同的许可发行修订

[原始准备receipt](packages/license-revision-preparation-receipt.json)记录正式packer inspect/pack命令与结果；它的旧状态“尚未GUI验证”是准备时历史，后续实际GUI与本目录独立比较另列。原件的packer `--help` exit1是工具没有独立help命令的预期usage，不当作打包生产失败；inspect与pack原始stdout/stderr全部保留。

| 身份 | 旧包 | 修订包 |
| --- | --- | --- |
| canonical package digest | `9155be816ce1fd976525e75bbc17c2d7ea9e2f203e0a8fc2ada2e2b0533d529f` | `af96d558d404572f6436d2ddf169635f629527786170d6bdd30148ba21adc447` |
| 物理ZIP字节 | 206036 | 206071 |
| 物理ZIP SHA256 | `220576c36b8e721eb477934bf2dad1832b1a757306f7d254f21c0f950639fff7` | `848674fc6a7e218036b44a085be191983ec4fbf3335d4466b09893f43f1e5393` |

[旧cellfn](packages/typed-author-original.cellfn)与[许可修订cellfn](packages/typed-author-license-revision.cellfn)都有实际字节。本次独立有限ZIP读取核对两包index内的每项长度/SHA，并按固定域分隔canonical-index重算package digest，结果与原receipt相同。两个archive仅 `license.txt` 与其index条目改变；`nodes.json`、完整类型/函数合同、manifest及实际704190字节模块逐字节相等，module SHA256均为 `5ba35a945ace5290d7451b7ca5b52f42c50d26cab6257c4f33f357b5baacbc22`。

这是为了QA提供可区分的精确发行身份，**不是算法升级**。没有重新跑guest或用Host算法代替真实模块；新的执行授权必须针对af96包，旧9155授权不能冒充它。

## 实际GUI兼容升级与完整历史比较

Root在原NativeReleaseQA作者图的正式函数库界面选择兼容升级。以下[实际review图](compatible/upgrade-review.png)显示af96新包与“将选中函数库升级到此包”；[升级后未授权图](compatible/upgrade-needs-grant.png)明确拒绝af96执行：

![af96兼容升级review](compatible/upgrade-review.png)

![af96尚未批准时拒绝](compatible/upgrade-needs-grant.png)

四份完整作者查询 [baseline](compatible/baseline.json)、[upgraded](compatible/upgraded.json)、[Undo](compatible/undone.json)、[Redo](compatible/redone.json)，以及[Root原history proof](compatible/history-proof.json)全部保留。本次[独立完整比较](audit/compatible-independent-comparison.json)得到：

- document revision严格2→3→2→3；ProjectRevision严格16→17→18→19，四次dirty=false。
- Undo的整个 `snapshot` 与baseline完全相等，Redo的整个 `snapshot` 与upgraded完全相等；外层ProjectRevision随历史操作前进，不把整份带PR的CLI回复称为逐字节相同。
- 解码完整author attachment后，恰有三处leaf变化：LibraryImport callable implementation的package_digest，package_source的asset与revision。source project、LibraryImportId、完整合同、node/pin/wire、typed overrides、布局及其余正文不变。

最初的[命名output图](compatible/upgrade-output.png)只有黑色独占运行表面，随后[history补图](compatible/upgrade-output-history.png)是MissingQA的Project面板，原件保留且不计输出。后续名为Missing reject的[延迟截图](missing-recovery/native-missing-handler-run-reject.png)终于显示全局OutputHistory的旧升级Run **`368a0d3fb65e`**：开始、输出“Native typed：复合参数已生效”、停止。按Root操作来源与可见Run归属，这是先前ReleaseQA升级运行，不是当前MissingQA执行；不能因截图名或当前canvas改变历史输出Owner。该图顶部仍是旧零参入口错误，因此也不能把它当作最新Missing拒绝图。

![延迟帧中的旧升级Run368a输出与停止](missing-recovery/native-missing-handler-run-reject.png)

## 缺Source正式作者准备：保存基线，不等于恢复验收

Root先在新 `NativeMissingSourceQA` 通过GUI建立空图；forward agent从公开schema/prepare/review/apply路径，沿实际redone作者查询提取完整合同、精确af96引用和typed values，建立三个节点、三条连线及两组实际typed override，package_source=None。没有直接写作者文件，也没有将静态SDK默认值冒充原作品实际参数。

[原始正式准备receipt](missing-preparation/original-receipt.json)、[来源证明](missing-preparation/source-provenance.json)、[预期owner remap](missing-preparation/18-expected-typed-overrides.json)、[公开图关系证明](missing-preparation/25-public-graph-proof.json)和[独立比对](audit/missing-baseline-independent-comparison.json)保留。原准备完整494个实际文件已封存为[all-originals.tar.gz](missing-preparation/all-originals.tar.gz)，其中[原manifest](missing-preparation/original-manifest.json)逐项列出493个材料及SHA；源码目录Python缓存排除。关键Mutation终态、review/请求链、负例与最终查询另以可读文件精选保留。

该阶段实际基线PR6、doc9、clean，3节点/3线、完整callables与source原件相等；仅按新owner替换LibraryImportId后，两组typed override的完整树及所有leaf值相等。八个正式apply均终态 `accepted_in_session`，cursor顺序连续。实际autosave随后完成，最终fresh Query和正式Catalog给出clean与saved revision；没有再发冗余Save。

两次只读Save/publication窗口拒绝原件保留：[首次revision conflict](missing-preparation/11-print-attempt1-before-wait1.reply.json)、[第二次journal identity mismatch](missing-preparation/26-before-save-wait1.reply.json)。之后[安全fresh Query证明](missing-preparation/15-safe-resume-proof.json)与[最终clean证明](missing-preparation/28-clean-baseline-proof.json)成功，不宣称已经实现writer修复或证明持久损坏；没有writer recovery、reopen或未知apply重放。Root本人只读HEAD/archive检查未提供独立FS命令原件，这里不补造它。

初始discovery invalid_request是只读payload探测；一次prepare Busy是已知终态失败、没有apply，ack后另建请求。原本地summary误期待internal graph_record导致KeyError也是审计recipe错误，正式公开Query提供bytes/counts/精确pin relations，未改变预算。原日志都在完整archive，未将它们算作作品Command生产失败。

Root第一次GUI试跑先拒绝“请选择零参数事件入口”，因为准备图的bare Begin尚无正式blueprint.ready Handler；这个错误不是缺Source拒绝，旧PR6/doc9基线与原件保持不动。

### Handler阶段完整原件与新clean基线

forward agent随后在独立子目录完成公开Handler准备，本目录完整保留[209个原始文件及阶段README](missing-handler-completion/README.md)、[原receipt](missing-handler-completion/receipt.json)与[208条原manifest](missing-handler-completion/manifest.json)。直接把旧bare Begin与旧orphan ready Event绑定的prepare被正确provenance门拒绝（known invalid_request，没有apply），不算生产缺陷；继而正式ensure `blueprint.ready`零参Event/Handler/entry，短暂4节点；删除旧unused Begin后3节点2线，再连接新entry→Task，终态3节点3线。

新的[完整clean Query16](missing-handler-completion/16-clean-baseline-query.json)为 **PR7/doc12、dirty=false、source=None**；[saved Catalog](missing-handler-completion/18-saved-catalog-selected.json)给出revision `01a13dda-9193-76a1-a2bf-2218e7473d14`。新Handler.event、Event.entry、Handler.entry和Handler.graph全部与实际图一致，新Event参数为空。Task和Print的完整node对象/PinId/property、两组typed overrides、LibraryImport/full callables和这两个节点的presentation都与旧基线相同；原orphan Event保留，未作无关清理。三次apply终态accepted，seq10→11→12→13。Query15仍dirty，Save前fresh Query16已clean，实际autosave已完成，没有发Save prepare/apply。[独立逐项比较](audit/handler-baseline-independent-comparison.json)已通过。

Root另取的[冷重开before原件](missing-handler-completion/root-before-cold-reopen.json)，与Handler16的**完整result完全相等**，单独保存且不覆盖旧doc9查询。这是以后实际冷重开比较的before；不能把before本身当成已经冷重开。

前一阶段Mac锁定时曾停在此before；随后解锁后的实际拒绝、冷重开、GUI restore、重新授权和复跑原件已补入下节。锁定属于已结束的采集过程，没有待补窗口项。

## 实际Missing拒绝、冷重开与GUI restore

Root选择新的零参 `blueprint.ready` 试跑，最新[原始AX文本](missing-recovery/native-missing-handler-run-reject.txt)明确显示：`项目运行准备失败：New Blueprint.bp：exact library type source is unavailable in trusted catalog`。这是原source=None基线的真实拒绝。两张[reject PNG](missing-recovery/native-missing-handler-run-reject.png) / [fresh PNG](missing-recovery/native-missing-handler-run-reject-fresh.png)都仍显示旧“请选择零参数事件入口”状态，不能替AX声称像素已更新；同时它们显示旧升级Run368a的成功历史，按前节分别归属。

Root正常退出旧PID83462后，CUA getAX意外拉起空应用PID88863；该空应用再正常退出，Root确认instances为空后，显式env-i启动同MissingQA项目，新PID **88892**、instance **`abd947a4-e9fc-429c-9ffb-130cf187c8a9`**。[Root冷重开proof](missing-recovery/native-missing-handler-cold-reopen-proof.json)保留这段不理想但真实的序列；未提供独立空instances/launch argv原件的部分不补造。不是把意外空应用当成项目重开成功，也没有writer recovery或作者修补。

[before完整result](missing-handler-completion/root-before-cold-reopen.json)与[after完整result](missing-recovery/native-missing-handler-after-cold-reopen.json)独立比较**完全相等**，PR7/doc12 clean、next_cursor=null。比较包含schema及完整snapshot：三个节点/三条线、Handler、typed overrides、来源None、布局均保持，不是几个字段的抽样。

之后Root通过正式FileImport选择af96，选择文件后[查询](missing-recovery/native-missing-after-file-choose.json)仍等于before；实际导入后[查询](missing-recovery/native-missing-imported-before-restore.json)为PR8/doc12 clean，整个snapshot仍与before相同、source=None。导入资产没有偷偷绑定作者节点。

Root通过[实际恢复对话框](missing-recovery/native-missing-restore-review.png)选择“用此包恢复选中函数库”；[AX原文](missing-recovery/native-missing-restore-review.txt)也明确此按钮和af96包。窗口zoom一次强制重绘后才正确捕获dialog，这属于采集限制，不作为本轮源码修补。

![af96正式恢复对话框](missing-recovery/native-missing-restore-review.png)

[恢复后完整查询](missing-recovery/native-missing-restored.json)为 **PR9/doc13 clean**。本次[独立完整body比较](audit/missing-cold-restore-independent-comparison.json)只发现一处变化：`library_imports[0].package_source` 从None变为同Missing项目的精确asset/revision `{project:01a13dbf…, asset:e1289779…, revision:4a32b851…}`。全部其它body，包括完整library/af96实现引用、原LibraryImportId、nodes/PinIds/wires、Event/Handler、typed overrides与布局相同。这与一次正式作者恢复的doc12→13、PR8→9一致，不把FileImport的独立PR7→8混成同一次命令。

### Restore后仍需精确批准，真实运行与停止

恢复并不授予执行权限。[最初needs-grant AX](missing-recovery/native-missing-restored-needs-grant.txt)仍是前一帧，不含本次拒绝，因此仅保留不计通过；[current AX](missing-recovery/native-missing-restored-needs-grant-current.txt)才明确拒绝未批准的完整af96 digest。[实际截图](missing-recovery/native-missing-restored-needs-grant.png)同样可见af96拒绝，graph仍为3节点/3线。

![恢复后未批准af96仍拒绝](missing-recovery/native-missing-restored-needs-grant.png)

Root明确允许本次执行后，[首个runtime回复](missing-recovery/native-missing-restored-runtime.json)是pending，不能提前当成功；同一operation `b6fd0423-9ea0-419d-9c3c-847552c3d561` 的[完成回复](missing-recovery/native-missing-restored-runtime-ready.json)实际state=completed、Run `bprun:01a13de8-3714-7791-a587-7067ccccd553`，0fault、diagnostics=[]、0tasks/0waiting/0queued_events、owner_state=ready、source_stale=false。实例source明确是MissingQA的project `01a13dbf…`、asset `01a13dc0…551e609cb816`，不与旧升级历史混用。

[最终输出图](missing-recovery/native-missing-restored-run-output.png)清楚显示四行：af96拒绝、新Run `7067ccccd553` 开始、“Native typed：复合参数已生效”、该Run停止，Asset `551e609cb816` 一致：

![恢复并重新批准后的实际运行输出与停止](missing-recovery/native-missing-restored-run-output.png)

[run-stopped AX](missing-recovery/native-missing-restored-run-stopped.txt)只给出4行计数、不枚举日志正文；正文来自实际截图，不从AX计数臆测。恢复前后runtime结果均实际关联同一operation回复；runtime completed状态与GUI随后停止记录分别保留。

[运行前](missing-recovery/native-missing-restored.json)与[运行后完整作者result](missing-recovery/native-missing-restored-after-run.json)独立比较完全相等，仍PR9/doc13、dirty=false；[Root原author proof](missing-recovery/native-missing-restored-run-author-proof.json)与[独立运行比较](audit/restored-run-independent-comparison.json)吻合，runtime也报告author_history_changed=false。没有把输出、grant或执行状态写回作者正文。

至此本阶段的missing拒绝→持久基线冷重开无损→导入未隐式绑定→GUI exact restore一次作者变化→未授权拒绝→明确grant→真实模块运行/停止→作者不变链全部完成，没有待补窗口验收项。这条冷重开比较发生在missing/source=None阶段；不额外声称restore后又进行了一次未记录的冷重开。

## 最终Web构建重新授权与运行

以下两张Root实际原图来自新构建重载、重新打开同一Web项目：先[要求重新批准9155包](web/final-build-needs-grant.jpg)，批准后Run **`e596265cf323`** 输出“Web typed：发行包导入后编辑成功”，随后停止并保留记录。

![新Web构建尚未授权](web/final-build-needs-grant.jpg)

![新Web构建批准后实际输出与停止](web/final-build-output.jpg)

这是实际可见复跑链；没有提供Web完整作者snapshot，不声称逐字段冷重开比较、浏览器进程重启或OS断网。本地静态发行与forced-offline失败边界继续以[已提交M5C](../blueprint-function-library-m5c-gui-release-2026-10-15/README.md)为准，旧证据不在本轮修改。

## 已提交来源与复制边界

[Root提交proof](provenance/m5b-committed-source-proof.json)基于[最终candidate21](provenance/source-commit-candidate.json)，本次用 `git show e14b7e94:<path>` [独立核对](provenance/independent-committed-source-check.json)21/21吻合。旧 `source-final-current` 采样与提交是20/21吻合，唯一差异是整个format registry SHA；[format归属review](provenance/format-constructor-review.json)及[最终登记门](provenance/format-final-constructor-reviewed.txt)说明：已测试的D4E helper移动两次from_value到resource_contract、2MiB to_vec预算与保留的两次query to_vec审计，最终更新serializer review元数据；无新作者格式，1159门后无新Rust修改。旧采样保持原样，不改成21/21来掩盖差异。

[manifest](manifest.json)逐份记原绝对Q路径、原SHA及副本SHA；二进制按字节复制，文本仅去文件末尾空白，空stream保持空。本轮只写这个新目录，保留 [/Volumes/App/codex/cell/blueprint-function-library/m5/upgrade](/Volumes/App/codex/cell/blueprint-function-library/m5/upgrade) 与 [/Volumes/App/codex/cell/blueprint-function-library/m4d/d4c](/Volumes/App/codex/cell/blueprint-function-library/m4d/d4c) 原件。

最终原件复制/独立核验结果见 [final-checks.json](final-checks.json)。本次文档编辑未运行Cargo或GUI；此前App/wasm门保留在已提交M5B/C，不借本阶段重复执行或扩大声明。
