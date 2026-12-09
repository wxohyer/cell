# ADR-0044：联合资源生命周期与稀疏 Saved

- 状态：Accepted，按用户2026-10-28要求并行开发C3/C4/C5，整体完成后统一测试。
- 基线：R4C1提交`c738307a`。
- 范围：C2含资产目录路径，C3普通创建，C4删除/恢复，C5正式复制的共同核心。
- 当前实施状态：限定Blueprint核心的功能与实际CLI原项目恢复/冷开/正常关闭已通过，按联合批次独立提交；证据与旧候选退出边界见阶段记录。

## 并行边界与领域范围

各producer准备未经reference来源证明的候选，统一builder拥有原Command、Entry/CID、
Diff、权限、对象/index声明与接受；统一保存和cold解释生命周期。不得各建作者、历史、
墓碑或文件写入规则。开发阶段只做必要编译/静态检查；整批代码冻结后一次执行去重的
功能、Native真实文件、真实Chrome IndexedDB和CLI无界面验收，通过后同步文档提交。

产品当前仅接入reference canonical的Blueprint进入本批生命周期，Core保持Adapter
通用，不以模板替代普通创建，不把尚无descriptor的UI/Scene/Library强开。每层活动
Author、SelectedSaved和Published各最多2个owner；旧Selected与新Author不一定同集，
因此一次选择最多4条边。已接受身份由Catalog.assets与retired_assets唯一保留，总计
最多2048，退休不占活动2的名额；不允许删除后复用旧ID。作业、正文、History、CAS、
访问与future上限不提高，normal_project_ready保持false。

C2先支持all-Folder原根的改名/移动，可含资产、空后代及无变化根；原all-Asset操作
保留，Asset/Folder类型混批明确Unsupported。原targets整批先验，不将前项产物当成
后项原源；主目录prefix不改历史Archive路径。一次joint Entry同时更目录与资产路径，
方向、空变化及授权由原根结构和原请求证明，不能把目录改名的子资产parent变化误当
独立move权限，也不能信历史自报capability降权。

## Saved 不存在与真实版本

Author index精确对应活动作者库存。Saved index稀疏对应逻辑选择库存，可缺新born，
也可保留作者已删除但尚未选择删除的owner。SavedOwner仍只表示真实immutable
revision，不设零ID、临时pin或假初始版本。完整有界Saved集合用真实membership、
root count、唯一性与selected inventory证明Absent；不凭未查到一次对象作缺席证明。

将selected_asset_catalog升级并统一命名为selected_resource_catalog，含库存及业务
metadata投影；新根从初始化起必填，不借None按新Author猜Saved。路径查询继续独立
typed投影，不从整个Catalog hash推dirty。选择不覆盖后来的版本库、当前pin、时间、
权限或其它非拥有字段。完整不可变版本与永久身份不受Undo/UndoSave撤回。

known Catalog中active与retired的current_revision都由当前SparseSaved解释：存在真实选择
才为Some，否则None；不能让退休record携带某次重放时偶然留下的pin。仅active正文更新
当前dirty，retired没有额外作者正文。实际Published保持独立读取；Archive中的删除时
资产记录保原历史值。已知身份的updated_at同时保留真实发布后的单调最大值，覆盖
保存N期间已被作者tail移入retired的资产，不随Absent选择退回创建时间。

reference的当前作者dirty只检查活动working copy；Native/Web只读查询与Session发布
状态使用同一解释。墓碑的dirty_at_delete是恢复所需历史，不是当前未保存正文；
Archive尚未选择或尚未发布仍由三层根比较判定，不能因此误报完全发布。Restore后
重新按当前Saved解释dirty，不为通过关闭门清除墓碑标记。非reference原规则不随此调整。

首次或恢复后的SavedAbsent需要新记录时parent=None；已有逻辑选择时取其明确parent。
选择前先核scope/实际Published库存。顺序为：语义完全匹配的真实logical SavedOwner；
否则经image、author revision、codec和immutable content核验相等的physical SavedOwner；
否则才生成新revision。复用不改旧record、parent或created_at，不仅比较正文hash。

## 一般 Archive 与真实保留

原Folders只保活动路径，其纯目录trash移入唯一ResourceArchive，统一资产/目录墓碑。
墓碑含原target、folders、assets、dependencies、entrypoints与真实working copy图像
metadata/refs，不重复嵌入正文JSON。Author、Selected和Published各有明确Archive根，
新writer从初始化起完整保存；旧缺字段格式明确拒绝，不补猜或迁移旧Entry。

本批选择完整历史Archive hydration及真实FULL闭包，以继续调用完整来源的纯规则。
Archive的真实成员及image表示谱系必须读取、校验、计费和保留；不声称shallow却在
运行时依赖正文，不造空bytes凑ProjectState。完整活动owner表本身仅是metadata，未归档
且未变化的active B不由此获得历史正文信用；原规则实际需要的引用来源另列强证据。

此选择有明确代价：较小的路径或Settings操作也可能因完整历史Archive而触及原History
64MiB限制。额外的retained canonical-image总量拒绝门沿用64MiB量级，按完整image身份
去重，不是新额度池；实际CAS并集、I/O、stage/resident/work仍照原预算收取。超额必须
稳定拒绝并保留旧确认状态，不删Archive腾空间，也不抬quota。已验证完整ref/codec的
Body Arc仅共享数据，不授CAS存在信用，所有真实根均纳入closure/prune。

Restore保原ID、路径、正文和内层身份，冲突/缺父/入口冲突明确失败；按当前稀疏Saved
重新归一pin/dirty，不能把dirty-at-delete当当前选择。Undo未发布birth也保identity-only
retired记录，供防复用和原Redo；该孤立身份不是用户墓碑，不能通过公共Restore调用。

## 原来源与上下文恢复

ResourceTopology封一条原cause，持完整metadata端点、活动owner表、真实原StateRoot
header与完整Saved membership，以及操作实际相关image和确切版本RawBody证据。
Execute绑定实际before StateRoot，字段自哈希不替代该来源。known-owner解析允许
active加retired供历史/Selected/Archive/exact revision，公开CurrentAuthor仍仅active。

原SourceSaved用于原cause重算，当前Saved用于上下文pin/dirty归一；Save N的checkpoint
插到tail M前后两者可不同，不能强求相等或改造原Entry。源主入口由原Settings证明，
不能用当前entrypoints拼过去Catalog。目录、路径、Archive、库存、main、owner和选择
在WAL/双栈同时校验，晚版本/时间只按明确单调投影保留，不整record回放。

Create/Copy共用冻结的ID映射与一次时间，cold不再次读时钟或分配新ID。普通创建调用
正式Adapter初始工厂与canonical；预声明初始输出上界，不能用总体32MiB文档上界的
双buffer预收而把所有小创建拒绝。Copy复用正式copier和source-aware身份重映射，
保实际source/产物版本内容证据。新copy target是未保存作者状态；归一pin/dirty后重建
真实Diff，不能沿clean source proposal的dirty=false。缺pin不回退latest，不裸复制或
将Shared改成Inline，当前profile不支持的引用明确拒绝。

需要I/O的准备进入原ReferencePrepareStep的owned materialization task：拥有原source、
request、domains、一次时间和同一预算，Native/Web在live锁/borrow外驱动原StorageHost，
完成后回同Core核原来源及当前权限。StorageHost仅Arc共享原字节端口，不重开Session/
backend，不新建writer，不在同步准备中block_on异步存储。维护续原candidate不重做
Create/copy，取消或失败不装半对象。

## 保存与关闭

SaveAll选择完整作者库存、目录、Archive、业务metadata与正文；没有活动owner也可发布
删除。Author等于逻辑Selected但不同于实际Published时，仍须真实发布；全部逻辑选择
边为空时不造checkpoint，即使请求Checkpoint，ProjectRevision仍正常推进。
fullyPublished同时要求logical clean和规范desired metadata/pin/Archive/main物理对齐。

新owner尚无Selected或physical库存时，Document保存明确requires_SaveAll，不能只发
孤立pin或顺带保存所有dirty父目录。partial Settings不能发布指向物理不存在owner的
main。其它partial不选择资源metadata，saved_through按本次覆盖的全部冻结变更独立推导，
不只看路径。冻结N发布、作者M保留及逻辑选择顺序共用Checkpoint/Preserve和原恢复通道。

历史树冷恢复的叶节点解码沿用既有预算Future容器，避免较大子任务被每层递归持有。
原32KiB类型上限与构造前work/stage/resident收费、递归深度/AVL/条数/字节检查保持；
每个实际叶任务仍从原作业累计收取容器费用，不借增大Wasm栈或重置额度恢复。

GUI、属性面板与渲染验收后置，Preview不动；本批源码完成不代表运行通过，实际结果
统一写入[阶段记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/large-document-p2-p3-progress.md)。
