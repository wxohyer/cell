# UI frontend

Owns the UI editor's registration, author canvas, widget palette, hierarchy, layout
Inspector, slot interactions and retained preview. The UI stays visually aligned with
the M0 current running screenshot. UI author document and Project Adapter remain in
`editor/ui`; ProjectSession, accepted commands and GPU submission remain in the shell/host.
Public entries are `DESCRIPTOR`, `UiAuthorViews`, `UiAuthorAction`, `LayoutPreview` and
`UiFontReceipt`. The Workbench Inspector slot is declared in
[`ui/inspector.eui.xml`](ui/inspector.eui.xml); the retained leaf handles the dynamic
Slot schema and its edit lease. Validate with `cargo test --locked -p ui_editor_frontend` and the
Cell Editor integration tests. The app's UI ProjectController adapter is still pending
Shell slimming in M5; this crate must not grow a second author document or undo history.
The live [`ui/document.eui.xml`](ui/document.eui.xml) declares the three-layer
document/AnchorPanel shell; the current UI canvas and toolbar are typed leaves
with the same layout and input behavior.
`hierarchy_intent` plans UI tree drops from the immutable LayoutDocument and
returns a typed reorder/reparent request for the Host's one Project Command.
`hierarchy::roots` projects the author widget graph into stable keyed TreeNodes
with the current component icons and ordered children.
