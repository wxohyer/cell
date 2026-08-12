# Cell UI Editor

`cell_ui_editor` is the visual authoring tool for EUI XML documents. The editor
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

The repository also includes `macos/Info.plist` so the binary can be wrapped
as a standard macOS application for visual QA or distribution.

All future editor layout changes should be made in the `.eui.xml` and
`.eui.css` files; Rust remains responsible for document state, commands, and
binding the `TreeView`/`Inspector` data.
