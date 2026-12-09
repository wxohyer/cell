# ADR-0043：已有资产路径与逻辑保存选择

- 状态：Accepted，接续已批准的P3-R4C资产生命周期分片。
- 日期：2026-10-28
- 基线：R4B3提交`9d823632`。
- 首片：R4C1已有合法owner的Asset改名/移动，不改变owner集合或领域正文。

## 范围与现有规则

[R4矩阵](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/large-document-p3-r4-capability-matrix.md)重新核对六项资产命令。
普通创建需要owner birth、未保存资产无Saved pin与首次revision；删除/恢复需要完整
资产墓碑、retired image及拓扑；复制需要正式Adapter身份重映射。这些后续分片不能
通过放宽Unsupported或用模板替代领域创建来完成。

本片仅接原RenameEntry的Asset目标和原MoveEntries的全Asset非空批次，保现有至多
2个合法owner、无跨资产依赖和无retired资产限制。Folder-only沿R4B；混合Asset/Folder
与含资产目录子树后续单独收口。全部原targets先验，原名称、父位置、冲突和权限规则
复用共同纯路径候选；合法同名/同父走ResultOnly，不增加作者cursor和History。

资产ID、正文、ImageId、作者revision、内容pin和已有版本库存均保持；路径命令不能
借改名分配新资产，不能将working copy强制设dirty来冒充正文变化。reference纯候选
不读取时钟，旧资源wrapper的时间策略保持原合同。

## 唯一权威与不可变证明

作者路径仍属于ProjectResourceState.catalog。新增AssetPaths effect，保存原
before_catalog、after_catalog和完整正反Diff，使用既有Role::Catalog，无新Role或全局
VERSION。端点只允许AssetRecord的path/display_name改变；owner/kind/tags/created_at、
权限、入口、依赖、Settings、正文、revision和时间都不能借路径effect改变。
原请求cause、逻辑Entry身份及完整候选在接受和冷开时共同核对，CAS存在不替代字节验证。

目录和路径会随历史变化，旧记录不能借当前目录或当前资产路径证明当时合法。
因此Folders effect新增必填before_catalog，Settings与AssetPaths effect新增必填
before_folders。它们记录原时点的完整来源，使冷开继续在完整source上调用原纯候选，
保留目录空子树前提及父闭包；不以无资产子状态或删除validator替代来源证明。
Undo/Redo两栈还须交叉核对路径投影、目录根与设置根；WAL Execute绑定真实before
来源，Undo/Redo允许后续保存造成raw Catalog差异，但仍核原拥有端点和其它维度。
这些证明进入原实际对象闭包和预算，不新增不受审计的来源信用。

用户已允许重新定制项目格式，本片不为缺少必填证明的旧effect猜测上下文或补写历史；
这些记录明确拒绝。原payload Role与全局VERSION不增加，不承诺旧项目兼容。
新writer接受后的Entry/CID仍不可重造，保存、重放和结果生命周期继续保原身份。

保存之后，current_revision及时间可能已经变化，直接重放整条旧SetAsset会冲突或覆盖
新pin。因此本片增加窄SetAssetPath操作，只校验和替换原path/display_name；其它字段
保持当前值。该操作由新reference producer构造，原通用from_states和旧事务SetAsset
策略不改。Undo/Redo与冷恢复仍绑定原不可变Entry/CID，不能重建一条“同ID”的新历史。

## Author、SelectedSaved与Published

Author取当前目录记录中的路径，Published取实际PublishedCommit.catalog。
StateRoot增加可省略的selected_asset_catalog，指向已选择路径的原Catalog证明；None
只按该state自己的catalog解释旧未编辑状态。首次路径修改物化原选择后，后继WAL、
Checkpoint和结果快照必须保留Some，不能降回None抹掉保存选择。

选择根只解释AssetId到path/display_name的投影，不能把整Catalog装回作者状态或覆盖
Settings、后续revisions、时间与入口。Catalog hash也会随Settings及保存版本变化，
因此dirty和No-op按有界、严格排序的路径投影比较；源Catalog的ref/hash与路径投影
token分别表达，不新造可写索引或另一份资产权威。

新AssetPathsSource查询提供明确三来源、原project/revision/cursor、路径source_token
与确切catalog_token，coverage仅为asset_paths_only。它不提供正文、资产墓碑或完整
Saved Explorer。现有旧资产列表saved的Published含义保持，不冒充逻辑路径选择。
所有平台与CLI/Agent共用同一QueryPort，Host只附加当前上下文与委托授权。

本片验收还核出旧reference的`saved_publication_state`曾直接返回作者state。R1a历史
接入说明将其当logical Saved，而helper、公开Saved metadata/domain/entrypoint及
publication snapshot的现合同均为LastPublished；路径可编辑后，这一差异会直接使
Saved查询返回未发布路径或撤销后的逻辑pin。本片明确移除该reference捷径，统一读取
Session已维护的真实published_state，保Legacy原fallback和当前作者权限策略。
这是公开Saved数据来源的明确收敛，不能表述为原实现一直已读Published。逻辑选择仍
由原selection根和显式来源表达，显式revision读取也保持原身份，不回滚物理发布。

## 保存、尾部与冷恢复

仅SaveAll选择路径，CommitWorkingCopy和SaveSettings保持路径隔离。即使领域正文
全部clean，路径dirty也必须真正发布；路径单独保存不制造无变化的内容revision。
保存选择使用AssetPathsSavedSelectionChanged Diff，不发作者改名/移动事件冒充选择。

冻结N的物理候选从原Published派生，只叠加N的路径投影，再执行原正文、Settings与
目录选择。N后接受的M保持作者尾部；原Checkpoint/Preserve与UndoSave顺序决定逻辑
选择，UndoSave不回滚已发布路径。选择边、witness、结果快照、实际新对象声明和所有
闭包按原预算计费与验证，保B1有界cold future和B2 fresh History/final D carry。

Author、SelectedSaved、Published路径必须分别使用相应目录集合校验父存在与冲突。
移动到未保存新目录后两来源可以不同，不能用作者Catalog验证Saved目录，更不能删除
父闭包检查来允许合法分叉。历史Settings/Domain只改变各自拥有字段，路径变化由原
AssetPaths端点、cause和WAL/历史顺序独立证明，不全局放宽Catalog相等校验。

## 验收与后续

本片以Native真实文件、真实浏览器IndexedDB和正式CLI无界面为验收范围，分别核原
Asset/Entry/CID身份、批次与No-op、取消/当前权限、保存后Undo不覆盖新pin、三来源与
部分保存隔离、N/tailM、保存/正常关闭/新进程冷开，以及实际材料缺坏拒绝与还原。
按受影响调用方运行测试，未变长链与故障证据明确复用，实际状态见
[阶段记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/large-document-p2-p3-progress.md)。

R4C2–5及R4D/E/F继续后续分片，normal_project_ready保持false；本片不代表默认空
项目普通资产创建或完整R4C已完成。GUI、属性面板与渲染验收后置，Preview不动。
