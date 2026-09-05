# EUI Project 适配

将 `cell_project` 的 Snapshot/History 投影为 `eui_components::ProjectExplorerModel`，
统一 EntryKey、资源种类、状态和只读能力。`cell_editor` 与三个 Arena 共用该投影。
本 crate 是项目与 UI 之间的适配层，不让基础 `eui`/`eui_components` 依赖项目领域。

`ProjectExplorerHarness` 集中三个 Workbench 的 Desktop Explorer 验证交互、项目会话打开、
命令转发、外改刷新和视图状态存储。应用键由组合根传入，继续隔离各入口的展开/选择状态。
它使用正式 ProjectSession 和平台用户目录提供器；同步 Desktop 验证宿主不是正式应用的异步
控制器。Web 空宿主明确显示未打开写会话；正式 Web 流程仍由 `cell_editor` 组合。

三个编辑器保留自己的领域工具栏和布局。这里不包含领域 Adapter、页面 Scaffold 或第二套
事务/历史。正式应用的异步执行器为 `cell_project::task_host::ProjectTaskHost`。

```bash
cargo test -p eui_project -p cell_ui_workbench -p cell_blueprint_workbench -p cell_scene_workbench
cargo check -p eui_project --target wasm32-unknown-unknown
```
