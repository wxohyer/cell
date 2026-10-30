# P3-R4 正常项目能力矩阵与分片

基线：`109e604e1be9771cc67606378e9803937946eda7`，2026-10-28。本表依据正式
Provider/ProjectSession、领域Adapter及CLI/Agent源码核对；“存在旧实现/测试”不等于
当前默认reference项目已支持。本轮只验CLI/无界面核心，GUI、属性面板、渲染后置，
Preview优化不动。当前阶段动态证据见[实施记录](large-document-p2-p3-progress.md)。

第 1 节保留 2026-10-28 的源审基线，不代表后续分片尚未实现。2026-10-29 普通
独立 Blueprint 的节点、连线、界面闭环与属性进展见第 10 至 13 节；各节单列实际
自动化和 Native 门，不能用早期“GUI 后置”覆盖这些后续结果。

## 1. 基线能力

| 能力 | 基线正式reference状态 | 实际入口/缺口 | 推进阶段 |
| --- | --- | --- | --- |
| 新建/打开空项目 | 已接入；Native/Web统一Provider | `create_with_domains/open_with_domains`，不回退旧create/open | 保留 |
| trusted Blueprint scalar pair模板 | 已接入，最多2 owner | `CreationRegistry`、Runtime initialize和load均有限制；不是普通CreateAsset | 保留并扩展 |
| Blueprint多节点移动 | 已验受限Delta链 | 唯一生产descriptor操作`blueprint.nodes_move` | 保留快路径 |
| Undo/Redo、Save checkpoint选择 | 已验受限Domain/SavedSelection | reference effect尚无普通Project或完整领域候选 | 按新增effect扩展 |
| SaveAll/CommitWorkingCopy | 已验受限owner保存 | 2 owner、无依赖与descriptor约束横跨producer/witness/load；不能单改上限 | R4A起分片 |
| 设置修改/设置保存 | 基线缺producer | 公共命令存在，reference接受/SaveSettings硬拒；已有Settings对象和root可复用 | R4A |
| 空自定义目录/目录变更 | 基线缺持久表示 | folders在`ProjectResourceState.folders`，不是Catalog字段；StateRoot无独立folders根，cold仅推导 | R4B |
| 普通资产创建/重命名/移动/删除/恢复 | 基线缺完整effect链 | 旧Project reducer/Command存在，reference通配拒绝；需可逆Catalog/owner/topology变更 | R4C |
| BP节点创建/删除/属性/连线/片段 | 旧领域规则存在，reference未接 | 增量prepare返回None后的完整Adapter回退未接持久producer；不能只扩大operations | R4D |
| UI创建/树结构/text/layout | 旧共享领域规则存在，reference未接 | 无persistence descriptor/canonical override；width属父边Slot，必须`ui.layout_set` | R4D |
| Scene/Prefab实体/组件/TRS | 旧完整Adapter存在，reference未接 | 现增量shell主要Inline BP，不是普通场景增量；优先接有界完整候选 | R4D |
| Library/Shared与跨资产依赖 | 基线不支持正常reference拓扑 | Library无descriptor/canonical；Shared不能复制成Inline；须真实source/pin/权限闭包 | R4E |
| 多owner、正常引用图 | 基线被首片限制 | create/init/load/save witness/frozen binding/replay均需成组扩展 | R4E |
| Material/Recipe等 | 旧领域能力存在，reference未接 | canonical/descriptor/完整候选与依赖Source要逐域接入 | R4E/F |
| Model/Texture/Animation/Effect/ImportRecord裸创建 | 部分有意Unsupported | 应经现有完整导入图、Blob/source记录；不开放任意字节写入替代业务验证 | R4F |
| 整项目导入 | 旧实现不可代表当前支持 | Web旧Manifest路径调用已硬拒的legacy open；Native无对应入口 | R4F |
| Import3d/FunctionPackage/ResourcePackage | 专用路径待逐项核对 | staged/sealed专用Port不等同普通reference命令通配分支，不能推断已支持或已拒绝 | R4F |
| Discard/恢复普通项目 | 基线仅有旧API/受限链 | reference preflight仍拒部分命令；须保原CID/epoch/根与恢复语义 | R4F |
| 结果事实/详情/Unknown原plan恢复 | R3已验有限边界 | 不因新增普通能力绕过原fact、预算、完整验证或迟到结果消费 | 全片保留 |

## 2. 统一接入的真实状态

App、HeadlessHost、CLI和Agent已经共用产品Adapter注册、Provider、ProjectSessionPort
及Checked prepare/apply/save，没有发现Unsupported后偷偷落回legacy写入。缺的是新
持久producer和冷恢复闭环，不应重建平行作者、历史或文件模型。

基线Host静态features、write_enabled及schema主要描述协议识别/权限，未与实际持久
producer求交；Agent的UI/BP/Scene便利setter能生成DTO，不代表该项目可执行。R4A先
由Core提供绑定project/PR/cursor/asset的有效能力，区分implemented、authorized和
supported；Host再叠委托grant，离线recognized类型与当前supported命令分开。
canonical domain schema fingerprint保持原义，producer限制用独立metadata表达。
`normal_project_ready`在本矩阵未闭合前继续false。

## 3. 分片与退出条件

| 分片 | 行为边界 | 必须闭合的门 |
| --- | --- | --- |
| R4A Settings与有效能力 | 五个非引用设置字段；main/icon保持原值 | 原Command可逆effect、当前权限、完整Diff/History、metadata-only SaveSettings/SaveAll、冻结N/tailM、Author/SelectedSaved/Published三来源、UndoSave、Native/IDB/CLI冷开；声明与真实producer一致 |
| R4B folders | 明确空目录集合持久根及可逆目录命令 | 普通创建/改名/移动/删除、冲突与原子性、Save/Undo/冷热一致，不把Catalog代当目录集合 |
| R4C 资产生命周期 | 同Core的资产/owner/目录关系及引用拓扑effect | 默认空项目普通创建资产；改名/移动/删除/恢复/复制、ID不复用、完整反向历史、Saved和冷恢复 |
| R4D 有界完整领域候选 | 保留已支持Delta，复用现有完整Adapter/reducer/codec | BP结构、UI语义树/布局、Scene/Prefab结构；原CID分配一次、完整Diff/闭包、Undo/Save/冷开，不能简化作者模型 |
| R4E 多owner与依赖 | 同步扩展create/load/witness/replay/source pin | >2 owner与真实跨域/Library引用、权限、版本身份、故障原子与冷开；不抹引用来过限制 |
| R4F 正常接入余项 | source-aware导入/资源类型/Discard/恢复与外部入口 | 专用Port与普通命令同权威路径，实际CLI/native文件/真实IDB，明确合法Unsupported与未完成项 |

每片源码、测试、实际CLI/无界面运行、文档通过后独立提交。第一片实现不代表R4完成；
后续边界可按实际依赖再拆，但不能省略实际消费者、保存或冷开半边。R3的未变故障/长链
证据复用；只有实现受影响才补相应门，不机械重跑整矩阵。

## 4. R4A 三层设置与格式映射

Author是当前已确认设置；SelectedSaved是可被UndoSave改变的逻辑保存选择；Published
是实际最新PublishedCommit。三者由明确ref及原Source验证区分，不能用cached Manifest
name或当前作者值冒充保存事实。设置Undo/Redo不回滚后来新增的AssetRevision。

新Settings effect携原request cause、before/after Catalog和Settings、完整正反Diff及
权限；普通Domain的metadata不变校验继续保留。Saved选择Diff明确为
`SettingsSavedSelectionChanged`，不虚报作者已修改。

StateRoot的selected_settings及SaveCompletion/SavedSelection的设置边是显式新增字段。
旧合法标量对象None按其原不含设置编辑的语义解释；新writer显式Some，后续WAL/CP不得
丢字段来抹选择。保现有全局VERSION，不承诺旧reader打开新effect；旧reader必须在安装
前fail closed。完整字节/hash/role/版本、closure、预算和原facts/CAS/ordinal身份不跳过。
新字段进原计数承诺，不另发明semantic fingerprint或第二作者authority。

## 5. R4B1 首片交付边界

R4A已独立提交`5352f371`，设置与有效能力的本片核心门通过；本表上方基线列继续
描述`109e604e`时的缺口，不将旧基线状态冒充现在。R4B1接续三层目录持久根和
正式CreateFolder，决策见[ADR-0040](../adr/0040-reference-project-folders-and-creation.md)。

首片只创建单个leaf；嵌套目录须先父后子。复用原唯一folders集合、名称/父位置/冲突
规则及SetFolder历史操作，保原CID、正反Diff、当前权限和预算；目录only SaveAll也
真实发布，Settings/Document scope保持目录隔离。Author、SelectedSaved、Published
各自来源明确，查询为完整有界folders-only集合，不冒充完整Saved Explorer。

目录根v1上限2048项（含标准目录）、路径UTF-8合计1MiB、单路径1024字节和512段，
编码上限8MiB；不是P4分页容量完成。旧合法None仅按原Catalog seed解释，引用到新
effect前必须真实物化；已Some不得在后继丢掉。

本片CLI/无界面核心门已通过，分层收据与source继承以[阶段记录](large-document-p2-p3-progress.md)为准。改名/移动
与删除/恢复分别在R4B2/B3后续收口，含资产子树与其它资产能力归R4C及后续；
Create的Undo不代表通用DeleteEntries已可用，normal_project_ready继续false。

## 6. R4B2 纯空子树改名和移动

R4B1已提交`ae294299`。R4B2复用原Folder effect接RenameEntry/MoveEntries，子树可有
空后代但不能包含资产，整批原targets先验，Asset/Project目标、循环/重叠/冲突继续拒绝。
所有标准目录为seed-only普通目录，显式集合不补默认路径；物理bootstrap布局不随逻辑
目录改名。合法同名/同父为原ResultOnly无变化结果，不生成空Folders effect。

本片核心门已通过，语义/保存与有限验收边界见[ADR-0041](../adr/0041-empty-folder-subtree-rename-and-move.md)
和[阶段记录](large-document-p2-p3-progress.md)。本片不扩资产、Delete/Restore、GUI、
渲染、属性面板或Preview，normal_project_ready继续false。

## 7. R4B3 纯空子树删除和恢复

R4B2已提交`ef86d776`。R4B3沿原DeleteEntries/RestoreEntries接入纯空Folder子树；
目录快照内同时保存活动路径与完整原路径删除记录，Author/SelectedSaved/Published
各自绑定整个bundle。空trash省略保原对象字节，Role、根类型与全局VERSION不变。
原Undo/Redo、N/tailM、Checkpoint/Preserve、SaveAll和UndoSave均涵盖删除记录，部分
保存不顺带选择目录。标准目录继续seed-only，显式快照不补默认路径。

恢复遇原路径占用或缺外部父目录明确拒绝，嵌套记录先父后子；允许活动/历史路径复用，
同root墓碑未恢复前不能再删。当前权限、批次原子性和完整Diff保留，Host提供独立
Restore prepare/授权。2048总路径和1MiB合计预算同时覆盖活动与所有删除记录的出现
次数及重复root字节，不把trash变成未计费空间。

本片CLI/无界面核心门已通过，设计与有限退出门见[ADR-0042](../adr/0042-folder-trash-bundle-and-restore.md)，
分层实际结果见[阶段记录](large-document-p2-p3-progress.md)。本片不支持含资产子树或
资产墓碑，R4C–F及整体R4/P3仍未完成；normal_project_ready保持false，GUI/属性/渲染
后置，Preview不动。

## 8. R4C 当前资产生命周期缺口与阶段

本节重新核对基线为R4B3提交`9d823632`，2026-10-28。上方第1节继续保留初始基线，
不能将较早旧reducer或DTO支持计为reference producer。下表记录该基线当时的缺口，
本批C2–C5的实际进展以第9节及阶段记录为准。当时六项资产命令已有公开参数与
Checked Host接入，资产目标尚缺完整reference effect、保存与冷开链。

| 能力 | R4B3基线缺口 | 分阶段边界 |
| --- | --- | --- |
| 已有资产改名/移动 | 被纯目录producer拒绝；缺路径元数据effect、逻辑保存选择及冷历史 | R4C1先接已有合法owner的Asset目标，含全Asset批次；不增owner、不改正文或版本身份 |
| 含资产目录改名/移动 | 目录prefix同时改变资产路径，不能用Folders effect暗带Catalog修改 | R4C2在C1基础上联合目录与资产路径，保完整子树Diff与原子批次 |
| 默认空项目普通创建资产 | 缺owner birth和未保存资产的Saved“不存在”表示；SavedOwner现要求已发布revision，首次保存却需parent=None | R4C3与R4D必要的领域创建/canonical前置衔接；不以trusted pair模板冒充普通CreateAsset，不伪造已保存pin |
| 资产删除/恢复 | 当前只持纯目录trash；缺retired owner/image、资产墓碑、入口/依赖及Saved拓扑 | R4C4按原身份完整删除/复活，原路径冲突拒绝，正文及引用保留；需要C3的owner生命周期基础 |
| 复制 | 正式路径是copy模块的完整闭包和Adapter identity remap，旧事务简化分支不能替代 | R4C5复用原完整copy规则；结构正文依赖R4D，跨资产/Shared/exact pin依赖R4E，不裸复制字节或改成Inline |

创建的缺口横跨initialize、load、witness、Save before/after与replay，不是Index缺少remove
或只需提高2-owner上限。完整R4C仍包含默认空项目创建和全部资产生命周期，不能因C1
已有资产路径通过就把这一行改成完成。R4C与R4D/E的依赖在各片实际准入时继续核对。

R4C1的CLI/无界面核心门已通过。沿原Catalog持不可变路径端点证明，在原StateRoot记录可UndoSave的路径选择；
只投影AssetId对应的path/display_name，不还原后续保存revision或Settings。dirty按
路径投影比较，不能把Settings或revision引起的Catalog hash变化当路径修改。
仅SaveAll选择路径，部分保存保持隔离；三层路径分别与各自目录来源验证父闭包。
实现合同见[ADR-0043](../adr/0043-reference-asset-paths-and-saved-selection.md)，
实际门禁状态见[阶段记录](large-document-p2-p3-progress.md)。

实际验收还核出reference公开Saved读取曾绕过published_state返回Author，现统一到
已维护的真实Published，逻辑SelectedSaved仍走独立根；SavedAssets、publication
snapshot与Saved domain都有撤销后的独立回归。这是本片明确的来源收敛，旧实现不能
冒称本来就是Published。C1不支持普通birth/death/restore/copy，完整R4C仍未完成。

## 9. C2–C5 联合开发与一次集成验收

基线为`c738307a`。按用户最新要求，C3/C4/C5并行实现，C2一并纳入共享基础和最终
集成批次；开发不逐项执行功能验收或提交，整批源码冻结后统一验证。本批核心门已通过，
Core 13、Native真实文件2、真实Chrome IndexedDB 2与Host/schema 3项功能门已通过；
实际CLI已完成原项目的已保存进程中断恢复、两次新PID冷开及正式正常关闭。旧候选的
unknown/forced退出单列，不抵正常close门。具体源码继承、首红与修复证据见阶段记录，不把编译、源码审计
或诊断运行计为功能通过。

本批当前领域为已注册reference canonical的Blueprint，保每层活动Author/Selected/
Published最多2个owner。已接受身份与退休记录不复用，active加retired最多2048，
仍受原Catalog/Archive/作业预算约束；不把2-owner误用于永久身份库存。UI/Scene、
Library/Shared及真实跨资产依赖继续由R4D/E提供，不通过删除引用来满足profile。

共享层统一ResourceTopology effect、完整真实Archive和原来源witness，Saved index稀疏
表示真实不存在；每层最多2但旧Selected与新Author并集最多4条选择变化。首次保存不
造假pin；新owner的Document单独保存明确要求SaveAll，不隐式发布父目录或其它资产。
复制复用正式exact-source/remap，保正确版本库存，但新target仍为未保存作者状态。
逻辑选择与实际Published分别推导，二者不同时即使没有逻辑变化边也允许真实发布，
不制造空checkpoint或无变化正文版本。详细合同见
[ADR-0044](../adr/0044-resource-lifecycle-and-sparse-saved.md)。

最终门聚合验证Create→目录联合路径→Delete/Restore→首次Save/UndoSave→Copy→保存与
冷开，以及原ID/内层身份、main、原结果事实、取消/权限/冲突/预算与缺坏材料恢复。
复用未受影响C1/R3收据，实际测试只在集成后由唯一QA执行，GUI/属性/渲染与Preview不动。
本批闭合canonical Blueprint的C2–C5核心范围；其它领域、引用能力及后续R4D/E/F仍按
第3节分片推进，normal_project_ready继续为false，不将本批称为完整R4/P3完成。

## 10. R4D 首片：普通蓝图节点编辑

2026-10-29 用户批准先接通普通独立 Blueprint 的添加、移动、删除节点，再逐版接入
连线及界面闭环。第一版以可逆结构增量复用现有领域规则和正式 Project Command，
补齐驻留索引、持久校验、历史与保存冷恢复，不通过 GUI 直接改正文。
本版专用自动测试和 Native 添加、移动、删除、保存冷开已通过；广包回归及平台边界见
[第一版记录](blueprint-node-editing-v1.md)，长期边界见
[ADR-0045](../adr/0045-blueprint-node-topology-edits.md)。
本首片不开放连线新增、属性、片段、内嵌行为或跨资产依赖，也不提高原 owner 与预算上限。

## 11. R4D 第二版：普通蓝图连线编辑

2026-10-29 用户批准接续第一版，实现 `blueprint.pin_connect` 与
`blueprint.pin_disconnect` 的 Reference producer。沿用共享领域规则，同事务处理
连接替换及展示清理，并补齐正反历史、保存冷开和无变化请求的零历史证明。
本版专用测试、Input/事件期映射、Native 连接断开替换及保存冷开已通过，具体证据和限制见
[第二版记录](blueprint-wire-editing-v2.md)
与 [ADR-0046](../adr/0046-blueprint-wire-topology-edits.md)。本版不扩大 owner、预算、
Library/Shared 或内嵌作者能力，也不将正常项目全部能力标为已完成。

## 12. R4D 第三版：基础蓝图界面闭环

2026-10-29 完成普通独立蓝图空白右键搜索、按源绑定的真实能力状态和中文失败提示。
正式生产 UI 自动化已覆盖创建、连线、历史、保存双冷开，Native 已完成搜索、粘贴
即筛选、编辑、保存冷开/继续写、只读与未支持原因可见性；具体候选、排除项和未验
门见[第三版记录](blueprint-ui-workflow-v3.md)，设计边界见
[ADR-0047](../adr/0047-blueprint-ui-availability-and-search.md)。
这只闭合已支持的基础节点/连线 GUI，不开放属性、图组织等缺 producer 的写入，
不将其它领域、Web 浏览器或完整正常项目能力计为完成，`normal_project_ready` 仍为 false。

## 13. R4D 第四版：普通蓝图节点属性

默认 Reference 项目的普通独立 Inline Blueprint 接入 `blueprint.property_set`，
常量、Print 配置、Format 参数数量及既有类型化节点参数继续复用原领域规则。
固定字段使用稀疏 NodeDelta，动态参数用冻结请求的可逆拓扑增量；统一 ProjectSession
拥有作者状态、事务、Undo/Redo 与保存冷恢复。已有合法 LibraryCall 的字段覆盖路径
保持原严格规则，其它函数库操作不因此开放。

具体字段、候选、自动化、Native 实际交互及未验门见
[第四版记录](blueprint-node-properties-v4.md)，决策见
[ADR-0048](../adr/0048-blueprint-node-properties.md)。其它领域、Shared／内嵌行为、
声明及图组织等 producer 不随本版放开，`normal_project_ready` 仍为 false。

## 14. 有界多资源创建与基础编辑

现有 Blueprint、UI、Scene、Prefab、RenderRecipe 模板统一接原 CreateAsset。
active owner 按现有 canonical 单 leaf 证明扩至 16，Saved 来源／目标各不超过 16，
稀疏差集可为 32；known identity、完整校验和原工作量／字节预算保持。类型能力
按 Session 的 create_kinds／asset_creation 投影，不能由“某个 Adapter 可建”推断全部。

UI 增加原 owning root 的有界结构变体，Scene／Prefab 可在无 Blueprint 附件时拥有
真实 typed root，Recipe 使用原小正文 codec；各自只登记实际基础 producer。
创建、编辑、历史、保存与冷开实际结果见
[交付记录](resource-creation-basic-editing.md)，决策见
[ADR-0050](../adr/0050-resource-creation-basic-editing.md)。导入和跨资源依赖拓扑未随
本分片完成，`normal_project_ready` 保持 false。

## 历史记录：R4D-P1 受限属性分支

以下保留原分支的阶段证据。当前能力以上述第四版为准，合并不恢复旧的四标量限制。

2026-10-29 用户授权从 `07b90056` 接入默认 Reference 普通独立 Inline Blueprint Program 的
受限 `blueprint.property_set`。本节记录当前片已验核心范围；第 1 节仍保留最初基线，
第 10–12 节的节点／连线／GUI 局部通过不自动成为本片属性证据。

| 字段 | resident 模板／NodeProperty | 请求 SemanticValue | 当前状态 |
| --- | --- | --- | --- |
| `blueprint.title` | 沿原目标范围／标题规则 | Text | 核心/Native/真实IDB/CLI通过；GUI后置 |
| `blueprint.enabled` | 沿原目标范围，required_enabled 函数入口／返回不得禁用 | Bool | 核心/Native/真实IDB/CLI通过；GUI后置 |
| `blueprint.value` | Float／Float | Number | 核心/Native/真实IDB/CLI通过；GUI后置 |
| `blueprint.value` | Integer／Integer | Integer | 核心/Native/真实IDB/CLI通过；GUI后置 |
| `blueprint.value` | Boolean／Boolean | Bool | 核心/Native/真实IDB/CLI通过；GUI后置 |
| `blueprint.value` | Text／Text | Text | 核心/Native/真实IDB/CLI通过；GUI后置 |

Descriptor 登记 operation 不放开同名所有字段：supports_incremental_action 核请求限制，
resident Working 核 value 三元组及完整 Asset／Definition／Graph／Node Ref、原 revision。
String／Name 即使共用 Text property 也不在本片，Object／Color／Vector／Duration、Library
输入／参数／上下文、Library／Shared 和内嵌作者继续按原限制，不因 scalar() 或 descriptor 扩权。

真实修改保原 NodeDelta schema／wire、完整正反 Diff／历史／保存恢复。受支持精确同值用
临时 property_noop 封存 revision／request／NodeDelta、双空 Diff，64 KiB 内重算精确比对，
只走原 ResultOnly；持久 validator／transition 拒绝 proof。最大 revision 下合法同值可核验，
真变化 checked_add；负零不归一，+0→-0 是作者变化。Core command preview 同准入且
verified no-op 先于持久 delta 校验，不能把临时 proof 当历史 delta。

原 32 MiB 正文、owner／身份／quota 不变，属性快路仍受 64 KiB delta／proof 与 128 KiB
正反 Diff 合计等原限制。有效能力在现 limitations 注明受限字段／三元组／请求与节点准入，
不增 capability wire；normal_project_ready 继续 false。

三项编译、独立oracle4项、Native public1项与真实Chrome IDB public1项已通过；
实际CLI同项目28原CID、三owned进程正常close及两次新PID冷开继续写均通过。
Provider重开与实际进程冷开分别记账，未变化证据按分支复用；长期合同见[ADR-0052](../adr/0052-restricted-blueprint-properties.md)，候选与分层
记录见[本片交付记录](blueprint-restricted-properties.md)。GUI／属性面板／渲染后置，Preview
继续暂停，R4E/F、P4 容量及 P5 删除不随本片开放。
