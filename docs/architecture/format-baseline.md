# Cell 当前格式基线

## 当前可编辑工程：`cell-document-project` v3

编辑器与本地 CLI 的文档工程入口创建和打开 `cell-document-project` v3。Bootstrap 与
`cell.document-project.head` 均使用整数 `3`，目录页和文档根使用 `CDP3`，页头版本是独立的
整数 `1`。现有结构作为文档工程的初始基线。桌面、Web 和 CLI 拒绝其他版本与 packed 工程，
不提供兼容读取或离线转换。见[文档分区设计](document-scoped-project-storage.md)、
[Bootstrap codec](../../db/src/document_storage.rs)和[分页 codec](../../project/src/document_storage_pages.rs)。

独立 Program 及 Scene、Prefab、Effect 的内嵌图共用[蓝图拓扑页](../../editor/blueprint/src/document_pages/topology.rs)。
v3 领域图头允许原有紧凑正文或带记录数的拆分图头。后者使用原生角色 4 的有序拓扑组，
内嵌时沿用所属领域的角色偏移。导出的作者正文保持原结构。新读取器兼容原图头，
仅识别整图页的旧版编辑器无法打开已写入拆分拓扑的文档。

### 旧领域迁移接口的退役边界

历史 `ProjectDomainMigration`、`MigrateDomains`、最低 epoch 与旧 opt-in 已退出当前作者接口。
[历史实现](https://github.com/wxohyer/cell/blob/501b7a09/project/src/domain_migration.rs)只用于追溯。
当前格式的事务恢复和 Undo/Redo 仍由 ProjectSession 管理。

### 文档工程的资源导入

资源批量导入复用同一 Bootstrap、HEAD、目录、文档根、索引页和段，正文与附属角色分别进入
同一文档索引。导入事务一次发布新资源的 Author 和 Saved 根，保留其他文档待保存的状态。

原资产元数据增加可选的 `raw_revision`，绑定新导入的不可变资源与目录中保留的 Saved
revision。分页作者文档和既有单组原始正文省略该字段。多角色资源在现有索引的 role `0` 下
使用 16 字节大端序号标记各组。序号 `0` 是目录清单，固定前缀 `CDRM\x01` 之后为小端
`u16` 记录数，每条记录携带 `u8` 角色名长度、UTF-8 角色名、32 字节摘要和小端 `u64`
正文长度。`content` 居首，附属角色按名排序，非空载荷对应后续序号的分块组。读取校验
清单结构、角色和资源的精确 revision，重开、结果确认和段整理沿用现有 HEAD 选根。

当前文档工程中，单组原始正文与清单式多角色正文按各自布局读取。GLB 的 Model、Material、
Texture、Animation、Prefab 及 ImportRecord 领域 codec 保留各自格式与校验；
`ImportDocumentResources` 是会话命令，结果票据绑定正文及各角色摘要。

## 封存对照的 packed 工程

封存对照版本的工程引导与 HEAD 均使用标识 `cell-packed-project`，wire 版本为 1，HEAD 还必须匹配 `packed_v1`。旧标识 `cell-project-refs` 在打开写会话前即被拒绝。控制记录保留规范 JSON，typed CAS 的固定头为 8 字节魔数 `CELLOB\x01\0`、1 字节版本、1 字节角色与 16 字节工程 ID，之后是有界的规范二进制载荷。RawBody 保存其原始字节。对象大小、权限、引用类型、语义校验及崩溃顺序分别验证。见[详细设计](packed-project-format-design.md)。

同一代的 HEAD 同时选择逻辑状态和物理 `pack_index`。小对象共享不可变段，索引页和段都按内容摘要寻址。创建和常规发布计划分别保存在独立位置，以便恢复中断的发布。整理先写完整的新段和索引，取得独占对象租约后核对当前 HEAD、原子换根，再清除已失去引用的旧文件。

## 2026-11-19 封存旧版的 HEAD 读取协议

正式创建写入 `.cell/HEAD.json` 的 `version: 2` 与
`reader_protocol: "object_collection_v1"`。新 HEAD 要求支持该读取协议的程序打开，
旧版程序在读取 CAS 前拒绝该 HEAD。任何发布和 Intent 恢复都要求源、Intent 与结果使用
同一 HEAD 协议。已经存在的 `version: 1` HEAD 省略协议字段，现行 reader 可继续打开、
编辑和保存这些工程，且它们继续写入 v1。自动回收只接受有新协议的 Ready HEAD。
`project.json`、CAS `ObjectRef` 和 typed `Envelope` 的版本仍为整数 `1`。
具体打开和发布边界见[项目引用状态格式](project-reference-state-format.md)。

## 2026-11-06：统一 1.0 基线

> **历史决策范围。** 这一批重置作用于当时的 Reference 等格式；不覆盖后续独立工程容器
> `cell-document-project` 的版本。领域文档、页结构和工程容器各按登记独立校验。

用户当时确认将项目容器、领域作者文档和关联持久化格式全部重置为 **1.0**；当时的整数
wire 字段统一写 `1`，不改为浮点数或字符串。机器登记的全部当前 family 均声明
整数 `schema_version: 1`。当前完整结构成为初始 1.0，读写双方同步采用同一结构；
旧格式 reader、迁移、双写、能力协商和升级回退 API 与实现全部移除，不保留退役壳。

| 格式轴 | 重置前当前值 | 新 1.0 基线 |
| --- | --- | --- |
| Reference Bootstrap／Manifest 投影／Head／Envelope／ObjectRef | 4 | 整数 `1` |
| SemanticDiff | 2 | 整数 `1`，保留显式身份与完整 changes |
| UI runtime | 2 | 整数 `1`，保留当前 runtime 结构与严格校验 |
| 普通 Blueprint standalone descriptor | `delta_version: 8` | `delta_version: 1` |
| Blueprint NodeInsert | `schema_version: 2` | `schema_version: 1`，保留来源／birth／身份约束 |
| Program／Library 及 UI／Scene／Prefab embedded Blueprint working schema | `.v2` | 对应 `.v1` |
| 纯历史对象 WAL header／单帧与 Sequence WAL 物理 magic | `2`／`CELLWAL2` | `1`／`CELLWAL1` |
| 其余已登记领域正文、资源、协议与关联对象 | 1 | 保持整数 `1` 及当前完整结构 |

作者 revision、storage generation、命令 sequence、项目或函数库发布版本、Host ABI
以及第三方格式版本具有各自语义，不属于文档格式重置。各 schema 的身份、领域职责、
必填字段、严格未知字段拒绝、预算、权限、完整 Diff 和恢复不变量仍独立校验，不能仅凭
所有数字相同相互替代。

旧 P1 迁移计划／执行／查询／恢复、capability 协商及升级回退 API 与实现已移除，
对应旧迁移 family 不再登记为当前格式。Reference 只读取当前 Bootstrap／HEAD 选中的
对象闭包，未被引用的旧迁移残留不作为恢复输入，也不被改写或删除。原项目、课件和旧
QA 材料不批量改写、不删除，本轮运行使用新建的受控项目。未知版本或不符合当前完整
结构的输入明确拒绝。

[机器登记](format-baseline-registry.json)仍是当前格式目录的唯一来源，
`scripts/check_format_baseline.py --check --self-test` 检查源码绑定、当前整数版本和拒绝
负例；它不能替代编解码、保存重开、Native／Web 后端或 GUI 的实际运行。
本轮基线、测试命令与实际结果见[重置记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/document-format-reset-2026-11-06.md)。

## 历史演进与阶段登记记录

以下内容保留各阶段当时的版本、实现范围和验证收据。其中“当前”、版本 2／3／4、
descriptor 5／7／8、旧升级入口及 family 数量均按原记录理解；与本节 1.0 基线冲突时，
以本节和当前源码／机器登记为准，不能据旧收据声明本次重置已通过运行验收。

2026-11-01 G1真实SDK Reference导入暴露生产缺口，已按[通用资源导入设计](reference-resource-import-design.md)
统一为单一Reference当前基线v4，Bootstrap/Manifest/Head/ObjectRef/Envelope、
通用ImportProof强闭包、精确依赖与多role Saved已接入。DB创建/严格拒旧及限定Native
SDK导入、保存冷开与GUI运行已验，见[G1证据](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-storage-g1-2026-11-01/README.md)；格式登记不代表其它领域或600/700长历史已通过。不增加v3兼容reader、迁移器
或双写，Blueprint正文、Pin增量和SemanticDiff不随Reference机械升版。下方v3描述保留历史范围。

2026-11-02 G4将普通Blueprint standalone descriptor切换为唯一当前8，新增嵌套
`LocalNodeDelete1`：原单／批删除request、完整asset/graph身份、被删NodeData/presentation、
稳定Node/Handler锚段及实际wire/routes/comment/group/groupPin/event/handler闭包同片读写。
必填可空字段和嵌套object形状由typed canonical Value比对约束；来源覆盖在owning replan前
拒绝缺项，正反重放沿原纯规则核验身份、当前来源、附属不变量及完整Diff。
拒绝旧standalone topology nodes_delete及descriptor7历史，不保留兼容reader、迁移或双写。
PinShape1、NodeInsert2、WireDelta1、Diff2、Snapshot1、Program1、working2与Reference4
各自版本保持。格式登记不代表Main GUI、新进程或600/700长历史已验。

2026-11-02 PinShape限定片当时将standalone descriptor切到7，使用
PinShape schema1：外层schema_version/asset/完整graph/pin_shape，内层保留完整
request、必填可空birth、仅目标node/presentation的before/after、原Pin/groupPin计数及
实际移除的wire runs/routes和groupPin行。仅真实新增Pin时携带原Project CID/cursor；
正反回放重新核对同一作者规则、存活/退休身份及完整影响闭包。PropertyTopology1的
producer/reader已物理删除，不读descriptor6历史，不增加fallback或迁移器。
NodeInsert2、WireDelta1、Diff2、Snapshot1、Program1、working2与Reference4保持；
Pin出生合同见[ADR-0054](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0054-confirmed-property-pin-birth.md)，实施范围见
[700节点记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/blueprint-storage-700-progress.md)。格式登记及静态检查
不代表Main运行、真实外部包GUI、保存新进程或600/700完整阶段验收已完成。

2026-11-01 Enabled联合候选新增独立`cell.semantic_diff`当前schema2，要求显式
schema_id/schema_version/changes，只读当前格式；SemanticSnapshot保持1，Blueprint
descriptor切为5。作者正文、working和Project Reference不机械升版；新变体、全部
生产/消费者和费用校准按[ADR-0053](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0053-enabled-state-semantic-diff.md)同片接线。
旧无头Diff与旧候选项目不加reader或迁移器，QA按原配方重建；实施与验收状态见
[700节点记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/blueprint-storage-700-progress.md)，格式登记不等于阶段已通过。

> 2026-10-29 主线集成更新：用户批准保留现有 typed UI、资源创建及蓝图第四版能力，
> 在此基础上补齐 D1。Full 首片限制仅用于合法 None 后的 Full 路径；当前实现和验证状态
> 以[集成记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/domain-full-d1-main-integration.md)为准。下文原阶段状态保留，不回写历史通过。

2026-10-29 G0 已具体批准[DomainFull / Reference v3](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0051-bounded-domain-full-candidates.md)
及[实施计划](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/r4d-full-candidate-plan.md)：Reference Envelope/ObjectRef/Head 与
Bootstrap/Manifest 新基线3、22Role不变、manifest无capability握手；DomainFull完整source/
allocation key/无delta、确定身份和全消费者同片。**当前集成候选的源码和机器登记已切换到 v3，
D1 整体验收尚未完成**；具体通过项和冷恢复预算限制见集成记录。本文下方既有版本／历史
段落只保留阶段决策，不能覆盖当前源码／registry，也不能作为新版能力通过证明。
旧项目兼容/迁移及旧writer握手不恢复，RawBody/领域codec/API/IDB版本不一律改3。

R3-C新增输出专用`cell.command_result` v1，Native与显式Web诊断桥使用同一转换函数，
完整保留原Core结果事实和Available/Expired详情状态。它不是作者正文、持久结果索引、
执行授权或重试凭据。原Terminal/StateRoot/WAL/Role及版本不变；只有已验证Terminal派生
缓存与详情读取策略变化，见[ADR-0038](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0038-command-result-facts-and-details.md)。

2026-10-26 决策更新：后续项目格式按 [ADR-0035](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0035-single-project-format-baseline.md)
采用新单一基线，不要求旧项目兼容或迁移。新布局尚未接线时，本文以下内容仍描述当前
代码及已交付原型，不把计划视为新的 reader／writer 支持。

2026-10-13 的完整作者模型仍以版本 1 为基线，格式登记自身仍为版本 1。
Program、Library、UI、Scene、Prefab 等作者正文保持其当前完整模型；版本数字不恢复更早布局。
格式由所属 schema 身份或固定角色、版本和完整正文识别，不使用 `format_generation`。

P1 对项目信封作唯一受控扩展：默认新建项目仍写 Manifest 1 / Head 1；已关闭项目可经显式
生命周期迁移到 Manifest 2 / Head 2，两者均要求且只接受
`cell.project.ui-author-delta.v1`，版本和能力须完全一致。v1 不允许能力字段，v2 缺失、重复或
未知能力均拒绝。普通打开不会偷偷升级；半态只由原 intent 绑定的显式恢复命令处理。
迁移保护原作品、历史和恢复材料，取得唯一租约并耐久验证后才接受新 UI property effect。
原 P1 迁移入口文档 `app/cell_editor/docs/project-format-upgrade.md` 已随接口移除；
其当时范围见 [P1 记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/large-document-p1-progress.md)和
[ADR-0034](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0034-large-document-roots-and-chunk-storage.md)。

这是现行 v1 项目的单次显式升级，不恢复此前全部历史 decoder。Content 仍是完整 JSON，
Catalog、恢复外层和发行容器各自按所属 codec 校验；P1 不启用 WAL v2、HistoryRoot 或分块正文。
既有 `cell.ui_runtime` 当前严格为版本 2（源码基线已经存在），它与 P1 项目信封升级无关；
登记本轮修正旧目录的版本 1 漏记，并不让 runtime reader 同时接受 1/2。
读取失败保留原输入，运行验收状态以 P1 记录为准。

迁移写屏障是独立窄格式 `MigrationJournalV2`：固定发布 journal/CID 路径与不可变 attempt
意图共同使用 schema 2，封闭 `kind: ui_author_delta_migration`，完整携带封存计划及 before/after
保护图像。普通 publication `Journal` 仍严格为 schema 1；这不开放通用 Journal v2。
头部版本 dispatch 仅选择对应严格 codec，未知版本/字段/kind 均拒绝。终态索引为独立
`TerminalIndex` schema 1，固定 `ui_author_delta_migration_terminal` kind，校验
command_id、intent_hash、proof_hash 与 direction；即使 proof 已落盘，active guard 清理并
flush 完成前普通打开仍拒绝。显式恢复候选仅可跳过已验证的精确 CID 与原始字节 digest。
旧候选私有 intent 路径保留为 fail-closed 输入；它不是被支持的旧 decoder。


## 真实登记与检查

本节保留校验器职责和分阶段登记的来历。具体 family、版本和数量以当前登记与检查输出为准；
下述 R2/R3/P3 数字和接线状态只描述各阶段，不是当前产品能力。

[机器登记](format-baseline-registry.json)记录已登记的格式，实际读写行为以所属 codec 为准。
`scripts/check_format_baseline.py --check` 核对实际 Rust header、必填身份和版本字段、版本常量、
身份拼写、生产 envelope 的覆盖及自动化公开的相同 JSON。登记与源码不一致应单独审查，
不能据详细登记推断整个检查已通过。
登记的格式类数、envelope/读取投影数和实际序列化边界由检查器输出；
同一格式的多个 codec 不重复登记为新格式。
编解码拒绝与保存重开仍由各所属 crate 的测试验证，静态检查不能代替运行验收。

R2b 的静态登记仅接续已审查的生产源码：新增 `closure` / `declared` 模块边与导入，
`ObjectBatch` 不可变字节证明、覆盖前完整身份检查，以及 `put/raw` 的先检查后写入。
checker 中的封闭声明、绑定名称和两个方法 token profile 与独立 profile 数据同步；
匹配规则、负例和拒绝策略不变。现有 `Envelope<T>` 的 role / version / project、
严格 Serde 和 RawBody 独立字节入口不变，没有新增格式 family 或 header；
仍为 134 个 family、118 个 envelope/codec header。静态登记不证明闭包、预算或
运行验收通过，实际阶段证据见[当前进展](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/large-document-p2-p3-progress.md)。

R3-B 新增 Native Provider 的位置元数据 family `cell-native-creation-location`：
实际 `NativeCreationLocation` 位于 `project/src/store.rs`，固定文件为
`.cell/creation-location.json`，必填 wire 字段为 `format / version / project / target / retained_origin`，
其中 `format` 严格为 `cell-native-creation-location`、`version` 严格为 1。它在原 staging 中、
initialization publication 之前以至多 16 KiB 的规范 JSON 原子写入并同步元数据目录。
reader 拒绝符号链接、非文件、超限与非规范字节，核对身份、版本、绝对规范目标及同父 staging；
恢复调用者再与实际 Project、bootstrap、原 plan 和路径绑定，取得 writer lease 后重读相等。
它仅约束原创建目的地，不是作者状态、恢复权限或发布成功证明；缺失时保留材料并拒绝，不补猜记录。
登记因此由前述 134 family／118 header 增为 135 family／119 header，没有为请求 context
伪造新持久信封。具体边界见 [ADR-0037](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0037-original-creation-recovery.md)。

本项精确登记 location reader 的 `from_slice / to_vec` 与原 create producer 的 `to_vec`。
Host 的 `decode_creation_recovery_context / from_value` 与有界编码另按内部 DTO 登记，
完整字段检查先于类型解码；不新增 context 持久信封。扫描器函数、匹配规则和负例不变。
Core 仅新增 `ReferenceLoaded / open_with_budget / CreationPublicationPlan` 私有重导出，
对应父文件声明 profile 57→59 与四个 bound name 精确登记；schema、codec、模块清单及方法 token
profile 不变，未增加原 publication wire 格式。静态登记不代替独立故障、租约、重开或 Native/Web 运行验收。

P3.0a 另登记 8 个 **codec-only / 未接线**固定角色对象：`EntryRecord`、`EffectRecord`、
`StackNode`、`HistoryRoot`、`AuthorRootSet`、`PublicationContext`、`RootDescriptor` 和
`WalFrameV2`。其 owner 为 history_objects.rs（`../../project/src/history_objects.rs`），
真实 wire 使用必填的 `header.role / header.schema_version / header.project`，没有
`schema_id` 字段；登记的 `cell.project.history.*` 是逻辑 family ID。对象版本为 1，
只有独立的 WAL frame 为 2；新 codec 不改变现行项目能力列表、迁移、History、保存或恢复路径。
引用中的 forward/reverse effect、Diff、授权、Catalog/Session/Settings 与 result-index
角色只作声明，本模块尚未实现这些 payload 的 codec 或 resolver。

机器登记的 `nested_header` 核对实际顶层类型、必填 `header: ObjectHeader`、共享 Header
的 `u32` 版本与类型化 role 字段，拒绝这些字段通过 Serde default/skip/flatten/rename
改变 wire；共享 `ObjectHeader` 由所属 family 覆盖，不能再排除为内部 DTO。
`object!` 的真实类型/角色绑定、role enum 的 snake_case、确切版本常量及版本分派作保守
词法 presence 核对；注释或字符串不能补足绑定。此检查不证明 Rust 类型/数据流或宏展开语义，
行为拒绝仍由独立 Native/Chrome 的同组 codec 用例验证。直接版本字段的原有检查保持不变；
新增 nested wrapper 与内部 BodyRef enum 只在显式登记的 nested-header owner 内增加覆盖。
ObjectRef、DomainSchema、BodyRef、PublishedBaseline、ClosureAccounting 和
ValidationProvenance 各自登记非独立信封理由，后四者显式列出实际 nested version 字段。

P3.0a 控制 DTO 的 JSON 上限为 1 MiB；512 MiB 仅为参照现有恢复对象量级的引用声明安全
上限，不提升正式作者容量，也不证明领域正文或闭包预算。`encode/decode` 在解析或完整
shape walk 前执行有界编码或 bytes/depth/lexical items/work/string 准入；
`validate_shape` 本身只作局部 shape 检查，`references` 是每个 Vec 的 fanout 上限。
对象存在性、完整来源/授权、栈闭包和计费重算仍由后续 resolver 负责，不能把小 ref 当作
小闭包。WAL 仅提供 `CELLWAL2` 单完整帧的 LE 长度与 CRC 校验，不代表连续前缀恢复或耐久。
实际 Serde inventory 只有 `encode/to_writer`、`decode/from_slice`、
`decode_wal_frame/from_slice`；`encode_wal_frame` 复用 `encode`，无直接 Serde 调用。

P3.0b-1a 的[历史 payload codec](../../project/docs/history-payloads-codec.md)另登记四个
未接线 family：`EntryWithOriginV1`、`HistorySequenceNodeV1`、`HistorySequenceRootV1`
和 `AuthorizationRequirementsPayloadV1`。它们使用独立的 `PayloadHeaderV1`、role/ref
与严格 decoder；原 Entry／StackNode／HistoryRoot／RootDescriptor 的 v1 解释不变。
该包交付时登记合计 112 个 family、113 个实际 envelope／codec header type；这些数量不表示
生产 writer 已支持新增格式。两栈合计 1000 条与 64 MiB 仍需后续完整 resolver 的实际计费。

四个 family 采用封闭的 `explicit_header_binding`：固定 parent 与四个实际 child source，
核对跨文件共享 Header／Role、真实 trait impl、ROLE 与局部 header 校验。反向 inventory
同时检查 codec impl 与任意字段名的共享 Header，不能通过内部 DTO 排除项隐藏 codec。
未审阅的生产 module edge、嵌套 codec、别名及宏等语法保守拒绝；test-only、注释与字符串
不补足实际绑定。此机制不解析 Rust 类型、宏展开、控制流或授权语义，支持范围外的源码
需先审阅后更新封闭配置。原 108 个 family 的登记、审计与旧扫描规则保持。

新模块仅有 `encode_payload/to_writer` 与 `decode_preflighted/from_slice` 两个实际 Serde
free-call；bounded decoder 的关联函数流式预检另作人工边界说明。正式 `--self-test` 在原
测试之后加载可移植的 `scripts/check_format_explicit_bindings_tests.py`，检查跨文件绑定、
反向遗漏与 nested codec／DTO 绕过。冷路径 verifier 只证明精确 root/head 绑定与 sequence
结构，未解析 effect/context 强根，不构造完整历史 closure、预算 ledger 或作者准入凭据。

P3.2a 曾登记未接线的 `project/docs/history-sequence-wal.md`（历史基线 `cce021c8`，当前已随文档存储 v3 收口删除）。

exact frame 与 prefix scanner 共享一次 budgeted decode。真实 Serde free-call 只有
`decode_complete/from_slice`；shape 预检的关联 `Deserializer::from_slice` 负责 unique-key／
object-only 与聚合 reference 额度，另作人工边界说明。词法桥只在 crate 内暴露原算法及
limits 检查，旧 codec 行为不变。prefix facts 仍为未解析／未认证的声明；即使完整扫描，
也不证明实际栈转换、闭包、授权、ledger、作者安装或 checkpoint 耐久。此 family 为
codec-only，未启用 writer、能力迁移或正式容量变化。

[恢复记录对象传输](../../project/docs/recovery-record-object-transport.md)另登记
`cell.project.history.recovery_record_manifest` 与 `cell.project.history.recovery_record_data`
两个私有 fixed-role family，schema 均为 1，profile 为 `canonical_recovery_projection_v1`。
它们独立于旧 Effect／Entry／WAL，实际只传输既有 RecoveryHistoryRecord 投影的十三种
operation、完整 changes／声明及 raw body；不证明 canonical author schema、typed state、
权限或安装。当前共 115 family／116 header type，transport refs 明确 private publication
namespace，另作非独立信封说明，不能与 resource CAS 路径或已准入 BodyRef 混用。

实际 free-call 为 codec 的 `json/to_writer`、`decode/from_slice`；关联 Deserializer 的
unique-key／operation／body-index discovery 另作人工说明。原 hash／length 先验，bounded
canonical 比较仅拒绝不支持的 transport 表示，raw body 保持原字节。大 data 采用独立
bytes／items／depth／string／work profile；共用词法循环的原控制 wrapper 与硬限不变。
该层有真实 put／去重／readback，但没有 Head 发布、作者 ACK 或生产恢复接线。

C7 新增 Python 部署 manifest 的固定角色登记：逻辑 ID 为 `cell.editor_cli_deployment`，
规范文件仍只有真实 managed_by/schema_version，没有 schema_id wire 字段。明确 `.py` owner
与指定 `producer_function` 由 AST 核对真实 dict 的确切整数版本字面量；不扫描发现其它 Python
格式，不证明赋值后的数据流。Python reader/writer 作为 manual codec review，不计入 Rust Serde
free-call inventory，读写拒绝和实际 OS 发布仍由独立执行证据负责。合同见
[CLI 部署](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-editor-cli-distribution.md#部署-manifest-的实际格式边界)。

序列化 inventory 只排除能证明为 test-only 的具体 Rust item/module，不在首次
`cfg(test)` 处截断文件。测试子模块声明、static 和 inline module 后的生产代码仍受审计；
字符串、注释与生命周期不会改变 item 边界，offset 与换行保持原样。
`cfg(any(test, feature = ...))`、未知 cfg 和不能确定边界的字段/参数属性保留生产可能性；
inner cfg 只作用于其所属作用域，const-generic header 不能冒充函数 body。
这是一套保守词法 inventory，不是 Rust 类型分析或完整数据流证明。`--self-test` 同时
检查过滤/误删反例、缺失 schema 身份、未知版本、信封/内部 DTO 登记遗漏及调用边界负例；新增实际
serializer 必须人工登记具体用途，不自动生成白名单。

信封 inventory 扫描生产结构的 `schema_version / schema / format_version / version / protocol`
整数版本字段及 schema 身份字段，不依赖格式代际标记。固定角色信封同样必须登记，内部版本化
DTO 则必须注明非独立信封的理由；仅有 schema 身份的分发投影也纳入检查。所属 header 的
身份/版本字段不得由 Serde 默认值补齐，未知或遗漏的序列化边界仍会使检查失败。

`serialization_boundary_audit` 按源码路径、函数、Serde API 和调用次数登记实际边界。
函数拆分或测试模块移位使扫描结果变化时，先复核解析类型、校验与编码，再更新对应记录。
CLI/MCP 工具请求的内部 DTO 和第三方 GLB JSON 块也需登记审查理由，但不因此新增 Cell 格式类；
GLB 的 JSON/BIN 填充、块长度与端序继续由既有编码逻辑负责。
Material Action 的计数 Writer 只核请求编码预算；Material／TextureBinding 的 to_value
用于完整语义投影和类型化参数，from_value 只解析有界 enum 文本。这些属于所属资源／
语义协议内部 DTO，不另设持久 envelope；真实正文仍由 AssetDocument 唯一 codec 编解码。

作者资源、剪贴板、Icon Pack、设置和性能报告通过自己的身份字段校验。
Project Manifest 沿用 `format/format_version`，性能报告沿用 `schema`，Automation 沿用
`version/protocol`。Project Head、Session、发布日志、租约和 Remote 请求等固定角色格式没有
`schema_id` wire 字段；它们由唯一端口/规范路径与具体结构识别，登记以 `fixed_role` 明示，
并独立校验当前版本和完整结构。不得把登记中的逻辑 ID 声称为并不存在的 wire 字段。

所有已声明的身份与版本字段必须显式存在，Serde 不补默认值。缺失身份/版本、错误身份、未知版本
都拒绝。数字 1 不代表旧文件兼容承诺；读取还须通过当前完整正文校验。正文内部的 Transform、曲线点、Slot、
资源引用、命令参数等 DTO 由所属 envelope 约束，不重复套文档头部。
登记的Arena作业快照及其codec helper执行相同检查；只纳入显式登记的源文件，不把其它
实验输出一并定义为当前生产格式。渲染作业快照是派生回放文件，不是Project作者资产。

## 保持的作品合同

CLI 批处理输入 `cell.automation_cli_batch` v1 是独立的前端编排信封，正式 owner 为
`app/cell_editor_cli/src/batch.rs`，由手动严格 codec 校验完整 schema_id/schema_version 与
steps/bindings，不新增作者文档格式或执行权威。每个构造后的 Request 仍经原严格 Request
codec；输出继续使用 `cell.automation_cli_reply` v1。大小、顺序依赖、完整结果预算和本阶段
验收见 [CLI batch](../../app/cell_editor_cli/README.md#批处理c4c)与
[C4c 记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-editor-cli-c4c-evidence.md)。

Blueprint 作者节点 `NodeData` 只保存逻辑；图的 `GraphData.presentation` 持久保存按稳定
NodeId 索引的布局。Program/Library 以及内嵌 attachment 的 UI/Scene/Prefab 都严格要求版本 1，
Prefab 外层与内嵌 Scene 的版本必须同时为 1；此前的版本 2 不再是当前读取格式。

普通作者 codec 只读取完整现行模型，不调用旧布局迁移，不回写输入，不接受缺失或未知的 metadata。
普通工程打开不执行历史布局升级，也不删除用户已有项目文件。
schema_version 是作者正文根字段；Memory 存储与磁盘存储遵守同一根格式，不能建立影子正文、
独立持久化或新的历史权威。

此次重置只调整格式版本和旧入口的支持范围。稳定 ID、AssetRevisionId、ProjectRevision、发布 generation、
Undo/Redo、权限、事务日志与当前会话恢复保持原语义，不能当作文件 schema 重置。
第三方 glTF、纹理编码、KSplat、WGSL/WGPU、算法 profile 和派生缓存版本遵守自己的规范。
Project/db 的数据库、锁、广播与远程路由保持原访问命名；这些字符串不是文档头字段，
也不参与格式代际校验。Editor 个人状态键和派生缓存路径以所属模块的当前定义为准。

ProjectSession 是作品唯一权威。连续交互先 Draft；确认后一次 Command，准备不写权威，
取消与无变化不增加历史。失败与未知写结果沿现行恢复/回执处理，不能以删除旧格式支持为由
删除新作品的恢复能力。

## 外部函数包的项目描述与来源

外部 `.cellfn` ZIP 使用既有 `cell.blueprint_function_package` manifest、固定角色的
`cell.function_package_index` 和 `cell.blueprint_function_library` 节点目录。项目接纳后的
描述文件另属 `cell.blueprint_function_package_document`，版本为 1，正式 codec 位于
[function_package_document.rs](../../editor/blueprint/src/function_package_document.rs)。两种包身份不可混用：
ZIP manifest 描述可分发的包，Project descriptor 描述同一包在资源系统中的确切归档与 blob 布局。

FunctionPackageDocument 必须显式提供 schema_id/schema_version；不含格式代际字段。
读取先限制描述字节，再以 object-only、拒未知/重复字段的结构解析并验证；写入先验证完整描述，
编码后再次检查实际字节预算。描述保存库合同、排序的模块/入口列表、package_digest、原始归档
SHA-256/长度和完整连续分块；归档按至多 4 个、每块至多 4 MiB 的 Project blob 保存，总量最多
16 MiB。模块条目须覆盖库函数，chunk 的范围和 blob 身份须完整；这些元数据验证不等于执行授权。
执行准备还通过同一描述重新校验保留归档的长度、SHA、各块以及真实包/模块/合同闭包，不以
文件名、display name 或单独一个合法摘要字符串代替内容验证。

以下对象属于既有正文或协议内部 DTO，不新增独立文件格式，也不补伪造 schema 头：

| 对象 | 当前归属与含义 |
| --- | --- |
| FunctionPackageModule / FunctionPackageChunk | 描述文件内部的模块 ABI/profile、入口与 blob 分区；由完整 descriptor 校验 |
| LibraryPackageSource | 作者 LibraryImport 中的确切 Project/Asset/AssetRevision 来源；revision 是资源身份，不是文档 schema 版本 |
| LibraryImportSourceKey / LibraryImplementationPublication | 不序列化的比较键，区分同库不同精确项目来源或实现发布；不授予读取或执行权限 |
| FunctionPackageExecutionIntent | 现有 Automation Request 或 GUI 意图内的 grant/revoke 请求；携带原 session_generation、ProjectRevision 和确切 package source/digest |
| VerifiedFunctionPackageExecution | 不可反序列化的本地授权证明，绑定原 Session；发布执行授权前再次验证，不随工程分发 |
| Worker 完成回执与任务 metadata | 有界平台适配载荷；真实 guest 输入/输出分别由显式 scalar、buffer、typed Wire 合同验证，不是新 Project 资源 |
| LibraryCallProperty.error_mode | 作者调用点内部字段，默认 propagate 省略；capture_business 显式选择声明业务错误捕获，不改变 CallableSpec、精确实现引用或包摘要 |

M6A 的错误模式沿现有 Blueprint/UI/Scene/Prefab 内嵌作者信封及片段 codec 保存，
不新增文件格式或格式版本。缺省保持现有普通调用的规范字节；显式值严格验证，
未知值、错误形状和额外字段拒绝。捕获只允许声明过业务错误的 compute Task。
其 failed 与三个错误文本口使用宿主保留角色的稳定身份，不加入外部成功输出合同。
普通调用和其它节点的动态口上限仍为 514，捕获节点为新增四口扩至 518，总领域预算不变。
相关实现与本阶段验证状态以 [M6 方案](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/blueprint-function-library-m6-plan.md)
和[阶段进展](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/blueprint-function-library-progress.md)为准。

来源声明和重绑定仍经 Project Command：客户端声明与授权读取的确切包描述比较，跨项目片段中的
不可用来源只能变成保留合同的未解析状态，不能自动选择 latest 或静默授予执行。执行授权意图
不改变上述资源正文格式。上述新 codec 与具体 Serde 调用登记在同一机器目录；Automation
继续公开 `format_registry::current_inventory()`，不维护另一份能力端格式清单。

## 相机组件与预演

同一 Entity 使用 Transform、Camera 和至多一个 Orbit/PlanarMove/Fly 控制器。控制器存储配置，
运行姿态属于运行副本。参数编辑、控制器替换与删除经统一 Scene/Prefab Command；替换类型分配
新组件 ID，精确旧引用须先显式解绑。删除 Camera 同事务删除控制器并清除显式主相机。

场景没有指定主相机时，从当前实际显示的编辑相机冻结运行后备视角；这个相机和运行导航状态
仅存在于运行内存，停止后丢弃，不保存到 Scene/Prefab、Project 历史或个人视图偏好。
有效显式主相机优先；已经指定但失效的主引用保留错误，不用后备视角掩盖问题。

## 声音组件

当前 Scene/Prefab 基线包含 AudioSource 的有界纯配置和 AudioListener；Scene 另外可选
`main_audio_listener` 组件身份。声音 clip 是既有 AssetRef 的浮动/精确版本引用，WAV/MP3/OGG
保持第三方原始编码，不新增 Cell 声音文件 envelope。播放游标、PCM 和设备属于运行内存。
未绑定 clip 可保存；精确绑定按同一权限/版本校验提交与重开。Prefab 不保存主监听器。

## CLI 与 MCP 输出

本机 Socket 使用正式请求/回执 envelope 与 request ID 校验。独立 CLI stdout 使用自己的只读包装：

```json
{"schema_id":"cell.automation_cli_reply","schema_version":1,"value":{"ok":true}}
```

`value` 是该 CLI 调用的实际 JSON 结果，示例只展示包装形状。这个外层没有 instance/request ID，
不能冒充 Socket `ResponseEnvelope` 的关联回执。错误同样使用此 CLI 格式；日志输出到 stderr。
标准 MCP JSON-RPC 传输继续遵循 MCP 合同，不额外包装 Cell CLI 头部。

## 文档与历史证据

当前架构与模块 README 以本基线和源码为准。带日期的历史设计、ADR 与验收日志保持当时的数字、
版本和结果，不能作为当前支持声明。历史源码路径已删除时以 plain text 和真实基线提交标明；
不存在的日志明确标记不可用，不补造验收证据。

## Typed 函数客体消息

`cell.typed_wire` 是显式 `cell.typed.v1` Task 的固定角色协议，版本字段为 `wire_version: 1`。
整数使用规范十进制字符串；Record、List 和无载荷 Enum 携带源内稳定 TypeId、FieldId、VariantId，
不携带 Runtime TypeSource 或执行授权。完整冻结 LibrarySpec.types 是声明权威，接纳输入和完整
输出 tuple 时复用 Definition 数值与形状规则。JSON 在原始字节、深度、节点、字符串及树分配
预算内解析，拒绝重复、未知和缺失字段；编码同样检查这些收紧限制。

编译记录 `cell.blueprint.functions.raw.typed.v1` 使用 `CELLBTF1` magic 与小端 payload 长度。
它只用于静态封包，const 门检查稳定键、显式闭合无环类型表及预算，动态解码再验证完整
LibrarySpec；封包比较完整类型表，最终 section 与精确调用引用复用 Definition 的 profile 门。
标量、buffer 与 typed 的消息和编译记录互不回退解析。项目资源继续使用既有 descriptor 与
LibraryImport，typed 消息不形成新的作者正文或持久来源。

## Native 进程 C1 临时传输

可选父监督使用 `CELLIPC1` 帧 version1、policy1：32 字节固定头与 143 字节冻结 Job，
profile/entry/原模块及包摘要/不透明来源逐字节绑定。共享协议不形成项目正文或新的授权权威。
Control 与候选每帧 64 KiB；typed/buffer 使用显式有界 chunk，稀疏 slot 身份不重编号。
status1 独立 kind 保留完整原 Wire，Business 仍须由父层按原合同裁决。详情见
[Native 进程监督 C1](../../blueprint_function_wasm/docs/native-process-c1.md)。协议与故障监督已由中心验证，范围见模块验收记录；不代表 App 产品或 OS 沙箱已验收。


C7最终2244包已沿实际安装/Native诊断正负例核对同一登记，现有87family/89Rust headers
和checker不变。旧a47 OS14与最终新payload update分窗记录，格式/纯测试不冒充GUI或
跨平台验收。本次发行证据文案是build/runtime_end之后的10MD增量，不改变已构建的
registry或产品source_inputs_sha256；详见[发行矩阵](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-editor-cli-c7-acceptance.md)。

## 可选读取规模 QA 信封

`read-scale-benchmark` 显式 feature 使用 `cell.qa.read-scale.config`、`.fixture`、`.report`
和 `.status` 四个版本 1 信封。前三者的正式 owner 为
`app/cell_editor/src/read_scale_benchmark.rs`；状态由实际 GUI driver
`app/cell_editor/src/ui/read_scale_benchmark.rs` 产生。Config 为拒绝未知字段的 typed 输入，
并校验确切身份、版本和固定实验参数；Fixture、Report 与 status 是隔离实验的诊断输出。
Report 的 `&'static str` 身份字段按实际只读 header 登记，status 按真实 `json!` producer
登记，不虚构 decoder。它们不改变作者正文、项目格式、容量或执行授权。

Registry 同时登记 Native/Web 配置解码和结果序列化的具体调用；共享诊断 snapshot helper
只投影原 Core/UI/work capture。静态登记不证明采样、分配或可见集验收通过；运行证据由
[读取侧扩展验收](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/large-document-p1-progress.md#读取侧放大对照建议)另行记录。

实验脚本另产生 `cell.qa.read-scale.plan` 与 `.summary` 版本 1：分别来自
`scripts/read_scale_benchmark.py` 的 `plan.result` 与 `aggregate.summary`。
登记保留真实 schema_id wire 字段，AST 精确匹配指定函数的唯一顶层局部变量赋值、
无位置参数或展开的 `dict(...)` 构造、确切身份字符串常量与整数版本字面量。
它不把同一函数内生成的 Config 当作 Plan，不扫描发现任意 Python 格式，也不声称数据流证明。

读取热点诊断沿用上述六类 QA 信封：`hotspot_plan.result` 与 `plan.result` 都写同一
`cell.qa.read-scale.plan` 版本 1，登记逐项验证两个实际 Python producer 的身份和版本，
拒绝重复、缺失和畸形 producer 声明。`allocation-diagnostics` 的阶段、采样计数、provenance
和实际调用栈均为 Report 内可选嵌套 DTO，没有独立 schema/version header；不另造格式 family。
旧 Config wire 不加 mode 字段，显式 mode 来自 Native 环境变量或 Web query。
诊断大报告的限制独立于作者输入预算，实际输出边界与采样有效性由运行验收核对。
