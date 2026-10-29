# P4-A0-2：精确 Saved Full 读取作业

> 日期：2026-10-29。实施基线：`3128b08c`。状态：限定接口片Core、正式Native/真实IDB及旧API定向补验已通过，未接生产消费者。
> 本文随候选记录 API 与限制，不表示 A0 全部来源、生产消费者、分页或容量验收通过。

本片遵守[文档根读取合同](../architecture/document-root-read-contract.md)，在既有
`memory-first-authoring` 下新增受控只读 Full 作业。原
[A0-1 作者作业](p4-full-author-read-job.md)的 API 和预算行为保持。

## 精确来源和生命周期

`ProjectFullSavedReader::open(port, request, limits, context)` 只借用原 QueryPort，并同步取得
原 Session 的 `ProjectSavedRootLease`。请求明确给出 ProjectId、AssetId、AssetRevisionId
及当前已确认的 Published ProjectRevision；没有 latest、路径或来源字符串选择器。

来源来自原 Session 当前 known active/retired Catalog 的 immutable revision，要求唯一
`content` BlobReference、完整 owner/record 身份、合法长度、当前可信 Blueprint 领域注册的
canonical Full profile。`source()` 报告该精确 content hash/length 和注册 codec/version，
不声称该版本是当前 SelectedSaved 或 Published 的选择。历史 revision 没有原 witness 时不报
ImageId、author revision 或历史 canonical equality；不重新编码历史字节。

lease 私有保存原 record/profile、Principal 与原 author lease lifecycle 的 Weak。每次读取及
缓存命中均由原 Port 检查两项当前 `project.view` / `asset.view`、生命周期、严格 Published
PR、已知 owner、immutable record/profile 和物理来源。恢复等原轮换点退休旧凭证；正文仍在
RAM 不延长权限。发布基线改变时旧作业 Conflict；以新 PR 打开同一旧 revision 是新作业。

读取前与交付前检查原 publication lane。occupied、uncertain、sealed 或未收敛发布状态
返回 Busy，RecoveryRequired 保留原优先规则。reader 不推进保存、flush 或 reconciliation。
原 Mutex/Web resource take 保持整次 Port 操作所有权；Web 前后核 external generation，
future Drop 沿原 RAII 返还 resource。

open 不执行 I/O，不保证物理 HEAD 已核新鲜。首次 Full 才经原 authority 核 Bootstrap/HEAD，
并复用原 exact resource read 的长度/摘要、Saved binding 和领域文档校验。reader 核回传完整
身份，独立再核摘要，最后复核原权限、来源和取消后才安装私有 Vec 缓存；不返回 references。

## 显式额度与单调费用

`ProjectSavedDocumentReadLimits` 嵌套原 Full 五轴限额，另外明确 Storage read/metadata 请求数、
Storage reserved bytes 和原 reference Budget 的 visits/logical_io/work/stage/resident 五轴。
没有默认放大量；创建作业时只能从原 cold 上限分出调用方额度，不改原角色/领域上限。
OperationContext.byte_budget 沿 A0-1 约束累计 Full logical 费用；Storage 有其独立累计限额。

所有 Full 尝试先计请求。准入后每次 hit/miss 收 exact content length 的 logical 费用；
随后的失败/取消不退款。缓存命中仍做两次 source validation，不能因免正文读取而免验源。
`usage()` 分列 Full/cache/payload/source、Storage attempts/reserved/returned、原 Budget 已用五轴
以及正文 retained length/capacity 和临时投影。返回字节指 Storage API Vec，既非 OS 盘片字节，
也不含浏览器引擎内部数据、预先打开项目的费用或真实 RSS。

令 `L` 是可信 exact content length，`C=1 MiB` 是原控制对象 cap，`I=100000` 是原 control
lexical items cap，`B=4096` 是原 Bootstrap cap。所有公式 checked 后，在对应工作前预扣：

| 阶段 | 原 Budget 的预扣投影 |
| --- | --- |
| 每次 source validation | io/stage/resident 各 `B+C`；work `4*(C+I)+2*(B+C)` |
| selected revision 的唯一 Image read 前 | 额外 work `C+I`，覆盖失败 lexical preflight 的未返回费用 |
| cache miss payload | io `L`；work `3L`；stage/resident 各 `2L+128` |
| 每次 Full 的 retained/temporary 准入 | buffer 投影 `2L+128`，成功返回时再核实际 Vec length/capacity |

原 codec 的成功读取、hash、解析、比较费用仍在同一个 Budget 内继续收取，因此部分费用保守
重复。source 投影覆盖 Bootstrap audit/count/serialize/lexical 可能失败的控制输入和比较；
Image 投影覆盖原 lexical scanner 在失败时未返回的 work。payload 3L 只代表底层摘要、领域
validation 输入、reader 独立摘要三项输入投影，不是领域内部全部结构遍历或 CPU 耗时。
retained/temporary 是返回 buffer/输入投影，不是任意 Adapter 内部 typed 分配的沙箱。

Budget 永久留在 meter，跨 await 直接借用 `&mut Budget`，不在成功后回写。usage 由原初始
额度减当前余额取得，失败及 future Drop 都保留费用。I/O ledger 在 backend await 前同步
预留并记尝试，返回后先记字节再查取消；短 Mutex 不跨 await，无退款或重建额度。
只读 Storage view 借用原 backend；metadata 前后查取消，read 把原 job token/priority 和原
nested cap 转交实际 backend。写入、复制、删除、枚举和 range 都拒绝。

原 Saved/resource API 仍委托同一个私有 validator；未提供本片 Budget 时保留原逐阶段
cold/default Context 行为，不把旧入口的额度悄悄合并。新作业的 Bootstrap、HEAD、binding
Image 和正文全部经过同一只读 view，不能把内部读取写成零。

## 取消与限制

取消在 read 开始、每次 Port/Storage await 前后、同步摘要/领域验证前后和 cache 安装前观察。
原 token 可跨线程取消；同步校验不能中途抢占，OperationContext 无 deadline。
取消、超限、坏来源或坏正文无交付，不修改作者、历史、Saved、Catalog 或 HEAD。

本片不支持非 Blueprint 领域、Chunked/Delta Saved reader、依赖闭包、完整 canonical 导出、
生产 CLI/Agent/Run/Publish/导出接线、跨 Session/进程/Tab 迁移、持久 reader 注册或 GC pin。
RAM缓存不提供磁盘对象删除保护；每次Bootstrap/HEAD来源改变拒绝，未命中时正文缺失/坏摘要拒绝。
缓存命中不重读正文，不据此声明磁盘每对象仍存在或整个项目完整。
GUI/视觉、Preview 优化和正常项目容量继续后置。

## 验证登记

实现阶段仅进行限定文件格式化和静态差异检查。Core、正式 Blueprint Native 文件、真实
Chrome IndexedDB、原 Saved/package/A0-1 回归与共享 wasm 编译由独立 QA 按冻结候选运行。
实现交接时各门为NOT RUN；实际结果如下，编译/源码审阅不计运行通过。

运行生成物目录：`/Volumes/App/codex/cell-a0-exact-saved-20261029/`。

## 本片实际证据

独立Astra高档完成设计、预算公式和12生产源审核，后续指纹/差分在生成物review/。
Sol低档QA编译Core/Native/Wasm通过后执行9个精确Core、Native与真实Chrome公共case
各1，通过精确身份、缓存重新授权/源I/O、费用/取消/Drop不退、坏回包、底层token等门。
正式Provider涵盖Saved N/Author tail、实际anchor/原SavedAPI对照、发布后旧job冲突与
新job旧N、独立ReadOnly缓存后writer改HEAD拒绝、known-retired历史N读取及新Provider重开。
Native文件路径/内容hash与history/catalog/cursor纯度均核；Web为真实IDB，不冒OS或浏览器reload。

首次Chrome暴露新idle误判：Web成功创建保留creation_publication恢复定位信息，不能当成
未决publisher。仅删除该存在性Busy条件，保实际lane occupied/uncertain/sealed、unknown、
RecoveryRequired/PR/前后authority。未清恢复上下文或改writer；原失败profile/log保留。
修后仅重编Wasm并新profile复验通过，原Native None分支及Core假Port按精确范围继承。

A0-1原6项精确回归通过。旧resource_read默认目标编译通过，但其首项fixture在旧create
处Unsupported，尚未进读取主体，其余4不执行；创建函数和整个旧测试文件与3128b08c
逐字节相同，证据review/legacy-fixture-baseline.md，不能将旧5功能记绿。
新增独立正式Provider旧None路径case在Native/真实Chrome均通过：预cancel+max0优先
Cancelled、仅ContextL-1及仅request.maxL-1各BudgetExceeded、随后正常exactN/anchor字节
一致与纯度不变。只运行新增case，原完整case不重复；覆盖仅这些None路径正负例而非旧广包。

真实issuer PolicyRule撤权未直接注入；fake原Port动态拒绝和不变PolicyEngine源码路径
分别记账。没有进程冷开、GUI/视听、消费者、容量或GC通过。所有input/work/stage/resident
数值是收费/保守输入投影，Storage returned仅API成功返回量，绝不冒OS物理IO/真实CPU/RSS。

证据索引为本批根qa/functional-summary.json；Core9+完整Native/Web2+独立旧None
Native/Web2+A0-1的6项共19个去重case。首次红与scope继承、编译夹具小修均留raw，
最终静态门与提交由主线同阶段登记。P5只更新已审旧SourceBinding并登记新volatile holder，
Role/wire不变，root_coverage=BLOCKED、deletion_authorized=false继续保持。

最终静态门已通过：Rust fmt、current-format、portable 32组及P5 inventory。codec仅将原read的
校验体抽成精确绑定helper；12项保护中另9项原literal不变，新增helper的身份比较、raw读取、
三处取消检查与旁路负例纳入第32组。P5 holder闭集15→16与登记同步，3个定向回归含
新增缺失/重复/未知holder拒绝通过；原CAS探针不重复。check_docs与diff检查通过。
原format和holder首红均保留，最终收据见qa/final-format-updated-results.json与
qa/final-holder-results.json；这些静态门不增加产品运行范围。
