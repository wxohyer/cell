# Cell UI Editor

`cell_ui_editor` is the legacy visual validation tool for EUI XML documents. The editor
shell is itself declared in `ui/cell_ui_editor.eui.xml`; application code does
not draw the editor chrome manually.

The current editor uses EUI `Menu` controls for the top toolbar and palettes,
`TreeView` for hierarchy navigation, and the native `Inspector` for editing the
selected widget. The authored preview is generated as EUI XML and mounted into
the declarative editor shell.

Version 2 adds parsed EUI CSS with editable widget classes, Ocean/Warm/Midnight
theme switching, XML/CSS source tabs, Desktop/Tablet/Mobile and 1x/2x previews,
plus Card, Login Form, and Toolbar component templates. Saving writes both
`app/cell_ui_editor/generated/dashboard.eui.xml` and `dashboard.eui.css`.

Version 3 adds EUI-compatible `bind`, `bind-property`, and `on-click` metadata,
a ViewModel-powered live preview, interactive command dispatch, and a
`BlueprintUiBridge`. The bridge forwards UI activity into Cell Blueprint's
`ExecutionContext` under `ui.command.*` and `ui.binding.*` event namespaces.

Run it with:

```bash
cargo run -p cell_ui_editor
```

采集优化构建下的真实窗口帧性能：

```bash
CELL_PERF_OUTPUT=target/perf/cell-ui-editor-idle.json \
CELL_PERF_SCENARIO=cell_ui_editor/idle/default \
CELL_PERF_WARMUP=120 CELL_PERF_FRAMES=600 \
cargo run --profile perf -p cell_ui_editor
```

可将场景替换为 `cell_ui_editor/tree_scroll/1000_nodes`、
`cell_ui_editor/selection/1000_nodes` 或 `cell_ui_editor/property_edit/1000_nodes`。
报告包含帧 p50/p95/p99、动作帧、各 CPU 阶段和 mesh
规模。详细的指标边界与基线比较方法见
[`docs/development/performance-benchmarking.md`](../../docs/development/performance-benchmarking.md)。

The repository also includes `macos/Info.plist` so the binary can be wrapped
as a standard macOS application for visual QA or distribution.

The authoritative author document now lives in [`ui_editor`](../../ui_editor/README.md). This legacy
app no longer owns Undo/Redo or a direct save path; project writes go through `ProjectSession`.
Independent UI editor experiments run in `arena/cell_ui_workbench`, while mature capabilities are
composed by [`cell_editor`](../cell_editor/README.md).

All future editor layout changes should be made in the `.eui.xml` and
`.eui.css` files; Rust remains responsible for document state, commands, and
binding the `TreeView`/`Inspector` data.
