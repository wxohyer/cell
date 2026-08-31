# Cell Project Explorer 组件设计

## 元数据

- 状态：`verified`
- 最后更新：2026-08-31
- 目标平台：macOS / Windows / Linux / Web
- 目标区域：Workbench Primary Side Bar
- 默认宽度：260 px
- 权威产品规范：[Project Explorer 产品规范](../../../docs/product/ui/project-explorer.md)
- 关联架构：[项目会话、单一 Explorer 与统一事务系统](../../../docs/architecture/project-session-explorer.md)
- 关联 ADR：[ADR-0017](../../../docs/adr/0017-project-session-single-explorer.md)

本目录记录 Project Explorer 的设计来源和后续视觉资产。架构、交互、状态、快捷键、菜单、性能
和验收的已确认规则统一维护在产品规范中，不在这里复制第二份权威正文。

## 已批准方向

- 一个项目工作台只有一个 Explorer；
- 三个应用共享 Explorer 组件契约，但继续维护各自的 Workbench XML/CSS；
- 默认将 `Content/` 扁平显示到项目根；
- 默认隐藏 `.cell/`、`project.json`、对象存储、恢复日志和缓存；
- 项目根使用 `project-identity-thumbnail.svg`；
- 单击 Preview，双击或 Enter 固定 Tab；
- Explorer 只输出 Action，所有修改由 ProjectSession 事务执行；
- 多选、拖放和外部导入延后到基础事务稳定后的里程碑。

## 已验证视觉覆盖

M3/M4 已在实际 UI Workbench 中检查：

- 默认、Hover、Selected、Focused 行视觉；
- Folder open/closed 与 Blueprint、UI、Scene、Code、Model、Material、Image 等类型图标；
- Dirty、ReadOnly、Error、Conflict 和 Pending Badge；
- 未打开、Loading、空项目、Error、ReadOnly、Conflict 状态稿；
- 内联重命名、Delete Impact、Undo/Redo；
- 260 px 默认宽度、Dark 主题和长名称单行省略。

尚待 M8/后续视觉回归：Drop Target、Import Progress、Light 主题和多 DPI 对比。

新增稿件继续使用 `draft -> review -> approved -> implemented -> verified` 状态流程，不覆盖已批准
快照。
