# Cell Editor

`cell_editor` 是 Blueprint、UI、Scene 的统一组合根。它拥有独立 XML/CSS，不复用三个过渡应用的
页面布局；系统层只创建一个 DesktopProjectSession、一个 ProjectExplorer、一个全局 History 和
一个 EditorRegistry。

EditorRegistry 按 AssetKind 路由：

- Blueprint → `BlueprintProjectAdapter`；
- Custom(`ui`) → `UiProjectAdapter`；
- Scene / Prefab → `SceneProjectAdapter`；
- 其它资源 → 通用 Asset Inspector。

切换编辑器不会重新打开项目、复制 Explorer 树或重建 Undo 历史。三个独立 Workbench 仍保留为
领域开发/回归应用。

M8 增加 stale lease 恢复、checkpoint、Desktop 外部变化检测、Web generation channel，以及
Explorer 多选/批量 Move/Copy/Import 语义。dirty 会话遇到外部变化时进入 Conflict，不静默覆盖。

```bash
CELL_PROJECT_PATH=/tmp/ExplorerDemo.cell cargo run -p cell_editor
cargo test -p cell_editor
cargo check -p cell_editor --target wasm32-unknown-unknown
```
