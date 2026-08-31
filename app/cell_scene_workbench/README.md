# Cell Scene Workbench

`cell_scene_workbench` 是 3D Scene 编辑器的新应用组合根。当前阶段只建立共享 Workbench
壳层，不接入 `render`、场景文档、实体层级、Viewport 或 Inspector 业务。

## 当前布局

- Activity Bar 顶部只有“项目管理”；
- Activity Bar 底部固定“用户”和“设置”；
- Primary Side Bar 只有项目管理页；
- Editor Area 保留为空白 3D Scene 工作区；
- Bottom Panel 可见但内容为空；
- Secondary Side Bar 只有属性页。

布局由本应用独立维护：

- [`ui/cell_scene_workbench.eui.xml`](ui/cell_scene_workbench.eui.xml)；
- [`ui/cell_scene_workbench.eui.css`](ui/cell_scene_workbench.eui.css)；
- [`src/ui.rs`](src/ui.rs)。

应用复用业务无关的 [`eui_components::Workbench`](../../eui_components/README.md)，但不与
Blueprint、UI 编辑器共享页面结构。未来跨编辑器复用应位于文档存储、事务、撤销/重做和资源
组织等系统层，而不是布局层。

单一 ProjectSession、共享 Explorer、项目级事务历史和最终统一应用的已批准架构见
[`项目会话、单一 Explorer 与统一事务系统`](../../docs/architecture/project-session-explorer.md)。

## 运行

```bash
cargo run -p cell_scene_workbench
```

## 验证

```bash
cargo test -p cell_scene_workbench
cargo check -p cell_scene_workbench --target wasm32-unknown-unknown
```
