# Cell Scene Workbench

`cell_scene_workbench` 是 3D Scene 编辑器的 Arena 试炼与回归应用。原生入口组合
`cell_3d::document`、`SceneProjectAdapter`、授权资源快照和 `render::three_d` 静态预览。
GLB 导入、Prefab 放置、选中实体的平移、保存与 Explorer 共用同一 ProjectSession 和历史。
当前只实现静态基础颜色画面；完整材质绑定、拾取/Gizmo、Web 写会话及正式 CellEditor 接入
仍是后续增量，不能从本批预览推断为已经支持。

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
- Primary Side Bar 的项目管理页承载 Scene 作者层级和共享 `ProjectExplorer`；
- Editor Area 提供 GLB 导入、创建实体、放置所选 Prefab、适应场景、删除选中与保存；
  `ImageViewport` 保持 UI 绘制顺序，左键旋转、右键平移、滚轮缩放仅修改临时观察相机；
- Bottom Panel 初始内容为空，但保留空 `SideBarHost`，可与 Primary/Secondary 双向接收 View；
- Secondary Side Bar 属性页显示选中实体及 X/Y/Z 平移输入，步进与文本值共用正式事务。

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

项目只有一个 Scene 时可自动打开；多 Scene 必须明确选择。已选 Scene 删除后不会自动跳到
其他 Scene。实体操作只针对选中身份，失效后清除；不再使用 Catalog 第一项或最后一个根实体。
快照更新失败保留最后成功画面并标记过期，同时禁用旧快照的属性输入。

GLB 对话框只接受自包含静态来源，文件读取上限 64 MiB，外部 URI 明确拒绝。
本原生增量同步执行有界转换，较大文件期间界面会等待。每次导入创建独立 namespace，
并仅给本次候选相对路径增加唯一目录前缀，仍通过正式暂存/准备/原子发布完成；
相同文件名再次导入不会覆盖此前资源。显式重导入及来源目录 resolver 不在此入口中。
导入成功只选择生成的 Prefab；按钮或将单个 Prefab 拖入视口会在世界原点创建实例，
再由属性坐标分开放置。精确鼠标射线落点属于后续交互增量。
预览消费保存的规范资源版本，Scene 草稿由同一会话加载；不会把材质草稿冒充已保存版本。
每个视口外部目标最长边限制为 4096，GPU 驱动和在途内存仍遵循 render 的预算说明。

可用[验收工程准备器](examples/prepare_static_scene_demo.rs)生成独立工程和双色立方体 GLB：

```bash
cargo run --locked -p cell_scene_workbench --example prepare_static_scene_demo -- /tmp/cell-scene-demo
CELL_PROJECT_PATH=/tmp/cell-scene-demo/StaticSceneDemo.cell cargo run --locked -p cell_scene_workbench
```

输出目录必须不存在；以准备器实际打印的工程路径为准。它保存两实例并只读重开核对投影，
不替代实际窗口、交互和视觉验收。Web 当前仍显示未接入写会话，编译通过不是 Web 功能验收。

## 验证

```bash
cargo test -p cell_scene_workbench
cargo check -p cell_scene_workbench --target wasm32-unknown-unknown
```
