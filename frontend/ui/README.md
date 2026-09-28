# UI frontend

Owns the UI editor's registration, author canvas, widget palette, hierarchy, layout
Inspector, slot interactions and retained preview. The UI stays visually aligned with
the M0 current running screenshot. UI author document and Project Adapter remain in
`editor/ui`; ProjectSession, accepted commands and GPU submission remain in the shell/host.
Public entries are `DESCRIPTOR`, `UiAuthorViews`, `UiAuthorAction`, `LayoutPreview` and
`UiFontReceipt`. The Workbench Inspector shell is declared in
[`ui/inspector.eui.xml`](ui/inspector.eui.xml), with keyed field templates under
`ui/inspector_*_row.eui.xml`. `inspector_rows` owns transient focus and revision-bound
edit leases; `inspector_schema` projects stable keys, and
`ui_editor::slot_inspector` parses Slot fields. Alignment and anchor presets use
shared `eui_components` controls. Confirmed edits become one Host Project Command. Validate
with `cargo test --locked -p ui_editor_frontend` and the
Cell Editor integration tests. The app's UI ProjectController adapter is still pending
Shell slimming in M5; this crate must not grow a second author document or undo history.
`inspector_schema` now projects basic widget, parent, multi-selection, parent Slot,
Anchor preset and size-unit rows with stable keys and editor kinds. The fixed
Inspector background remains a retained leaf to preserve the current Workbench
appearance; editable fields are separate declarative controls in a scroll container.
Slot fields are mounted in a declarative `Collapse`, with a nested 边距 group
for the existing four `item.margin` values (the equivalent of parent Slot padding).
Its editable header displays one number for equal sides, or comma-separated
left, top, right, bottom values. Confirming one finite number sets all four sides;
confirming four finite numbers sets each side in one existing Slot command.
The header remains editable when folded. Overlay slots place horizontal and vertical
alignment immediately after the margin group; both use shared guide-and-bar icons.
Folding is presentation-only and keeps field IDs, values and command leases; root
widgets have no Slot group. The anchor picker shows the current preset icon and
opens a three-column, four-row vector-icon grid. Custom anchors and mixed selections
are displayed explicitly; selecting a preset still submits one existing layout command.
The live [`ui/document.eui.xml`](ui/document.eui.xml) declares the three-layer
document/AnchorPanel shell. The current canvas stays a typed leaf; the toolbar
declares save, zoom out, zoom in and canvas size as four `UiAuthorTool` children
under a small responsive layout widget, with 338×36 preferred geometry and compact
icon cells. Their existing action indices (2–5), press-time activation and
per-document IDs are retained. Design/preview mode is presented by the Host's
TitleBar; `UiAuthorViews::mode` and `activate_titlebar_mode` use the same document
state and preview interaction/clipboard lifecycle as the original mode buttons. The old
monolithic `AuthorView` Toolbar branch has been removed; the bounded layout and
button presentation now live in `author_toolbar` rather than the author canvas.
`document::UiDocument` owns the applied author revision and is the sole installer
of its preview body/font patch. Sidebar rebinding and tab activation reuse that
preview; dropping the document releases it even if sidebar handles remain.
`hierarchy_intent` plans UI tree drops from the immutable LayoutDocument and
returns a typed reorder/reparent request for the Host's one Project Command.
`hierarchy::roots` projects the author widget graph into stable keyed TreeNodes
with the current component icons and ordered children.
The live Workbench hierarchy and component-library mount points are declared in
[`ui/hierarchy.eui.xml`](ui/hierarchy.eui.xml) and
[`ui/palette.eui.xml`](ui/palette.eui.xml) and contributed by this frontend's
`REGISTRATION`; their complex tree/cards remain retained controls.
