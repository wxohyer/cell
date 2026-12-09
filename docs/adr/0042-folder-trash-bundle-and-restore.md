# ADR-0042：纯目录删除记录与原路径恢复

- 状态：Accepted，接续已批准的P3-R4目录阶段。
- 日期：2026-10-28
- 基线：R4B2提交`ef86d776`。
- 范围：无资产目录子树的DeleteEntries/RestoreEntries、原历史与三来源保存恢复。

## 背景

[ADR-0040](0040-reference-project-folders-and-creation.md)建立目录三层持久根，
[ADR-0041](0041-empty-folder-subtree-rename-and-move.md)接入纯空子树改名和移动。
目录删除还需要保存完整子树，才能在保存、Checkpoint/Preserve和新进程冷开后恢复；
只保存活动路径或依赖Explorer缓存都不能满足这个合同。

## 目录快照与唯一权威

沿用现有`Role::Folders`，其payload为`paths`与可选`trash`。每条
`ProjectFolderTombstone`含原`root`和完整`folders`向量，所有者仍为
`ProjectResourceState`；外部查询仅提供投影，不建立第二份作者状态。
空trash使用default与skip-empty，原无删除记录对象的规范字节和hash不变。
不增加Role、根类型或全局VERSION；旧reader对非空新字段明确拒绝，不承诺双向兼容。

Author、SelectedSaved和Published的既有目录引用均指向整个bundle。Folder effect、
Save witness、WAL/Checkpoint、终态及恢复验证都同时处理活动目录和删除记录，不能只
比较活动集合。活动路径与Saved相同但trash不同仍是dirty，SaveAll必须实际保存。
UndoSave只改变逻辑保存选择，物理Published保持原事实；Settings/Document scope不
顺带选择目录bundle。冻结N后的作者M也按整个bundle校验，不丢失尾部删除/恢复。

正式`project_folders_source`查询增加可省略的`deleted_subtrees`，使用相同公开类型。
`source_token`绑定整个bundle，`coverage:folders_only`包含目录域的活动与删除子树，
不包含资产正文、资产墓碑或完整Saved Explorer。保原完整project/revision/cursor与
当前权限校验，不能用当前Catalog推测其它来源的删除状态。

## 删除、恢复与路径复用

复用原DeleteEntries/RestoreEntries候选及正反Diff，将不读时钟的纯目录候选提取为
共同实现；旧事务wrapper保留原时间策略。reference入口仅支持Folder目标，Delete
整棵子树不能含活动资产，内部墓碑不能混入资产、依赖、入口或working copy。
retired assets仍不支持。全部原targets先验，拒绝或取消不安装部分候选。

13个标准逻辑目录继续采用seed-only普通目录策略：纯空时允许删除和恢复，显式目录
快照不补回默认路径。物理bootstrap目录不是逻辑作者目录，不随此命令删除磁盘布局。

恢复使用记录中的原路径。目标路径已占用或外部父目录缺失时明确失败，不覆盖占用者、
不改名恢复、不自动补父。删除记录保留后可以新建同路径活动目录，但在原记录仍存在时
不能再次删除同root；同路径活动目录会阻止恢复。祖先改名或移动不重写历史删除路径。

先删子目录再删父目录可形成嵌套记录；原批次规则拒绝祖先与后代混合恢复，须先恢复
父记录、再恢复子记录。活动集合与trash之间、不同trash之间允许路径重叠，不用去重
掩盖路径复用。每条记录内部则必须非空、严格排序且唯一，首项为root，所有后代位于
root之下并具有完整内部父闭包；记录root严格排序且唯一。

## 权限、预算与格式门

Delete与Restore分别沿原`project.resource.delete`、`project.resource.restore`及双向
project.view权限；Undo/Redo、apply与cold继续检查当前授权。Host增加独立的
`command.prepare.restore`正式路由，prepare生成原opaque plan，取消沿原生命周期，
不能借用Delete授权执行Restore。CLI/Agent构造同一Command，经同一ProjectSession执行。

活动路径数加所有trash内folders的出现次数总计不超过2048；跨记录重复路径照常计数。
原root元数据的重复字节也进入UTF-8合计1MiB预算；单路径1024字节、深度512，Role和
查询上限8MiB不变。复制、构造、读取、编码和重放均按完整bundle计费。

仅Folders采用depth 5、items `12*2048+26=24602`、string 6144的lexical profile。
扫描先限制结构，再以实际词法项数乘64预留typed节点的work/stage/resident，checked
算术失败即拒绝，随后才serde。原输入字节费用保留，不用每次固定收取最大项数预算。
其它Role不扩容，Source C/D、ByteVerifiedCache和有界cold future门保持原合同。

格式登记只更新Folders声明形状与三个bound names，保原方法guard、schema记录数、
family/header类型数和registry。不能用重生成宽泛白名单代替独立审查。

## 验收与后续

本片以CLI/无界面核心为退出范围：完整Diff与Undo/Redo、三来源及部分保存隔离、
N/tailM的Checkpoint/Preserve、原CID事实与详情退休、新Provider冷开、缺坏材料拒绝/
还原，以及Native真实文件和真实浏览器IndexedDB。Host授权、opaque prepare/cancel与
正式CLI保存/正常关闭/新进程冷开另列收据，不能由Core测试替代。
实际结果与证据继承见[阶段记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/large-document-p2-p3-progress.md)。

GUI、属性面板和渲染验收独立后置，Preview不动；含资产子树、资产生命周期、多owner/
依赖及其余领域接入继续按[R4矩阵](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/large-document-p3-r4-capability-matrix.md)
推进，`normal_project_ready`保持false，本片不作为完整R4/P3完成结论。
