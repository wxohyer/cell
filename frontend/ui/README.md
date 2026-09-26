# UI frontend

Owns the UI editor's registration, author canvas, widget palette, hierarchy, layout
Inspector, slot interactions and retained preview. The UI stays visually aligned with
the M0 current running screenshot. UI author document and Project Adapter remain in
`editor/ui`; ProjectSession, accepted commands and GPU submission remain in the shell/host.
Public entries are `DESCRIPTOR`, `UiAuthorViews`, `UiAuthorAction`, `LayoutPreview` and
`UiFontReceipt`. The Workbench Inspector slot is declared in
[`ui/inspector.eui.xml`](ui/inspector.eui.xml); the retained leaf handles the dynamic
Slot controls and edit lease, while `ui_editor::slot_inspector` owns their stable
field projection and single-field parsing. Full declarative Slot rows remain a later P5 migration. Validate
with `cargo test --locked -p ui_editor_frontend` and the
Cell Editor integration tests. The app's UI ProjectController adapter is still pending
Shell slimming in M5; this crate must not grow a second author document or undo history.
`inspector_schema` now projects basic widget, parent, multi-selection, parent Slot,
Anchor preset and size-unit rows with stable keys and editor kinds. The current
retained Inspector leaf consumes those values unchanged; its visible rows are not
yet rewritten as declarative controls.
The live [`ui/document.eui.xml`](ui/document.eui.xml) declares the three-layer
document/AnchorPanel shell. The current canvas stays a typed leaf; the toolbar
declares its six actions as separate `UiAuthorTool` children under a small
responsive layout widget. These retain the current 450×36 and compact geometry,
press-time action, icon/text/selection treatment and per-document IDs. The old
monolithic `AuthorView` Toolbar branch has been removed; the bounded layout and
button presentation now live in `author_toolbar` rather than the author canvas.
`hierarchy_intent` plans UI tree drops from the immutable LayoutDocument and
returns a typed reorder/reparent request for the Host's one Project Command.
`hierarchy::roots` projects the author widget graph into stable keyed TreeNodes
with the current component icons and ordered children.
