# Cell Scene Workbench

`cell_scene_workbench` 是 3D Scene 编辑器的 Arena 试炼与回归应用。当前已接入共享的可写
`ProjectExplorer`、`cell_project` Snapshot、资源事务和项目级 Undo/Redo。M6S 已接入全新
`cell_3d::document` 文档和 `scene_editor::SceneProjectAdapter`；它不迁移旧 `render::Scene` 或 ECS。实体、Transform、
组件、Prefab 实例、AssetId 引用和保存与 Explorer 共用同一历史；完整 Viewport 投影仍在后续产品
阶段组合。

项目树投影、会话打开、Explorer 操作和视图状态存储由
[`eui_project`](../../eui_project/README.md) 统一适配；领域演示仍由本入口维护。

应用显式注册 [`cell_icons`](../../icons/README.md) 内置包，为共享 ProjectExplorer 提供文件夹
与场景类型图标；EUI 统一负责资源准备和主题着色。

## 应用图标

应用使用 [`cell_icons`](../../icons/README.md) 中的 Cell 品牌资源；桌面启动将内嵌 PNG
解码为 RGBA，交给 winit 设置 Windows/Linux 窗口图标。macOS 的 Dock/Finder 图标由
`.app` bundle 提供，Web 使用页面 favicon。

## 当前布局

- Activity Bar 顶部只有“项目管理”；
- Activity Bar 底部固定“用户”和“设置”；
- Primary Side Bar 的项目管理页承载共享 `ProjectExplorer`；
- Editor Area 提供新 Scene 文档事务工具栏以及 Revision/实体/组件/Prefab 实例/保存状态；
- Bottom Panel 初始内容为空，但保留空 `SideBarHost`，可与 Primary/Secondary 双向接收 View；
- Secondary Side Bar 只有属性页。

布局由本应用独立维护：

- [`ui/cell_scene_workbench.eui.xml`](ui/cell_scene_workbench.eui.xml)；
- [`ui/cell_scene_workbench.eui.css`](ui/cell_scene_workbench.eui.css)；
- [`src/ui.rs`](src/ui.rs)。

应用复用业务无关的 [`eui_components::Workbench`](../../eui_components/README.md)，但不与
Blueprint、UI 编辑器共享页面结构。未来跨编辑器复用应位于文档存储、事务、撤销/重做和资源
组织等系统层，而不是布局层。

验证成熟的 Scene/Prefab 领域能力应先提升到 `scene_editor`、`cell_project` 或
`eui_components`，再由 [`app/cell_editor`](../../app/cell_editor/README.md) 组合；正式应用不依赖
本 Arena crate。

单一 ProjectSession、共享 Explorer、项目级事务历史和统一 `cell_editor` 的已批准架构见
[`项目会话、单一 Explorer 与统一事务系统`](../../docs/architecture/project-session-explorer.md)。

## 运行

```bash
cargo run -p cell_scene_workbench
# 打开同一个 Desktop 工程进行 Explorer 检查
CELL_PROJECT_PATH=/tmp/ExplorerDemo.cell cargo run -p cell_scene_workbench
```

未设置 `CELL_PROJECT_PATH` 时 Explorer 显示“未打开项目”。设置后应用获取单写者租约，支持新建
文件夹/资源、内联重命名、复制、二次确认删除和项目级 Undo/Redo；同一项目不能同时由三个独立
进程写入。Explorer 展开/选择状态按 `ProjectId + app key` 写入 `user://`，可用
`CELL_USER_DATA_PATH` 覆盖 Desktop 用户数据根。

领域摘要与 Explorer 的 Undo/Redo、删除和刷新结果同步更新；文档读取优先使用当前工作副本，
无工作副本时读取已保存正文，因此重开后可以继续执行领域工具栏操作。

## 验证

```bash
cargo test -p cell_scene_workbench
cargo check -p cell_scene_workbench --target wasm32-unknown-unknown
```
