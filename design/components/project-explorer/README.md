# Cell Project Browser 组件设计

## 元数据

- 状态：`approved`（沿用现有 Workbench 风格，无新增独立原型）
- 最后更新：2026-09-03
- 目标平台：macOS / Windows / Linux / Web
- 默认区域：Workbench Bottom Panel
- 默认高度：280 logical px；同一运行态还原原几何，跨启动高度持久化尚未接线
- 权威产品规范：[Project Browser 产品规范](../../../docs/product/ui/project-explorer.md)
- 关联架构：[项目会话、单一 Project Browser 与统一事务系统](../../../docs/architecture/project-session-explorer.md)
- 关联 ADR：[ADR-0017](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0017-project-session-single-explorer.md)

本目录原有 Project Explorer 资产保留为 v1 视觉基线。Project Browser v2 不再单独制作视觉原型，
直接复用 EUI Workbench、TreeView、工具栏、面包屑、Tiles/List、Focus 和 Theme token 的现有
风格。当前实现事实、后续能力和验收规则只在产品规范中维护，不从 v1 视觉资产推断 v2 已拥有的
交互。

## 已批准方向

- 一个工作台只有一个 Project Browser、一个 ProjectSession 和一条项目 History；
- Browser 默认位于 Bottom Panel，Primary Side Bar 留给当前编辑器的业务结构；
- 左侧 Source Tree 与右侧 Asset View 可分别显隐；
- 两者同显时 Tree 只显示 source 与文件夹，Asset View 显示当前目录直接子项；
- Asset View 默认中等 Tiles，并可切换 List；
- 面包屑与前进/后退完成目录导航；
- 单击资源只选择，双击或 Enter 才打开；
- 最大化只扩展同一个 Browser 到整个 Workbench bounds，其它区域为零几何；还原后保留位置、选择、
  模式与滚动；它不是操作系统窗口全屏；
- 所有项目修改仍由 ProjectSession 事务执行。

以上浏览与布局能力已经进入当前组件和 `cell_editor`。最后一项是资源修改必须遵守的架构边界；
当前已经实现重命名输入、两阶段删除确认和右键菜单，真实指针拖放、全局 DragPreview 与外部文件
接收仍未完成。

## 既有视觉复用

以下 v1 视觉资产可作为后续实现参考，但不等于 v2 Browser 已完整复用：

- Folder open/closed 与 Blueprint、UI、Scene、Code、Model、Material、Image 等类型图标；
- Hover、Selected、Focused、Dirty、ReadOnly、Error、Conflict 和 Pending 状态规则；
- 内联重命名、Delete Impact、Undo/Redo 的交互模式；
- Dark Theme、长名称省略、Tooltip、Badge 和全局 DragPreview 的表现方式。

当前 v2 已有两列分隔、Tiles/List、两层显隐、面包屑/历史、固定中等 Tile、最大化/还原、重命名
输入、两阶段删除确认和右键菜单。当前没有搜索、用户可调缩略图、真实缩略图或可见项虚拟化；
Browser 专用 Tooltip/完整状态 Badge、真实指针拖放、全局 DragPreview 和外部文件接收仍需在运行中
的 GUI 内实现和验收。后续不再用静态稿替代实际 GUI 验收。

## 多源模型与未来 Library / Package 后端

当前组件已有多 source、Library/Package origin 和只读 capabilities 模型。未来类库与内容包后端接入
后，资源仍进入同一个 Source Tree 和 Asset View；库资源拖入编辑器时只允许目标项目产生事务，不能
修改库 source 或创建第二条 History。Library 后端、发布、版本解析、下载和挂载协议尚未实现；本目录
不把模型存在描述成已经可用的类库产品能力。
