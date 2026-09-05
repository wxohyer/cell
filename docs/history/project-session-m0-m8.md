# Project Session M0-M8 historical plan

Snapshot: approved 2026-08-31, archived 2026-09-05.
This is a historical plan, not the current implementation status.
See the [current architecture](../architecture/project-session-explorer.md).

## 实施规划

以下 M0–M8 记录已经完成的 Project Explorer v1、ProjectSession 和统一事务建设过程，是历史实施基线，
不是 Project Browser v2 的现行交互规范。其中 Preview/Pinned、Primary Side Bar 全文件树等旧表述
均由产品规范取代；本节不据此宣称 v2 已完成。

每个里程碑都遵循“实现、测试、实际运行、视觉/交互检查、提交”顺序。没有完成当前里程碑的
验收，不进入下一阶段。

### M0：评审与 ADR

交付：

- 评审本文和 Project Explorer 设计；
- 确认 `cell_project` crate、单写者、Content 扁平和单一项目历史；
- 记录 ADR；
- 固定术语和模块边界；
- 为后续工作建立 Issue/Milestone，不把待办留在权威文档正文。

验证：文档链接、术语一致性、依赖图评审。无代码变更。

### M1：`cell_project` 契约骨架

交付：

- 新建 `cell_project`；
- 定义 ProjectRevision、CommandRequest/Result、Snapshot、Diff、Session 状态和 Adapter trait；
- 建立 mock adapter 与内存测试后端；
- 不接 UI、不迁移任何现有编辑器。

测试：JSON 往返、Revision 冲突、dry-run、权限拒绝零副作用、Diff 顺序和依赖边界。

### M2：只读 ProjectSession 与单写者

交付：

- 接入 `ProjectWorkspace`、ResourceCatalog 和 MetadataOnly 打开；
- 建立进程内唯一会话注册表；
- Desktop 单写者租约第一版；
- 输出只读 ProjectSnapshot 与 ExplorerSnapshot；
- 不实现写操作。

测试：重复打开返回同一 Handle、租约拒绝、只读回退、损坏 Manifest、未知版本和 10k Catalog
按需投影。运行三个应用读取同一 Fixture。

### M3：共享 ProjectExplorer 只读组件

交付：

- 补齐 TreeView 通用图标、激活、右键目标和稳定映射；
- 新建 `ProjectExplorerModel`、`ProjectExplorer` 和 `ExplorerAction`；
- 三个应用分别在自己的 XML/CSS 中组合同一组件；
- 支持展开、选择、Preview/Pinned 打开、刷新和 Collapse All；
- 不实现重命名、删除和拖放。

测试：三应用结构测试、键盘/语义测试、1k/10k 节点性能、Desktop/Web 构建和三个桌面视觉检查。

### M4：资源事务与项目级 Undo/Redo

交付：

- CreateFolder、CreateAsset、Rename、Move、Duplicate、Delete 和 Restore；
- ProjectChangeSet 和统一 OperationHistory；
- source/Catalog staging、恢复 tombstone 和 ProjectDiff；
- Explorer Action 接入命令；
- 全局 Undo/Redo 状态栏与菜单命令。

测试：每个操作 apply/revert、跨资源原子性、失败 rollback、权限、路径安全、引用保护、历史预算、
Undo 后新操作清 Redo。运行并手工检查新建/重命名/删除/撤销。

### M5：Blueprint 接入

交付：

- Blueprint Adapter 实现 validate/apply/revert/encode；
- Blueprint 编辑行为进入 ProjectSession 历史；
- Explorer 与 Blueprint Editor 根据同一 Diff 更新；
- 移除或隔离旧的独立快照历史入口。

测试：节点创建、移动、属性、连线、资源重命名引用、跨 Explorer/Blueprint Undo 顺序、运行图编译
回归。实际运行 Blueprint Workbench。

### M6：UI 与 Scene 接入

先 UI、后 Scene，分别一个可独立回退的提交：

- UI 层级、属性、绑定和资源引用进入统一事务；
- Scene 实体、组件、Transform 和资源引用进入统一事务；
- 每个领域建立固定 Fixture 和 Diff/Undo golden test；
- 三个独立应用达到相同项目命令契约。

不得一次提交同时迁移 UI 与 Scene，以便定位领域适配问题。

### M7：统一应用组合根

交付：

- 新建统一应用组合根；
- 一个 ProjectSession、一个 Explorer、一个 EditorRegistry；
- Blueprint/UI/Scene 作为不同 Editor View；
- 统一打开、切换、保存、Undo/Redo 和关闭流程；
- 三个独立应用移入 `arena/`，作为有期限的试炼与诊断入口。

测试：跨三类资源打开、编辑、Undo/Redo、关闭重开、布局恢复、Desktop/Web 和真实视觉交互。

### M8：恢复、外部变化和导入拖放

交付：

- journal/checkpoint 恢复；
- Desktop watcher 与 Web generation；
- 外部导入、树内拖放、多选和批量事务；
- 冲突诊断与显式解决流程。

该阶段不能与 M4 的基本事务混在一起，以免恢复语义掩盖基础原子性问题。

