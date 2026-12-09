# ADR-0041：纯空目录子树改名、移动与默认目录策略

- 状态：Accepted，接续用户于2026-10-28授权的R4B2。
- 日期：2026-10-28
- 基线：R4B1提交`ae294299`。
- 范围：无资产的目录子树RenameEntry/MoveEntries，原Undo/Redo、保存与冷恢复。

## 默认目录的唯一权威

13个标准目录是新项目和早期reference None对象的初始化seed，之后与其它目录同属
`ProjectResourceState.folders`。它们不是不可改名的系统anchor；纯空时可改名或移动，
含资产时按本片统一门拒绝。该策略替代[ADR-0040](0040-reference-project-folders-and-creation.md)
中留待后续决定的标准目录政策，保留其三层根、预算和保存合同。

显式Some目录根的Explorer/Browser投影只读权威集合，不union默认路径或从Catalog补父。
因此标准目录改名/移动后旧路径不会被投影重生。初始化/旧None继续使用唯一标准目录
seed；只持Catalog的旧投影保其推导用途，不能当作显式目录或完整Saved快照。

ProjectLayout的固定物理目录属于bootstrap/存储布局，不是这些逻辑作者目录；本片不
OS rename、重建物理目录或另建路径存储。现产品创建/粘贴/拖入位置从当前Root/Folder
快照解析，模板的固定路径仅用于新项目初始化。未来调用方选择已不存在的旧逻辑目录
应按原目标校验失败，不能为调用方悄悄重建作者目录。

## 操作范围与确定性

RenameEntry仅接受Folder目标；MoveEntries仅接受非空、互不重叠且不重复的Folder
目标集合，目的为当前项目根或已有目录。全部源目标先按原before校验，不能把前项移入
的新路径当后项来源。源子树包括任意层次空子目录，但不能包含活动资产；既有profile
对retired assets/tombstones的全局限制保留。Project/Asset目标、含资产子树、批次循环/
重叠/路径冲突及缺失成员均在安装前拒绝，失败不产生部分目录或历史。

复用原名称、目标和prefix规则，抽共用不读时钟的纯候选供旧wrapper、reference和cold
调用；旧wrapper保资产/Catalog时间策略。reference子树操作保持Catalog、Settings、
owner、images和依赖不变，不新增FolderId、effect或持久版本。

每个实际变化的选择根沿原EntryRenamed/EntryMoved描述整棵子树的prefix改变；反向
目标使用新路径，事件保持选择顺序。完整SetFolder操作集合与before/after Folders根
共同核实所有后代，不能把root事件解释成只移动该行或替后代生成新身份。
目录身份仍为路径，异步目标须保完整project/PR/cursor，旧路径不能静默绑定新对象。

## 无变化、权限与预算

合法同名改名或同父移动在完整目标与当前权限校验后，沿原ResultOnly成功合同返回
空ActualDiff，不改作者根、cursor或History；可保原CID结果事实，不制造before==after
Folders effect。混合批次过滤未变化根事件，全部未变才整批No-op。旧None形状不因
No-op升级Some或物化seed。cold从原请求重算同候选、核空operations/正反Diff及当前权限。

Rename/Move分别复用原project.resource.rename/move与双向project.view；apply、Undo/
Redo和读取继续检查原当前Principal/Host grant及来源。元数据只宣告Folder-only且无资产
的producer，不能由命令DTO包含Asset变体推断资产能力已经支持，normal_project_ready
继续false。

修改前按整目录集合、全部目标和新prefix上界预留clone/rewrite/路径构造费用，checked
计算溢出或上限拒绝不安装候选。保R4B1的2048项/路径合计1MiB/单path1024/深度512，
最终候选沿原完整validator检查父闭包与碰撞，不靠截断Diff、分页或提高预算绕过。

## 保存、恢复与验收

沿原Folders effect、Single cause和三层选择，作者N/tailM、SelectedSaved、Published
各自独立；SaveAll、Checkpoint/Preserve、UndoSave及部分保存隔离合同不变。实际CAS
读取、正反Diff、requirements、原Entry ID/creator CID与历史顺序在冷开复核。
不新增writer、保存算法、恢复plan或格式迁移，不重发未知结果命令。

本片正式保存/冷开还复现旧缓存历史节点再入的新声明缺口：曾写入的缓存节点不等于
本次frozen N可达库存。Save最终历史投影使用fresh HistoryProjection，将完整可达
HistoryNode metadata实际编码到独立batch，以原merge_charged合并；最终D筛选保留
本次实际产物keys，即使它们曾出现在pending prefix。旧prefix库存不等N当前闭包，
不能让后置差集再次删掉本次carry。保原reader和闭包审计。
这一最小修复的代价是受原预算约束的O(nodes≤1999) metadata投影；普通编辑保cache，
Entry及领域正文不在此重新编码。1000引用上限门只验证metadata预算和完整树，不作为
1000次实际事务或冷恢复容量证明。

本片以Native真实文件、真实Chrome IDB、CLI实际改名/移动/保存/关闭新PID冷开、
有限拒绝/预算/权限/cold材料正反控验收。全部默认目录普通策略与不复活、合法No-op、
真实旧None No-op及prefix增长拒绝有独立收据；未受影响R4B1/R3证据按源和路径复用。
源码、编译、测试、运行及未验分别登记于[阶段记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/large-document-p2-p3-progress.md)。
GUI、属性面板和渲染验收后置，Preview不动；Delete/Restore及含资产子树继续后续阶段。
