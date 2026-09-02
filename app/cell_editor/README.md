# Cell Editor

`cell_editor` 是 Blueprint、UI、Scene 的统一正式组合根。它拥有独立 XML/CSS，不复用三个 Arena 试炼应用的
页面布局；系统层只创建一个平台 ProjectSession、一个 ProjectExplorer、一个全局 History 和
一个 EditorRegistry。

业务控制器只持有 `ProjectSessionHandle` 并调用 `ProjectSessionPort`；它不按
`DesktopProjectSession` / `WebProjectSession` 分支读取 Snapshot、Catalog、History 或执行命令。
平台项目发现、创建/打开和 Explorer 用户状态统一通过 `ProjectStoreProvider`；生产代码不直接
依赖 `DesktopFsStorage`、`WebStorage`、`ProjectWorkspace` 或 `ResourceRepository`。
项目 Future 统一交给 `ProjectTaskHost`：Native 在后台线程执行，Web 使用 `spawn_local`，两端通过
同一 pending/queue/poll 契约返回；Controller 不再直接选择执行器。失败通过
`ProjectControllerErrorCode` 向 UI 暴露稳定类型。

EditorRegistry 按 AssetKind 路由：

- Blueprint → `BlueprintProjectAdapter`；
- Custom(`ui`) → `UiProjectAdapter`；
- Scene / Prefab → `SceneProjectAdapter`；
- 其它资源 → 通用 Asset Inspector。

切换编辑器不会重新打开项目、复制 Explorer 树或重建 Undo 历史。三个独立 Workbench 位于
`arena/cell_blueprint_workbench`、`arena/cell_ui_workbench` 和 `arena/cell_scene_workbench`，作为
领域开发、视觉试炼和回归入口。

Primary Side Bar、Secondary Side Bar 和 Bottom Panel 使用三个 `SideBarHost` 组成统一的 Tool
View 拖放域，View 可以在三者之间双向移动；Bottom Panel 初始为空但仍保留落点。Editor Area 的
文档/View Group 属于独立拖放域，不能移动到这三个 Tool View Host。

## Arena 能力提升规则

- Arena 可以保留各自独立的 XML/CSS 和快速试错界面；
- 可复用领域能力先进入 `editor`、`ui_editor`、`scene_editor` 或 `cell_project`；
- 可复用 UI 能力先进入 `eui_components`，但不提升编辑器专属页面布局；
- `cell_editor` 只组合正式 crate，不依赖 `arena/*`；
- 能力至少通过领域事务/Undo 回归、Desktop 实际交互和 wasm32 编译后，才进入统一编辑器。

M8 增加 stale lease 恢复、checkpoint、Desktop 外部变化检测、Web generation channel，以及
Explorer 多选/批量 Move/Copy/Import 语义。dirty 会话遇到外部变化时进入 Conflict，不静默覆盖。

## 应用菜单

- macOS 使用系统全局菜单栏；
- Windows、Linux 和 Web 在 `TitleBar/LeadingSlot` 使用一个水平 `Menu`，其“文件 / 编辑 /
  帮助”子菜单通过 EUI Popup Overlay 展开；
- macOS 只移除 Leading 菜单；TitleBar 的中央区域、Trailing Slot 和三个内建布局按钮保持一致；
- `BottomBar` 提供 Left/Center/Right Slot，当前未覆盖的区域继续显示 Workbench 默认状态文本；
- `CellEditorCommandRegistry` 是命令定义和执行的权威入口；菜单只提交 command ID；
- 两种菜单表现以及后续快捷键共享同一组命令，不直接包含项目业务逻辑。

“创建项目 / 打开项目”命令接受平台项目选择；Desktop 菜单通过原生 Save/Folder Dialog 补全路径，
再创建或打开真实 `.cell` 工作区。Web 使用 EUI 项目对话框和 IndexedDB 逻辑 `ProjectId`，通过
`WebProjectSessionRegistry` 创建、列举和重新打开项目，不把浏览器下载路径伪装成本地目录。
Web 的 IndexedDB 操作通过异步任务队列返回 UI，并在等待期间保持宿主帧更新；可写 Session 使用
Web Locks API 持有 `ProjectId` 级跨 Tab 写租约，并用 BroadcastChannel generation 拒绝陈旧写入。
项目元数据、事务和恢复状态以 IndexedDB 为权威；`Content/**` 由存储 Provider 镜像到 OPFS，
stamp 不一致时自动回退 IndexedDB，不向编辑器业务暴露后端差异。
“保存项目”创建持久
Checkpoint；“创建蓝图 / UI / 场景”
在 Explorer 当前目录创建对应类型资源；撤销/恢复进入项目级 History；剪切/复制/粘贴操作当前
Explorer 项目资源。帮助菜单提供 Cell 文档位置和 Cell Editor 版本说明。

## Web Splash

Web Bootstrap 使用“万象星海 v7”作为启动背景，在 WASM 下载/启动、图形后端初始化和首个
Workspace Frame 准备期间显示真实阶段。Splash 属于 `index.html` 的 DOM Bootstrap 层，不进入
EUI Widget Tree 或 OverlayManager；首个可见 EUI Frame 提交后淡出并从 DOM 删除。

慢速网络下显示 `WASM / GRAPHICS / WORKSPACE` 阶段和不定长进度，不伪造百分比。启动失败时
保留背景并显示可复制诊断；`prefers-reduced-motion` 下停用进度位移动效。

常用快捷键遵循 Desktop 编辑器习惯：创建项目 `Cmd/Ctrl+Shift+N`、打开 `Cmd/Ctrl+O`、保存
`Cmd/Ctrl+S`、撤销 `Cmd/Ctrl+Z`、恢复 `Cmd+Shift+Z` 或 `Ctrl+Y`，以及剪切/复制/粘贴的
`Cmd/Ctrl+X/C/V`。Blueprint、UI、Scene 使用 `Cmd/Ctrl+Alt+B/U/S`。命令没有有效上下文时菜单项
显示为禁用；History 为空时撤销/恢复默认置灰，并在事务后实时刷新。

Project Explorer 使用无外框 TreeView 填满侧栏内容区，溢出后出现纵向滚动条。节点右键菜单提供
重命名和两阶段确认删除；主键拖动到项目根或文件夹会提交 Move，按住 Alt/Control 拖动会提交
Copy。拖动资源时，全局浮层会让资源图标与名称跟随指针，可接收的文件夹以整行强调色显示落点。
单击 Blueprint/UI/Scene 资源会把中央工作区路由到对应编辑器状态；当前阶段只验证选择与路由响应，
不实现完整编辑画布。

```bash
CELL_PROJECT_PATH=/tmp/ExplorerDemo.cell cargo run -p cell_editor
cargo test -p cell_editor
cargo check -p cell_editor --target wasm32-unknown-unknown
cd app/cell_editor && trunk serve
```
