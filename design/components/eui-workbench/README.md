# EUI Workbench

## 元数据

- 状态：`implemented`
- 最后更新：2026-08-28
- 目标平台：macOS / Windows / Linux / Web
- 设计画布：1440 × 900
- 关联规范：[UI 设计系统](../../../docs/product/ui/design-system.md)
- 关联实现：`eui_components/src/workbench.rs`

`Workbench` 是与业务无关的应用工作台容器。它复刻 VS Code 的空间组织规则，但不包含
文件系统、编辑器、终端、搜索、源代码管理或扩展服务。调用方提供 Widget 内容，组件只
负责布局、区域显隐、位置切换、拖动尺寸和状态快照。

## 视觉稿

[![EUI Workbench 默认布局](workbench-overview-v1.svg)](workbench-overview-v1.svg)

## 稳定区域

| 区域 | 默认尺寸 | 规则 |
| --- | ---: | --- |
| Title Bar | 35 px | Leading/Center/Trailing Slot、标题和内建布局控制；不拥有窗口系统按钮 |
| Activity Bar | 48 px | 跟随 Primary Side Bar，始终位于工作台外缘 |
| Primary Side Bar | 260 px | 可移到左/右、折叠、拖动调整宽度 |
| Editor Area | 弹性 | 始终吸收窗口尺寸变化，最小宽度 320 px |
| Secondary Side Bar | 300 px | 永远位于 Primary Side Bar 对侧 |
| Panel | 220 px | 支持 Bottom / Left / Right、折叠和最大化 |
| Bottom Bar | 22 px | Left/Center/Right Slot；不直接读取应用状态 |

静止 splitter 的视觉宽度为 1 px，命中热区向两侧各扩展 4 px；Hover 和 Drag 使用主题
Accent，不能通过加粗整个面板边框模拟命中状态。外层 Workbench 与嵌套 DockPanel 使用
同一套 `1 + 4` sash 契约。

## 主题与样式

- `WorkbenchTitleBar` 和 `WorkbenchBottomBar` 是正式 Widget，不再由 Workbench 分散手写子内容几何；
- Title Bar 内建 Primary、Panel、Secondary 三个系统布局按钮，应用只能在三个业务 Slot 中布局内容；
- macOS 菜单走系统菜单栏，只省略 Title Bar Leading 菜单，其他 Slot 与系统按钮保持跨平台一致；

- Workbench 的 Canvas、Surface、Field、Border、Text、Muted 和 Accent 全部读取 EUI
  Theme 语义角色，不保存独立的固定深色副本。
- 声明式 CSS 使用 `wb-` 命名空间，避免在不支持后代选择器的 EUI CSS 中污染其它页面。
- `WorkbenchStylePatch` 只覆盖显式字段；切换 Theme 时，其余字段继续继承新的 Theme。
- `ActivityBarStylePatch` 对声明式宽度、条目高度和图标尺寸执行同样的字段级覆盖，避免
  尺寸 CSS 把 Activity Bar 冻结在初始主题。
- 示例的 Dark/Light 两套外观共享同一份 `token(...)` CSS，不维护重复色板。
- Editor Group、Explorer、Search 与 Source Control 示例分别复用 `TabView`、`TreeView` 和
  `ListView`，不以 Label/Frame 重新描一套控件皮肤。

## 交互契约

- 再次激活 Activity Bar 当前项目时，仅折叠 Primary Side Bar，不销毁页面状态。
- Primary Side Bar 改到右侧时，Activity Bar 同步移到最右外缘，Secondary Side Bar 移到左侧。
- Panel 改为 Left/Right 时只占用 Editor Area 的空间，不覆盖两侧 Side Bar。
- 拖动区域尺寸必须受最小/最大尺寸约束，并通过通用 `UiAction::Resized` 输出变化。
- 布局状态由调用方决定是否持久化；Workbench 只提供可序列化快照和恢复接口。
- 宽度不足时优先保留 Editor Area，再压缩 Secondary、Primary；不静默改变用户的显隐状态。
- 所有子内容都保留在 Widget Tree 中，隐藏区域使用布局显隐而不是销毁后重建。
- Primary Side Bar、Secondary Side Bar 和 Panel 是同一个 Tool View 拖放域，页面可以六向互移；
  即使 Panel 初始为空，也使用空 `SideBarHost` 保留落点。
- Primary/Secondary 内容区使用上/下 Dock；Bottom Panel 内容区使用左/右 Dock。Panel 移到
  Left/Right 后，Dock 轴同步切回上/下。
- Editor Area 内部使用可嵌套 View Split Tree；Tab Bar Center Drop 负责移动/排序，内容四边
  Drop Zone 负责创建 Left/Right/Top/Bottom Group，布局反馈使用透明 Accent 面。
- Editor Area 的文档/View Group 不加入 Tool View 拖放域，不能拖入 Primary、Secondary 或 Panel。
- 高级编辑区状态包括 Group Maximize/Expand、左侧 Pinned Tab、单一 Preview Tab 和
  Split-in-Group 双 Pane；Alt Drag 与窗口外 Drop 使用宿主请求，不在组件层复制业务 Widget
  或创建平台窗口。

## 非目标

- 不注册文件、终端、搜索、调试、Git 或 AI 命令；
- 不持有文档、Editor Group 模型或业务 ViewModel；
- 不依赖 `app/*`、`arena/*`、`eui_winit`、数据库或 Blueprint；
- 不复制 `EditorWorkspaceShell`，两者保持独立公开组件。
