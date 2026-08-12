# Cell UI Editor

`cell_ui_editor` is the visual authoring tool for EUI XML documents.

Version 1 includes a widget palette, hierarchy, live canvas, property inspector,
drag-to-create, hierarchy ordering, undo/redo, XML preview, and saving to
`target/cell_ui_editor/dashboard.eui.xml`.

Version 2 adds parsed EUI CSS with editable widget classes, Ocean/Warm/Midnight
theme switching, XML/CSS source tabs, Desktop/Tablet/Mobile and 1x/2x previews,
plus Card, Login Form, and Toolbar component templates. Saving writes both
`dashboard.eui.xml` and `dashboard.eui.css`.

Version 3 adds EUI-compatible `bind`, `bind-property`, and `on-click` metadata,
a ViewModel-powered live preview, interactive command dispatch, and a
`BlueprintUiBridge`. The bridge forwards UI activity into Cell Blueprint's
`ExecutionContext` under `ui.command.*` and `ui.binding.*` event namespaces.

Run it with:

```bash
cargo run -p cell_ui_editor
```

The repository also includes `macos/Info.plist` so the binary can be wrapped
as a standard macOS application for visual QA or distribution.

Shortcuts: `Cmd/Ctrl+S` save, `Cmd/Ctrl+Z` undo,
`Cmd/Ctrl+Shift+Z` redo, `Cmd/Ctrl+D` duplicate, and `Delete` remove.
