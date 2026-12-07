# Reference 正式 ImportResourceGraph 最小闭环设计

日期：2026-11-01。设计已按Reference v4当前基线实施，并通过真实SDK导入、编辑、运行、保存与新进程冷开的限定Native验收，见[阶段证据](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-storage-g1-2026-11-01/README.md)。审查基线 `/Volumes/App/worktrees/3dc9/Cell`，分支 `file-storage`，HEAD `1160f2608e2222b73179ef1099caefb5ddb46eef`，当时未提交G1/Pin候选与契约修改保留。本文是实施合同，不替代验收收据；其它领域未登记的profile不因此变为支持。

遵守[存储类型解耦](storage-type-independence-contract.md)、[内存权威与持久化](project-memory-persistence-contract.md)及[输入与命令](editor-interaction-command-contract.md)三项契约。本片是[通用G1设计](blueprint-storage-generic-mutations-design.md)被真实SDK运行暴露的必要导入前置，完整G1仍须公共字段、实际运行、保存与新进程验收全部通过后交付。

## 结论与范围

首红是真实生产缺口。`qa-sdk-reference-second/1-parent.log:799-800`：`generic_sdk_reference.rs` 在 `prepare_function_package_import_retained → begin_import` 收到 `unknown field format`；Reference3 HEAD 被 legacy `ProjectHead` reader 解释。只修该解析或 capability 不能闭环。

最窄正确路线：复用原 Session、ImportRun/SealedImport、通用图校验、Reference capture/ticket/task、ResourceTopology、Reviewed accept、现 WAL/Undo/Redo/Save；增加可重放的通用导入输入证明、精确资源引用和多 role 内容闭包。DomainFull 是已有 owner 的正文替换，不能冒充创建整个资源图。禁止新 Session、seed 项目、写 HEAD、清历史、降低验证、按库名/函数名分支，或导入专用落盘回读后再安装作品。

本工作是既有 Reference 资源能力补齐，范围确实包含新资源的依赖/auxiliary blob/历史来源，不是存储引擎重设计。G1 不能把真实 LibraryCall 的闭包删除后宣称通过。

## 可立即分工的三接口

1. **Reference staging source capture/validate**：`import_staging.rs`。保持公共 ImportRun/SealedImport 为不可伪造 Session 内 handle；内部原 RunState.head 改为明确 source variant。Reference source 保原 Session binding、project/principal、LiveSource、完整 edit cursor、state/config/policy generation；绑定已捕获来源，不能事后重新采当前 cursor。Legacy 实现如仍存在可保留自身分支，Reference 严禁借 legacy HEAD。staging 清单是保留材料，不能成为作者权威。
2. **通用图计划与 Reference reviewed carrier**：`import_prepare.rs` 抽出无发布的图 planner，输入冻结 ProjectResourceState、原 request/CID、Adapter 列表、验证过的 blob 只读来源、graph、时间/预算；输出 ChangeSet、分配表、已验证 canonical roots/bytes、内容及完整引用证明。`reference_resource_prepare.rs` 捕获原 ticket/task，完成后继续原 Reference candidate。`prepared.rs/open.rs/web_session.rs` 包装现 ProjectPreparedSessionEdit + seal + imported-assets preview；不能构造 legacy PreparedProjectCommand 或走 legacy apply。
3. **Generic import topology proof + replay**：`reference_resources.rs` 与 `reference_format/{schema,load,save_witness,history_ledger,save_replay}.rs`。沿 ResourceTopology 新增通用 Import allocation/source proof，按原候选输入及确定 ID 映射重建、比较完整 candidate 和正反 Diff；事件进入现 history 与 publication，不新增导入历史系统。

Core owner建议拥有上述 project 文件；领域 owner单独拥有 `editor/blueprint/src/function_package_adapter.rs` 及其 readonly working-state helper。format registry/ADR/docs 由 root 整合。QA继续唯一 Cargo 调度。

## 源码证据与不可跳过的缺口

| 位置 | 当前事实 | 必需补齐 |
| --- | --- | --- |
| `project/src/open.rs:1983-2070`、`web_session.rs:1966+` | port直连legacy staging/prepared | Native/Web同一Core Reference route |
| `import_staging.rs:120-136,196-226,229-280` | RunState持久legacy ProjectHead，begin读publisher.head | 明确Reference source；小根/lease核对，不能旧codec |
| `import_staging.rs:318-383,435-470` | stage/seal/validate反复读取刚写对象 | 同任务已验证字节保留与复用；不能新增导入回读循环；已有公共persist回读另记S3-P |
| `import_prepare.rs:48-909` | 通用身份/来源/adapter/blob/引用/权限验证已存在；最后装legacy prepared | 抽共享planner，保所有现不变量 |
| `reference_capabilities.rs:421` | import_resource_graph=false | 生产闭环后按Adapter/权限准确暴露 |
| `reference_resources.rs:928-936` | topology名单无Import | 增加同一producer路由 |
| `reference_resources.rs:1082-1090,1183-1186` | 禁catalog.dependencies、禁working references | 替换为完整通用引用验证，不是删除判断 |
| `reference_resources.rs:1146-1161` | Full image上界仅Create/Duplicate | 用通用Import输出证明及已预留上界 |
| `reference_resources.rs:431-508` | cold rebuild只有Create/Copy/lifecycle | 同一导入planner的冷重建入口 |
| `reference_format/schema.rs:288-297,314-328` | Allocation仅Create/Copy；topology无原graph | 新通用Import proof |
| `reference_format/load.rs:1743`、`save_witness.rs:213` | active及Saved source拒所有dependencies | 在作者/历史/Saved统一验证有界闭包 |
| `reference_format/load_save.rs:298` | Saved revision仅一个content blob | 通用role/hash/len集合与auxiliary可达闭包 |
| `reference_resources.rs:351-385` | current_revision由SparseSaved选择归一化 | 新Imported Accepted不伪造Saved；精确目标revision仍独立保留 |
| `editor/blueprint/src/function_package_adapter.rs` | 未实现persistence_descriptor/open_working_state/canonical_image_bytes | 领域提供现接口上的readonly Full root/codec；Core不识别包名 |
| `prepared.rs:70-86`、`open.rs:2109+` | Public prepared仅Local legacy/Remote；Applied分支expect last_publication | Reference carrier及真实accept结果语义，不假装已publish |

## 通用导入证明与格式判断

现 schema 不足以证明 Import 原因：ProjectCommand 仅有 destination，无法从它重建候选 source body、bindings、package_saved_images；现 ResourceContentProof 仅 owner/revision/content，且非Copy必须空。因此不能宣称本改动完全无格式变化。

建议最小模型：`ResourceAllocation::Import { manifest: ObjectRef }`，manifest 为严格的通用导入输入对象；Role/上界按其实际作用登记，不把它塞入某个领域 delta。manifest包含：

- 原项目/command ID/cursor对应的binding，原输入graph摘要；版本/schema必填。
- 每候选key/kind/path/name/tags及原document的RawBody引用；候选bindings完整保留，含Existing/Candidate/CandidateRevision。
- package_project、package_sources中的原asset/optional revision，package_saved_images的原revision/hash/document及blob role表；不能用目的项目当前版本代替原精确来源。
- 每staged blob的hash/len/role及关联候选，封闭完整集合；run handle及principal授权不从持久manifest复活。
- 由原CID namespaced generator确定的asset/revision映射；每次恢复独立复算，不信载荷给出的ID。
- 原blob读取/校验材料和领域canonical output/历史image的引用；每条都应进入通用对象闭包、history ledger、pending保护及后续GC根。

Reference event沿用ResourceTopology，source仍为FrozenResourceSource；manifest补充“外部输入”，不是替代原作者来源。Before/after metadata、owners/images、完整正反Diff均保留并相互校验。

**已锁格式决定（root 2026-11-01确认）**：统一Reference v4，现全局VERSION/ObjectRef/Head/Bootstrap/Manifest关系一致升级；不增加v3兼容reader或迁移器。新增严格ImportProof typed role，控制元数据上限1MiB，正文/辅助块使用RawBody refs；不提高任何现有cap。Blueprint正文、差量、Pin及Diff各自保留当前版本，不机械升级。同步strict codec、format registry、ADR与负例。导入内部子阶段通过不代表G1交付，继续完整真实SDK公共字段/历史/保存重开/平台门。

## Staging 与准备的具体语义

begin阶段只验证writable/import permission/原revision并捕获当前作者source；不改变作者、history或Saved。原port只显式提供ProjectRevision，Reference必须在begin同时捕获edit cursor，之后prepare/apply始终用它，防止相同published revision下隐式换成更新作者基线。

Reference source要区分逻辑LiveSource和物理ProjectionSource。后台覆盖/发布可能改变HEAD或CAS投影而不改变作者cursor；不能机械要求物理HEAD永远相等，也不能把新投影混到旧已编码plan。复用原maintenance ticket/physical capture规则，在同一逻辑来源下续接并重投影，作者来源改变则stale拒绝。

stage按原chunk/total/count限额计所有尝试和dedup，校验hash/len并持有不可变bytes或已验证受保护来源。新写对象使用后端可靠写入保证；已存在但不可信CAS对象才做有界验证。seal冻结完整集合，无作者accept。prepare只读，无manifest/CAS/HEAD写；暂存material允许引用之前的stage输出。

planner保留现全部校验：path/元数据/图数/引用数/descriptor/总字节限制，candidate及retired identity碰撞，所有Adapter唯一匹配，源精确pin及package remap，未知binding/外来blob/unreferenced blob拒绝，role唯一/hash/len，跨块validator，领域commit与references/relations，existing目标权限与可读版本，完整dependency diff，历史和pending准入。冷恢复调用同一语义内核与等价blob源，不复制第二套业务规则。

Canonical roots和body由同一次prepare产生并保留；Full image与预览消费它。不能prepare验证后再落盘读回重建同一作者Root。预算先给可证输入/Adapter输出上界；按实际metadata/bytes/references/hash/remap/codec及proof闭包计费；不得仅用已经分配出的结果长度事后补准入。

## Accept、结果与原CID

Reference carrier建议是现 `ProjectPreparedCommand` 的内部新variant，包含原 `ProjectPreparedSessionEdit`、seal/原import binding、imported-assets preview、原结果查询材料。公开调用方仍可走prepare_import_graph/apply_prepared，GUI/CLI/Agent共用，不另开作品命令。

apply在原Session内先检查完整binding、cursor、policy/config、principal/权限、seal状态及预算；原candidate被原子安装为Accepted，seal在同一不可失败安装段转Consumed；一次确认一个history entry。不能先消费seal再因可预见验证失败丢材料。结果必须表达Accepted而非凭旧ProjectCommandStatus::Applied承诺发布；若现公共返回type确实只表示durable，则必须扩充/映射到现ProjectSessionEditResult，而不是伪造last_publication。兼容调用点要明确更新，不用测试中Applied断言驱动错误实现。

保留原CID和查询binding；重复apply不得生成新CID或新asset。Unknown沿原author result/原publication ticket核实。仅取消未接受run；Consumed、pending、Unknown不能被retire误判为“HEAD未动所以未发布”。取消仅失效handle，保守保留objects，且不产生作品history。

## 依赖、原版本与 Saved

Reference现no-dependencies profile必须由有界、精确dependency验证替代，覆盖accepted source/candidate、typed公共字段、Full、历史回放、Saved witness、当前查询及冷开。同一完整canonical root的referenced_assets与catalog edges严格一致，完整asset/revision/project/contract来源由Adapter验证；不能按裸库名合并。

函数包只读不等于无持久作者：Adapter提供正式Full工作根，operation schema仍空；archive chunks由通用blob角色表保留，不把159792B archive嵌入蓝图节点，不在Core写特殊解码。领域验证archive结构及契约，Core拥有hash/len、身份、访问权限与引用生命周期。

目的图中的精确revision是不可变导入材料；其存在不代表目的项目已Saved。Import Accepted保持新owners dirty及SparseSaved未选择，原source真正Saved证据独立保存。`normalize_known_pins_from_sparse`不能抹掉immutable revision库或精确引用闭包。

首次Save选择冻结版本N，保留每个revision全部blob角色及精确依赖；N后继续编辑M时ACK只确认N，不能覆盖M。是否复用导入时预分配的revision必须按现Save的不可变身份语义证明，不能为保旧QA的preview.revision==Saved.revision断言强行填Saved。QA应从真实Save结果取得source精确revision；不可改成虚构pin。原包与后续复制包的exact revision映射保持可追踪。

Saved、source/target revision和所有chunk都进入同一对象保留集合，Undo导入移除活动资源但不能释放Redo需要的包；Redo恢复同asset/revision/image/Pin身份，不重导入、不重分配。若已有Saved仍保留该资源，则Undo作者与Saved选择按现历史合同分别表达，不能借Undo清Saved对象。

## 原内存权威与故障边界

Accepted→RecoverySynced→Saved分开。作者查询/显示从原内存root出发；staged manifest、CAS内容、HEAD不得成为最新UI中转。冻结N材料进入原publication；N写失败保留作者/history/seal保留责任，必要背压，禁止回滚为磁盘状态。Unknown保留所有原材料并查原任务。恢复仅接受有效root/log，不能扫描import目录猜成功。

与pin_budget_design已对齐：真实BP候选是新external sourceAsset/revisionNone/source_accepted=false；仅package有真实Saved来源。正式Import确认才创造目的Accepted事实，不借空Source.bp Saved捏造来源。现ObjectBatch.persist的公共readback仍属S3-P已知限制，此设计不顺带删除；但不得新增import专用readback链，也不得将其作为UI来源。

## 实施顺序与退出门

A. Core抽共享图planner和source binding，补Reference carrier/原capture接线；未完成前cap保持false。领域owner并行补不可变包Full descriptor/root。

B. 通用Import proof/schema与ResourceTopology producer/replay，完整dependencies、multi-role与immutable revisions/closure一并接线；不以只导入空资源先绿关闭G1。

C. 按风险跑Core与领域测试，唯一QA调度Native/wasm；然后真实159792B包及LibraryCall图正式导入，保存、新PID冷开、继续title/enabled/move、Undo/Redo。第二个同形不同名SDK输入必须无需改生产存储源码。

必须覆盖：stage/prepare纯度，same published revision但cursor变化拒绝，foreign session/principal/seal，缺chunk/错hash/len/重复role/额外blob，missing exact source/篡改contract/错误revision，完整dependency Diff，预算先拒原子性；Undo/Redo后完整IDs与bytes；Save N/edit M；失败/Unknown/关闭保留原作者与原票据；accept前/后崩溃及新PID恢复。Native/Web后端、编译/运行/GUI/视觉分别记录。

600/700长历史cold和S3-P回读/队列全合同不因小SDK导入通过自动关闭。本文只给设计，全部实现、格式选择和运行结果仍需owner及root复核。


## Root锁定后的具体字段合同与消费者映射

以下字段以当前未接线 `reference_import_proof.rs` 草稿为命名依据；字段不得凭默认值补猜。所有新的持久struct/enum使用deny_unknown_fields，canonical编码与长度先验，nullable字段要求key存在（可使用现required_option）。

| 结构/字段 | v4含义与校验 |
| --- | --- |
| `Role::ImportProof` | 独立typed角色，Envelope/ObjectRef.version=4，project为目的项目，1MiB上限；不能按RawBody/Value叶解释 |
| `ResourceAllocation::Import { manifest }` | manifest只允许同project/version的ImportProof；拓扑原命令必须ImportResourceGraph，非Import不得声明此allocation |
| `ImportProof.schema_version` | 严格1；外层Reference v4与proof payload版本分别核验 |
| `project, request_binding` | 必须等于真实项目及原Author request完整binding（含CID/cursor/principal/destination/flags等）；effect source必须与原cursor一致 |
| `assets[]` | 1..剩余活动owner名额，key唯一；保存原顺序，不为排序改变领域输入语义。每项key/kind/path/display_name/tags/document/blobs/bindings必填 |
| `assets[].document` | 原source descriptor的完整RawBody引用；不是输出canonical body，不得被输出替换。输入descriptor限制沿现import planner |
| `assets[].blobs[]` | 每image内role唯一且不是content，完整RawBody ref，必须来自staged完整集合 |
| `bindings` | 完整slot→TargetInput（Candidate+key+pinned；CandidateRevision+key+source_revision；Existing+完整ImportAssetIdentity）；未知/缺key交同planner拒绝 |
| `package_project` | 必填可空；Some才声称精确package项目来源，None不可猜当前项目 |
| `package_sources` | key必须属于实际候选；源asset/revision完整保留，revision是必填可空；不是源作者已接受证明 |
| `package_saved_images` | key属于有合法source的候选；每源revision唯一、归属核验；hash等于原document字节摘要；每项原blob角色完整，不以当前Saved替换历史Saved |
| `staged[]` | 按digest严格递增、无重复；完整typed ref与所有候选及历史image实际使用auxiliary引用集合相等，不允许多余/遗漏/同digest不同len |
| `allocation` | keys精确等于候选key集合；以原CID按现import/asset/key与import/revision/key独立重算；历史revision映射也由同planner按原来源确定，不信caller ID |
| `ReferenceImportAnchor` | head仅保守持久保留锚；published_revision/cursor/state_epoch/accepted_ordinal用于诊断与原来源核对，不是cold可恢复授权 |
| `ReferenceImportSource` | LiveSource+PhysicalReadCapture进程内信用；validate还须在调用方原锁内核registry session/principal/权限/lease/policy；物理观察不得代替语义source |

原Author request目前仅携ImportResourceGraph.destination。proof摘要因ResourceTopology allocation被原event、history及WAL牢固引用，是完整外部输入因果的一部分。carrier/结果缓存还必须保留 `(原request binding, proof ref或等价graph digest, run binding)` 的同一绑定，拒绝同CID绑定不同graph；不能只比较destination后把另一份图当成原请求重试。不得允许调用者自制此绑定或从proof构造可submit token。

| 消费者/文件 | 必须处理的新增边与校验 |
| --- | --- |
| `reference_format/schema.rs`, `db` Bootstrap/Manifest生产常量及format registry | 全局v4一致；新Role、Import allocation；旧v3严格拒绝测试；独立领域版本保持 |
| `reference_import_proof.rs` | freeze/validate/reconstruct共用shape计量；原输入metadata与RawBody refs，deterministic allocation；不能把构造成功当领域验证成功 |
| `import_staging.rs`, `reference_import_source.rs` | 原run/seal/原source；取消与Consumed/Unknown保留；冷材料没有live授权 |
| `import_prepare.rs`, `import_package_sources.rs` | 唯一共享planner；原raw source与canonical output分开；精确Saved remap、权限和领域关系完整 |
| `reference_resource_prepare.rs` | 原ticket/cursor/policy/config；预算及原input携带proof；同一次prepare保留roots，source witness与import source同时有效 |
| `reference_resources.rs` producer/rebuild | 新图candidate、完整dependency与多role；同planner重建；Full image上界来自真实Import规则；source/output证明不可偷用Copy含义 |
| `reference_session.rs`, `session_review.rs`, `prepared.rs` | 新carrier只包装原review；preview/requirements/result binding/Consumed与Accepted原子；支持同CID结果查询 |
| `open.rs`, `web_session.rs`, 现remote/Host match调用方 | 相同Core route；Accepted与durable Applied清楚；不expect未发生的publication；原outcome ticket可查询 |
| `reference_format/declared.rs` | ImportProof用具体typed decoder；declared byte-valid不等于语义或完整closure-valid |
| `reference_format/history_ledger.rs` | Effect→ImportProof强边；ImportProof→所有source documents/saved docs/chunks强边；相同typed ref逻辑去重；原FrozenResourceSource仍单独完整保护 |
| `reference_format/load.rs` topology_entry | 校验request/source/allocation/proof；验证shape与预算后读原input，同planner重建，比较全部metadata/owner/image/dependencies/Diff；不能只信after image |
| `reference_format/load_entry_reuse.rs`, `load_domain_full.rs`, runtime/domain路径 | 有依赖root验证同一actual references，原验证cache绑定source/schema/adapter；不因已打开而跳过新Import cause |
| `save_witness.rs`, `load_save.rs`, `reference_save.rs`, `reference_selection.rs` | 精确Saved及多role、历史immutable revision闭包；新作者无Saved不变；Save N不可覆盖作者M |
| `save_replay.rs`, resource archive与Undo/Redo | 原topology前后端点方向正确；proof/source材料在Undo与Redo历史内保留；不生成新ID、不重导入 |
| pending/reservation/publication/retention/GC | proof及全部依赖作为同一任务冻结材料保留；Unknown不释放；无任何新cap或旁路删除；history trim后仍受Saved/读者根保护 |

## 独立领域coder的精确接口清单

文件所有权仅 `editor/blueprint/src/function_package_adapter.rs` 与可新增同目录readonly工作根模块/测试；不改Core和SDK包正文格式。

- `ProjectDomainAdapter::persistence_descriptor()`：已有函数包codec身份与当前版本、新readonly working schema、`operations=&[]`。现Core descriptor要求delta_version/max_delta_bytes/max_paired_diff_bytes正数，填受控非零合同不等于提供delta操作；validate_persisted_delta保持显式Unsupported。
- `working_state_schema()` 与 `open_working_state(asset, bytes)`：只创建经过现strict package descriptor codec校验的不可变工作根。构造缓存canonical bytes/encoded bound/retained metrics，不读磁盘或执行guest，不重新分配asset身份。
- `canonical_image_bytes(asset, bytes)`：复用现严格descriptor decode/encode规则；验证实际返回length/capacity上界。canonical的是descriptor，archive chunks原字节在独立role中保留。
- `ProjectDomainWorkingState` 必需方法：schema、encoded_size_upper_bound、encode、referenced_assets（包自身无跨资源依赖时空slice）、prepare_action/transition显式Unsupported。不得伪造空成功delta以“只读”通过验证。
- 预算方法：`preparation_metrics()`、`working_state_open_upper_bound()`（需要时保守open-budget hook），依据真实descriptor中的字符串、目录、声明、chunks数组实际shape，先预付再分配。不可硬编码本次QA库名、函数数量、159792字节。
- 保留现 `prepare_import_document` / `prepare_package_document_with_sources`、`validate_document/validate_commit`、`begin_import_blob_validation/validate_import_blob`。descriptor root有效不代表archive实际chunk或跨块hash已验证；后者必须仍在正式Import blob validator完成。
- 原create_document/apply_action保持不可变拒绝。此工作不增CreateLibraryCall语义；LibraryCall创建仍属原G2，G1使用正式整图Import前态。

## 未接线proof/source草稿独立审查（2026-11-01）

当前review是源码检查，未运行；问题须在正式接线前修复或用调用方明确封闭证明。

1. `reference_import_proof.rs:274+ reconstruct` 在clone package_sources、collect staged map、构造Vec/克隆bindings/tags时没有自身结构预付。read_mixed_raw的费用不覆盖这些metadata；freeze的作业费用不能传给冷恢复重用。先按decoded proof的受控shape预留work/stage/resident，然后构造；必须保证validate原request/project先于I/O，可用私有ValidatedImportProof carrier。
2. `validate:174-233` 目前未显式校验staged恰等于全部实际auxiliary引用集合、每image重复role、package_sources/package_saved_images未知key、历史revision重复。共享planner最终仍要核，但reconstruct之前需先限shape，防止先克隆/读取后拒绝。
3. `package_project: Option` 默认Serde允许缺字段；按v4严格合同改成必填可空。新增嵌套ImportAssetIdentity.revision同样避免缺key自动None的语义歧义，不重写无关旧DTO时可新建proof专用严格identity DTO。
4. `reserve_graph` 在支付work前遍历任意graph；应先O(1)数量门、每行有限预付work或原输入scan预算，再计shape。冻结前须验证现existing+new <=16，而非只graph.assets<=16。allocation clone、BTreeMap节点、keys集合及format派生缓冲也明确纳入费用，不靠未解释65536常数兜底。
5. 1MiB proof与16384 import refs不改变Reference cap：`history_ledger.rs:138` 每fact最多512边；`load.rs:4171` 普通WAL最多512 new objects。G1最窄先按原cap交集预检且给事件其它对象预留位；不能把proof当叶避开fanout。将来内部ledger分组只解决ledger，不自动解决WAL上限。
6. source草稿采用PhysicalReadCapture是正确方向；原state_epoch确实覆盖adapter replacement（history.rs:627）。调用方仍须重验registry session/principal、权限、lease和policy。observe仅小HEAD/Bootstrap来源信用，不能当CAS存在或作者合法证明；同lane ACK可接受，但已编码ProjectionSource不得悄悄换根。
7. `ImportProof`应该保存原输入而非现输出；current refs满足这个方向。allocation中历史revision的映射由冷planner复算；冷material不得把run_id/seal补成一个live能力，哪怕类型构造函数是pub(crate)。
8. 新Role的declared decoder、history强边、load的actual proof读取、save/retention可达性全部完成前不能开capability。proof.validate返回Ok不代表Adapter archive/来源/权限或Saved闭包已验证。

9. cold读取长度需在I/O前按原导入更窄边界检查：普通descriptor单份2MiB/graph16MiB、package source context64MiB等；RawBody的512MiB外层cap不能替代这些。原package_sources会克隆正文/descriptor及declared引用，抽planner后这些费用也必须预付，不能只付proof结构。
10. **权限与Undo/Redo必修**：`history.rs:2193 referenced_state`只理解SetAsset/SetRevisionRecord；`:2222 check_reference_changes`只看SetWorkingCopy。Reference finalizer把partial operations收束为ApplyResourceTopology（reference_resources约855-895），因此只沿原authorize_history_change_set并不足以重验新依赖图。应从topology选正/反catalog endpoint构造实际目标视图，再对相应body transitions的target roots使用统一validate_domain_reference_list（asset.view、active、kind、exact revision owner）；删除方向还核remaining active references无悬空。不能只加bodies循环却继续读错误catalog。补“导入成功后撤销目标资源读取权限→Redo拒绝且作者/history不变”与Undo移除目标闭包回归。
