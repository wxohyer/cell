# EUI Project 适配

将 `cell_project` 的 Snapshot/History 投影为 `eui_components::ProjectExplorerModel`，
统一 EntryKey、资源种类、状态和只读能力。正式 `cell_editor` 使用该投影。
本 crate 是项目与 UI 之间的适配层，不让基础 `eui`/`eui_components` 依赖项目领域。

`ProjectExplorerHarness` 为 Desktop Explorer 验证交互、项目会话打开、
命令转发、外改刷新和视图状态存储。应用键由组合根传入，继续隔离各入口的展开/选择状态。
它使用正式 ProjectSession 和平台用户目录提供器；同步 Desktop 验证宿主不是正式应用的异步
控制器。Web 空宿主明确显示未打开写会话；正式 Web 流程仍由 `cell_editor` 组合。

Explorer 视图偏好只使用 `schema_id = cell.explorer_view_state` 与版本 1，保留现有缓存命名空间
`cell-baseline-1/explorer`；该路径名不是文档头字段。缺失/错误头和未知版本只读拒绝，不修改旧文件，也不进入作品历史。

三个编辑器保留自己的领域工具栏和布局。这里不包含领域 Adapter、页面 Scaffold 或第二套
事务/历史。正式应用的异步执行器为 `cell_project::task_host::ProjectTaskHost`。

Desktop 启动共用 `cell_project::DesktopProjectStartup`：`CELL_PROJECT_PATH` 指定现有工程，
`CELL_PROJECT_ACCESS` 仅接受 `writable`（缺省）或 `read-only`。非法值显示错误且不打开工程。
只读模式可与已有写窗口并行浏览，修改仍由 Session 拒绝；不会因写租约冲突自动降级。

```bash
cargo test -p eui_project -p cell_editor
cargo check -p eui_project --target wasm32-unknown-unknown
```
