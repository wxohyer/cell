# ADR-0017：每项目单一会话、Explorer 与事务历史

- 状态：Accepted；项目会话、浏览器和命令所有权不变，历史布局部分已替代。
- 日期：2026-08-31

> 下文的单一项目级 `OperationHistory` 是当时的布局。现行文档工程中，每个打开文档的
> 多视图共享由同一 ProjectSession 托管的有界内存历史；见[文档分区合同](../architecture/document-scoped-project-storage.md)。

## 背景

Cell 当前分别开发 Blueprint、UI 和 3D Scene 三个 Workbench 应用。它们的页面布局和编辑器
能力会明显分化，因此不应共享完整 UI Scaffold；但它们编辑的是同一个项目容器，需要共享资源
目录、稳定身份、文档组织、事务、撤销/重做、权限、版本和恢复语义。最终产品还会把三个编辑器
组合到一个项目级工作台中。

如果每个应用或编辑器分别持有资源树、Working Copy 和历史，会出现三个 Explorer、三套撤销栈、
跨资源操作无法原子提交、路径与 AssetId 不一致，以及合并应用时复制状态等问题。如果把活动会话
放进 `db`，又会让持久化内核拥有 UI 生命周期、打开编辑器和领域 Provider 编排，破坏模块边界。

现有 `db` 已具备 ProjectWorkspace、ResourceCatalog、不可变资源 Revision、Checkpoint、
ReversibleOperation、ChangeSet 和 OperationHistory；`cell_semantics` 已具备类型化 Action、expected
Revision、Snapshot 和 Diff，但尚无项目级高层编排者。

## 决策

### 单一项目会话

- 一个打开的 `ProjectId` 在一个宿主进程中最多对应一个权威 `ProjectSession`；
- 一个可写 ProjectSession 持有项目 Revision、Working Copy 注册表、Adapter 注册表、事务管理器、
  一个项目级 OperationHistory、Diff 订阅和单写者租约；
- 打开同一项目时返回现有 Session Handle，不创建第二份 Catalog 或历史；
- 当前三个独立应用遵循同一会话契约，最终统一应用只创建一个会话。

### 新增 `cell_project`

新增 UI 无关的正式 `cell_project` crate 作为项目会话编排层：

- 依赖 `cell_id`、`cell_permission`、`cell_storage`、`cell_semantics` 和 `db`；
- 不依赖 EUI、渲染、应用或 Blueprint/UI/Scene 具体实现；
- 领域能力通过应用注册的 Adapter/Provider 进入；
- `db` 继续负责持久化资源内核，不拥有 ProjectSession 生命周期。

### 单一 Explorer

- 最终项目工作台只有一个 Explorer；
- 当前三个应用可以分别显示同一个 `ProjectExplorer` 组件，但不能各自实现权威资源树；
- Explorer 只消费项目快照并输出 `ExplorerAction`，不直接访问文件系统、Catalog 或存储；
- 三个应用继续维护各自 XML/CSS，复用组件而不复用页面布局。

### 统一命令与事务

- Explorer 和所有编辑器的数据写操作都转换为 `ProjectCommandRequest`；
- 请求携带 principal、expected ProjectRevision、label、merge key 和 dry-run；
- ProjectSession 统一执行校验、权限、依赖、领域适配、持久化、历史、审计和 Diff；
- 一个命令最多提交一个原子 ProjectChangeSet 并发布一个有序 ProjectDiff；
- 失败、拒绝、dry-run 和 Revision 冲突零副作用；
- 重命名、移动、删除和 Undo 保持 AssetId 不变。

### 项目级撤销历史

- 一个项目只有一个 Undo/Redo 时间序列；
- Explorer、Blueprint、UI、Scene 和未来编辑器的 ChangeSet 进入同一历史；
- Undo/Redo 也经过权限、事务、持久化和 Diff；
- 选择、展开、滚动和 Panel 尺寸等 UI 状态不进入项目历史；
- rollback、会话 Undo/Redo、恢复日志、Asset Revision 和 Project Checkpoint 保持不同生命周期。

### 单写者

- 过渡期三个独立进程不得同时写同一 `.cell/` 工程；
- 第二个进程默认只读打开并显示当前写入者，不静默抢占；
- 最终统一应用通过进程内 `ProjectId -> ProjectSessionHandle` 注册表保证唯一会话；
- Desktop 和 Web 使用不同租约实现，但共享命令、Revision 和 Diff 语义。

### Explorer 决策

- 默认将 `Content/` 扁平显示在项目根下；
- 默认隐藏 `.cell/`、`project.json`、对象存储、恢复日志和缓存；
- 项目根使用项目身份图标，受管资源按 AssetKind 显示类型；
- 单击 Preview，双击或 Enter 固定 Tab；
- 第一阶段文件夹使用规范化相对路径身份，出现独立身份需求后再引入 DirectoryId；
- 普通删除可撤销，永久清理由独立垃圾回收策略执行。

## 后果

### 正面

- 三个编辑器共享项目事实和事务，而不被迫共享布局；
- 跨 Explorer 和领域编辑器的 Undo 顺序一致；
- 最终合并应用只调整组合根，不迁移项目格式或拼接三份历史；
- UI、人类操作、自动化和 Agent 可以共享类型化 Action、Revision 和 Diff；
- 权限、审计、恢复和并发保护集中在一个可信入口；
- `db`、`cell_semantics`、领域模型和 UI 的职责保持清晰。

### 负面与成本

- 需要新增 `cell_project` crate 和 Adapter 注册协议；
- 现有旧 ProjectRepository 快照历史及领域直接写入口需要分阶段迁移；
- 多文件 Content 与 Catalog 提交需要 staging、提交清单、恢复标记和故障注入测试；
- 过渡期需要项目租约，限制三个独立应用同时写入；
- ProjectExplorer 需要扩展 TreeView 的通用图标、激活、右键、重命名和拖放能力；
- 统一应用必须等系统契约成熟后创建，整体工期比直接拼接三套 UI 更长。

## 替代方案

### 每个编辑器拥有自己的 Explorer 和历史

拒绝。会形成多份权威状态，无法定义跨编辑器事务和撤销顺序，最终合并成本最高。

### 把 ProjectSession 放入 `db`

拒绝。`db` 不应拥有活动编辑器、Widget、进程租约策略和领域 Provider 生命周期。

### 把 ProjectSession 放入最终应用

拒绝作为长期方案。过渡期三个应用会复制编排代码，系统契约无法独立测试或复用。

### 立即合并三个应用

拒绝。当前编辑器业务尚未分别成熟，提前合并会把临时状态和布局耦合成新的事实来源。

### 用整项目快照实现统一 Undo

拒绝。大项目、二进制资源和跨资源操作的内存/持久化成本不可控，也无法正确表达合并键和局部
故障恢复。

### Explorer 直接操作文件系统

拒绝。会绕过 AssetId、Catalog、权限、引用、事务、历史和 Web 存储契约。

## 关联文档

- [项目会话、单一 Explorer 与统一事务系统](../architecture/project-session-explorer.md)
- [项目会话与 Explorer 实施计划](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/project-session-explorer-implementation-plan.md)
- [Project Explorer 产品规范](../product/ui/project-explorer.md)
- [文档与资源管理系统](../architecture/document-resource-system.md)
- [工程容器格式](../architecture/project-container-format.md)
- [ADR-0006：统一文档与资源存储](0006-document-resource-storage.md)
- [ADR-0015：统一语义协议与领域语义适配](0015-cell-semantic-system.md)
