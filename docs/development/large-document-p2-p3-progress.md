# P2 作者结构与 P3 共享历史实施记录

2026-10-29 当前范围：P3热路径、保存恢复、发布/结果生命周期与正常项目接入继续分阶段
推进；R2b已独立提交`4d0d85e5`。用户将UI属性面板按行更新移出本次计划，后续统一
规划界面刷新，不在P3后自动接着实施。原作者canonical入库、每阶段测试/实际运行/文档
同步后独立提交的要求保持，预览优化继续暂停。批准合同见
[ADR-0036](../adr/0036-canonical-author-documents-and-staged-persistence.md)，执行见
[总体设计](../architecture/large-document-authoring-and-storage-design.md)和
[实施计划](large-document-authoring-implementation-plan.md)。

## P3-R4C2–C5 联合批次（CLI/无界面核心验收通过，2026-10-29）

按用户最新要求，将C3普通创建、C4删除/恢复、C5正式复制并行开发，C2含资产目录
改名/移动一并接入共同基础。整批源码完成后统一执行去重验收，通过后一个独立提交；
不再逐producer重复完整测试与提交。范围及持久格式决策见
[ADR-0044](../adr/0044-resource-lifecycle-and-sparse-saved.md)与
[能力矩阵](large-document-p3-r4-capability-matrix.md#9-c2c5-联合开发与一次集成验收)。

producer、Core、保存/冷恢复、Native/Web Port与Host/CLI入口已汇合。四项生产
检查、四类测试代码构建及最终CLI构建均已通过；后续修复按受影响目标重新构建，
未变化的成功用例按源码分支复用，不将早期编译收据冒称最终功能通过。

| 验证轴 | 当前结果与证据边界 |
| --- | --- |
| Core 13 | 联合目录/出生/删除的Checkpoint与Preserve、N/tailM及冷恢复；材料缺坏/权限/取消、FULL Archive真实闭包、四条稀疏选择边、物理发布权限；三项投影与三项Future门；旧路径与Settings链均通过。`closure-fix-r11/`复验受影响Future三门，其余按`review/source-scope-resume.md`精确索引继承原成功回执，不声称同一最终artifact全部重跑。 |
| Native真实文件 2 | 普通创建、含资产目录、Archive、首次保存/身份保留；复制重映射、main、替换、物理重发布与冷开均通过。最终`closure-fix-r11/`两项补强并复验已发布dirty墓碑、空活动集发布、冷开Restore和当前发布/dirty状态；复制同时核dirty源与Saved源，不以内存fixture替代。 |
| Host/schema 3 | Archive worker、交付与cached GET的当前授权、ACK/过期，以及完整命令schema及样例两门通过，见`functional-campaign/endpoints-r10/Host-exact-*`。 |
| 真实Chrome IndexedDB 2 | 最终`closure-fix-r11/`两项均通过，原runner/harness、默认栈与预算、独立profile/cache，分别5.22s与5.43s；同公共逻辑核真实Web Provider/IndexedDB，不是GUI或渲染。诊断生成JS与旧C1环境对照均不计本批通过。 |
| 实际CLI | 原项目仅创建一次，目录操作、Delete/Restore、Create/Undo/Redo、Copy、发布N/UndoSave及tail M、最终Save均已明确成功；最终冻结候选完成已保存原项目的进程中断恢复、两次不同PID冷开及正式关闭，各真实父wait exit0。原12个CID、history、三源及物理项目相等，见`cli-continuation-r4/`；原退出unknown与受控故障退出单列。 |
| 格式与静态 | current format及依赖门通过；完整selftest首轮仅旧Role数量20与新21不符，已修正该测试并单项通过，其余30项及既有组复用原成功证据，不重复执行完整31。最终fmt、文档及diff命令与原始回执见`final-gates/final-static-r1/`与`final-gates/final-static-r2/`，完整汇总见`final-gates.json`。 |

首项冷开曾触发原32KiB Future门，实际36104字节；现只将checkpoint图像子任务放入
既有预算容器，保factory前计费，实际Native父Future降至16712字节，原32KiB不变。
后续联合验收修正了退休身份的当前稀疏pin/单调发布时间、目录effect的真实after根、
来源header对应原始Catalog、复制输入与输出proof角色，以及冷恢复的解释后冻结N基线。
各首红原始日志均保留。保存Review展示顺序与实际Diff顺序不同的CLI oracle改为完整
对象的多重集合比较，保重复次数及所有字段；作者结果仍按原精确序列核验。

最终真实Web冷开首红通过原异常完整调用链收敛：71个实际Wasm帧累计1049216字节，
超过默认1MiB栈，随后externref异常是二次失败。仅在历史树叶节点复用原有预算Future
容器，walk单帧由35840降至2896字节，原1MiB、32KiB、AVL/身份/闭包检查均不变。
`web-glue-r2/r3/`保留诊断，`review/web-fault-resume/`保留实际产物静态映射；诊断不计
验收，最终两项必须在未修改的runner/harness下通过。

CLI首红来自Archive历史`dirty_at_delete`混入当前作者dirty。reference Session现只
检查活动working copy，Native/Web dirty查询共用此解释；旧非reference规则保留。
Archive历史dirty及未选择/未发布的Archive根判断不改，恢复后仍按当前Saved归一dirty。
最终双端回归同时验证保存后可完全发布、保留墓碑冷开、恢复同身份正文后重新dirty，
没有通过清空历史标记或重复保存规避该问题。

最终CLI冻结SHA为`32cfcfaecdf501f58deec6ca74fcd2312b3e6ad53ec46b1a1dfedcb80c2f2203`，
构建到运行的3297项Rust/manifest指纹与r11一致。原PID65322因执行中断退出unknown；
旧候选PID75465受旧dirty判定阻塞正式关闭，核全部成功原CID及已同步状态后，作为
已保存项目故障验收受控SIGKILL，真实原父记录exit -9，明确不计正常关闭。新候选
PID78488、78573分别正式冷开同一项目并正常close，各自真实父wait exit0；published
revision4、author/saved_through/recovery_synced均为15、fully_published为true。两次
冷开原12个CID事实、10条Undo/0条Redo、三源完整token与物理项目相等。全流程18个
实际作者/保存/history CID唯一，442个完成纯read独立ACK，writer ACK为0；最终恢复
新增作者写、Save、Undo、Discard及Create均为0。并发冻结N/tailM由独立Core门证明，
不把顺序CLI观察冒称并发。原失败及原结果均保留，见`cli-continuation-r4/RECEIPTS.json`。

本批生成物在
`cell-large-document-p2-p3-20261025/p3-r4-normal-project/p3-r4c-asset-lifecycle/r4c2-c5-integrated/`。
上述相对生成物目录均以`/Volumes/App/codex/`为根。最终唯一20项功能账本为
`final-gates/functional-ledger-20.json`：10项Core与3项Host按未受影响分支继承，r11实际
执行3项Core、2项Native及2项Web；不声称20项均在同一最终二进制重跑。
最终仅按rustfmt交换`reference_session.rs`两行import，精确逆转即回r11全文件hash；
这项无语义差异单独记录，不重复构建或功能测试。未重跑1000次业务长链、workspace
全目标或R3全部故障矩阵；本片冷开/累计容器费用结论限于所列实际用例，不承诺任意
历史深度或实际RSS。
`compile-only/run-r2/`保留四个生产检查原始日志与无源码漂移收据；
`format-review/`记录人工审阅的Archive字段、格式登记与原保护函数字节比对。
格式登记已更新并运行上述门；源码审阅、诊断与功能/实际运行分别记账，不相互替代。

本批仍限定已注册canonical Blueprint、各层最多2个活动owner及2048个永久已接受身份。
UI/Scene、Library/Shared与跨资产引用等后续R4D/E范围不由本批自动开放；
normal_project_ready仍为false。GUI、属性面板、渲染验收后置，Preview不动。

## P3-R4C1 已有资产改名与移动（CLI/无界面核心验收通过，2026-10-28）

从R4B3提交`9d823632`接续，先以该源码重新核对六项资产生命周期能力，结果已更新
[R4矩阵](large-document-p3-r4-capability-matrix.md#8-r4c-当前资产生命周期缺口与阶段)。
协议入口及旧完整业务规则存在，reference缺的是资产effect、owner生命周期和保存
冷恢复；普通创建还缺未保存资产无Saved pin与首次revision，复制须沿正式copy/Adapter
身份重映射，不能用模板或简化事务替代。首片按[ADR-0043](../adr/0043-reference-asset-paths-and-saved-selection.md)
限定已有合法owner的Asset Rename与全Asset Move；目录混合、birth/death/restore/copy后续分片。

实现保原AssetId、正文、ImageId、revision与版本库存；路径/名称用窄可逆操作，避免
保存后Undo覆盖当前合法pin。Author/SelectedSaved/Published路径来源明确，dirty比较
路径投影而非Catalog hash，仅SaveAll选择路径。目录、设置、路径effect增加原时点
source proofs，冷开按完整source复算并交叉核双栈/WAL语境；缺字段旧effect明确拒绝，
不补猜或改写旧历史。沿原实际声明、闭包、三轴预算和有界future，不提高容量上限。

本片生成物统一在
`cell-large-document-p2-p3-20261025/p3-r4-normal-project/p3-r4c-asset-lifecycle/r4c1-asset-paths/`，
全R4C源码审计在其父目录`audit/`。Core、cold/save、Host/Port、闭包计费和测试源码按
文件所有权并行完成；复杂历史因果独立审查，最终报告为`recovery-review/final-release-review.md`。
最终门禁与精确source继承以`final-gates.json`为准，不把源码审查计为动态执行。

| 验证轴 | 实际结果与证据边界 |
| --- | --- |
| Core新功能与受影响门15 | 路径N/tailM的Checkpoint/Preserve、当前读取/写入权限及取消、真实Catalog/Folders/双Diff缺坏与还原、旧目录和Settings链、projection三轴与512上限、真实Catalog独立并集/入边计数、1000引用metadata预算及三项future门通过；`tests/retry-r4/`、`retry-r5/`、`retry-r6/`按具体分支复用，不冒称同一binary全重跑 |
| Native正式Provider3 | 生命周期/No-op/完整原事实与cold、11项精确拒绝及整批纯度、路径/目录/Settings/正文混合与partial保存、两种owner保存历史、后发布版本库存和Selected/Published分离通过；`tests/retry-r9/`与`retry-r10/` |
| 真实Chrome IDB3 | 最终公共源码同三case经真实Web Provider/IndexedDB通过，每项独立profile/cache；`tests/retry-r10/`，不是GUI或渲染验收 |
| 旧Public受影响2 | B3目录生命周期与R4A设置/正文混合保存通过，`tests/retry-r9/independent/` |
| Host及schema5 | 新只读grant/迟到context/三来源及严格DTO三case通过；新query definitions的完整local refs与formal samples两case通过；`tests/retry-r10/`及`tests/schema-consumer-r1/` |
| 构建 | LFS/环境、最终debug CLI、App wasm检查通过，`cli-final-r1/`；CLI build到实际执行期3284项Rust/manifest指纹delta为空 |
| 实际CLI | 一次正式创建pair，Checked取消/改名/移动/No-op/冲突、UndoRedo、Settings与clean document scope隔离、路径SaveAll/UndoSave/三来源/LocalSelected、最终Save和新PID冷开一次通过；`cli-actual-r1/` |
| 格式与静态 | current format与完整selftest通过，内含portable31；fmt/deps通过，`tests/static-final-r1/`；最终docs/diff与精确提交集合在同目录及`final-gates.json`独立收据核定 |

实际CLI以冻结SHA `2ed96060a34329eb99176dcdd3ecdf260b4b8f6c3ac8fe21147b6bd56a945a02`
执行，配方SHA `08748e6ffa8e7edbd5ba330a9b02bdc59766c4c70217768d748a77e713d43a7c`。
7个原creator CID顺序与7个唯一logical IDs完整核对，redo为0；原rename事实从Available
到Expired及cold保持，final Save完整Available回执cold相等。原PID26442与新PID27473
由各自实际父进程wait exit0，非PID消失推断。190次完成纯read完整留raw后GET/ACK/GET，
writer ACK为0，原128/4096额度不变；实际配方没有首红或重发写，driver exit0。

独立QA保留开发期间首红并按根因修复：路径-only保存两入口判定漏asset_paths；prepare
及窄操作要求漏asset.view，现所有原target（含No-op）与正反/冷最低权限均核当前
读取授权，factory按最终操作重建真实requirements。混合保存曾因cold Diff顺序不同
被拒，现与producer一致，不弱化wire校验。部分Document保存允许保留旧全局前缀，
终态一般shape补其同session且不超expected的例外，SaveAll仍相等，精确frozen proof不变。

旧Settings用例默认栈曾abort，唯一LLDB诊断停在launch未得栈，已有界结束，不能计通过。
实际macOS IPS定位Provider初始coldopen，静态反汇编证实异步栈帧增长；仅将latest
Save proof验证future放入原有界容器。实际Native类型含容器29368bytes，原32KiB与
factory前三轴收费不变；原默认栈失败和三项future门现已通过，未设RUST_MIN_STACK。
最终仅给该Native类型测试加排除wasm的cfg，删唯一cfg行后源码精确回原通过hash；
正常CLI/App及Web集成不编此cfg(test)文件，Native正文不变，证据`tests/final-native-cfg-r1/`。

两类测试oracle按正式合同纠正并增强：accept负例区分Rejected/Unsupported并核准确
错误码，不泛接受Err；Catalog的full/shallow计数从实际Effect逐边独立计算，同时保
CAS并集、无Catalog子边扩散与B raw零历史信用。Undo owner Save可合法切回逻辑pin，
后续路径/Settings/Folder Undo保持该pin和完整库存；另用Preserve场景证明路径Undo
保留后发布pin。公开Saved读原有reference捷径实际返回Author，本片明确统一到真实
Published；SavedAssets、publication snapshot、domain在UndoSave/Undo正文后仍按物理
来源读，显式逻辑选择不变。前轮仅追到调用层的错误判断已在独立审查报告纠正。

格式实际仍137families/119headers；schema53→54、bound names661→669为人工最小登记，
原10保护函数字节不变；新增两只读DTO JSON边界登记，不增family。完整selftest已含
portable31，旧已加载runner自动多排一次独立31，明确记为配方冗余、无新增覆盖，不再
追加等价执行。Host编译时公共integration test曾并行变化，原全局guard保留停机收据，
随后只按该非Host编译输入的精确delta复用原artifact，不隐瞒为全源完全相同。

未重跑未受影响1000业务长链、完整R3故障或workspace全目标矩阵；metadata上限测试
不是1000次真实事务。GUI、属性面板与渲染验收后置，Preview未改。R4C1已闭合本片
核心门，R4C2含资产目录、C3普通创建、C4删除/恢复、C5复制及其它R4能力仍未完成，
normal_project_ready保持false，不把本片称为完整R4C/R4/P3完成。

## P3-R4B3 纯空目录删除与恢复（CLI/无界面核心验收通过，2026-10-28）

从R4B2提交`ef86d776`接续，按[ADR-0042](../adr/0042-folder-trash-bundle-and-restore.md)
接原DeleteEntries/RestoreEntries与独立Restore Host路由，仅支持无资产Folder子树。
活动paths与完整原路径trash复用一个Folders快照，三来源、Save/UndoSave、N/tailM、
Checkpoint/Preserve和cold按整个bundle处理；正式查询增加deleted_subtrees。
标准目录继续seed-only普通策略，Restore遇占用或缺父明确拒绝；历史记录不随活动
祖先改名/移动。路径复用保留，总2048/1MiB同时计活动和所有记录，不单独扩大trash容量。

本轮raw统一位于`cell-large-document-p2-p3-20261025/p3-r4-normal-project/p3-r4b3-folder-delete-restore/`。
本片核心测试与实际运行门已通过，以下按实际证据分层；最终静态门与独立提交分别
记录收据，不把源码完成视为整个R4/P3完成。

| 验证轴 | 实际结果与边界 |
| --- | --- |
| Core新增3 | N/tailM的Checkpoint/Preserve、当前delete/restore权限与prepare纯度、实际bundle及正反Diff缺坏/还原通过，`tests/core-r1/` |
| Native真实文件3 | 正式Provider的Delete/Restore完整Diff/UndoRedo、原fact及详情退休、Save/三来源/cold、默认目录/路径复用/嵌套恢复/冲突与部分保存隔离通过，`tests/native-public-r1/` |
| 真实Chrome IDB3 | 同3公共逻辑经真实Web Provider/IndexedDB通过，`tests/chrome-r1/`；不是GUI验收 |
| 受影响旧门5 | R4A设置N/tailM、B1有界cold future两case、Folders解析预算与合法转义1、B2子树改名移动保存冷开1通过，`tests/affected-core-r1/`与`tests/old-public-r1/` |
| Host与构建 | LFS环境门通过；新增Restore授权/opaque plan/cancel与旧schema2共3项通过`tests/host-r3/`；最终debug CLI构建与App wasm check通过`cli-final-r2/`，无Rust漂移 |
| 实际CLI | 正式创建一次、Delete默认UI及嵌套子树、保trash的Create/Rename/Move、保存/正常关闭/新PID正式查询trash、Restore prepare/cancel/UndoRedo、占用冲突及移走后恢复、三来源/LocalSaved/最终Save与cold通过；`cli-actual-r1/`及明确续行`cli-continuation-r1/` |
| 静态与格式 | 当前format检查、完整selftest及portable31已通过，`tests/format-r2/`与`tests/format-r3/`；checker仅Folders声明和三个bound names数据变更，原10方法guard/registry不变，实际仍137families/119headers。最终fmt/deps/docs/diff与精确37文件集合核对单列于`tests/static-final-r1/`，实际退出码及源继承以`final-gates.json`为准 |

实际CLI首次运行已保存并正常关闭一次，新PID冷开正式查询发现完整trash。
随后占用原路径Restore prepare返回确定failed/external_conflict/exit4；原session port
将Core PathConflict映射为ExternalConflict，recipe错误预期path_conflict导致断言首红，
不是观察到恢复成功或未知写。原FAILED与owned Host保留，不重Create或重发原writer。
原失败前的三来源/context已落盘，disk/history前态只在局部变量中，没有持久化收据，
不能事后补拍冒充。同现场全before落盘、fresh-context及独立label/operation的prepare
冲突负例已通过，完整bundle/history/磁盘字节前后相同；见`cli-continuation-r1/verification.json`
及before/after收据。该结果不反向补算原246全纯度通过，随后仅续未执行尾段，续行
driver exit0，最终保存、新PID冷开、原fact与17个唯一History IDs/creator CID顺序通过。
原三个Host PID6255/6387/7239均由各自父进程实际wait exit0；第二个Host的关闭收据
交叉引用原supervisor的`initial-supervised-host-exit.json`，原失败recipe最终exit1单独
保留，不把PID消失当正常退出，不抹掉首红。

全流程98个已完成纯read在完整原raw保留后显式GET/ACK/GET，全部在ACK前仍有完整
正文，ACK后为精确bare summary、retry_safe=false；writer/prepare/failed ACK均为0，
小事实及128/4096额度不变。最终CLI二进制SHA为
`08d425a5cac4bd0a66347d4830a8ed3413f93fab810fa2400d16c9d9aa550e77`。
原配方SHA、单独审过的续行SHA及每次进程/命令raw均保留在本轮生成物，不改写原配方
或补写失败项目。这里的CLI验收是Native无窗口；真实Chrome IDB来自上表独立公共门。

旧R4B2的1000引用History metadata门不涉及本片Folders decode，其wire与预算未改，
按路径复用，不重跑1000业务或完整故障矩阵；R3故障与结果生命周期未改部分保原收据。
trash越root、内部缺父与重复乱序有严格源码校验，本片没有另列typed材料负例，不将
缺坏字节测试扩称这些逐分支动态门。
GUI、属性面板和渲染验收后置，Preview不动。含资产子树和R4C–F继续后续阶段，
normal_project_ready保持false，整体R4/P3尚未完成。

## P3-R4B2 纯空目录子树改名与移动（CLI/无界面核心验收通过，2026-10-28）

从R4B1提交`ae294299`接续，按[ADR-0041](../adr/0041-empty-folder-subtree-rename-and-move.md)
接原RenameEntry/MoveEntries，仅Folder-only且源子树无资产。13个标准目录为seed-only
普通目录，显式投影不补默认路径；同名/同父沿ResultOnly空Diff，不改作者cursor和
History。原Folders effect、三来源与保存/冷恢复复用，无新格式或FolderId。GUI/属性/
渲染后置，Preview不动，目录Delete/Restore及含资产子树仍未开放。

Core、Native、真实Chrome、旧入口受影响替代回归、Host与实际CLI已按有限门通过，
source继承逐项登记；最终文档/集合检查和独立提交以交付收据核定。全部raw统一在
`cell-large-document-p2-p3-20261025/p3-r4-normal-project/p3-r4b2-empty-folder-moves/`。

| 验证轴 | 实际结果与边界 |
| --- | --- |
| Core新增5 | N/tailM的Checkpoint/Preserve、prepare/cancel/当前权限、rename实际Folders与正反Diff缺坏/还原、1000引用metadata预算、直接shared wrapper原ID/时钟/apply-revert均通过。权限C2继承未改路径；最终Save实现影响的C1/C3和metadata在`tests/core-r5/`复验，wrapper在`tests/affected-core-r7/` |
| Native正式Provider4 | 子树完整路径/root Diff/历史/原fact/Save/cold、批量与含资产及1029字节增长拒绝、全部13默认目录/No-op/投影无复活、真实旧None复制后No-op/flush/cold不升级；`tests/native-public-r6/` |
| 真实Chrome IDB3 | 同3公共逻辑逐项通过`tests/chrome-r2/`，真实Web Provider/IDB，不是GUI验收。旧None仅Native实物，不用删Some伪造 |
| 旧受影响门 | 正式ResultOnly同cursor来源失效1及B1 Create public1通过；两个旧session_catalog共用旧create fixture已Unsupported，首项未到业务规则即失败、另项未跑，不计PASS；以新直接shared wrapper1验证被抽取调用方，保明确scope |
| Host/构建 | 原schema tags与全部formal sample roundtrip2通过`tests/host-r4/`，LFS环境门通过；最终debug CLI与App wasm check通过`cli-final-r6/`，未修改原Host路由/权限规则 |
| 实际CLI | 原新工程只Create一次，完成nested rename、批量move、默认UI改名及Assets空子树移动、cancel/UndoRedo/保存选择；触发正文回执窗口背压后于同Host续行未执行尾段，最终Save/原fact/完整12个History IDs及新PID冷开、HEAD/CAS不变通过`cli-resume-read-ack-r7/` |
| 静态/格式 | fmt/deps/diff通过`tests/static-final-r7/`；当前format为137families/119headers，checker/registry/profiles/受保护源与B1逐hash相同，完整selftest/portable31复用`tests/format-r2/reuse-proof.json`，未重跑等价全套 |

实际保存/冷开曾两次拒绝，原两盘完整保留：旧cached history_node仅在seq4曾声明，已
不在frozen N8实际闭包；Save重组历史又引用它。fresh投影初修已补实际编码，但后置
`!prefix_objects`差集仍抹掉本次D。最终独立history_objects fresh投影、merge_charged，
在最终D明确carry本次实际metadata keys；其它prefix规则、SourceC、reader、codec和
额度不改，不补写坏盘。独立只读审计在Save9实际D23中发现唯一node：曾seq4声明、
N当前闭包没有、最终图需要且本次D实含；完整typedRef/CAS hash/length和盘面前后都核。
证据为`tests/native-public-r5/save-D-carry-audit.json`，正式原cold门随后完整通过。

该最小修复的成本是Save有界O(history nodes≤1999) metadata投影与原预算内合并；普通
编辑保cache，不重编码Entry/领域正文。上限门只构1000 typed entry refs的owning树、
实际编码1999 nodes+root并merge后核原预算、完整canonical tree；无IO，不冒称1000真实
业务或完整Save容量。后续source-covered cache优化须单列，不能把warm CAS存在当N覆盖。

CLI曾在纯status读触发原128活跃正文槽背压，原150/FAILED保留，原写结果没有重做。
先GET核原Save及真正最后UndoSave的确定终态；等待期间正文按既有TTL已退休，小事实
仍保留。受审64个已完成纯read在执行前均为PayloadExpired，显式ACK后逐个GET仍为
Acknowledged/retry_safe=false，不能说此次ACK才释放64个活跃正文槽。原状态、三来源、
HEAD/CAS和History Undo10/Redo1精确保持后，仅续未执行branch/finalSave/cold尾段。
未ACK writer、删facts、提高128/4096额度、重Create或重发原命令。原PID39764由原父
39761实际wait0，后续PID42725由其父实际wait0；原失败监督exit1保留，续行driver exit0。
受审清单/原body及哈希/授权/TTL分支见`cli-ack-execution-r7/`及续行交叉收据。

其余首红分开保留：缺ProjectEntryRef导入属类型门；Envelope<Value>重排导致canonical
测试错误后改按真实Folders/Diff类型；public曾拿Save前Available与cold后Expired整态
相等，最终按原完整immutable fact与明确Expired同时核warm/cold，不改R3C退休规则。
旧legacy create fixture不恢复、不放宽持久规则；新增直接wrapper门不代表reference支持
资产改名/移动。真实早期reference None夹具只复制到测试自有目录，运行前须设置
`CELL_R4B_LEGACY_PROJECT_PATH`至任务保留的原producer；缺前置明确失败，不虚记跳过PASS。

本轮protected格式源、工具和registry逐字不变，实际原B1 checker raw亦为137/119；旧
汇总的120是笔误，已纠正文档，原raw/历史汇总不重写，不是本轮少了类型。最终CLI SHA
为`406c7cdbfd67010414ce6cf6a20e57e879e7df25570df6288f096deb39d28bb5`，分层证据统一
索引任务根`final-gates.json`。未重跑未受影响1000业务长链、完整故障或GUI矩阵；完整
R4/P3尚未完成，下一片为R4B3目录删除/恢复及其tombstone持久闭环。

## P3-R4B1 目录持久根与创建（CLI/无界面核心验收通过，2026-10-28）

从R4A提交`5352f371`接续，仅接目录Author/SelectedSaved/Published三来源及原
CreateFolder，闭合原Undo/Redo、SaveAll Checkpoint/Preserve、部分保存隔离和冷开。
决策见[ADR-0040](../adr/0040-reference-project-folders-and-creation.md)。目录改名、移动、
删除/恢复及含资产子树不在本片开放；normal_project_ready保持false。GUI/属性/渲染
验收继续后置，Preview不动。

原CreateFolder分支抽共用纯候选，旧wrapper保时间策略，reference不改Catalog时间，
先父后子语义不变。三层根、terminal/WAL/CP/Save proof、实际seed物化、完整正反Diff
和当前权限都沿原Session/History；空owner K的目录only SaveAll也真实发布。
仅公开完整有界folders-only查询，不宣称完整Saved Explorer。Folder专用lexical profile
与typed节点预留阻止解析前大Vec，Domain候选clone额外计实际目录集合费用。

必要新门及最终clean source复验已通过；最终文档检查与独立提交由交付收据核定。全部raw统一在
`cell-large-document-p2-p3-20261025/p3-r4-normal-project/p3-r4b-folders/`。

| 验证轴 | 实际结果与来源边界 |
| --- | --- |
| 新Core4 | N/tailM的Checkpoint/Preserve、缺/坏folders和reverseDiff/还原正控、当前create/delete权限、解析前项数与合法转义名均通过；`tests/core-r1/`。该binary早于唯一Domain目录clone计费补充，4case不走该分支，按路径复用，不冒记最新全源重跑 |
| Native正式Provider4 | 原子创建/nested/取消拒绝/历史；目录only保存与UndoSave；BP/Settings/目录partial scope；真实旧None CLI产物首Create升级和冷开，`tests/native-public-r2/`。其中partial实际走最终Domain clone计费路径 |
| 受影响原10 | 原R4A N/tailM1、projection7、ledger2通过，`tests/affected-core-r2/`；新根完整计数/强浅边保原负例，不重跑1000或全故障矩阵 |
| Chrome真实IDB3 | 原前2case逐项通过`tests/chrome-r2/`；mixed partial/cold第3原OOB保原红，共享有预算Box因果候选通过后，最终无marker业务源码同case也通过`tests/chrome-final-r7/`。不是GUI验收或整份旧失败aggregate转绿 |
| Host/CLI单元 | Host来源/当前交付guard/strict decode原3通过`tests/host-r3/`；真实生产delegation需求及prepare→cancel新增1通过`tests/host-r5/`；CLI命名/显式来源和拒非法输入2通过`tests/cli-unit-r3/` |
| 实际CLI | 原默认Create仅一次；原首次prepare因Host遗漏项目view而Failed，核零作者/history后原PID16943正常exit0。新binary于同原工程续行，无Create，完整目录三来源/部分保存/UndoRedo/最终保存/新PID冷开通过，PID19426与19564均真实wait0，`cli-resume-r6/` |
| 最终clean小门 | 原缺/坏cold1和新堆容器预算2通过`tests/core-final-r7/`；Native mixed partial1通过`tests/native-final-r7/`。公开业务test字节恢复原5055c52，无阶段日志或layout诊断残留 |
| 最终CLI只读 | `readonly-final-r7/`的info/三folders/三Settings通过，完整typed CAS history为undo6/redo0且等R6，HEAD/CAS及138个原项目文件逐字不变；独立C3 session_result为正式Unsupported5，facts证据复用R6 connected与Core完整cold，不冒称该surface支持 |
| 构建/静态 | 最终debug CLI与App wasm lib检查通过；fmt/deps/当前format137/119/diff通过`tests/static-final-r7/`。原完整格式suite按相同checker/registry/profiles/Python输入逐hash复用，未重新全跑 |
| 格式 | 新Folders Envelope后137families/119headers（原汇总误记120，本轮核原raw纠正）；原完整selftest及独立portable31通过`tests/format-final-r3/`。人工只改6既有body+2records、BATCH_ROLES20→21、13bound names及2serde边界；10token/matcher原样。正控19→20仅对应唯一新Folders，原各row及全部负例保留 |

Host实际prepare红灯属于生产delegation漏项：只增加当前项目精确scope的project.view，
原writer/op/ancestor/Core当前权限不放宽。原plan是owned候选，拒绝时Drop，未到作者/
reservation安装；现场仍按原Failed、cursor/history0、无flight/unknown、fullyPublished
核实后才正常close。原现场和lease变化单列，不能说完全没跑过Core prepare或盲重发。

Web越界经真实console定位到mixed保存后的cold；外层future约8KiB，不等于内部poll栈。
原wasm与诊断wasm的prologue/source分开审计，r5临时future局部变量会扰动frame，不能
把其最后日志倒记原候选faultpoint。最终采用共享state()有预算堆容器，先核Future+PinBox
实际大小≤32KiB、扣原三轴后才factory/Box，保全部validator、源、格式与stack/timeout。
最终已删除全部temporary marker/layout诊断，最终同业务case已通过；不以该小门宣称
穷尽浏览器或深度容量。原故障确切指令和动态峰值SP没有独立测量，不混同静态帧和布局。

Host测试初轮把唯一外层context误作strict Core DTO，后精确核context与完整字段集再
剥离；CLI单测配方曾误给不存在的feature，修正式默认配置；格式旧正控硬编码19因新role
改20。这些原红逐项保留，不混成产品运行故障，不移除Core deny_unknown或放宽守卫。
未受影响R4A/R3证据继续按源/路径继承，R4B2/B3与其余R4能力尚未完成。

最终debug CLI SHA为`26a2600b27841cdb3089c2f1408e1dd154d99478ed780c6b27b7009603ecb996`。
分层门与source继承统一索引为任务根`final-gates.json`，不把早期binary的所有用例
写成最终同binary全部重跑。只读C3未开放的facts入口仍明确Unsupported，不另造文件读
旁路或重复connected写流程。当前完整R4/P3尚未完成，下一片按矩阵推进目录生命周期。

## P3-R4A 设置事务与有效能力（CLI/无界面核心验收通过，2026-10-28）

从`109e604e`接续，先核对[正常项目能力矩阵](large-document-p3-r4-capability-matrix.md)。
审计确认默认reference与原通用Project/Domain命令之间有实质producer缺口，旧类型、旧
reducer、静态schema或旧测试都不等于当前已支持。分片按设置、目录持久根、资产生命周期、
有界完整领域候选、多owner/依赖、导入及余项推进；R4尚未完成，normal_project_ready
保持false。用户本轮继续只验CLI/无界面、Native真实文件与必要真实IDB，GUI/属性/渲染
后置，Preview不动。

首片R4A接原UpdateProjectSettings的五个非引用字段，main/icon保持原值；原Settings纯
reducer产生可逆effect与完整Diff/权限，Undo/Redo保留后来追加的Revision。metadata-only
SaveSettings/SaveAll即使owner K空也真实发布，原CID/History/facts与预算不绕过。设置
Author、logical SelectedSaved、physical Published三来源有明确token查询，UndoSave只改
逻辑保存选择。SavedSelection变化公开为SettingsSavedSelectionChanged，不能假报作者变化。
设计与旧对象映射见[ADR-0039](../adr/0039-reference-project-settings-and-effective-capabilities.md)。

Core有效能力区分implemented/authorized/supported并绑定project、PR、cursor及可选asset，
Host再叠原grant；离线recognized与当前supported分开，canonical schema fingerprint不变。
CLI saved设置映射SelectedSaved，Published只显式source查询，不用cached Manifest name
填三层作者事实。两owner/无依赖/目录等原限制未解除，不宣称普通项目已全面支持。

本片新增能力、受影响短回归与最终候选冷开门已通过；最终文档检查及独立提交由交付收据核定。
首轮type错误（RuntimeCapture缺selected settings、ChangeSet错误类型）已按原事件来源修正。
源码复核还收口两项实质边界：Settings effect必须从确切raw Catalog投影metadata，不能
把UndoSave后的logical pin混入；Host能力必须在worker结果交付时叠当前grant。

| 验证轴 | 实际结果与收据 |
| --- | --- |
| Core设置原2例 | 冻结N/接受M、原fact和完整History、Undo M后UndoSave、Redo与新K分支、三来源冷开；缺selected对象拒绝/原bytes还原正控。`tests/first-core-r4/` |
| Native正式Provider3例 | 默认空项目设置保存冷开；BP dirty下Settings-only Save不虚升全项目saved_through且保Revision；ownerSave/UndoSave后设置修改，raw库存与logical pin分别保持。`tests/first-core-r4/`和`tests/public-r5/` |
| 真实Chrome IndexedDB | 同3逻辑例逐个独立profile通过，使用正式Web Provider与真实IDB；不是GUI/渲染验收。`tests/cli-wasm-r7/` |
| Host有效能力4例 | 实际ReadOnly Session保producer但不支持写；Writable Core叠readonly Host grant在Query/Discover/AgentQuery一致；显式source解码与无可用查询不回落静态能力；真实worker读后撤grant交付收窄。canonical schema完整内容/hash保持。首例`tests/host-r6/`，其余`tests/host-r9/` |
| 实际CLI | 默认空项目真实Create一次，取消prepare零作者/历史/HEAD/CAS变化；五字段N、正式SaveSettings N、M与SaveAll M、UndoSave后新K清redo，实测Author=K/SelectedSaved=N/Published=M；独立saved命令确为N，最终SaveAll K正常关闭、新PID冷开，同原facts、完整logicalID/creatorCID/Entry顺序与HEAD/CAS。`cli-actual-r10/result.json` |
| 最终受影响回归 | 最终load候选的reverse Diff缺失/同长度损坏均拒绝，还原原bytes后完整cold正控；原formal pair全流程1与CLI Author/SelectedSaved路由2通过。`tests/affected-final-r11/` |
| 构建/静态 | 最终Core/BP/CLI定向编译、debug CLI与App wasm lib检查通过；fmt、依赖边界、当前format 136/119、diff通过。`tests/affected-final-r11/`及`cli-final-load-r11/`；docs最终门另由交付收据核定 |
| 最终CLI只读冷开 | 最终load候选只读原R10新工程及R3-D原盘项目，8条info/三来源查询全通过，实际typed history分别undo5/2、redo0；旧selected_settings=None按既有语义读取。两个原项目全部文件逐字不变，无复制/写入/保存/恢复。`readonly-final-load-r11/results.json` |
| 格式合同 | 136families/119headers、完整explicit12/enum31及portable31通过。只人工登记3个既有body、1个新record、5个bound names及4处精确serde边界；matcher/其余AST及10方法guard未放宽。`tests/format-preflight-r2/`和`tests/format-final-r6/` |

CLI实际父进程确认PID4541与4668均exit0；最终Save为PR4、cursor/savedThrough同seq4、
WAL ordinal7。原N作者CID和终态保留，冷开后完整历史保N、SaveN、M、K、FinalSave的
原ID与次序，已Undo且被K分支清除的SaveM不残留。实际CLI仅用既有Checkpoint政策，
不虚称提供Preserve参数；history细节从真实HEAD/WAL/CP与typed CAS读取校验，不新造
公共history API或平行事实。原N与最终Save的只读fact查询未重发作者命令。

红色取证保留并分类：早期测试误用同步freeze在projection pending时冻结、跨发布比较
遗漏合法ProjectRevision变化、Core Terminal缺PartialEq均为测试/编译问题。Host最初将
完整schema误当顶层schema_ref，又对完整BP schema沿用32KiB默认projection budget；
最终按typed完整schema独立hash，明确申请已有合法1MiB预算，未扩大生产上限或丢断言。
只对明确Busy的只读CLI观察有界重试，写入/Create不重试。它们不转写为产品性能回归。

提交前最后源审发现Settings effect仅重编码Diff引用，checkpoint冷开可能遗漏实际CAS
读取。修复仅在Settings分支复用原`read_raw`分别读取正反Diff，保原exact编码、预算与
错误路径。新增精准Native缺失/同长度损坏reverse Diff及还原正控已通过，分别报原missing对象
错误与CAS original byte identity；还原后完整cold均通过。合法路径复用原证据，并以
最终候选补只读cold，不重发已通过的写流程。

最终debug CLI的SHA为`18fe1c7434fade677617f828966a66313a7389c22ed1546f7ca49ee39d711c7b`；
原R10写流程收据保留原binary来源，最终候选只补read-only cold，不合称全部同binary重跑。
分层门、复用范围与未验项索引为任务根`final-gates.json`。

本轮未重跑不受影响的R3长序列、故障全矩阵或GUI；保留既有证据及其原限制。当前实际
IDB3例不扩称所有Settings损坏/所有OS/断电故障；UI/Scene、资产/目录、多owner/依赖等
仍按矩阵后续R4B–F推进。完整P3/R4尚未完成。所有raw和候选指纹位于
`cell-large-document-p2-p3-20261025/p3-r4-normal-project/p3-r4a-settings/`。

## P3-R3-D 真实故障（本轮CLI/无界面核心门通过，2026-10-28）

本片从`1e0e45d2`接续，补真实进程中断、OS租约接管和真实浏览器IndexedDB故障恢复。
GUI、属性、渲染验收后置，Preview不动。保存/事实/详情语义、预算和既有持久格式不变。

生产窄修仅在`project/src/lease.rs`：严格OS启动身份语法，缺失可选boot不证明换进程，
claim/heartbeat/清理核完整冻结owner，并复用原64KiB canonical reader。旧模拟identity
fixture仅换成合法OS格式，保相同/不同身份意义。两条新增wasm测试依赖来自现有workspace，
Cargo.lock只增加本地Blueprint测试依赖边，没有包版本、checksum升级或新包。

当前Native租约4父与Save三个真实SIGKILL父门已通过，具体raw在任务
`cell-large-document-p2-p3-20261025/p3-r3d-core-faults/tests/`。Source仍保持旧Saved且新
Save不Applied，Intent完成原Final，Final普通open零HEAD写；原作者fact与双文档保持。
辅助child仅供父门调用，不单独计PASS。首轮Source文件oracle遗漏合法reclaim inode，
最终按旧/当前完整owner精确区分运行协议并保所有raw bytes，不删除inode或忽略任意journal。

本片规定的三轴动态门已通过；最终文档/静态与独立提交以交付收据及Git历史核定。

| 验证轴 | 实际结果与边界 |
| --- | --- |
| Native租约 | 4专项：真实活owner拒接管、自己child kill/wait后正式接管及旧token fence、畸形身份、macOS boot退化/same-ID完整owner字段变化；`tests/native-r2/`，新owner heartbeat/归档/Drop保持正确 |
| Native进程 | Source/Intent/Final 3父门实际SIGKILL并wait signal9通过，完整双BP作者/Saved/history与原CID；`tests/native-r3/`。Root从实际pending plan校hash/length/project后独立逐字复核Intent恢复Final，`native-intent-exact-byte-audit.json` |
| 真实IDB三故障 | `tests/idb-r5/`：abort的hit/delegate/request-success/abort/complete为1/1/1/1/0；Intent和Final提交后ACK错误为1/1/1/0/1。Intent缺失/坏plan拒绝且project新增writes0，原bytes还原正控通过；双作者/Saved/history及原plan/CID保持 |
| 真正浏览器cold | producer只留未恢复Intent，不计恢复PASS；Chrome主PID90771实际退出后，同`http://127.0.0.1:63851`和cold-profile由新PID90887完成consumer，原项目/index/全部非HEAD bytes与原plan Final一致。无JSON回灌，consumer后PID亦退出；不是同realm重连或GUI验收 |
| 正式CLI NativeFacade | 新lease候选debug CLI，自己Popen PID90413 SIGKILL/wait -9，PID90425正式接管、不同leaseID与完整原owner字节归档；原fact/body、完整作者、history、RecoverySynced和HEAD/CAS不变，仅reviewed Save收尾正常exit0。`native-cli-run-01/`；Saved限水位及HEAD/CAS证明，不扩称直接全Saved读或重跑Undo/Redo |
| 原受影响回归 | 原lease unit12、R3-B Native creation4共16通过，`tests/affected-r5/`；完整owner/heartbeat改动实际影响这些路径，复用当前Core binary，不重编重跑新Native7 |

IDB首轮取证listener晚于原TransactionFuture回调，产品已真实abort而统计快照仍为0，
原红保留。最终在同一真实terminal handler先计事件，再委托原Rust handler；ACK故障
直接调用捕获的原失败回调，不走actual-abort计数wrapper。没有timer/yield、弱化1/0
断言或修改产品事务语义。编译中的fixture mut/VirtualPath显示错误同样单列，不当产品
运行缺陷。独立复核与关闭依据在`source-review/addendum-r3d-final-20261028.md`。

本轮只构建必要debug CLI并运行headless Chrome底层测试，没有GUI、属性/渲染、签名或
GUI包。生产候选仍为lease文件窄修；未改共享publication/loader/结果语义或格式版本。
未受影响的R3-C1000、结果/事务门及格式checker完整selftest/portable31复用，不机械全跑。
`reused-format-evidence.json`确认checker、reviewed profiles和4个保护源文件与`1e0e45d2`
逐字相同；本轮当前格式`--check`136families/119headers通过。审计仅移除已委托bounded
reader的旧read_record直接serde调用登记，没有修改匹配器或扩大版本/解码范围。

这不是任意私有步骤kill、硬件断电、所有IDB损坏或其他OS运行的穷尽证明；Create/flush/CP
各个私有切点、worker重启失败及更多交接组合不转记为已验。现有未受影响门继续复用，
GUI相关项另列阶段，Preview暂停。完整P3仍按正常项目能力与后续有限门推进。

## P3-R3-C 结果事实与详情（核心范围验收通过，2026-10-28）

本片从`f5b41ec7`接续。用户最新要求保留现有实现，优先CLI/无界面编辑、Undo/Redo、
Save、关闭重开和失败恢复；保留Native真实文件与真实浏览器IndexedDB必要底层验证，
不运行Native/Web GUI、属性面板或渲染交互。已写的界面薄接线保留，验收另开阶段。
R3-B旧GUI收据不复跑、不转记R3-C；整体界面刷新及Preview优化继续不动。

设计见[ADR-0038](../adr/0038-command-result-facts-and-details.md)。保原不可变Terminal
与结果索引，RAM小fact只作派生，详情从事实中分层；自然Save水位之前的详情退休，
当前Save自身保留至下一Save。原CID/完整input binding/终态不因详情消失而遗忘；
同CID同binding过期重交明确Expired，同CID异binding在副作用前拒绝。完整query核实际
bound principal及当前权限，Unknown不表示未执行。事实继续4096/16MiB有限背压，
未覆盖WAL、历史和latest Save proof必需材料不因公共详情过期被跳过或删除。

Host operation UUID与Core CID独立；正文TTL返回PayloadExpired，显式ACK返回
Acknowledged，小事实在同startup保留至4096上限，不能靠TTL遗忘旧UUID重新执行。
typed成功结果缓存经弱Session+CID复核，不保活旧writer，详情过期后不再复放旧正文。
新增只读`session_result`复用原CLI request，prepare窗口有界导出原Query，不猜主体或CID。

本片CLI核心退出门已通过，最终文档与独立提交以收据及Git历史登记；不声称完整P3、
R3-D或界面阶段完成。分层证据如下，跨端同case不另计独立逻辑用例。

| 验证轴 | 本轮结果与收据 |
| --- | --- |
| Native公有Blueprint | 2 exact：Save严格退休旧详情/保当前Save、同CID同异binding、256真实NoOp交付窗口、自然CP/Save/fresh Provider；完整A/B、作者/Saved、history/cursor及作品bytes守恒。首case在`tests/first-runtime-r2/`，修租约oracle后第二case在`tests/core-bp-r5/`，未机械重跑首case |
| 真实Chrome IndexedDB | 同2 exact，独立headless browser profile与实际IDB；原fact、NoOp、过期及fresh Provider一致，`tests/core-bp-r5/`，不是GUI/浏览器App验收 |
| Core安全/费用 | 3 exact：完整principal与当前权限、真实Save后伪水位/缺仍必读Request/Diff的冷开拒绝与还原正控、4096/16MiB独立fact背压；`tests/core-bp-r5/`。合成额度权重仅证明helper，不冒称4096次实际业务运行 |
| Host/CLI/错误映射 | Host生命周期/wire4、真实typed guard1、CLI分类2、Resource双向类别1通过；`tests/type-host-r4/`及`tests/host-r6/`。固定header后只重验受影响typed-wire，未重跑未改TTL/CLI等价case |
| 原受影响短回归 | detail预算1、原成功完成丢失恢复1、KnownFailed丢完成重交1通过，`tests/affected-r7/`；复用既有生产binary，不扩大原A2/GUI矩阵 |
| 原受影响长门 | Native1000混合edit/Undo/Redo、自然多CP、完整creatorCID/logicalID/entry顺序及fresh Provider冷开通过，`tests/long-r6/`。546.50秒包含完整oracle与真实IO，不是产品P95；新fact账/cold carrier实际影响该路径，故只补这一Native长门，不机械重复Chrome1000 |
| 构建/格式 | locked Core/App/CLI编译、正式debug CLI及App wasm check通过；136families/119headers、原完整format反例及独立portable31通过，`tests/format-final-r6/`；没有Native签名或GUI验收包 |

Host真实guard使用正式Provider/BP接受结果、生产SourceLease/retain_result_read_guard
和Operation读取，覆盖Available/Host撤权/Session或generation变化/Save退休/Weak释放
及实际Writable重开；它手置typed receipt，明确不是全queue调度证明。Core当前权限
由独立负例覆盖，真实CLI再覆盖正常queue和读回，不将这些层互相替代。

正式CLI用同一原QA工程完成：Create及move各一次，原作者CID
`projectcmd:01a17dfc-cf49-7a80-9d96-2353f63a7f61`恢复成同fact/完整结果；先核
cursor1/RecoverySynced1、SavedThrough0、PR1，再实际Undo/Redo和reviewed Save。
Save CID为`projectcmd:01a17e16-64c1-7f13-90df-d4936cebe6da`，结果为PR2、SavedThrough3、
WAL ordinal4，原作者详情Expired但fact不变，当前Save仍Available。两个状态不得混成
当前全部Saved或把Unknown当未执行。

正常关闭后，将该最新Save严格验证出的单个必读Request对象移入本任务备份，正式冷开
实际报storage_unavailable/object does not exist；finally还原原物理bytes。新PID冷开后
同fact、最新Save完整结果、A的作者/Saved和history一致，关闭后完整HEAD/CAS不变。
PID83895由原监督父真实记录exit0，PID84474由新driver wait到exit0；主driver exit0。
综合证据为`runtime-headless-r10-support/cross-receipt.json`及原工程
`runtime-headless-r7/result.json`。CLI没有开放选择旧CID重发的写入口，防重执行本身由
Core/Host exact验证，不虚称CLI发过该重复写。

首轮Native256窗口的全文件快照只差实际lease owner的原子heartbeat临时文件；
HEAD/CAS/history全相同。最终测试只排除实际owner leaseID/PID对应的运行heartbeat
协议并另存收据，session.lock仍逐字核对，Web全IDB不排除；原红保留。编译中发现的
新增Expired enum在store与Resource错误转换遗漏已补显式映射，不用wildcard；
Resource双向保持明确类别，未改存储规则。记录与raw均在任务目录
`cell-large-document-p2-p3-20261025/p3-r3c-result-lifecycle/`。

CLI配方首轮把catalog/domain query外层组装错，修正后只续原工程；后续单次只读Busy
来自正常recovery flush屏障，最终只对明确Busy的只读观察做20次/30秒有限重试，写入
不重发。完整View oracle还需把原node_presentation Diff映射到attachment/记录长度等
派生字段；最终从原before、完整Diff及独立context逐字段构造expected，不忽略差异。
这些配方失败与原raw保留，不计产品回归。早期PID82133/83153消失没有退出码或已证
原因，仍记unknown；不把它们写成产品崩溃或OS kill故障门通过。最终两会话exit0由
真正父进程各自核实，原已接受CID全程未重发。

本片未做物理GC、旧格式持久fact迁移、所有Host队列竞态、完整workspace/all-targets
或GUI验收。R3-D其余核心后端故障继续分阶段；界面相关项另开验收阶段。格式checker
只更新已独立审查的两处声明形状和一个bound name，配套reviewed JSON一致，规则AST
未变；新增只读family和serde边界逐函数登记，没有放宽匹配器。最终fmt/deps/docs/diff
门及提交指纹由最终交付收据核定，不机械重复已通过等价测试。

## P3-R3-B 创建恢复：实施与验收（2026-10-27）

本片从 `dd16a026` 接续 R3-A2，新增正式 `RecoverCreation` 生命周期命令及
`project.lifecycle.recover_creation` 能力，Native/Web Provider、App 和 CLI 共用同一
恢复路径。请求保留原 publication CID、plan、HEAD 摘要和目标；它们是待验证提示，
不能替代实际位置、对象、权限或 writer guard。恢复不重发 Create，不再次执行模板。
原 Create 的 Host correlation ID 与 Kernel publication CID 分别保留，恢复绑定后者。
决策见[ADR-0037](../adr/0037-original-creation-recovery.md)，内核合同见
[R3-B](../../project/docs/reference-wal-reservations.md#r3-b创建的原-plan-恢复)。

共享层完整验证原初始候选与领域/历史闭包，再按原 Source、Intent、Final 续接；
一份显式恢复预算贯穿验证、ACK 和 Session 交接。Native 新增有界位置记录，绑定原
staging 与 target；同 lease ID 跨真实 no-overwrite rename 移动并重新绑定 heartbeat。
Web 按实际 index 与数据库核验，保留既有导航时间；完成索引事务并读回，通知接受派发
与其它 Tab 已处理分开。实际已有活动 Session 返回 Busy，释放后才允许同 context
确认原 Final。

本片实现、定向测试和限定实际运行验收已收口，静态门通过。分层验证如下，最终文档
检查与独立Git提交以本片最终收据及Git历史为准。

| 验证层 | 已核结果与证据 |
| --- | --- |
| Native Provider | 4 exact：NeedsOpen、Source/Intent/Final、真实 staging sync/rename/parent sync 权限故障、late target 双目录拒覆盖；同 lease ID 与完整字节断言通过。`tests/native-matrix-r8/` 中仅这4项为绿，随后旧db oracle红灯单独保留 |
| db 原受影响回归 | 原 staging 不能普通 open；测试改用正式 retained creation reader，拒覆盖、target sentinel、bootstrap 与身份断言保持。`tests/db-r9/` 单项补验通过，不放宽生产 normal open |
| 原受影响回归补门 | lease4、store创建/并发/拒覆盖/普通重开4、db布局6通过；`tests/strict-negative-r13/` 原7绿与 `tests/remainder-r15/` 旧store1/db6分账，不重复冒算缺省全包门 |
| 真实 Chrome IDB | 2 exact：generation channel 构造失败、index 实际 commit 成功但客户端 ACK 丢失；原 context 恢复、现存时间保留、活动 Session/实际锁 Busy、释放后立即同 context 重复通过。`tests/web-release-fix-r5/` |
| 新增严格拒绝门 | Native3 exact（能力/CID、反序列化改目标/项目/plan/Final、缺位置/plan/已发布HEAD/改位置/live owner）及真实IDB1 exact（已有index后丢HEAD/foreign DB）通过。保原context、零HEAD/IDB写入、完整材料不变、不返回部分Session；`tests/strict-negative-r12/` 与 `tests/strict-negative-r13/` 分别保能力门和剩余最终绿 |
| 公有 Blueprint | 真实模板生成两份文档后用权限故障取得原 Unknown；恢复、新 Provider 重复确认与再次正式重开通过，factory count 始终2，完整 Asset/Revision/Catalog、HEAD/CAS 与内容一致。`tests/blueprint-public-r10/` 实际恢复1 exact |
| Host/CLI 路由 | CLI FakeTransport 5、Host RouterOracle 3 exact，通过严格参数/CID/generation与不调用Create断言；不计真实Provider或GUI恢复。`tests/db-r9/` |
| 实际 CLI 进程 | 独立尚未恢复的真实 Blueprint 故障现场，首恢复及另一新进程同 context 确认均退出0；原 publication CID、project、全部 nonlease 文件一致，retained 到 target，GUI专用现场未变。`runtime-cli-r11/results.json` |
| 实际 Native GUI | 同签名候选正式 connected Recover，原 operation 后读为 created，身份/原CID/plan匹配，21个原非租约文件逐项相同；实际显示两 Blueprint，正常关闭后新PID普通冷开也显示原资源。`gui-actual/receipt.json` |
| 实际 Web GUI | 最终wasm、隔离origin，正式Create1/fault1/Recover1；原context恢复后20条真实IDB逐键长度/SHA一致，窗口显示两Blueprint，实际持有项目锁Busy。关闭原tab后新页面从实际index普通打开成功；不是新浏览器进程冷开 |
| 构建与静态 | locked Native/Web/CLI、环境/LFS和Native strict签名通过；格式135families/119headers、原完整format selftests及独立portable31全过，fmt/deps/diff通过。`tests/remainder-r15/`；最终docs检查单独登记，不冒称workspace/all-targets全跑 |

另一个具名 fixture generator 只生成 CLI/GUI 各自独立的真实 Unknown 现场，不调用
Recover，manifest 标记 `EXTERNAL_FIXTURE_ONLY`、`recovery_pass=false`；其执行通过
不计恢复通过。受控生成物均在任务目录
`cell-large-document-p2-p3-20261025/p3-r3b-creation-recovery/`。

保留全部首红：Web 初次 active Busy 公共分类不准确，修正为既有 LeaseBusy；其后
立即重复恢复仍 Busy，经真实 Drop/request completion trace 定位为锁释放 ACK 竞态。
修复只等待本 realm 已 Drop 锁的真实 request completion 一次，随后仍走原 ifAvailable，
没有 timer、抢锁或等待外来 writer；原无等待测试按原判据转绿。Native 测试包装器的
两轮 trait 编译错误、旧 db retained reader oracle 错误分别保原日志，不计产品首红。
严格负例的缺 plan 文本断言首轮猜错，最终按真实 StorageError Display 和该请求的确切
VirtualPath 匹配，不改为任意 Err。受影响旧 post-publish 回归原本用旧 ResourceRepository
读取 reference HEAD；ProjectWorkspace 已正常打开，旧 Repository 才报缺 schema_version。
测试改走正式 Provider 普通 open，保发布回执、原身份与 HEAD/CAS 守恒；初稿又误用
旧 INITIAL=0，按正式初始化的 PR1 合同纠正，两个测试首红均保留，不改生产基线。

实际 GUI 限制原样保留：Native 首次 CLI 等待读报 attach grant 过期，但保留原
operation；随后只查询该 operation 得到 completed/created，没有重发。只读审计确认
是既有 Attach/Operation 两次 RPC 之间 generation 轮转的竞态，旧 Open 有相同记录；
Recover 共用原等待路径。Native 首帧曾仍显示未打开，正常非作品交互后显示原工程，
冷开显示正常；不据此宣称即时呈现时序无缺陷，也不在本片改整体界面刷新。两个 Native
进程均已消失，但 supervisor 未捕获退出码，不写 exit0。Web 使用用户现有 Chrome
profile 的独立 origin，正常关闭本轮 tab 并新页面重开，未重启用户浏览器进程。
Web 的 indexed 缺 HEAD/foreign DB 拒绝当前对外诊断码仍为通用 Internal；正式 outcome
保 Unknown、原context 与 `retry_safe=false`，没有改判 Applied 或允许重发。负例核
实际原因和零写入；不据此宣称双端诊断码完全一致。

Native signed SHA `73d7e1045907139589cfc20542eb6a0426f5417b8fe618d017cbc0e492996985`，
最终 Web wasm SHA `06cf6ab935fd7c6f5159afc87e808660b8a20e15c12803517a088f782302d202`；
CLI 首恢复与 GUI 连接使用 `5da3eb88…`，官方 helper 环境最终 CLI 为 `a3301784…`。
最终官方CLI又在原CLI专用现场用原context实际幂等确认，退出0且完整非租约文件
delta为空，见 `runtime-cli-final-idempotent-r15/receipt.json`；这是最终binary重复确认，
两者分开登记，不把不同 binary 冒称同一首恢复。完整三包 manifest 与生产源码指纹在
`gui-candidate/handoff-receipt.json`；补测试与最终文档单列预期差异，不能写整树零漂移。
检查器仅更新两项静态声明/名称登记及配套reviewed profile；Root独立AST比较确认除
`_EPH_DECLARATION_PROFILE`、`_EPH_BOUND_NAMES` 两个赋值外代码完全相等，原拒绝规则
与反例未放宽。证据为 `source-review/final/root-checker-ast-review.json`。

R3-B交付时完整 R3 仍含 R3-C 结果生命周期及 R3-D 其余真实后端、kill 与 Host 故障验收；
R3-C本轮核心范围见上节，正常项目
能力仍属 R4。本片不扩结果 expiry、界面刷新或 Preview。R3-D明确接续CLI原operation
鉴权轮转、Native首帧视图滞后、最终Web新浏览器进程冷开，以及真实later HEAD/交接
竞态与worker重启失败补门；源码有相应保护不代表这些组合已全部动态覆盖。最终交付
仍需文档与独立提交门，不声称完整P3或完整R3完成。

## 既有阶段记录

R0 将 Main 的代码候选统一为 A18 Core／B13 Host／最新独立测试；private 只读保留。
这次集中使用原冻结字节，不把复制或旧收据转记为新版本通过。R0 设计提交与后续实现
提交分开；当前长链预算与 canonical/Saved 实现仍须按新阶段完成。

R0 已独立提交 `bb5760a6dd5268800daea33327bc70880700693b`。九份批准文档经独立
差异审、check_docs 与 diff 检查；同一 Main 候选的原 App pointer→接受→手动保存→Open
自动用例实际一项通过，修正后的历史/作者 cursor 断言均执行。该用例无 OS 窗口，不算
真实 GUI 或 P3-R1 完成；103 项源码/配置与另六项工具 SHA 前后相同。

## P3-R1a 当前有限实施边界

R1a 先保留即时 Entry/Terminal/StateRoot/WalFrame 坐标与原 wire，将 WAL 累计配额的
精确派生去重移入原发布作业；不是全面后台投影完成。作者接受前按本事件完整 typed
refs（含 frame）求逻辑预留，owning bytes/共享驻留另计。未证明跨事件去重前不减费；
worker 计算实际 union 后，只按 WAL/event ordinal 核销冻结前缀，保留 tail 和原 CID。

普通覆盖 checkpoint 可保留已验证表示，不顺带执行全文重锚、Image 裁剪或结果退休。
Checkpoint/Plan/HEAD 控制开销仍须预留；Save 正文/重锚预留和 canonical/Saved anchor
属于后续 R2，不能由 coverage-only CP 冒称关闭。正式维护触发策略与旧红灯分别记录。

额度不足时先进入未接受的维护流程，不缓存最终 Rejected 后再重复同一 CID；原 job
结束后复核原基线和权限，源改变则 Conflict。IO 期间不持 actor 锁。Unknown/失败不撤销
既有 Accepted，不清预留或重发作者命令。Web 分步通过现 TaskHost 窄适配真正让出，
总预算与原票据跨步累计；不把 spawn_local 或立即自唤醒当作后台 CPU。

P3-R1a 本片实现与既定验收已收口，本片提交以Git历史及最终收据为准。完整模块边界与限制见
[受限引用项目与WAL预留](../../project/docs/reference-wal-reservations.md)。它仍保即时
Entry/Terminal/StateRoot/WalFrame坐标，不等于全面持久投影延后或整个P3完成。

最终r4同源结果：Native pending6、retained5、allowance2通过；Native正式loop4与
因果admission2、Chrome真实IDB同loop4通过。1000=800edit/100Undo/100Redo，无中途QA
flush/Save，最终一次publicflush覆盖；Native观察48个正恢复CP，两端完整800entry
creatorCID/logicalID/digest顺序、Saved/作者/非目标与freshProvider通过。测试耗时包含
完整oracle与并行负载，不是产品P95。

实际Native CUA与隔离Chrome Playwright已完成支持profile的Draft取消、拖动确认、
Undo/Redo、manual checkpoint、UndoSave/RedoSave与B不变；Native另验AutoSavePreserve插入，正常
退出后新PID冷开、Chrome页面reload和真正browser新PID冷开均保持完整状态。Native
中途dragEsc未运行，与Native文字取消及Web真held-drag取消分别记录；Web真实Ctrl+O
picker打开原项目通过，鼠标File/Recent未呈picker不标通过。

原9/131/151预算红灯、原Unknown续接额度失败、prepared跨ACK计费B1与迟到ACK水位B2
均保留；修复以对应实际定向/长链回归验证。Artifact observer曾混淆physical Catalog
和logical Saved，已按当前source角色分开核验，原误判/key/realm错误不记Core失败。
KnownFailed/Projecting取消两动态项按独立退出判定列P3-R3必补，不冒称当前通过。

最终证据位于任务 `p3-revised-r1a/` 的 `qa-final-ack-r4/`、`qa-native-web-final-r4/`、
`gui-acceptance-r4/overall-receipt.json`、各次source-review及formal-static-applied-r1。
102Rust/9config/6tools绑定当前候选；静态七文件patch仅更新源形状检查，registry/wire与
102Rust/三项运行产物不变，复用原运行证据。最终文档/静态与Git提交结果另登记。

P4/P5只并行完成前置合同草稿；P6只读核验工具已独立提交789366cc，不是产品P6完成。
下一步按用户顺序继续P3热路径后续/保存恢复收敛，再UI行级更新；Preview优化继续暂停。

## P3-R1b-1 进程内来源合同

R1a 独立提交为 `59b2766e`，P4/P5 前置合同为 `e9c0fb0b`，P6 只读工具为 `789366cc`。
当前片从已包含这些提交的 `1b1542f7` 开始，8份Rust实现将进程内接受来源与确切投影
坐标分开。`LiveSource` 使用原lane弱身份、Project、类型化epoch和原event ordinal；
`ProjectionSource` 继续核确切StateRoot和有效previous-frame。prepare/maintenance/Save
保双guard，ReadAuthority保原head/state/revision/权限检查，未改wire/预算或Input/GUI。
普通ACK及当前coverage CP保合法来源；同cursor的ResultOnly仍令旧prepared失效。
Save N的实际edit/no-op tail M保持原条目、CID及live/持久双链，不删除原proof检查。

独立源码审查无阻断；唯一QA实际通过原6+新4共10项Native来源回归，Native默认lib、
feature all-targets、wasm feature lib检查，以及Native正式pair和32edit一次publicflush。
真实Chrome以各自fresh profile/origin执行同两条逻辑用例通过；旧复用profile的两次
先行通过仅保留preliminary，不当正式fresh门。Native/Chrome是同组两例跨端复验，
不重复计独立逻辑用例。fmt通过，103Rust/9config/33tools在运行前后全部匹配。

本片实际运行门使用正式Command/Session、真实文件/IDB及fresh-provider重开；未重跑
R1a的1000序列、OS窗口交互或新视觉门，不声称新GUI/进程冷开证据。它是后续延后投影
的来源合同前置，尚未移动派生多索引/StateRoot计算，也不声称时延、容量或完整P3改善。
R2 canonical/Saved anchor、R3故障补门、normal-project和UI行级更新继续按计划。

证据在任务 `p3-r1b/`：`core-source-freeze.json`、`qa-frozen.json`、
`source-review/r1b-independent-review-receipt.json`、`qa/run-r1/qa-result.json`及
`final-hash-axes.json`；格式门134 families/118 headers、30组portable工具回归、最终文档/依赖/差异检查通过；
本片Git结果及精确字节在收口收据分别绑定。
新增模块需要同步封闭静态清单；工具更改只复核精确shape及针对性负例，不修改Rust/wire，
因此不重跑未受影响运行链。两条历史ca75绝对链接修正单独提交`b1a40a69`，只改导航。

并行的P4/P5验证准备完成24个测试自有模型正负例与正式Rust接缝清单，生成物位于任务
`p4-p5-validation-prep/`。这些只是fixture/oracle自测，正式codec/分页/CAS闭包门均未运行，
`deletion_authorized=false`。下一步接正式decode/Command观察，不能当P4/P5产品通过。
PreviewDocumentSync优化继续暂停。

## P3-R1b-2A1 Index 投影形状与直接持有上界

从`130ee6d0`继续，仅在原Index节点维护refs、完整envelope编码字节、project walk访问
上界和整棵强root的类型/真实capacity模型。put/remove/balance/load共用checked构造，
O(1)读取摘要；stored只降低future投影，不消除仍被持有的根。祖先缓存允许保守多计。
原wire、hardcaps、Runtime与WAL准入/接受时机保持原样。

独立源码审查无阻断；唯一QA实际执行新8例Native与真实fresh Chrome/Wasm同组8例，
原pending10例Native，默认Native/feature all-targets/wasm lib检查，Native与真实Chrome
的public pair和32edit一次publicflush，全部通过；fmt通过。104Rust+9config+36tools
共149项运行前后完全匹配，跨端同组用例不重复计为独立逻辑例。

8例用实际ObjectBatch输出/refs和每次编码登记核上界，以真实容量为独立驻留下界；
MemoryStorage的persist/load验证stored确认与共享摘要，浏览器运行另验证Wasm布局。
实际IDB/文件保存重开由public pair/32flush证明，不能用MemoryStorage代替。未重跑
1000序列、OS GUI或新视觉门，不声称codec多遍work/stage、临时峰值或整事件预算已兑现。

证据在任务`p3-r1b2a/`的`source-candidate.json`、`index-bound-proof.md`、
`source-review/index-bound-source-review.json`、`qa/run-r1/qa-result.json`，以及
正式format/docs/dependencies检查和最终收口收据。格式基线仍134families/118headers，
未改checker或registry。下一片A2组合StateRoot/WalFrame与完整作业费用，B才启用原worker
延后投影及Save N/tail M映射。P4/P5仅验证准备，Preview继续暂停。

## P3-R1b-2A2 普通事件投影承诺与原job划拨

从A1提交`2815cdad`继续，新增普通`save=None`事件承诺合成器。四Index与StateRoot/
WalFrame逐轴给refs、logical、codec bytes/native items/lexical items/depth/string边界，
连原quota slice和metadata copy合成projection allowance，再同原Control publication
floor一次原子取额。任一轴不足或溢出不部分扣款，子额度消费/丢弃不复活父预算。
原Control公式只保一份，原10个受保护方法、encode语义、wire/registry/hardcaps保持。

独立审查修正并复核facts反查最坏work、额外登记Vec复制、Blob/Audit formatter scratch、
refs Vec header/Arc slice handle；源码无阻断。单事件retained政策覆盖facts、四root与
输出/当前临时clone和Vec→Arc重叠，排除外部history/cache/quota根的整体生命周期，
不称完整Session/RSS峰值。新type不提供作品/身份或领域有效性证明。

唯一QA实际通过新增7例Native与真实fresh Chrome/Wasm同组7例；原Index8 Native、
原allowance2 Native、默认/feature Native及wasm检查，Native/真实Chrome的public pair
和32edit一次publicflush，fmt均通过。106Rust/9config/36tools在本运行窗前后全匹配。
原pending10按未改来源guard复用上片证据，未重复运行；无1000/OS GUI/新视觉或实际
峰值测量。跨端同组不重复计独立逻辑用例。

证据在任务`p3-r1b2a2/`的`core-source-candidate.json`、`core-proof.md`、
`source-review/a2-source-review-receipt.json`、`qa/run-r1/qa-result.json`及最终静态/
文档/提交收据。codec新增私有helper边和声明已精确同步静态清单，工具与源码分轴绑定；正式134families/
118headers、portable31组、最终文档/依赖/差异检查通过。
本片未接接受队列；B仍须同immutable facts/roots/shape绑定、多事件固定前缀组合、
具体carrier计费、原worker让出、Save N/tail M和失败/Unknown续接，一起启用延后投影。
P4/P5仍仅验证准备，Preview继续暂停。

## P3-R3-A2 租约、外来 HEAD 与原查询预算（有限内核片验收通过，2026-10-27）

从A1提交`354655df`接续。本片收口原plan的租约失效、外来HEAD隔离和原query额度耗尽，
没有改变writer、wire、schema或预算上限，也未实施界面刷新或Preview优化。

真实baseline first-red已保盘：原flush经HEAD委托后错误处于Unknown，受控backend
adapter真正释放原ProjectWriteLease后，same prepared.persist和正式freeze→prepare
均错误透传普通OperationFailed。原状态/plan/job/保护根没有丢失；缺陷是对外错误分类。
正式修复仅flush.rs的共享early guard：在原I/O前位置检查，原Unknown遇guard错误继续
报RecoveryRequired，首次确定未发布错误保持原code/Pending；状态锁不可读保守未知。
不改phase、plan、job、quota或作者状态，不把所有护栏失败都误升级Unknown。

| 验证轴 | 实际结果与边界 |
| --- | --- |
| Native内核4项 | 原lease双入口red→green；首次Pending无plan普通错误对照；正式donor HEAD隔离/同plan恢复；原query预算真实耗尽 |
| 外来HEAD | 从另一正式项目取实际Head，reconcile实际读取并拒绝、零覆盖；恢复原Intent后续同plan/原CID ACK，作者/历史/Saved/水位守恒；owner仍在时的ReadOnly重开不冒称new PID |
| 查询额度 | guard持续真lease健康，前508次成功fund均实际到达HEAD读取；上界510由原IO余额及每轮4MiB预收推导，第509次实际escrow耗尽。仍Unknown/RecoveryRequired，原parent+publication五轴单调；再试无新读取/写入/owner或余额复活，不以earlyfence循环替代 |
| 正式Blueprint/Native | 新3加原A1六共9 exact通过：公有Core的实际lease撤销、foreign HEAD原CID恢复及释放writer后的公有cold/完整小history/cached CID；实际DesktopPort健康故障另计 |
| Native Port健康事件 | 正式Native writer的session.lock owning record被移走，真实worker产生sticky health错误；同CID prepare-only实际返回FaultedSession（8761次观察/2964ms，原30s硬界），除指定lease协议文件外全部作品/control/CAS bytes不变，不靠固定sleep猜状态 |
| 共享Web/静态 | 当前源码wasm locked编译与实际Chrome相关Save/Source3项通过；fmt、依赖、格式baseline与diff通过；未改checker/registry，不无故重跑全workspace/1000/完整格式自测 |

Core恢复路径的RecoveryRequired与Native Port健康失效的FaultedSession是不同层次，
不能强行同码。受控backend adapter始终真实持租约并heartbeat，撤销通过take/drop
实际lease，健康期第二writer确被拒；此门不冒称Native后台worker或OS takeover。
后者的Native sticky路径已由独立正式Port case观察，仍不代表OS锁接管/crash恢复。

任务证据在`p3-r3a2-fence-budget/tests/baseline`、`fix-r1`、`matrix-r2`、`actual-r3`、
`wasm-r3`和`static-final`，source-review另存独立审计。各阶段绑定实际binary/source：
Native矩阵完成后仅追加BP测试，生产/unit/hook不变；不把不同阶段整个workspace哈希
夸作相同，也不机械重跑未改门。所有故障现场、消费错误码与逐次query材料持久保留。

这是有限Core/Port故障片，未改GUI输入/布局，不声称新GUI故障流程、实际kill、新进程
恢复或真实IDB负例通过；Chrome三项是相关正向回归，不是新的IDB lease/foreign/budget
故障。R3-B creation、R3-C结果事实/详情生命周期、R3-D实际后端/Host与kill/full IDB
仍按原计划推进，整个R3/P3尚未完成。UI刷新实施已移出本次，Preview继续暂停。

## P3-R3-A1 完成回执收敛与 owning lane 隔离（有限内核片验收通过，2026-10-27）

从R2b提交`4d0d85e5`接续，范围文档独立提交`4fbacf22`；UI属性面板/界面刷新优化已移出
本次，Preview继续暂停。本片只收口原Save完成回执及publication关键状态，不扩creation、
结果详情过期、正常项目或R3全部故障。

两条真实baseline红灯与项目现场已保留：Preparing/Sealed确定失败的Save在Completed
丢弃后保KnownFailed，但原CID重交被错误当作仍在进行；另一正式Session的完成结果会
污染接收方recovery_required，已知失败结果还可能触碰原归属lane。产品修复只在
reference_save：保留的prepublication KnownFailed须原publisher已死且原Err仍在，
才重交原结果；不重新编码、发布、创建预算或把phase重置为Preparing。foreign结果
先核权威project、确切lane与edit Session，再读cached结果/outcome或改任何状态。
同lane重复回执仍走原cache，真正本Session已发布但source不符仍报RecoveryRequired。

needs_reconcile表示原结果可收敛，不等于lane已空。Native/Web maintenance的WaitSaveLane
不拥有原Save CID，不能自行重发/安装；真实poll在Preparing及KnownFailed丢完成后保持
Pending，原CID结果消费清lane后waker收到通知且同future Ready。该消费者门实际通过。
只读cfg(test) probe观察原phase/job/plan/余额，无phase setter、假plan或生产fault开关。

| 验证轴 | 实际结果与边界 |
| --- | --- |
| Native内核模块5项 | 原2 red→green；foreign成功/确定失败及同项目不同ReadOnly Session隔离；KnownFailed waiter补证；真实publisher Projecting取消与原job续接；Source/Intent/Final ACK三variant |
| Projecting门 | 自然到原checkpoint阈值，真实旧CP CAS read被poll为Pending；Projecting且ReadyJob借出，drop后KnownFailed/原job归slot，再用同prepared完成CP与ACK；未用readonly More或sleep代替 |
| 原plan门 | Source/Intent/Final成功delegate分别2/2/3；Final最后两次实际ACK字节相同，原plan/CID/prefix/作者/历史及原费用保留 |
| 真实Blueprint/Native Fs | 新2加原4共6 exact通过；正式Provider/Adapter、真实lease及公有API；5项目在结果消费后释放writer并cold，公有全A/B作者/Saved/catalog/history/cursor一致、完整小历史UndoRedo通过，成功原CID cached Applied零重发 |
| 共享Web | wasm locked编译通过；真实Chrome选定3项Preparing N/tail M、source-tail拒旧来源、reviewed Save释放Port通过；不把Native Fs新5项或MemoryStorage算作真实IDB故障 |
| 静态 | fmt、workspace依赖、格式baseline、diff均通过；产品/registry/工具规则无新变化，不无故重跑R2b全长1000或整套format负例 |

证据在任务`p3-r3a-publication/a1-qa-receipt.json`及`tests/baseline-evidence`、`fix-r1`、
`publisher-r2`、`actual-bp-cold-r2`、`wasm-subset-r1`、`a1-final`。每项实际binary/source
分别绑定；最终KnownFailed case只增加消费者断言，生产及其余case无变，按明确hash继承
已通过收据，不拼接不同产品源码。旧编译接线错误与原失败raw不覆盖、不当产品通过。

本片是纯内核/接口片，实际运行门为真实Native文件与正式Blueprint公有API/fresh Session，
没有新GUI输入/布局或界面刷新实现，不声称GUI迟到回执、故障UI流程或crash/kill通过。
失败Save CID没有持久发布，未新增失败CID跨cold重交的schema合同。

下一片R3-A2继续实际租约失效、异Head隔离与原Unknown/query额度耗尽；R3-B/C继续
creation正式恢复与结果事实/详情生命周期，R3-D补实际kill/Intent/Final重启、真实malformed
IDB与Host迟到结果。它们均不由A1绿灯代替，整个R3/P3仍未完成。

## P3-R2b 实际对象覆盖与闭包计费（有限阶段验收通过，2026-10-27）

从R2a提交`b97bbb3f`接续，完成受限Blueprint profile的实际new_objects、角色闭包与
保存proof校验。writer的D是原受控batch完整typed refs，可包含已有、pending重放或真实
中间对象；不等于后态传递闭包差集或CAS首次物理写入集合。loader分别冻结确切source/
epoch/ordinal下的前态库存C、实际required A与声明D，验证A−C被D覆盖，再推进C∪A∪D。
本帧observed只省重复typed解码，不能倒灌C。额外D逐项核自身真实字节/具体DTO/完整身份，
只授浅层字节库存，weak source/header/siblings不递归取得后代信用。

同帧重复typed key拒绝，跨帧重复去重；同role/digest的project/version/length冲突在
容器修改前拒绝，跨role同digest分别计逻辑费用。普通uncovered WAL与Save tail完整计
D+frame的原64MiB union，cache或CP已有对象不免声明费用；CP/Plan/HEAD走原control。
立即被CP覆盖的Save自段另算完整typed union/身份/逻辑账，沿原Save job、role及frame
上限，不机械加ordinary 64MiB/513门或另建预算池。latest Save proof在uncovered为空时
也执行，以旧parent publication的真实N→tail→M作为C审计Save，after只作A/observed。

接受前incoming完整hash使用绑定确切Arc/Project的Weak证明，重复核对只复用该字节证明；
每次仍按当前pending核完整身份和双向role/length兼容。make_mut或另一Arc不能借用证明。
实际原预算耗尽直接返回BudgetExceeded，只有原容量不足可进入维护；不插额外CP或重做
原语义候选。通用任意batch检查仍核完整hash，未把这项证明变成全局CAS或语义信用。

冷开把source/context守卫前置：同列完整IndexRoot及count相同才共享已完整验证的Arc，
其余在原load pass登记必要refs，删除第二次全树walk。排序增量批量合并库存，只创建
实际变化的祖先；声明去重使用借用Vec排序，实际删除BTreeSet分配。新增节点/Vec及比较
继续按原五轴收费，没有退款、提cap、新Cold或跳过原领域/历史/结果验证。临时诊断探针
已移除。R1c prior/CID/Entry与R2a canonical Full、精确Saved锚点范围保持。

| 最终候选验证轴 | 实际结果 |
| --- | --- |
| Native专项 | 27 exact：25新增加原2 first-red；含完整身份/alias、缺D、错DTO、cache逻辑费、普通Delta/IndexRoot及covered Save Effect选择性漏报、原预算真实耗尽、批量union独立oracle |
| Native原受影响 | 40 exact；原约37.7MiB候选的精确投影回退与接受保持 |
| Native保存/public | 6 Save加3短public，共9 exact |
| Native规范/容量/长链 | A/B、容量/escrow6、两自然CP与专门public1000，共10 exact；合计86条Native exact通过 |
| Chrome | 新共享逻辑21加原16；真实IDB canonical A/C2与public4含1000，共43条exact通过；跨端同case不另计独立逻辑用例 |
| 长链/原故障盘 | Native/Chrome原完整two-CP exact从创建、1000混合、原选定Saved/Undo/Preserve/Redo到最终cold通过；最终CLI只读恢复原失败cursor1007/PR3项目，30,890文件前后无漂移 |
| 实际GUI | Terra/medium单独操作最终签名Native/Web；从上轮作品恢复，Draft取消/确认、UndoRedo、保存、双静止快照、正常退出和新PID/新连接cold完整作者/Saved/历史对比通过 |
| 构建/静态 | locked Native/Web/CLI、wasm编译和Native strict签名通过；134families/118headers、原完整格式selftest及portable31、docs/deps/fmt/diff均通过 |

最终任务证据在`p3-r2b-closure/tests/final-r4-receipts/`、`tests/static-tooling-r2/`、
`gui-final-r4/receipt.json`及各source-review收据；运行与静态收据分别保留。格式登记仅
接续已审模块/声明/put与raw token和引用名称，checker除四个字面登记外AST/规则不变。
原三项read_raw guard变异改为唯一函数span注入，避免新库存helper使全文件首匹配落错；
原merge负例锚点接续checked merge实际impl，31项原约束与反例不删、不skip。
七条tooling/docs/变异测试路径更新另列expected delta，生产/config/assets/runtime fixture
及实际binary保持；最终交付文档另核doc-only变化，不冒称原整树零差异。

原始失败不覆盖：两基线冷开错误返回Session、首轮重复hash导致Hot拒绝、Native长C的
cold decoded resident红灯及所有原项目/二进制/raw均保留。最终真实allocation优化后，
同盘快速诊断与完整新项目长门分别通过，没有把旧R2a只读成功或人工短序列当新门。

GUI限制保持分轴：最终两端Save均观察到Preserve，未宣称本轮新增Save history；正式
Native/Chrome Save与长C另验手动checkpoint及UndoSave/Preserve/Redo。Native AX toolbar
Undo未验证，实际快捷键UndoRedo通过；一次CUA超时后先读到已接受结果，未重发。
Web live SaveIdle/recoverySynced/unpublished接口未暴露，完整IDB/作者RawBody/cold证明
不代称这三个API。真实malformed IDB负例仍NOT_RUN，MemoryStorage wasm不冒称IDB。

本片不代表整个P3完成。R3继续KnownFailed/真实Projecting取消、kill/Intent/Final ACK、
creation正式恢复与结果详情过期/CID生命周期；普通项目/R4、nonFull、UI行级与P4/P5/P6
不在本片。后续模型按用户最新分工：测试/构建/无窗口GPT-6.1 Sol/low，computer use
GPT-6.1 Terra/medium；常规开发Sol/high，复杂Core至多Astra/high。Preview继续暂停。

## P3-R2a 规范内容与精确 Saved 锚点（有限阶段验收通过，2026-10-27）

R1c已独立提交`ba3b4bae`，Native/Web实际GUI与新进程冷开均通过，进入批准的R2保存/
恢复阶段。R2a先闭合受限Blueprint producer的正式创建与冻结N保存：新版本实际content/
RawBody使用领域canonical输出，精确Saved地址取自已授权Catalog中该AssetRevision唯一
content，再独立证明Image的owner/id/author revision/codec与canonical语义，不从当前
ImageIndex倒推历史版本字节。外部原件与二进制资源不改写，canonical不重分配持久ID。

本片保持正式producer与reader的canonical Full Saved不变量，anchor仍在现已计费Image
强闭包；不提前开放非Full Saved/任意重表示，也不冒称R2b实际new_objects闭包/计费已完成。
创建沿原单体与64MiB aggregate输入门，并单独核输出aggregate；Save/初始化沿原parent
预算，以临时escrow先锁可兑现上界、按实际容量消费，只归还同parent未用余额，不退款
已花费用或新建Cold。R1c prior/default Save proof、原CID/Entry/expected/N-tail/Unknown不变。

独立Terra/high QA完成六份Blueprint fixed source/golden的真实解码/领域/literal首验；
Native/Chrome均通过escrow4、A实际入库Catalog→raw CAS→public exact三路与最终capacity2
边界。Native B用真实Fs Preparing冻结N后接收tail M并核完整Entry/CID顺序；Web B用
真实Port/IDB及仅测试项目/CID停靠门补平台能力，严格scalar领域不冒称Blueprint浏览器
并发。两端C的两个不同且覆盖序号递增自然CP、1000混合、manual/auto pin/UndoSave/
Preserve/RedoSave及完整身份/冷恢复均通过。原成功日志未打印每个CP数值，证明来自实际
exact执行与源码直接断言，不捏造digest观测收据。最后容量postcondition只限定成功返回，
两端正向codec路径的增长证明不变，未为打印值重跑长C。

最终候选Native40、Chrome16、原Save并发4/准入2、两端public前3、三检查/两端测试目标
编译名单通过；DB生产未改，不重复R1c已过db48。格式134families/118headers及独立portable31
通过，validator函数/原10protected/schema/registry/token mirror不变。Vec成功容量合同
`capacity<=2*max_body+128`由锁定serde1.0.151/Rust1.99增长规则及边界/拒绝测试闭合；
这不是任意native Adapter内部或失败路径allocator沙箱，也不把保守费用当实际RSS。

Native实际GUI旧PID603恢复期两条有效节点移动的输入来源不明，日志证明在旧PID被接受
并消费；旧3条after-timeout快照不是退出前基线，对首次cold的错误比较保NOTPASS。未删
有效历史凑过；9231静止两次完整快照后Quit0→9970新PID冷开完整5条/root/pin/body一致，
再Quit0。最终包10236实际Draft取消/唯一确认X240/唯一手动Save，Catalog/raw与独立literal
一致、B不变；Quit0→10737新PID完整7条/root/pin/body一致、实际Inspector240/69.75391，
再Quit0。原CUA timeout、frame submission日志及sample主线程event等待均保留，不据此
判GPU死锁；一次标准激活恢复后正常退出，无强杀、无render/Preview修改。

最终Web独立headed进程10982→11377真实Draft/Escape、确认、手动Save、UndoSave/RedoSave
与原logical pin/entry、B不变及完整4条/root/AB正文冷开一致，实际Inspector180/130，均
正常close。先前两次只有Preserve的保存不计手动checkpoint。GUI所用CLI未暴露public
exact API，GUI仅声明Catalog/raw/literal/实际视图；三路公共API证据由正式A/B/C单列。

旧`reference_saved_raw`的raw-512/同Image不同raw/硬CP256与512 oracle已被ADR-0036替代，
原718行及SHA和历史证据保留；本轮旧oracle NOTRUN，不伪造新红灯。活动target显式改为
canonical内容/外部源不变/一次edit/Undo/flush/fresh Provider/immutable pin与完整redo身份
短回归，actual exact1通过；不ignore/should_panic/伪CP，两自然CP与1000由C覆盖。

三包同源构建及严格签名通过。该末端test-only同步后重新构包，Native签名前及签名区外
代码同GUI包、尾签名随provenance改变；CLI完全同，Web15/16文件同，唯一HTML差异是
5条modulepreload换序，完整link多重集及其余字节相同，不冒称全signed/入口字节同。
实际GUI证据按已核代码/资源等价绑定。源码、原始结果、包比对与审查在任务目录
`p3-r2-saved/`；最终文档/静态/精确范围核对后独立提交。Preview继续暂停；普通import、
normal-project、nonFull Saved、UI行级与旧格式兼容不扩入本片，R2b闭包计费仍待后续。

## P3-R1c History 接受前续接（有限阶段验收通过，2026-10-27）

从`763e129e`继续，保留已合入的其它UI/EUI工作，单独收口B留下的普通作者History热路径。
领域语义只准备一次，原CID、Entry、ID候选与来源跨等待保留；HistoryProjection/HistoryLedger
移入接受前owned任务，每步一节点/fact/edge，每32步真实Pending/Host让出。精确闭包字节
及必要trim完成后才一次编码terminal/result，接受后的四Index/StateRoot/WalFrame仍走B原作业。
没有改变wire、1000条/64MiB历史、pending/WAL上限或Preview。

原pending通过不可变队列O(1)捕获，逐步验证节点注册、完整typed ref、实际payload长度与
hash。提案local memo不进入durable缓存；原pending snapshot保活子树、source ledger保留
已有完整闭包，ACK必须在全部真实persist后才获得durable确认。接受时仍按current pending
重核费用。History超限只trim原execute允许移除的最老undo；原Entry/IDs/语义与已花预算不变。
一个原准备parent一次划出原Hot份额，其余用于历史计算，More/trim不建立fresh Cold。

第一轮feature lib存在一处闭包Result类型推断错误，已补显式类型；第二轮feature lib、
libtests编译和实际名单通过。短门首轮24项通过后，新增Port冲突测试误期待外层Err，实际
返回原CID的Ok(Conflict)+RevisionConflict，旧候选确已被拒；原红灯与修正分开留存，
不修改生产Port错误合同。portable31工具组已通过。独立源码审查未发现本片明确阻塞缺陷。

R5 Native短门34项已通过：R2原样通过24项与R5补充/剩余10项分别绑定各自实际binary，
生产源码及原样用例哈希等价，不谎称34项均由同一binary执行。新增独立测试覆盖原候选More纯度、edit/no-op拒旧source、未flush节点复用计数、完整Entry
顺序与冷开、ledger显式对象长度并集/重绑定/失败锁存及真实Native/Web Port让出。另补
真实64MiB准入加64KiB可逆余量的闭包裁剪、terminal/root最终history直接oracle与History More中
普通ACK，避免用count-limit代替byte-limit，两项均已通过。最初两个36MiB delta被DB估算
先行裁剪、未触精确finisher的原件保留；后改用独立严格边界域，不改原fixture或生产cap。
Exact票据不额外持facts，原测试unwrap误用也保留；最终按真实WalFrame核terminal/Entry/CID。
Native默认/feature与wasm三检查、wasm测试编译/名单、真实Chrome11短门及Native Save
并发4/准入2均通过。三包Native/Web/CLI新构建、产物字节及Native严格签名核验通过；
Native/Web公共循环前3项各通过，但两端1000混合均在完成操作后fresh Provider冷开失败，
返回`BudgetExceeded: staging`；R5未通过、不提交，不据墙钟声明P95或性能收益。原失败盘、
全文件hash、源码、二进制/wasm身份与双端raw完整保留。Native失败盘HEAD covered966/
last1000，需处理34条尾帧；B通过盘covered990/last1000只有10条，不能靠额外CP修验收。

只读同盘诊断实际在cursor979的ledger阶段耗尽stage，输入项目全文件hash前后不变。
`state()`原来每帧从空HistoryLedger完整重建，最多35次；新节点大小128B相较旧112B
放大收费，但按旧大小也超过总预算，不能只删摘要掩盖根因。窄修先在普通帧精确source
相接后复用前一已完整验证Ledger；仍完整检查本帧所有事实/语义、baseline/limit与frame，
初始CP、Save/proof保持默认独立路径，原Cold额度不变。R7同盘先消除stage瓶颈，仍在988
的results段耗尽decoded resident；R8严格继承旧结果后推进到999，余下是Execute Images
逐项AVL查找的访问超限。R9改为完整有序归并后，同一原失败盘只读冷开到1000通过，
全文件hash前后不变；这只是诊断，不替代原public1000。原R5与R6/R7/R8失败全部保留。

正式R10已移除并归档临时日志/ignored探针，public测试恢复原HEAD完整oracle。新freeze
绑定3232份Rust/config与59工具，独立源审/格式门通过；同一Native binary的40项、实际
Chrome16项、Native Save并发4/准入2、三检查及fmt均通过。包含真实逆序CID的冷开收据
字典序回归，历史仍按接受顺序；索引完整引用/删除替换/count伪装等负例不放松。正式
Native/Chrome各public4均通过，含全新1000混合、全部作者/Saved/history ID/creator CID/
digest/dirty/cursor与fresh Provider冷恢复完整oracle，不以R9 probe替代。

受影响db包追加验证发现43通过/5旧断言失败；5例逐进程exact隔离仍失败，源码与HEAD
完全相同，已排除并行污染。旧断言仍期待完整Manifest/name/time/70KiB扩展持久化与v2
能力信封，实际已提交单一格式只保存三字段canonical Bootstrap、64KiB限额和身份视图。
本轮仅同步cfg(test)模块，保并加强拓扑、atomic publish、reader/no-write与严格格式负例，
生产前缀逐字节不变，没有增加旧兼容路径。R11 db全48通过；其余3231份源/配置与59
工具同R10，原功能证据按生产源码等价复用，不无故重跑。

R11三包已重新构建并验签：CLI完全同，Native未签名代码/UUID及签名区之前字节同R10，
签名区因构建来源资源记录不同而变化；Web15/16文件完全同，Wasm/JS/片段均同，唯一
HTML差异是两条modulepreload换序，完整href/integrity多重集与其余字节一致，不冒称全字节同。
R10完整Web实际GUI及新browser PID冷开通过；R11又以实际新入口reload/picker重开原项目，
完整HEAD/state/history/AB正文/Saved pin相同，实际Inspector160/120，served16文件逐SHA一致，
浏览器与server正常清理。Draft/确认/UndoRedo与真正toolbar Save/UndoSave/RedoSave各有
独立证据；Meta+S先前只观察到Preserve/已保存路径，不冒称该次为可撤销手动Save。

原锁屏阻塞经用户明确手动解锁后解除。Native同R11包实际文字Draft/取消、确认一次、
UndoRedo、第二次编辑后toolbar真实Save、UndoSave→额外Preserve→原RedoSave通过；
Preserve允许新物理revision/time，保作者image/body与原redo条目，RedoSave恢复原manual
完整pin。B完整作者/SelectedSaved正文与pin均不变。92506正常Quit exit0后93433新PID
同原项目冷开，完整HEAD/state/history条目/logicalID/creatorCID、AB查询与Saved正文/pin
一致，查询只排除host_startup身份；实际Inspector120/0，93433再正常Quit exit0。
Root独立查看冷开截图，源/工具/签名与CLI身份不漂移，无owned进程残留。

首次短Popen未持续监督导致空窗口、首次AX Undo未命中且出现未确认字母、一次旧AX元素
过期及Preserve整对象比较误用均保留原件；空窗口正常关闭，字母Esc取消无新增事务，
恢复后的实际UndoRedo/B导航各有证据，不冒称原路线通过。Native原子mid-drag Esc因
工具无中间取消API仍NOTRUN，文字取消与Web held-drag取消分别通过；GUI不冒称Save N/
tail M并发，该门由实际Native/Web Port与Save回归单列证明。总体收据绑定
`gui-acceptance-r11/overall-receipt.json`，最终文档/静态/精确范围核对后独立提交。
逐版源码、原始失败与验收收据位于任务目录`p3-r1c-history/`；本片已完成测试/QA使用
Sol/low，后续测试、QA与computer use改用用户最新指定的GPT-6.1 Terra/high。

后续顺序保持：规范作者编码实际入库及AssetRevision.content精确Saved锚点，同片闭合
writer/reader/冷恢复/proof；再收口冷恢复共享验证与实际闭包计费，以及原plan的故障/结果
生命周期。已有publication lane/writer guard复用；不另建Saved账本或writer，不接旧格式兼容。
UI属性行级在P3热路径、保存和恢复后完成；Preview优化继续暂停。

## P3-R1b-B 实际延后投影（有限阶段收口，2026-10-27）

从`56eb210c`继续，完成普通事件的不可变facts/四Index/StateRoot/WalFrame原worker接线，
Save N/tail M与Native/Web Host共享owned step，readonly准备不发布HEAD，未投影当前状态
不返回假坐标。原wire/schema、creatorCID/EntryArc/Diff与hardcaps保持；不是R2 canonical/
Saved anchor、R3全故障、normal-project、UI行级或P4/P5完成。详见
[实施合同](../../project/docs/reference-wal-reservations.md#r1b-b事实接受与派生投影)。

截至R5：Native新7+原来源10+实际Port4共21例通过，24个变更Rust前后hash一致；类型及
测试目标编译通过。随后Native默认/feature与wasm检查、真实Chrome/IDB Port4、Native Save并发4/准入2均
实际通过，冻结清单156条分组记录、155个唯一路径hash一致（registry在config/tools重复计入）。
原公共4例随后在Native/真实Chrome各4/4通过，
1000混合两端完整oracle/冷恢复均完成，Native观察22个自然CP。两长例并行耗时525.33s/
720.80s只作功能用例墙钟，不作输入延迟/P95。同候选新Native/Web/CLI构包和签名/字节检查通过；实际Native/Web GUI与新进程冷开
随后完成，均按真实输入/数据/视觉分轴记录，不以无窗口测试替代。代码/工具/测试代理按本对话最新模型策略分别推进。

保留原红灯：r3新前6通过，但3072个合法Namespaced ResultOnly/48前缀自然stale输入
未触发fallback，496.62s后NOT_REACHED，max refs182/retained1,551,901。原源码/日志归档，
不算生产数据反例或fallback通过。R4改用独立受验证codeword Delta域，tiny请求/diff，
实际Delta约36MiB，原cap不改；empty pending下A2保守peak超64而Exact单份fit，正式自动
Project/continue/apply/flush/cold读在R4/R5实际通过，不冒称自然stale路径已触达。

R4旧来源#8空CP报object pass work；独立定位是empty publication clone仍收空模型metadata，
codec额为0。R5仅当rows与五类集合全空时返回Default，非空路径与CP control escrow原样；
原red先复验通过后补齐Native21。没有提高阈值、Cold或访问信额掩盖失败。

证据在任务`p3-r1b-b/`的各TYPE checkpoints、`qa/native-smoke-r1/`、
`qa/native-smoke-r4/`、`qa/native-smoke-r5/`及分角色审查/源码收据。格式门纯数据同步由
Sol/high完成、独立Sol/low验证134families/118headers与portable31，原10protected methods/
validator算法/schema/registry不变；仍与后续真实运行分轴绑定。预览优化继续暂停。

Native真实文本Draft更新/取消保持历史0/0，确认、恢复后工具栏Undo/Redo、手动Save
独立checkpoint、UndoSave/自然Preserve/RedoSave、原B完整字节/pin不变通过。原68053
normalQuit exit0，69454新进程同项目冷开，HEAD/fullhistory IDs+creatorCID/Saved pin/
AB全文及完整author快照一致，实际Inspector120/0，再normalQuit exit0。

Web在独立headed profile/origin50563以原ticket1正式创建项目，held-move Draft截图与
readonly IDB证明未改HEAD/history，pointer-up前Escape取消；确认/Undo/Redo/manualSave/
UndoSave/RedoSave与原B不变通过。页面reload和实际Ctrl+O重开原project通过；69553
正常关闭不存在后70007新browser进程同profile冷开，再经真实picker确认原project，
完整HEAD/state/history/AB正文及Saved原pin不变，实际Inspector120/80，最终正常关闭。
本GUI顺序操作不冒称Save N/tail M并发，该项由实际Native/Web Port4单独证明。

原Native两次CUA超时路由仍NOTPASS；只读端口一直响应，sample主线程Metal drawable
等待，源码8关键文件同HEAD，未据此判Session死锁或B回归。解焦点后单次工具栏Undo
有独立成功证据，B导航后fresh只读观察到实际生效。未改render/Preview/帧率/重建候选。
Native atomic-drag中途Esc仍NOTRUN，与文本取消和Web held-drag取消分开。CUA quit后
只读查询曾自动启动owned空窗口69431，已区分并正常清理，不拿空窗口误判cold失败。
两次Native启动配方路径问题（SUN_LEN和symlink私有目录校验）保原件，最终用真实700
短目录/Volumes/App/codex/r1bb5e，原任务e目录软链保历史引用；全部仍在授权任务生成根。

最终构包证据`gui-candidate-r5/candidate-ready.json`、GUI总收据
`gui-acceptance-r5/overall-receipt.json`绑定完整冻结清单/NativeCLIWeb字节，最终owned app/
browser/server均清理。Final文档/静态/Git提交收据另绑定；本片退出不等于P3全部完成。

旧HotHistoryStage在ReferenceReview形成前Budget耗尽的None维护分支仍可能重新domain
准备，明确留R1后续收口；已形成原facts/候选后的worker/Exact/维护不重做语义/IDs已验证。

2026-10-26 最新范围：用户明确后续无需兼容原项目格式，项目文件可完全重定制。
按 [ADR-0035](../adr/0035-single-project-format-baseline.md)采用新单一基线；旧项目读取、
旧 recovery 转换、v2→v2 capability 升级及兼容迁移不再是后续交付门。当前已提交源码与
以下历史验收事实保留，尚未接线的 prototype wire 可直接替换，不为保兼容另建平行系统。
唯一 ProjectSession／Command、Native／Web 一致性、完整 Diff、预算、Unknown／迟到结果、
保存／新格式重开和故障验收仍有效；预览优化保持暂停，原作品不自动改写。

状态：2026-10-25，用户确认继续已批准的大文档 P2／P3 主线。P3.0a 已独立提交
`8a2b204bb38e6b2cab9bbeb11953e13b5054257d`。P2.1a 的源码审查、相关测试、实际
Native/Web 作者／历史／保存／冷开与独立数据复核已通过，已独立提交 `f484d403`。
P3.1a 已融合到该基线，源码、相关测试、精确 Native/Web/CLI 构包及双端真实应用验收
均通过，联合独立终审为 DATA_READY，已独立提交 `845d2c60`。P2.1b 的声明／组集合与
正式名称准入已完成本项验证并提交 `42c54d31`；GUI 可见拒绝反馈保留为 P2.5 未验行，
没有由 CLI 结果替代。P3.0b-1a 的四类 payload codec 与冷路径结构校验已独立提交
`3f5e3f71`。P3.1b resident 内存 replay／保存选择已通过独立源审及同组 Native／Chrome
八项验证并提交 `b26bed07`；P3.2a 纯字节前缀 reader 已通过源审及同组 Native／Chrome
十四项验证并提交 `5a194474`；恢复记录对象 IO 已通过真实 Native 文件／Chrome IDB
同组十项验证并提交 `ba90877c`；P3.1c 真实 ProjectSession 的 entry producer-origin
接缝已通过独立源审及 Native／Chrome 验证，仍未接入生产 WAL。
整个 P2／P3 尚未完成。

实施起点为 `7568364d1674bbd7c1d516f582857c127b1d5685`，当前分支
`codex/large-document-p1`。P1 已完成独立验收；后续层级临时分配优化分别提交于
`89f962df` 和 `7568364d`，不是 P2／P3 的替代交付。

依据：[实施计划（修订已批准）](large-document-authoring-implementation-plan.md)、
[P0 冻结合同](../architecture/large-document-p0-contracts.md)、
[ADR-0034](../adr/0034-large-document-roots-and-chunk-storage.md)和
[P1 实施记录](large-document-p1-progress.md)。

## 范围与所有权

- P2：在现有 owning root／effect／lease 合同后演进稳定 ID 持久集合、顺序、删除状态与
  索引，接入结构 delta、可见图切片及有界调度；GUI／CLI／Agent 继续共用 Project Command。
- P3：共享不可变历史条目与栈根，以 BodyRef／checkpoint／WAL 引用消除跨 epoch seed
  重复；沿用唯一 ProjectSession、保存 tail、UndoSave 与 Unknown 契约，项目持久布局
  按新的单一格式实现，不再接旧项目兼容迁移。
- Project／db 的共享 Core 保持单一写入 owner；领域与前端只消费冻结接口，不并行改写
  Core。独立 QA 继续拥有构建、测试与实际 Native／Web 验收。
- 按用户最新指定，子智能体默认 GPT-6.1 Sol／high，后续测试/构建/无窗口QA使用
  GPT-6.1 Sol／low，computer use界面操作验收用GPT-6.1 Terra／medium，不因模型调整重跑已通过门；
  复杂 Core 架构／状态机任务才使用 Astra／high，且不超过此上限。
- 前一轮暂停的 UI PreviewDocumentSync 优化不纳入本次。P2 的 Blueprint 可见图切片
  按其独立设计推进，不借此修改 UI 预览同步算法。
- 正式容量保持现有限制，5k／10k 及新大正文能力待 P4。原课件与历史不迁移、不删除；
  实际演练使用 `/Volumes/App/codex/cell-large-document-p2-p3-20261025` 内隔离副本。

2026-10-26设计要求（实施已依2026-10-27用户调整移出本次，留待统一刷新规划）：UI属性编辑按[属性投影精确失效契约](../architecture/editor-projection-invalidation.md)
只查询／更新实际变化与依赖行；已显示最终接受值的输入只 ACK，不 set 值或重建整面板。
完整 Diff、Project 权威、迟到结果与 Draft 契约不变，预览优化仍暂停。当前只读源码审计已完成，
行级机制尚未实现／验收，不把既有整面板缓存或 Widget 复用冒称完成。

## 分项推进与门禁

| 工作包 | 当前状态 | 本项退出要求 |
| --- | --- | --- |
| P2.1 持久集合与分页内存结构 | P2.1a 已提交 f484d403；P2.1b 集合／正式名称准入本次交付；边／locals 后续，GUI 拒绝反馈转 P2.5 待验 | 真实 owning root 接入、稳定身份／顺序／删除语义、结构共享计数、canonical 等价及调用方回归 |
| P2.2 结构 delta | 尚未实现 | 节点／边增删与批量闭包、完整 Diff／Undo、原子失败与来源校验 |
| P2.3 可见图切片与索引 | 尚未实现 | 可见集合、mesh／hit 同版本、局部失效及真实交互 |
| P2.4 有界调度与显式物化 | 尚未实现 | 取消／迟到结果、预算／缓存上限、Native／Web 共用语义 |
| P2.5 联合验收 | 尚未执行 | GUI／CLI 等价、Draft／取消、结构历史、切图、保存与重开、双端运行 |
| P3.0 历史根与 codec 合同 | P3.0a／P3.0b-1a 已提交；按最新范围统一新格式，原型 wire 可替换 | 不可变身份、严格新 codec、预算、未知格式拒绝及坏样本；不要求旧 reader 兼容门 |
| P3.1 共享条目与栈根 | P3.1a 已提交 845d2c60；P3.1b 已提交 b26bed07；生产 entry-origin 接缝本片交付，持久 entry/effect 根后续 | Undo／Redo／checkpoint 语义等价，根克隆不枚举全部历史 |
| P3.2 引用 WAL 与连续恢复 | P3.2a 已提交 5a194474；recovery 投影对象 IO 已提交 ba90877c；生产引用写入／可信恢复仍未接线 | 有界 frame、checkpoint 耐久、连续 prefix、背压与损坏处理 |
| P3.3 保存交错与新格式重开 | 尚未实现；旧兼容迁移要求取消 | Preserve／manual save／tail、新格式原子发布与重开、失败恢复 |
| P3.4 联合验收 | 尚未执行 | 1000 混合操作、每次／每 10 次保存、flush 故障、kill／重开及双端运行 |

实现、协议审查、测试、编译、实际运行、视觉和生成物分别登记。每个可独立验证的实现边界
在所需门通过、文档同步后单独提交；容器微基准或 codec 测试不代替正式应用接入。

## 首个实现边界

P2.1a 将现有 UI 私有 AVL 抽为 `blueprint_definition::author_collections` 的纯 std／Arc
作者集合，沿已有依赖供 UI／Blueprint 使用。UI 成员由稳定 ID 表决定，退休成员不能回落
到旧 base；Blueprint 节点表保留业务顺序与精确身份。旧根保持不可变，普通 root clone
只共享根，单成员更新记录实际路径复制。内部 ordinal／tombstone 不进入原作者 JSON。
新插入不能复用 retired ID；restore 必须明确恢复原身份与顺序，不原地清理历史租约。
当前结构 Command 不因容器就绪而提前接受新 delta；其持久准入属于 P2.2。
当前 UI 全节点迭代仍逐 ID 查询，不宣称所有读取已变为可见规模成本；声明与 group
的整表复制仍待 P2.1b，空间／邻接与可见投影仍待 P2.3。

P3.0a 固定纯对象 codec，不接当前 writer／recovery，也不把未来 capability 加进产品支持
列表。不可变 EntryId 与原 Command／ChangeSetId 分开，栈节点链接与 entry 内容分开，
发布上下文不能通过覆写同一个 EntryId rebase。LegacyBlob 仅表示精确完整基线的引用，
新 checkpoint／frame 不复制全文或历史 seed。codec 的局部结构校验不证明引用闭包存在、
领域语义、权限或耐久；这些门随 resolver、历史、WAL 和迁移接线逐项完成。

历史实现中的迁移仅支持 v1 到 P1 的 UI capability，并拒绝已升级项目再次迁移。
原计划要求 P3 增加 v2 到 v2 能力升级和旧 P1 reader 拒绝；该要求现已由 ADR-0035
取消，保留此处仅用于追溯此前交付。

## 首批验证记录

P3.0a 的[对象 codec 合同](../../project/docs/history-objects-codec.md)经独立 Astra／high
源码审查，无剩余源码阻断。九组共享用例实际在 Native public integration、真实 headless
Chrome Wasm integration 和原 Native lib 三个入口执行通过；这是同一组九例的跨入口验证，
不是 27 个独立用例。原全 lib Wasm 测试编译被既有 native-only `pollster` 调用阻断，
改用现有依赖支持的独立 public integration target，没有修改旧 suite 或新增依赖。

P2.1a 的 Native 完整库结果为 definition 73 passed、Blueprint 109 passed、
UI 104 passed／2 ignored；新增六例在 Chrome 实际执行为 4／1／1，全部通过。
其后新增的 embedded group-only 编码回归在 Native／Chrome 各 1 passed；两次真实
nodes_move 令节点精确返回基线，但 group 由 f32 累加留下差异，必须拒绝错误的原字节
快径，完整 canonical 与独立 flat reducer oracle 相同，旧租约与两条 Undo 也保持精确。
P1 hot／session／runtime-equivalence 三个 integration 入口各 1 passed，另保留 1 ignored。
领域 all-targets、默认 features Native App all-targets、Wasm App lib／bins 均通过；
App 自动保存后继续编辑 Controller 回归实际命中一例并通过。workspace fmt 通过。
这些检查没有被记作真实 Native/Web Editor 交互，App 候选与运行证据另行登记。

原编译错误与测试失败日志保留。P3 首轮为测试 seed 类型错误，损失为零地转换到 u128；
P2 的接缝编译窄修保留原断言。新 Blueprint 顺序测试曾错误地假设空图含默认节点，
独立核对真实 fixture 后改为显式空图断言、完整成员数量与全部 ID 顺序比较，production
未因此放宽。测试修复与每次源码 SHA 分别记录，不将失败尝试覆盖为通过。

新格式登记保留全部旧条目，新增的八个 codec-only family 使用实际嵌套 header，
没有虚构 `schema_id` 或开放 production capability。静态检查器审查曾发现 Serde
snake_case 属性可被注释伪造的漏报，已改为实际 attribute token 匹配并新增拒绝反例。
独立 Astra／high 复现原坏例已被拒绝，r3 完整静态检查通过：108 个 family／108 个
header type，保留全部原 self-test，新增 31 个 nested-source 坏例、5 个登记形状坏例，
registry 负例总计 26 个。文档、依赖政策、workspace fmt 与 diff 检查通过。

P3.0a 的 `8a2b204b` 包含四个 codec／测试文件、机器登记与严格检查器，以及相关说明。
没有修改当前生产 OperationHistory、会话接受、保存、恢复、迁移或 capability 支持列表。
该提交没有混入当时的 P2 工作树增量；P2 Native/Web 候选以它为基线并单独冻结来源。

当前本机证据入口为 `/Volumes/App/codex/cell-large-document-p2-p3-20261025`：
`p3-core/qa-result-r2.json`、`p2-qa-tests-pre-runtime-r5.json`、
`p3-source-review-r2.json`、`p2-source-review-r5.json` 和 `p3-registry/`。

## P2.1a 实际运行与独立收口

精确候选基于已提交的 P3.0a `8a2b204b` 加 r6 的十一份冻结文件；不是复用旧 P1 binary。
Native/Web/CLI 均保留默认 features，使用同一锁定源码和显式 release profile。签名后的
Native 主程序 SHA 为 `f0bb905992f6a04e201883b1fdde64dab273f06ca40bfae835d12c1fdfe36735`，
UUID `439631DC-DB6F-3C07-8F43-878E0663EF72`，深度严格签名校验通过。
Web 实际 Wasm 为 `cell_editor-2b5296d804d454ad_bg.wasm`，SHA 为
`eb34f408f8662506314f59e78862e3fd45d695af885e950276ca4a7f4e6f1d0d`。

| 实际门 | Native | Web |
| --- | --- | --- |
| 作者输入与取消 | 真实 Draft／Escape，作者 cursor 保持 0 | 正式导入与打开，Draft／Cancel 无 accept、Saved 不变 |
| 三次作者确认 | P2-ONE → 指定节点 X120→240 → P2-TWO，cursor 1／2／3 | 相同三项实际确认，cursor 1／2／3 |
| 历史 | Undo2／Redo2，cursor 4…7，每步同源码 CLI 后像核对 | Undo2／Redo2，cursor 4…7，每步实际 accept／receipt 与后像核对 |
| 保存与重开 | 完整保存／恢复 ACK 后正常退出，新进程打开项目及 Main | 完整 Save，页面 reload 后经打开项目选择器重新打开 Main |
| 冷态可见值 | 真实 Inspector 为 P2-TWO，两进程正常 exit 0 | 真实 Inspector 为 P2-TWO，冷开 Preview→Design 后再次 Draft／Cancel，Saved 不变 |

Native 最终、Native 冷开、Web 最终和 Web 冷开四份完整 Saved 正文均为 2,173,821 字节，
SHA-256 均为 `096764881546d6d7ea218bf72291fb893c91f2333ea76ea4a9ca693007f8a79c`，
逐字节相同。独立完整解析树递归比较保持类型、数组次序与 f64 bits，仅课题文本和指定
节点 X 两处变化。逐步分页 snapshot 只作相应后像证据，不代替完整正文比较。
这不是独立 Rust canonical producer 的运行 oracle；canonical 语义另由上述领域差分回归验证。

Web 的实际路径保留以下限制，不回写成理想化流程：

- 返回设计时曾出现灰色只读／资格问题；Escape 清焦点并正式重选 Design 后恢复，
  根因未唯一归属。两次没有 Command 的输入先核已存状态后保留，不计为成功或未知写重发。
- 历史动作没有普通属性的 UI observer endpoint，使用真实 accept、精确回执 cursor 与
  可见／正文后像证明；七个正式动作观察窗口均无 Core／observer dropped。
- Undo2 后存在一次正常文档 Save，之后 Redo 分支保留、两次重做各接受一次。
  不能将该路径称作没有 Save 交错；原始时序完整保留。
- 使用独立 profile／origin，但未采导入前空 DB 库存，不宣称该项证据。
- 编辑器画布／Inspector 目视不等于课件运行、声音、GPU 呈现、性能倍率或正式容量验收。

独立 Astra／high 复核结论为 `DATA_READY`，已重算十一份源码及实际 Native/Web/CLI
文件身份、原始接受日志、完整字节、全树预期差异、正常退出和原图。主代理也复看两端
冷态图与取消后态。原课件及旧验收包不变，专用应用、浏览器、服务器与 caffeinate 已回收。

证据在本机根的 `candidate-p2a-r6/`、`runtime/{native,web}/runtime-result.json`、
`p2a-final-qa-handoff.json`、`p2a-independent-runtime-review.json` 和
`p2-r6-test-delta-result.json`。本项不声明 P2.1b／P2.2–P2.4 或 P3 生产接线已完成。

## P3.1a 共享内存历史根交付

内存合同见[共享历史根](../../project/docs/shared-history-roots.md)。`OperationHistory`
改为单一不可变共享根，包含 Undo／Redo 与 limits；clone、首 epoch、review 和 save-tail
的 seed 捕获只保留根句柄。AVL 条目共享冻结 operation，路径更新不复制无关 payload，
显式备份视图保持原顺序。接受前核确切 source root，接受后的 commit 仅安装已准备根。
稳定计费、Clone 语义隔离以及失败 scratch 的合同均经独立源码审查。

本项保留旧 `CELLRCB1`、`RecoveryHistorySeed` Vec 编码、完整恢复比较及 Preserve
publication-metadata rebase；相应全量工作仍存在。最后一个根释放也可能析构大量退休
正文。因此 O(1) 根捕获不代表 WAL 放大、所有历史操作或整窗性能已经解决。

隔离 Core 验证为 db 45 passed，Project 374 passed／1 ignored／8 明确 filtered；
八项旧硬编码输出路径用例未执行，不称为全量未过滤通过。新增十二项 Native 用例覆盖
泛型历史、私有 AVL 与 Core seed／late-tail；公开七项契约在 Native 与真实 Chrome
各通过一次，是相同七例的跨平台验证。P1 Core integration 五例和既有 Chrome 调用方
五例通过；融合后的 Native App／CLI all-targets 与 App Wasm lib／bins 检查通过。

融合 scoped-save 回归发现两个基线已有的 App 交付问题。清洁 `f484d403` 与融合候选
都能复现：Core 已接受回执，但完整 Reference 分页槽没有进入后台 read-work 判定；
同 Session 切视图还可能丢失应消费的项目 metadata。结果是 Core cursor 已到 18，
UI 仍停在 11、dirty 与保存资格陈旧。窄修将真实 pending 槽接回原分页／Busy 退避，
同 Session 继续消费必要 metadata 后跳过旧投影，不同 Session 退休而不污染新项目。
Scene Save 仍使用已获资格的冻结 cursor，没有填 live cursor 或自动重发 Conflict。

原 embedded-UI 与 Scene scoped-save 用例均保留全部历史、Saved、dirty 与冷开断言，
修复后完整执行至结尾通过。新增两项真实 Reference 生命周期回归在 Native 通过，覆盖
同 Session 的 Busy／分段／完成以及不同 Session 的零读取退休；没有宣称完整 App
该测试 target 已在 Chrome 执行。旧 scoped observer 还适配了真实 `Blueprint::HistoryReceipt`
变体，原事件仅重入队一次，原断言未删除；这不代替生产交付修复。

测试输出也改为受本次 QA 的 TMPDIR 控制。此前四份可确证属于本次运行的 fixture 已按
逐文件 hash 迁入任务根，并保留原路径软链接；未知临时路径和旧项目未猜测删除。
首次正式 Native 构包因 ENOSPC 失败，原日志保留。仅清理本次任务的 incremental 缓存后，
在新 retry 目录按相同源码重新构包，失败尝试未覆盖成通过。

最终冻结为二十一份改动源码及四份未改 codec 的二十五项 SHA，纯格式调整经独立复核。
精确 Native release 签名主程序 SHA 为
`0741b2fc3de8f7c40fc02f90b0f43495acd534da904efa6dfacaf3a12388ca9d`，
UUID `59FE7FE1-11A5-386F-974A-76E145DAF5FB`，深度严格签名检查通过。
Web `cell_editor-bdd63c218e8d40e1_bg.wasm` 为 78,336,112 字节，SHA 为
`32fe44b1ab56c769e89c747741317ed14563b225b469905d260516e6bea78f6e`。
CLI release 同源构建通过。三份构建前后来源核验一致。

Native/Web 本项实际门已完成，未扩大为整个 P3 收口。Native 正常 idle AutoSave 的 Preserve
同步 Saved／Recovery 至 cursor 1，保存后继续编辑接受 cursor 2；一次较慢的切 tab
期间 AutoSave 再次完成，该次只按 Preserve 记录，不计作手动 Checkpoint。
随后 GUI 确认 `P3-MANUAL-FINAL` 并立即执行文档 Save，接受到 cursor 3、发布 PR24；
正式 CLI UndoSave 到 4，回执为保存 pin 回退、dirty true、Undo 3／Redo 1，正文仍为
Final。中间一次正常 AutoSave 发布 PR25／saved-through 4 后，CLI RedoSave 到 5，
恢复 manual pin、dirty false、Undo 4／Redo 0，正文仍为 Final。独立审查核实此链路，
不称为纯 GUI 历史操作或没有 Save 交错。

后续 Blueprint Float 2→3 与 Main `P3-SCOPE-FINAL` 分别接受到 cursor 6／7；最终
作者／Saved／Recovery 均为 7，PR28、fully-published。切 tab 期间正常 AutoSave 先行，
scope snapshot 已完全发布，不能据此声称这段实机窗口覆盖了“两域同时 dirty 的局部
保存隔离”；该完整语义由上述原始 scoped-save 回归承担。最终 ProjectSave 的正式
回执是 PR28→28、空 changes 的 validated no-op，不计为额外手动 Checkpoint。

主代理完整解析两份最终 Saved，保留字段类型、数组次序与 f64 bits；Main 2,173,829
字节 SHA `476c57c54ebac7d13bc40ab9bfa3957d9ae3adcfa321d9a6d8a79e116a5657ed`，
仅指定 text 改变；Blueprint 3,389 字节 SHA
`10cc87d28740934a3fbf7e52bbc88cec9348019c6f6db5cb18a5606cde84bc48`，
仅指定 Float 2.0→3.0。已复看最终 UI 与新进程的 Main／Blueprint 三图；冷态分别显示
`P3-SCOPE-FINAL` 和 3，两份 Saved／Cold 原始字节完全相同。作者进程 PID49015 与
冷开新进程 PID51014 均正常 exit 0，后者使用同一二进制、新 Session、PR28／cursor 0
且 fully-published。关闭前 CUA guard 记录一次选中项变化，公开 AX 复读为“重置参数”；
没有观察到作者操作，来源不归因，作为证明完成后的视图变化保留。

退出后完整 authoring 日志含七次接受及对应 cursor 1…7 的恢复回执。命令 capture 与
UI observer dropped 均为 0；host frame detail 则 dropped 11,871、detail_complete=false，
不能写成全局无丢失，也不从此日志推导性能分位或帧完整性结论。

Web 完成正式导入、Preserve 保存后继续编辑、GUI 手动 Save、GUI UndoSave／RedoSave、
两域字段编辑与最终保存，原 Session 实际接受 cursor 1…7。首次 Preserve 与手动 Save
的完整正文分别与 Native 对应步骤相同。最终 Head 为 PR29，仅保留原 UI capability；
发布时序不同，不要求两端 Head／Revision ID 相同。

Web 这次存在一项明确保留的截图环境失败：第一次 Undo 短批在点击后的截图等待超过
30 秒，随后同 Page 截图与一次有界底层截图也未及时返回。作者动作暂停后，独立只读
Runtime 与原 epoch 4 snapshot 证明唯一 accept CID
`01a17216-a022-7521-99d8-847a43ce5433`、receipt 4 和 Recovery ACK 4，因而将原作者
结果由 Unknown 结算为 Accepted，没有重发 Undo。随后核实专用 Chrome 窗口已最小化，
而 DOM 仍报告 visible／focus、字体 loaded。只恢复该确切窗口至 normal 并 bring-to-front
后，fresh CDP 截图正常返回。来源不归因具体操作者，也不将恢复后的 PNG 称为原 Undo
时刻截图；原 30 秒失败和时间记录缺口均保留。

同 Page 的 Playwright 截图有串行队列，原 helper 还可能在迟到完成后停止 capture。
余下步骤因此沿原 epoch 4 继续，使用独立 snapshot 与 fresh CDP 图，不重新 start/reset；
Redo 5、Blueprint 6、UI 7 各只新增一次 accept，并各有 receipt／ACK，旧记录前缀保持。
较晚的进程采样只说明被采窗口主要等待，target→renderer PID 未证明；仍不把此次
最小化恢复事实扩大为所有等待层的唯一根因或产品性能结论。

完整最终 Saved／ACK 后关闭旧 Page，再创建新 Page／Wasm，使用同一 origin/profile
正式重新打开项目。冷态 Inspector 分别为 `P3-SCOPE-FINAL` 和 3；不是只读取原实例内存。
Native final、Native cold、Web final、Web cold 两域正文分别逐字节相同，字节数与 SHA
如上。主代理复看六张最终／冷态原图；Web 旧图物理像素 1280×720、新 Page 图为
2560×1440，CSS viewport／DPR 原始记录保留，不称为逐像素等价，也不称为重启浏览器
进程或清空磁盘缓存。专用 Chrome 正常关闭，自有 server／caffeinate 已按身份回收。

本机证据入口为 `p3-history/`、`candidate-p3-history-r2-retry1/`、`logs/` 与
`runtime/{p3-native,p3-web}/`，位于上述任务根。最终入口为
`p3-history/final-runtime-evidence-index-r4.json` 和两端 `runtime-result.json`；r4 补齐此前
已执行的 Scene／UI scoped EOF、Reference 生命周期、Busy／分页、最终调用方与 fmt
闭环链接，r3 与早期失败保持。独立终审
`p3-history/independent-final-runtime-review-r3.json` 结论为 DATA_READY，无剩余阻断。
主代理的
完整源锁／四份原字节复核为 `root-final-source-and-raw-review-r3.json`。
下一份持久 WAL／能力迁移分解与隔离纯 payload 候选均未纳入本次实际包，尚未激活新
capability、entry writer、对象闭包 resolver 或 WAL 恢复。

## P2.1b 声明／组集合与正式名称准入交付

以 `845d2c6038e7caa847199f294a2e720d17ad7639` 为融合基线，变量与接口改为
`OrderedAuthorMembers`，保留原业务顺序；名称索引按 kind 分开，使用精确原字符串，
trim 仅判空。group 采用 GraphId／PresentationId 两级持久 map。完整 member Ref
核对 Asset、Definition、kind 与 typed ID；嵌入定义按确切身份定位，不再广扫全部声明。
移除旧连续容器 getter 后，调用方改用 iter/get/count；App 的完整 group DTO collect
仍在原显式位置，`planned_group_moves` 的全组／成员扫描仍存在，不声称所有 warm
命令与投影均为 O(变化量)。

正式 Session 基线曾真实接受重复变量名与接口名，并改变作者 root、cursor、history
和 revision。修复后相同三项名称契约通过：两个同 namespace 重复名拒绝且状态原子
不变，合法 rename／UndoRedo 保持原 case／显著空格及 namespace 语义。新增三项领域
集合用例覆盖 32／256／1024 当前合法规模的 payload 共享、顺序、精确身份、完整 canonical、
跨 graph 的 group 与历史；原 embedded group-only 0.1→0.125 回归完整保留。

独立工作树测试为 Blueprint 全库 116 passed、UI 104 passed／2 ignored；三项名称与
三项声明集合在真实 Chrome 各通过三例。Main 融合后再次通过 Native BP/UI/App
all-targets、Wasm 领域／App caller checks、Blueprint 全库 116、Chrome 精确 3＋3 及
workspace fmt。UI 生产源码未改，本次组合不无故重跑其全库或旧 Core 374 项。

融合十一份文件中，十份逐字节等于原冻结 B 候选；App 仅五处 getter hunk。独立审查
将这五处在内存逆转后，整份 App 文件精确等于 `845d2c60`，其余二十四份 P3 源锁与
codec 摘要保持，已提交的回执调度／分页修复没有覆盖丢失。未增加 format、capability、
结构 delta、正式容量或 Preview 优化。

精确候选为本机 `candidate-p2-members-r1/`，独立 Native bundle
`dev.cell.large-document-p2-members.r1`。三个 release 默认 features 构包完成，最终源锁
十一项加三十项保护内容全部匹配。签名主程序 137,909,360 字节，SHA 为
`12756c0076b542d24a2984da268fc230f2a3eaabc0d5d3d8e50b550e3dd7fdab`，
UUID `B8244483-B0E4-365B-BE2F-12D2A03486D1`，deep／strict 签名检查通过。
Web Wasm 78,399,884 字节，SHA 为
`dadd7418ed0bdb28dbfa8ecfaf8bad6efd31dac39f392051a4a3f646409e0690`；
CLI 同源镜像与完整 profile／环境另由 manifest 绑定。

实际使用正式 prepare/apply 创建共同 seed：两个 Number 变量、两个 graph=None 的
未完成 Function 接口、两个各含一个真实 Float 的 collapsed group。七个 seed 命令保存、
ACK、正常退出后冻结同 ID 的 Native/Web 副本；seed 不冒充后续 GUI 编辑。graph=None
是合法的 NotReady 作者状态，本项不 Run；GUI 新建函数会创建图并进入既有 fallback，
没有拿它冒充目标字段路径。

两端各完成一次变量名称＋默认值确认、一次接口名称确认、一次 group header 拖动，
实际 author cursor 1／2／3，再经真实工具栏 Undo／Redo 至 4／5。Draft 更新不推进
cursor，Undo／Redo 只针对最后 group move；名称的完整双向语义另由正式 Session 回归
证明。正常 AutoSave 未停用，保存并正常退出／新 Page 冷开后，本端 final/cold 原始字节
一致。实际 `.bp` Inline 的正向 GUI 不能扩大为 Library、UI、Scene 各宿主全 GUI 覆盖。

Native final/cold 为 6,729 字节，SHA
`a7de47cb49bb7de74327659eeb4544489331af380a5255de2eb01dc0e41ab4be`；
Web final/cold 为 6,732 字节，SHA
`5bc1408f68e3241f4ccc1645f9e019adec9d8dbc5129869ae9c4932e5fb9fad3`。
两端从 seed 的完整解析树各仅七个叶子变化：同一变量名／默认值、接口名、指定 Float
与 group 的四个坐标；其它 ID、数组顺序、group 和声明不变。Native 与 Web 的实际
world-space drag delta 分别约为 f32 (41.196014, 20.598007) 与 (51.28204, 25.64103)，
跨端完整树只差四个坐标，没有归一化浮点数或声称不同输入的正文逐字节等价。
首次坐标未命中／fast drag 只选中而无 Command 的尝试保留，不计为接受。

重复名证据明确分层：Native GUI 变量尝试有 dispatch/consume、作者未推进、Draft
保留并可正常 Cancel；接口只有未提交 Draft。Web 两个正确目标确认均未推进作者
cursor，但没有留存明确 Rejected code／具体可见反馈，不能以 disabled 或空 cursor
代替终态。早期 CUA 旧 ID／输入保护事件与可能的部分自有动作保留；用户明确没有
手工操作，不归因具体外部操作者，也没有据此猜修产品。

额外在 Native final 的独立副本、精确包与新 Session 上执行两个 fresh-context／fresh-request
正式 CLI 碰撞：变量和接口都在 prepare 阶段返回 `invalid_request`，原因为
`declaration name is already used in this namespace`，没有 apply。每步前后正式 connected
`source=author` 包中的完整 `PackageAsset.document` 均与 Native final 同字节，status、
context、cursor、revision、dirty 不变。这不是 Saved-only 或分页替身；内部 opaque root
与完整 history 长度没有由该接口暴露，严格 root/history 不变性仍单列为前述 Session
用例的证据，不能伪称本次 CLI 观察到了它们。

独立终审为 `COLLECTION_AND_NAME_ADMISSION_DATA_READY_WITH_UI_FEEDBACK_UNVERIFIED`，
集合与正式名称准入范围内无阻断；原实际配方中的“两种 GUI 可见 duplicate failure”
没有静默改成通过，以下待验行继续属于后续联合验收。各自 Native 会话正常 exit 0，
自有 Chrome、server 与 caffeinate 已回收。原课件／旧验收包与源锁保护内容保持。

- [ ] P2.5 声明表单 GUI 可见拒绝反馈：以正确原 member／完整 Ref，单次确认后观察
  匹配原请求的终态／code 或 Workbench 错误，并核 Draft、可编辑资格与不变后态。
  当前缺的是这项观察，尚未证明存在产品缺陷；CLI 与 Chrome Session 结果不替代它。

本机入口为 `p2-members/final-evidence-index-r1.json`、`final-runtime-result-r1.json`、
`independent-final-runtime-review-r1.json`、`root-native-web-data-review-r2.json`，以及
`runtime/p2-members-native-cli-rejections/result.json`。本项不声明 P2.2 结构写入、领域
冷态 tombstone／ordinal 恢复、P2.3 可见切片、P3 新 writer 或整个 P2 完成。

## P3.0b-1a 四类 payload 与有界冷路径结构校验

本包在 `42c54d31` 后独立集成，实际合同见[历史 payload codec](../../project/docs/history-payloads-codec.md)。
新增 EntryWithOrigin、binary sequence node/root 与双向 AuthorizationRequirements 四类独立
codec。KnownCommand 与 LegacyUnproven 分开，缺失原 command 证据不生造 CID；授权需求按
既有 CapabilityId／ScopePath 的 typed Ord 严格有序且唯一，不按显示路径文本排序。
原 P3.0a 对象、旧 typed ref 和 RootDescriptor 的 v1 解释保持。

冷路径 verifier 绑定 exact Project／root／两个 head，即使空栈也读取 root 并核对身份。
它重算 count／height／AVL、拒绝重复 active entry，并对两个栈共享 object、logical bytes、
lexical work 与深度预算。review 首轮发现 aggregate work 仅在整对象扫描后计费，r2 改为
扫描前取 remaining aggregate allowance，在逐 token 消耗时拒绝；新增反例能区分提前拒绝与
旧实现的扫描后拒绝，也覆盖 late-malformed 输入。原失败版本及复核结果保留。

返回的结构凭据字段私有且不可 Deserialize。它只证明 sequence 结构并列出未解析的
effect/context 强根，不证明完整 closure、64 MiB ledger、当前权限、作者 lineage 或
可安装根。每对象 1 MiB 是控制对象预算，合计 1000 条是声明和结构上限，均不提高正式容量。
本包未接入生产 OperationHistory 持久化、ProjectSession writer、WAL、迁移或 capability。

隔离源码 r2 已由独立 QA 实际执行：Native public integration 14 passed，真实 Chrome
Wasm public integration 同组 14 passed，另有 Native cycle guard 1 passed 和不可 Deserialize
的 compile-fail rustdoc 1 passed。两平台是同一组十四例；私有 cycle case 验证 ancestry
保护机制，不声称构造了 SHA 合法的循环内容寻址图。二十四项私有源锁在测试前后相符。

四个新 family 的自然跨文件 Header／Role／显式 trait impl 通过封闭
`explicit_header_binding` 登记。独立审查先后复现了未覆盖 child source、反向 codec 遗漏和
nested codec／DTO 排除绕过，修复后重放均拒绝；保留原登记和旧扫描函数。最终 r3 窄审查
通过，Root 按冻结 SHA 集成七份新文件和 lib 单行 export，再集成检查器、登记与可移植
self-test 模块；没有用旧私有 lib 覆盖主线后续接缝。

主线独立 QA 再次执行 Native public 十四例与 Chrome 同组十四例，全部通过；
`cell_project` Native all-targets、Wasm lib／该 public harness 编译及 workspace fmt 均通过。
另对未启用 `memory-first-authoring` 的默认配置执行 Native／Wasm lib 检查，均通过，
覆盖新增 module 无条件导出时的默认调用方配置。
原 Core 十三份源码、旧 codec 三份和新增七份加 lib 单行组成的二十四项源锁在测试前后
精确一致；私有 cycle 与 rustdoc 结果按同源码继承，未重复整套旧 Core 测试。
正式格式入口 `--check --self-test` 通过：112 family／113 header type、新十二组测试与
所有原有 scanner／header／nested／Python／二十六个 registry 负例均实际执行。
文档检查为 915 Markdown，依赖政策与 diff 检查通过。

本项不需要新增 Editor 构包或 GUI 验收：
没有生产接线，先前 P3.1a／P2.1b 的实际运行结果也不扩大为本包的 WAL 运行证据。
本机原始证据位于任务根的 `p3-next/qa-payloads-r2.json`、`payloads-source-review-r2.json`
和 `registry-work/r3/independent-prototype-review-r3.json`；主线结果为
`qa-main-payloads-r1.json`、`root-main-payload-integration-r1.json` 与
`independent-main-payloads-review-r1.json`，正式原始日志见任务根 `logs/p3-main-payload-*-r1.*`
及 `logs/p3-payload-main-format-selftest-r1.log`。

本包已独立提交 `3f5e3f7105ad86b92368093d70145247e98b8f68`。P3.1 后续首先建立
保留原 command binding、可逆 endpoint 与 K owner 保存选择的内核（原 `project/docs/normalized-history-memory.md`，已随未接线代码清理），
然后接入引用 WAL、保存迁移及故障门。旧 `CELLRCB1` seed 与 Preserve 全历史 metadata
rebase 在本次提交后仍存在，P3.2／P3.3／P3.4 不因此改为完成。

## P3.1b resident replay 与保存选择内核

本项基于 `3f5e3f71`（原模块说明 `project/docs/normalized-history-memory.md` 已随未接线代码移除）。
它是未接线的私有内存纵切面：实际 `ProjectResourceState` 持有正文，唯一
`OperationHistory` 持有 Arc 不可变操作，保存解释由 Project 私有 owner map 管理。
原始完整 Edit／Save 请求、CID、权限来源及 source 坐标保留；semantic request ID、
ChangeSetId、可重复的作者 u64 revision 和临时正文 wrapper 都不替代该身份。

两类历史效果分开：标量 inverse 恢复记录的 semantic endpoint，保存 checkpoint 只替换
K owner 的选择，literal dependency pin 保持精确旧值保护。内存用例覆盖 B 先 dirty，
再 manual SaveA → UndoSaveA → PreserveAutoSaveA → PreserveSaveB → RedoSaveA；
最后恢复 A 原手动选择，保留 B、全局物理事实和 revision records。这里没有改变生产
Preserve／SaveAll 准入。完成保存检查原 accepted tail 的连续来源，处理 checkpoint crossing
和清除 Redo 分支后的 suffix execution，保留原 payload／CID、一次 cursor 边及已接受 body root。

首轮独立源审发现三个具体信任边界：可替换 seed 字段不能证明 factory 来源；source guard
遗漏 tombstone／完整成员集合；保存重放生成的临时 wrapper 会覆盖已接受 B 的 root。
这些按源码路径归因，没有伪称旧版已动态复现。修正后 seed 仅工厂构造、scope 每次完整
校验，tail 先核 endpoint 再复用 current body／root／reducer；只在身份实际不同时更新
map，no-tail 未选 B 子树的共享有准确指针断言。N7 使用独立完整作者状态 oracle 与现有
Diff 向量的精确比较，不把公开 `ProjectChange` 声称为所有内部 metadata 的可执行补丁。

原 r2 首轮 Native 编译成功、八函数全部命中，但 0 passed／8 failed，统一为 fixture
`MissingNamespace("value")`。r3 改用合法 `scalar.*` 请求键和属性名；没有放宽现有校验。
最终 r3 Native 八例与真实 Chrome 同组八例全部通过；四个原 Native 同步 pollster 用例
各一例、db 空根 ABA 一例也通过。feature-on Native all-targets、默认 Native／Wasm lib
和 workspace fmt 均通过。Wasm 的四处 target gate 只排除原同步 Native 测试；保留文件中
其余 pure cases，不新增公共作者／fixture API 或依赖。db 新增一个只读 O(1) 根身份谓词。

源码锁为九份改动加二十一份受保护源码，实际测试前后三十项 SHA 全部匹配。Root 将九份
源码按精确字节集成到相同 `3f5e3f71` 主线，只有三份说明／导航另由 Root 更新；不把私有
候选与主线精确集成说成两次独立用例。格式仍为 112 family／113 header type，本项没有新
持久 codec、capability 或 active writer。N1 中的 1000 次 resident 内存操作不代替 P3.4 的
持久化混合序列、每次／每十次保存、flush 故障和 kill／重开矩阵。

当前来源快照、候选克隆与比较仍包括完整 catalog metadata（revision records、policies、
依赖等），不能只按资产数或 K 计算整次成本。首包限两个已有保存 revision 的 resident
owner，未打开／无 revision／混合 legacy／结构／Settings 不准入，也不接 manifest producer。
新内核没有替换生产 `CELLRCB1`、Preserve 全历史 rebase 或物理发布／恢复流程。

本机证据在任务根 `p3-normalized/`：`source-ready-r3.json`、`source-review-r3.json`、
`qa-r3.json`、`root-main-integration-r1.json` 与 `final-review-r1.json`；原源审、r1／r2 源码
和 `qa-r2.json`、`logs/normalized-native-eight-r2.raw.log` 全部保留。正式 WAL 后续先实现
独立的 CELLWAL2 连续前缀 reader；纯 prefix facts 不充当作者恢复或安装凭据。

## P3.2a Sequence WAL 字节前缀读取

本项在 `b26bed07` 后独立交付（原 `project/docs/history-sequence-wal.md`，历史基线 `cce021c8`，当前已随文档存储 v3 收口删除）。
新 `SequenceWalPayloadV1` 以 direct role／schema／Project／profile 闭合唯一格式，沿用
CELLWAL2 二十字节封装与 CRC 范围。previous 链绑定原始 payload digest，单帧 exact API
与 scanner 共用一次 budgeted decode；没有新 magic、旧 decoder fallback 或 role 目录扩展。

WAL sequence 与作者 cursor 分开，结构 fence 只推进前者、保持作者／history 不变。
输入 anchor 未认证，fence 不是完整 checkpoint；同一 scan 的 CID 集跨 fence 保留，
独立 anchored call 则不继承去重知识。坏最终 CRC 始终为 corruption，中间坏帧后不搜索
magic；此前完整 facts 与从整个未接受帧开始的 remainder 均保留。输出只列条件事实及
待解析强根，不认证 entry 目标、effect／context、闭包、权限、ledger 或作者安装。

引用 discovery 在 typed Vec 分配前检查实际出现次数，字段顺序可变，fence／execute／
undo-redo 的基础引用为 2／3／4，再加 new_objects。长度／额度与五次实际 byte pass 的
保守 work reservation 在昂贵处理前检查；达到帧数上限不额外读 header。原词法算法只
通过一份 crate-private bridge 复用，旧函数体、budget 和四个 payload 角色不变。

独立源审无阻断。Native default integration 十四例、真实 Chrome 同组十四例全部通过，
逐函数名一致，是十四个独立用例。包含独立逐位 CRC／手写 framing、三帧每个切断位置、
完整末帧及中间损坏、raw digest 链、坐标／CID、严格形状、任意字段顺序下的精确引用
额度、预算优先级、4096 小 fence 与 1 MiB 边界。不可 Deserialize 的 Facts compile-fail
一例，旧 history codec 九例、旧 payload codec 十四例在 Native 通过；默认 Native／Wasm
lib、feature-on Native all-targets 与 fmt 均通过。没有重复未改的 normalized 八例或旧全库。

Root 按四份冻结源码精确集成到相同基线 Main，再登记一个真实 fixed-role family 和唯一
生产 free-call `decode_complete/from_slice`；关联 `Deserializer::from_slice` 流式预检另作
人工说明，没有假 audit 或扫描器扩展。完整 `--check --self-test` 为 113 family／114
header type，原全部 self-test 及十二组 explicit-binding 测试通过；旧登记、Serde 审计及
排除项保留。四项候选加十七项保护文件在实际测试前后二十一项 SHA 精确一致。

本机证据位于任务根 `p3-wal-prefix/`：`source-ready-r1.json`、`source-review-r1.json`、
`qa-r1.json`、`root-main-integration-r1.json` 和 `final-review-r1.json`；原命令／环境／退出码
见 `logs/wal-prefix-*-r1.*`，正式格式日志为 `logs/p3-wal-prefix-main-format-selftest-r1.log`。
这次没有实际 Storage writer、read-range、durable ACK、迁移或 App 交互；后续仍须完整
resolver／effect／账本、引用写入、保存迁移及 P3.4 故障门，旧 CELLRCB1 生产路径未替换。

## RecoveryRecord 对象 IO 与字节传输

本片在 `5a194474` 后独立交付，完整边界见[对象传输说明](../../project/docs/recovery-record-object-transport.md)。
它传输现正式 `RecoveryHistoryRecord` 投影，不是全部 `ProjectChangeSetData`；source
capture 只持有原 Arc，parts 借用原字段，显式 prepare 才编码。十三类 operation 全部作为
数据保留，Some 正文及 tombstone 内 working copies 提取到独立 private-publication 字节
引用，None、双向完整 changes／requirements、对象声明及其覆盖顺序不变。domain／working
schema 只是 label，不新增 Adapter，不恢复 creator CID／typed state，不执行 InjectedFailure。

小 manifest 与 metadata／operations／双向 changes／raw bodies 分开，真实 Publisher CAS
逐对象 store 后 bounded readback 核 exact logical bytes，manifest 最后写。已有 packet
复用对象，不产生新 atomic writes；反序列化只还原 byte-backed unclassified record，
不调用 from_recovery_record／apply／install。可选 parent barrier 默认关闭，Web 只确认
IndexedDB transaction 和读回、`durable_flush=false`，不冒称 fsync 或作者 ACK。

唯一逻辑字节、对象数、occurrence、work 与 staging 分账；读取 manifest 后先验证全 refs
及聚合预算，再 fetch child。每个唯一 body 只构造一个不可变句柄，所有引用共享。
1 MiB 只限制 manifest；大 data 保留独立限额，4 MiB delta／8 MiB paired changes 和
16 KiB Settings 均实际验证。共享 lexer 仅提取同一 numeric-bound 循环，旧 wrapper 的
限制与错误不变；transport 默认深度 96、硬限 127，真实 Native／Chrome 验证包裹后的
127／128 边界，不增加 `unbounded_depth` 或依赖。

首轮实际 Native 在 B 独立测试缺 Arc import 时编译失败、未执行用例，原日志保留。
独立源审另发现声明 map 在 metadata／work／staging admission 前完整 clone；修正先作
checked 三表 occurrence／work，再无分配三路 merge 作 bounded count，之后才构造 union。
零 operation、12,288 输入声明、8,192 unique 的三种低预算门验证构造计数零、无 IO，
默认正例验证 probe 确实接在真实路径；thread-local 隔离 Native 并行测试。

最终 r2 Native 真实 DesktopFsStorage 十项、真实 Chrome IDB 同组十项通过，逐逻辑名
一致，不称二十个独立用例。包括完整投影、正文精确二进制、capture／COW、不重复写、
共享 hydration、早预算、坏 refs／canonical 数据、损坏既有 CAS、委托前后错误及深度。
Native 使用任务目录、新 backend 挂回同目录；Web 使用 task-owned profile 和同 origin
新连接。成功 wasm runner 没输出确切随机 DB 名，不补造记录，不称 browser cold。

因共享 lexer 因子化，旧 payload 十四例与 prefix 十四例均分别在 Native／Chrome 通过；
默认 Native／Wasm lib、feature-on Native all-targets 和 fmt 通过。九份候选加二十份保护
源码在测试前后二十九项 SHA 精确相同。Core 八份与 B 唯一测试文件分工清晰，publisher
只增加 object_path 的 crate-private 可见性，函数体不变；无 Storage／Editor／db／Cargo
或 preview 修改。Root 将同基线九份源码按精确字节集成，不伪称第二次 Main 用例执行。

机器登记新增 manifest／data 两个真实 private fixed-role family 和 transport ref 审核，
生产 free-call 只有 codec `json/to_writer` 与 `decode/from_slice`；流式关联函数另行说明。
当前为 115 family／116 header type。正式 self-test 首次暴露旧负例依赖“删除最后一项”
的位置假设：新增最后一项是显式 reference_version 审核，不是通用 header。修正只让该
负例明确删除真实可发现的 ObjectRef 审核，不重排条目、不改生产扫描规则；失败原始日志
及修后完整 self-test 单独保留。

任务根 `p3-record-transport/` 包含 source-ready／source-review／qa 的 r1、r2，原九源
副本、`root-main-integration-r2.json`、`final-review-r2.json` 和原始日志索引。
该层证明实际对象 put／去重／读回，不证明 Head compare-and-swap 发布、语义 effect／
closure／ledger、WAL writer／RecoverySynced、保存／能力迁移或真实 Unknown／kill／冷开。
旧生产 CELLRCB1／Preserve rebase 仍存在，P3.3／P3.4 继续保持待验。

## P3.1c 生产条目来源绑定

本片沿真实 ProjectSession 新条目接受、durable commit、Undo／Redo 和 SaveFlight
保留原 command producer 关联；没有创建第二条历史，也未接新的持久 WAL。
详情见[历史条目生产来源](../../project/docs/entry-producer-origin.md)。

来源位于 ProjectChangeSet wrapper，与共享 payload Arc 分开；原始 CID、principal、
expected revision／cursor 在 save-alias 改写前捕获。新条目正式绑定一次，移动不覆盖
creator，非空显式 Save checkpoint 使用 Save CID，Preserve 不新增叶。保存 tail 的
进程内重构只继承确切原条目关联；普通恢复记录仍为 unproven，不能凭逻辑 ID 伪造。
成功 merge 标记为固定大小 MergedUnproven；超预算合并 scratch 被丢弃时，原快照和
独立条目仍保持来源。该关联是历史元数据，不是 payload 封印、当前权限或成功回执。

独立测试使用实际 Session Command／prepare／apply／accept 与真实接受的 SaveFlight
尾部，未手工填造 tail，也没有用独立 toy history 代替。r5 Native 十项与真实 Chrome
同组九项通过；Native 额外 Head gate 在实际委托写入点阻塞并接受后续编辑及 Undo／Redo。
共享用例覆盖 fresh 多入口、no-op／seqMAX／dry-run／stale／失败、creator 与 move CID
区分、UndoSave／AutoSave／Redo、save alias 原始基线、checkpoint crossing 和 merge。
当前恢复与实际 scoped Settings retained 读回验证完整历史 ID 顺序、正文仍 dirty、已保存
metadata 和 unproven 来源；这些是当前内存接缝事实，不恢复未来旧项目兼容要求。

新增来源接口不单独编码正文；payload Arc、encoder trap／counter 和 recovery 投影核对
均通过。瞬态 CreateCheckpoint 的私有 creator 只经源码接点、实际回执／状态／叶数量
联合核对，未增加 getter 或宣称直接运行观察到该字段。

首轮旧测试调用签名未适配导致编译失败；随后新夹具误将 CID 等同 logical ID、未修改
Settings 却期待持久 Applied，以及测试模块路径拼写错误分别被编译／运行发现。修正
仅涉及独立测试上下文和夹具，保留来源拒绝、Applied 要求及所有原始失败日志；正式
Core 六份从首个 SourceReady 起未改变。最终候选八份加保护二十三份按 SHA 冻结。

广覆盖 Native feature lib 为 403 passed／0 failed／1 ignored／8 filtered；明确排除七项
向旧绝对路径输出的 read-admission 用例和一项旧格式 SIGKILL 专项，避免操作任务目录外
材料，不称无保留全库通过。受影响 import、生命周期和 save-tail 已在实际执行组内。
对象传输再次通过实际 Native 文件十项与真实 Chrome IDB 同组十项；IDB 新连接不等于
浏览器冷开。默认 Native／Wasm lib、feature-on Native all-targets 与 workspace fmt 均通过。
此片不替代新格式创建／引用 WAL／无保存重开／故障或真实 GUI 验收。预览优化继续暂停。
任务根的 `p3-entry-origin/source-ready-r5.json`、`source-review-r5.json`、各版原始日志
与最终 QA／集成报告构成本片证据；Main 使用同一精确源码，不伪称第二次测试执行。

## P3 新项目引用格式：实现与验收中

按 [ADR-0035](../adr/0035-single-project-format-baseline.md)，后续项目只设新格式基线，
不再把旧项目 reader、转换器、双 writer 或迁移握手作为退出门。新布局与预算见
[项目引用状态格式](../architecture/project-reference-state-format.md)。以下为未提交候选的
分版本证据，不能与前述已提交阶段混为一项完成结论。

实际 Native 文件与真实 Chrome IDB 已跑通同一条双蓝图正式创建、Command 修改、WAL
flush、不 Save 释放并重开、Undo／Redo、scoped Checkpoint／Preserve Save、UndoSave／
RedoSave、再次重开的正向链路。比较包含完整作者与 Saved 正文、保存 pin、history
summary、cursor、资产身份和未选 owner，并验证关键 Undo／Redo 行为；完整历史 entry ID
顺序仍须另验。IDB 新连接不等于浏览器冷启动，同一逻辑双端通过不算两个
独立用例。对应最终正向候选为 Core r11，不把之后的账本修改自动计为已通过。

r11 Native 另通过一项 hash 与长度均有效、重新链接当前对象图的负例：冷开拒绝绕过
已覆盖 Save proof 的 checkpoint。后续普通 checkpoint 中重绑定 Save terminal／结果
前缀的 S2b 问题已进入新候选与独立负例，尚待该版本实际执行。

Main r11 的四项真实 Native 保存并发用例均通过：Preparing 期间接受真实 tail、HEAD
委托前后阻塞时拒绝重入、确认后原请求恢复与双完成安装幂等，以及遗漏 Host 完成后的
原候选恢复。用例观察的是发布写次数，不是心跳或所有磁盘写入；尚无 Web 异步并发、
进程 kill、电源故障或真实 GUI 通过结论。

private r13 接入实际闭包账本与跨普通 flush ACK 的 WAL 累积计费。首个 Project
feature all-targets 编译仅报告缺失 BTreeMap import，原失败保留；r14 只补该 import，
三项 Project 检查（feature Native all-targets、默认 Native lib、feature Wasm lib）均通过，
前后 55 源码加 9 配置 SHA 一致，尚未执行新账本的运行门。独立审查另发现 SavedSelection
冷验证必读的历史 Catalog 没有计入闭包，已要求按实际对象浅强引用计费。未来重锚空间预留、Save-tail
裁剪、大历史冷缓存、冷 WAL 对象覆盖、结果退役、创建同原 plan 的恢复，以及 Saved
原始字节 pin 与语义 ImageId 的分离仍须闭合；P3 与 64 MiB 容量门均未完成。

Main Host R10 的三个精确用例实际为二项通过、一项失败：非活动 B 的 dirty／重复创建
guard 和 Draft／pending Run guard 通过；真实单节点 pointer 拖动在提交后被拒绝为
`action has no persistent reference producer`，尚未实际接受或保存。修复应落在共享
Command lowering，不把真实指针用例换成手工 MoveMany 后宣称 GUI 通过。原声明编辑用例
仍未通过，不隐藏或替换该门。

后续实际记录按候选分别保留：

- A15 的正式双蓝图 full-pair 正向链路再次通过；admission 两例为一项通过、一项失败。
  新 later-checkpoint 用例在修改准入就被拒绝，尚未执行篡改或 cold causal 断言，不能
  宣称 S2b 负例通过；512 事件 Saved raw 回归也因此未运行。
- 只增强原失败断言的诊断后，确认该拒绝发生在 cursor `9→9`，为
  `BudgetExceeded: object visits / NeedsCold`。A16 保持 Hot 256 不变，增加八个固定阶段
  的计数；原 exact 场景实测 charged 256，失败阶段 WalIndex，其 181 次 attempts 明显
  高于 HistoryLedger 的 47 次。两次失败均保留，未靠提高预算、吞错或重试作者动作通过。
- B11 把单节点 Move 在共享 lowerer 规范为既有 MoveMany 单元素批次，保留完整来源与
  graph／node 身份，descriptor 和真实指针测试不变。领域目标实际十项通过（原七项加
  新三项）。App 指针用例越过原 producer 拒绝，随后在 Save／recovery flush 协调处
  因 `Save owns publication lane; recovery flush is paused` 失败，完整用例仍未通过。
- 历史 Catalog 真实 CAS 的两项新回归使用正式 Core、合法测试领域和独立角色并集
  oracle。首轮编译成功，两个运行均因测试领域标识符含非法连字符而失败；仅将常量改成
  合法的 `qa.catalog_scalar` 后，同两例实际二项通过。验证 distinct／shared Catalog
  精确字节账、物理 pin 与 B raw 不递归计费、旧 cold 账保持，以及 fresh provider 重开。
  测试中的 history 对比是 summary／cursor；这些结果不算生产 Blueprint、Chrome、
  完整 64 MiB 容量或 warm transition 验收。r1 失败及 r3 测试源均保留。

任务目录 `cell-large-document-p2-p3-20261025/p3-new-format/` 中保留逐版 source-frozen、
原始命令日志与 QA 收据；上述主要证据分别为 `compile-checkpoint-r11/qa-result.json`、
`main-chrome-save-proof-r1/qa-result.json`、`main-save-concurrency-r2/qa-result.json`、
`compile-checkpoint-r14/qa-result.json`、`main-host-fixture-r2/qa-result.json`、
`main-native-core-r15-r1/qa-result.json`、`private-budget-diagnostic-r16-r1/qa-result.json`
和 `main-single-move-r11-r1/qa-result.json`。
Catalog 两例的真实结果另见 `main-ledger-real-cas-r2/qa-result.json`；它使用 A15 生产
源码加受条件编译保护的 test-only mod，不包含私有 A16 预算诊断或 A17 的 WAL 索引修改。
Inspector 按属性精确投影与行级失效仍是设计门，见
[投影契约](../architecture/editor-projection-invalidation.md)；尚未改其 Rust 实现。
PreviewDocumentSync 优化继续暂停。

## 前置证据与限制

P1 的三项既有 UI frontend 测试失败已在未优化基线隔离复现，详见
[层级分配优化记录](hierarchy-allocation-optimizations-2026-10-25.md#验证进度)。后续受影响
回归仍保留原断言，不将其隐藏或顺带改为通过。

Native／32 整窗请求流量及 Web 峰值的只读分析保留为独立证据：现有两轮数据不足以唯一
判定代码因果；Web 尾部与 Recovery 时序交叠，另有未归因的小幅固定峰值差异。本次不通过
关闭维护、过滤样本或扩大优化范围消除这些现象。
