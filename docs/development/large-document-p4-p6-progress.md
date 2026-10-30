# 大文档 P4–P6 批准计划与进展

## 当前接续入口（2026-10-30）

用户认可按当前新格式的 600～700 节点蓝图重新组织交付，并要求文档格式归一、
不做旧文档格式兼容。设计文档完成后，用户于 2026-10-30 授权实施，当前启动 S0 基线；
新增局部拓扑、持久页和回收能力尚未交付。
当前设计见[700 节点编辑与存储设计](../architecture/blueprint-storage-700-design.md)，
执行顺序、代码所有权、指标与状态见[实施计划](blueprint-storage-700-implementation-plan.md)。
后续按 S0 基线 → S1 局部变更 → S2 属性回显 → S3 持久页与恢复 → S4 保留与回收 → S5 最终验收。
必要的 Blueprint 属性回显与 GUI 验收前移；通用 Preview/渲染优化仍不在范围内。

下文保留各阶段当时的历史事实，不再作为当前 NEXT 清单。A0 reader、P5 登记/oracle、
P6 工具均复用，不能冒充生产分页、安全删除或性能达标。第 16 节的 D1 NOT RUN 是 G0
时点状态；当前 D1 已集成至 `d7d6913c`，限定测试通过与长历史冷开未通过见
[集成收口](domain-full-d1-main-integration.md#快速安全收口)。新设计不将该已知失败记为通过。

## 原批准基线与进展记录

2026-10-29。批准源码基线：`cb2e7972`，checkout `/Volumes/App/worktrees/86d3/Cell`，
分支 `codex/large-document-p1`。合同编辑开始时 git status 为空。该基线已包含蓝图界面 V3，
本次没有重跑历史验收；V3 的限定 Native 交付及 Web/其它能力边界见
[交付记录](blueprint-ui-workflow-v3.md)，正常能力仍按[R4 矩阵](large-document-p3-r4-capability-matrix.md)。
本页是本次批准计划和首片启动账本，不是 P4/P5/P6 完成记录。

## 1. 已批准顺序与边界

先同步并独立提交本次合同，再按文件所有权并行 P4-A0、P5-A 只读准备、P6 外围证据账本；
共享 Core 一次一包，R4D/E/F 继续分片。根本约束见
[实施计划](large-document-authoring-implementation-plan.md)与
[设计](../architecture/large-document-authoring-and-storage-design.md)。

A0 Full reader 可提前，不再等待整体 R4。A1 生产 Blueprint 页仍依赖相关 R4D producer、
稳定 Node/Pin/owner、精确 Saved、原 CID/Save tail/恢复与读取权限，以及 A0 协议；具体
新 role/version/格式映射先审。B1 专门接 R4C 的 Catalog/Folders/Archive 三层根，B2 按域接
相关 R4D/E/F，C 从 A1 起逐消费者闭合；D0/D1 容量仍需相关 R4E 与所有必要消费者。
P5-B/C reader/维护与真实删除门不因准备提前而开放。P6-core 与 P6-gui 分账，final 仍要求
两者及 P4/P5 前置闭合。GUI/属性/渲染当前后置，PreviewDocumentSync 继续暂停。
三条 prep 首片后，R4D 下一唯一 Core 写包记为 NEXT：受限普通独立 Blueprint 的 title/enabled
及 scalar value；须核正式 producer/codec/历史与保存恢复，不按 descriptor.property_set
名称盲放 Library/Shared 或其它属性能力。该片尚未实施/验收，不改变当前能力。

当前 Blueprint 正文 32 MiB、单 delta 4 MiB、正反 Diff 8 MiB 不变。100 MiB 总项目含附件、
单正文、canonical 导出、大值和媒体是不同目标行，不能提升一个限额便声称容量全开。
本批不新增 writer/格式/配额/容量/真实删除，也不把只读准备记为生产页/GC 完成。

## 2. 三条首片与当前状态（初始均为 NOT RUN）

| 首片 | 实施边界与产物 | 后续片 / 明确不计入 | 当前状态 |
| --- | --- | --- | --- |
| P4-A0-1 ConfirmedAuthor Full read job | 仅原 author_root_lease 当前已有 working_copy；复用原 Session 和权限，每次核旧根授权/lifecycle；单调累计请求/逻辑字节/max_full_bound，同步 materialize 前后观察取消；受限API且未接生产消费者 | A0-2 再做精确 Saved 与更多来源/消费者；首片不新建 Saved 凭证/wire，不宣称物理分页、同步中途取消、精确实际 encode、生产页、容量或 GC reader 保护 | PASS（A0-1接口片）；Core6去重门、Native与真实IDB同case及wasm编译通过；生命周期替换按实际能力分账 |
| P5-A-prep1 当前 inventory / 只读规格 | 当前 22 Role / 21 typed、边与 holder 静态 inventory；可选真实 Native CAS 单 ObjectRef 字节探针；列 retained union/oracle 正负例规格与报告字段 | root_coverage=BLOCKED、deletion_authorized=false；单对象 hash/type 探针不等于闭包展开、全根覆盖或 P5-A 完整退出；P5-B/C 与真实删除继续关闭 | PASS（只读准备）；11回归、登记及两Ref Native探针通过；全根walker/oracle仅规格，覆盖仍BLOCKED |
| P6-prep1 外围证据账本与 validator | 定义 gate/候选/输入/构建/artifact/测试/执行/后端收据、继承/影响分析与状态；只读验证结构/关联和明确请求的现有字节 | 不执行命令、不认证构建来源；历史 binary 只有 recorded hash 无 actual file 时 artifactBytesVerified=false；不改旧 verifier、不把账本准备称 core/gui/final 通过 | PASS（准备工具）；13项定向回归及合成/历史样本CLI通过，非P6-core/gui/final |

OperationContext 当前为 cancel/priority/byte_budget，没有 deadline；deadline 是目标能力，
首片标 NOT_SUPPORTED。全局预算目标含 work/I/O/pages/dependencies/decoded/resident/temporary，
A0-1 仅报告自己实际可观测的计数，不能以估计 bound 冒实际物理/encode 成本。
未来 A0-2/A1 的 source/anchor/作业累计预算与取消目标见
[根读取合同](../architecture/document-root-read-contract.md)，实际调用者门见
[十类消费者清单](p4-document-reader-checklist.md)。

P5 当前 anchor/R3 fact/detail 已实现，当前图及真实删除缺口见
[生存期合同](../architecture/project-object-liveness-contract.md)。prep1 不复制 HistoryLedger
作独立 oracle，不以 generic 字符串扫描、HEAD 前后相等或 writer lock 证明全图/reader 安全。
未来 P4 role/schema 必须继续登记，未知/缺块/身份冲突/不完整 lease 均阻断删除判断。

## 3. 证据、继承与候选核验

外围账本关联输入快照 → 构建原命令/工具链/profile/features → artifact hash/实际字节核验 →
测试 binary/精确名单 → 执行原日志/退出码 → Native/IDB/CLI/GUI 收据。分别记
inputs_verified、executed、functional_pass、runtime_pass、gui_pass；缺证据维持
NOT RUN/BLOCKED，记录 hash 不等于读过 artifact。旧工具保持
[既有窄职责](acceptance-candidate-verifier.md)，不运行测试、不认证构建来源或产品通过。

继承必须绑定原候选/收据/断言、当前 delta 与受影响路径、继承理由/审核人及未覆盖轴；
原首红和替代收据同时保留。蓝图 V1/V2/V3 的 Native 局部门不能升级成实际 CLI、真实 IDB、
Web GUI 或其它领域通过。未变化路径可继承既有证据，公共 Input/Command 等变化按影响补门，
不为新 HEAD 机械重跑全部历史，也不自动继承全部门。

性能先冻结硬计数、profile/数据/冷热/机器负载/测量终点与仪器覆盖，再做交错配对 run；
Input/Draft、Command、projection/ACK、flush/CP/Save、read/materialize、前端整窗与
renderer/GPU/present 分层。wall span、逻辑 payload、Storage API 字节、净对象增长、物理
分配、RSS/Wasm heap 分开；缺仪器记 unknown，不能用 bound/成功 payload 冒实际测量。
GUI 回显属于后置 P6-gui；暂停的 Preview/刷新成本如实计入整窗总量，阻塞时保留归因与
BLOCKED，不删慢样本/扣成本求通过，不因此恢复优化。

## 4. 合同提交时状态（历史冻结）

合同覆盖实施计划、设计、root reader、十类消费者、对象生存期、候选 verifier 外围边界及本页。
编译、测试、Native/Web/CLI 运行、GUI/视觉与真实删除均 NOT RUN；本文不将任何未来门标 PASS。
本批运行生成物目录为 `/Volumes/App/codex/cell-p4-p6-prep-20261029/`，合同工作记录在
`contracts/`。静态审查、check_docs/diff 与独立提交由主集成线复核后另记；未提交不冒称提交。

## 5. P6-prep1：证据账本准备工具已验

合同已独立提交`9f878a84`，Sol低档QA的check_docs/diff均通过。首片新增
[外围证据账本](acceptance-evidence-ledger.md)及只读validator，保留旧candidate verifier。
关联原命令/exit/log SHA、候选、artifact metadata/实际字节、逐门状态与限定继承；
保留全部已列失败，不认证未列失败、作者、构建来源或产品通过。

定向13项用例按实际变化去重：r1中12绿及1个根内软链接oracle首红保留；r2修正为
根内允许/越界拒绝并通过；有限JSON浮点解析新增拒绝1e999后，r3补path/strictJSON两项，
其余11项继承原成功范围。合法有限浮点仍接受；不透明引用只核字节，不猜JSON语义。
合成账本和真实C2–C5历史小样本CLI通过，实际导入3门，保留旧失败与unknown/forced退出；
历史artifact缺实际字节时artifactBytesVerified=false。报告的历史PASS不提升为当前候选验收。

运行收据位于`/Volumes/App/codex/cell-p4-p6-prep-20261029/qa/p6-r1/`、`p6-r2/`、
`p6-r3/`；真实样本在同根`p6/c2c5-sample/`。脚本最终SHA为
`8499a19105f288365cc9654db5cf08d9946b6b6e4f0fd11e91e39947d0d683d9`。
本片没有执行账本命令或产品编译；不计P4/P5、GUI、容量或删除通过。

## 6. P4-A0-1：作者 Full 读取接口片已验

[接口与费用说明](p4-full-author-read-job.md)记录本片仅包装原 QueryPort/author lease，
不新建作者、Saved、writer或持久reader pin。只提供既有memory-first-authoring下的API，
未自动接入生产消费者，不另称该既有feature默认关闭。精确Saved/更多来源留A0-2。

Core6项去重门通过：原5项在r3通过，新增原Port生命周期错误传播在r4通过，其余按
新增独立fixture分支继承；覆盖缓存计费与撤权、同步编码中取消、失败预扣、无回退等。
Native真实文件与独立Chrome真实IndexedDB公共case各1项通过；Core/Native/Wasm
no-run均通过。全Rust/Cargo指纹稳定。真实后端验证Full/Source、各额度/取消、读取纯度、
Undo保旧根、Redo、保存、释放Session/Provider后新Provider冷开；不是OS进程或浏览器重启。

原测试仅unwrap外层结果，错误期待reference Discard使lease失效；实际该命令仍Unsupported。
修后显式核command.status及唯一Unsupported诊断，确认cursor/history/catalog和旧正文不变。
真正reference Discard/恢复安装仍归R4F，不能把拒绝调用记为生命周期替换通过。两次测试
编译错误与该oracle首红均保留；原Port Conflict传播由受控Core fixture证明，不冒真实替换。
证据目录为本批根`qa/p4-r1/`至`qa/p4-r4/`；最后`p4-r4/complete.json`为true。

## 7. P5-A-prep1：登记与只读探针已验

[只读准备工具](p5-typed-retention-preparation.md)交付当前22Role/21typed、27份源码
绑定和15类已知/未知holder登记。P4仅新增lease只读getter及cfg(test)构造，主代理审
精确差分后只重绑定session_edit.rs，另26项原SHA不变，非自动接受源漂移。

Sol低档QA的11项定向回归、实际源码inventory及两条真实ObjectRef Native探针均通过；
读取published_commit/checkpoint共2252字节，原隔离QA项目275文件含HEAD的内容hash前后
相等。证据在`qa/p5-r1/`，不启动writer、不沿JSON猜图、不跟随发现边。
root_coverage始终BLOCKED、deletion_authorized始终false；payload语义/canonical及全根
覆盖未验证。独立retained union图oracle尚仅正负规格，不能从字节probe或静态PASS推成
P5-A全图、真实IDB、GC或删除通过。该registry依赖已审P4源码，P4接口片先提交后再提交本片。

## 8. R4D 格式审计补登记

最终current-format首红来自本批开始前已有的蓝图TopologyDelta与JSON解码边界漏登记。
已独立源码审查，按既有内部delta政策最小补3条registry数据；Rust/检查器/匹配规则/
family/配额不变。说明与证据见[连线V2后续审计](blueprint-wire-editing-v2.md)。
当前6项Core及双端reader、P5探针和P6工具绿不替代这个机器门；修后current-format、
docs与diff回执独立保存，原红不覆盖。后续R4D受限属性、R4E引用和R4F接入仍按NEXT推进。

## 9. R4D-P1 受限属性核心门已验

[属性交付](blueprint-restricted-properties.md)及[ADR-0052](../adr/0052-restricted-blueprint-properties.md)
记录title/enabled和Float/Integer/Boolean/Text的严格value三元组、同值proof/ResultOnly、
原NodeDelta/预算/身份不变及能力limitations。Core preview与accept同准入，真实delta仍严格
持久校验。领域oracle4、真实Native/Chrome公共case各1及实际CLI核心链均通过，分别计证据。
CLI同一项目28原CID，三进程均正常close，两次新PID冷开继续编辑保存；保存来源按明确
Published/Selected身份/精确CAS证据分开。测试原红与配方Source纠正保留，不重发writer。

此片当时安排独立提交后继续P4-A0与只读准备，R4D具体新Effect/wire/UI/Scene profile待审；
该历史状态由第16节用户具体G0批准更新，不因后台推进自动启用。真实删除和GUI/渲染、Preview
边界不变，normal_project_ready仍false。下一片源码/预算/lifecycle问题按已批准合同冻结。

## 10. 后续有界完整候选提案（当时待审，现 G0 见第16节）

[架构提案](../architecture/r4d-bounded-full-candidates-proposal.md)与
[实施拆分](r4d-full-candidate-plan.md)已形成Proposed稿，包含DomainFull、受控身份派生、
UI真实父边Slot、Scene无Inline完整root及新profile数值的具体待定项。总体R4D方向已批准，
该记录当时新增持久wire/nonce/root/profile尚无G0具体批准；2026-10-29后续具体批准与实施边界见第16节，不由后台推进自动启用。
文档交付不算实现/测试/Native或IDB通过。已批准的A0精确Saved读取和P5独立只读准备
继续推进，真实删除、GUI/属性/渲染和Preview边界不变。

## 11. P5 声明图独立 oracle 已验

[显式图oracle](p5-declared-graph-oracle.md)只接受完整ObjectRef+context与显式强/浅/弱/
验证依赖及原因。独立算法不调用HistoryLedger或生产walker；不同原因按各自强度传播，
浅后升强/晚到原因重新排队，物理按(project,digest)去重保role别名，长度冲突拒绝。
输入8MiB/node10000/edge50000/visit200000为工具硬前门，不是项目容量开放。

Sol低档QA19项及正反CLI均通过，预算/非法文本在JSON编码前拒绝，失败清空union及
相应计数。正例仅为显式模型1物理对象17字节，不是真CAS验证。源码SHA
5bc6d1998b848cbc851408e62b9e6342f4adba6c6ab01aa594862702a1623fc5，原日志与来源
快照在`/Volumes/App/codex/cell-p5-graph-oracle-20261029/qa/`。生产root覆盖、reader/维护
屏障与删除仍未实现；所有结果固定BLOCKED/false，后续完整walker另验。

## 12. P4-A0-2 精确 Saved Full 接口片已验

[交付说明](p4-exact-saved-read-job.md)记录opaque exact revision lease、当前可信Blueprint
Fullprofile、严格Session PR、两项view/Principal/Weak/idle lane、长期原Budget与只读meter。
原算法通过private storage/budget委托共用，旧None路径保原cold与错误顺序；旧codec read
可逆抽取证明等价，read_raw逐字节未改。费用公式在设计/源码独立审核，drop后仍在job。

Core9、新完整Native/真实IDB各1、正式旧None路径新增Native/真实IDB各1、原A0-1六项
精确回归通过，按受影响分支去重共19。首次Web历史creation context误判Busy修后复验，
原失败profile保留；真实active publisher/unknown/recovery守卫未弱化。旧5个resource_read
fixture在原create入口基线阻塞，不计通过，由新正式None正负例补可执行范围，不修无关旧夹具。

P5登记从27扩为30source证据，已审4处旧helper/注册差分，增加lease/job/meter及volatile
exact-read holder；其余23旧hash不变。knownholder从15增16，仍无生产完整root快照，
覆盖BLOCKED/删除false。A0-2没有新wire/GCpin/生产消费者/分页或容量；后续仍按相关
领域/来源前置推进；此处当时DomainFull G0待审状态由第16节后续具体批准更新，不将持续任务本身视为批准。

本片静态门fmt、current-format、portable32组、P5 inventory及3个定向holder回归通过，
原9项codec保护逐字节保留，新增2helper精确绑定；未知/缺失holder仍拒绝。docs/diff通过，
原format/holder首红和修后收据分别留存，不以静态PASS扩展19项功能范围。

## 13. P6 当前 A0-2 证据导入审计

[账本说明](acceptance-evidence-ledger.md#当前-a0-2-证据的导入边界与后续采集)记录5门最小
抽样，保留6分代候选、136份原文件与4个抽样首红。现有validator只读CLI exit0，独立
复制/冻结hash核验通过；5门仍因原始argv/metadata采集结构缺口而BLOCKED，未补造历史
执行或放宽规则，不是A0-2已验19项功能门被重判失败。原binary历史多代不能拼为最终全测。

本片不改产品/validator，不重跑既有产品绿门或工具13回归；给下一项新执行明确原生
argv+exit、stdout/stderr及path+sha采集配方。全部artifactBytesVerified=false、无GUI/final
升级。证据目录 `/Volumes/App/codex/cell-p6-current-ledger-20261029/qa/`。

## 14. P4 三类生产消费者静态接线复核

[源码复核](p4-consumer-source-audit.md)绑定9ce1a26e的40文件/69符号区间，逐字节核基线。
CLI/Agent分页在Full正文/关系/snapshot之后；当前query context未贯穿正文阶段。Run保完整
冻结bytes和后续exact payload，SavedPublished metadata与交换SavedOnly的current metadata
不同。三链未调用A0 Full job，不能宣称生产局部读取或容量收益。

无新wire的有限候选与作者元数据/外层累计预算前置已列明，未改变既有阶段依赖或接生产；
本片仅静态审计及文档，未跑产品测试/后端/性能/GUI，相关已绿门不重复。

## 15. R4D 完整候选的持久消费者准备

[Effect审计](r4d-effect-consumer-audit.md)绑定9ce1a26e的36文件/64符号段，六变体闭集
及73生产variant命中逐项有源hash。补充明确WAL最后Domain-only路径、Undo/Redo双栈、
旧Settings形状白名单、单delta断言、真实ledger/source边与历史权限重算六检查点；
save_replay/declared通用消费者也须同候选验证。待审提案与计划同步导航/具体清单。

本审计片不新增DomainFull、nonce/root/profile或格式版本；当时G0待审，后续具体批准见第16节。只读审计不替代
编译、核心测试、Native/真实IDB和CLI验收，生产源码未改，既有绿门不重跑。


## 16. R4D DomainFull G0 合同已批准

2026-10-29用户具体批准[提案](../architecture/r4d-bounded-full-candidates-proposal.md)与
[实施计划](r4d-full-candidate-plan.md)，[ADR-0051](../adr/0051-bounded-domain-full-candidates.md)
以`3908fa3e`源码事实收口G0。该状态替代上文当时待审指针；仅合同Accepted，D1生产实现/
编译/测试/Native真实IDB/CLI/保存冷恢复均NOT RUN，不先改当前行为或正式registry事实。

新单基线为VERSION3：refs Envelope/ObjectRef/Head及dbBootstrap/Manifest3，22Role不变。
新Manifest required_capabilities=None、Some拒绝；历史cap2语义/工具可留但不参与新Reference
兼容读取/迁移，旧1/2bootstrap安装前拒绝。按ADR35不加旧writer握手/旧应用验收门，旧材料不改。
领域codec/working schema/RawBody原文/API/IDB等不一律改3。

DomainFull必填完整source、allocation Option的key（None写null）、owner/端点/codec/revision/
creationSaved/全双Diff，无delta，after canonicalFull。原Image/Change UUIDv5身份规则不改；
新增nonce按冻结SHA256域+project16/CID16/authorbinding32/owner16/before16，首16设UUIDv8/
RFCvariant。局部ID共用derive_domain_local_identity，以nonce16+keylen u32BE+ASCIIkey+
ordinalu64BE；UI keys ui/widget/node与ui/widget/default-content，各ordinal0，构造前注入，
仅widget_create需要Some，初始root仍AssetId工厂。完整字节/位规则见ADR，不用Display/as_u128。

Full默认关闭、无upper拒绝，typed优先且Err不可fallback，合法None才经精确Full准入；
prepare/preview/accept同原候选。Core/UI完整reducer复用原apply_action_with_context，原
preparation/Hot/History池不扩，Effect全部持久消费者、权限/闭包/最新proof必须同D1闭合。

D1只开无外部依赖UI Builtin创建/树操作/真实StoredSlot与单property text/name/visible；
properties_set/replace_content/clone/duplicate/paste后置。UI完整双Diff合计1MiB已批，正文原
上限不扩；canonical字节变化而双Diff空必须拒绝，含±0/显式默认/ChildLink序完整见证门，
不改semantics全局eq。Scene参数已批但D1不开Scene/Prefab/fragment，Scene具体root/schema
留D2；normal_project_ready=false/ownerquota、GUI后置/Preview暂停/删除不开。

G0文档由主线独立review、唯一QA做docs/diff后单独提交，随后Core+UI按文件所有权实施。
本节不登记未来执行PASS；生成物 `/Volumes/App/codex/cell-r4d-domain-full-20261029/contracts/`，
实际后端/CLI/故障/性能等收据按D1阶段另补。
