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
Inspector confirmations keep bounded per-field Pending / Rejected feedback. Same-frame
Enter/blur duplicates are coalesced before dispatch; later Busy or stale candidates keep
their text and require explicit reconfirmation, preserving the original lease. Completion
must match the authoritative field projection (Slot values use the domain normalizer),
not merely an unrelated revision change. Editor cancellation discards only the focused
local candidate and preserves dispatched requests; Modal and Preview focus stay scoped.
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
The live [`ui/document.eui.xml`](ui/document.eui.xml) mounts the typed author canvas
as the document root. The document has no local toolbar or floating tool hit region.
The Host's TitleBar presents grouped mode, save/history and zoom/fit tools plus the canvas-size control. `UiAuthorViews::mode` and
`activate_titlebar_mode` preserve the original preview interaction/clipboard
lifecycle; `toolbar_state` projects the original save capability and canvas-size
label. Typed `UiAuthorToolbarAction::{Save, ZoomOut, ZoomIn, CycleCanvasSize}` enters
`activate_titlebar_action`, reusing the existing author action indices and state.
Saving still queues one revision-bound `UiAuthorAction::Save`; zoom and canvas-size
changes remain view operations. The retained `author_toolbar` factories are
compatibility presentation only and are not mounted by the formal document.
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

The default canvas-size mode is `UiCanvasSizeMode::Fullscreen`: the author preview
root receives the available author-canvas client size and resizes with its Host.
This is a viewing mode, not operating-system fullscreen or stored root dimensions.
The cycle retains fixed 800×600, 1024×768 and 390×844 frames before returning to
Fullscreen. `canvas_size_mode` and `toolbar_state` expose the mode and display label.
`zoom_factor` reports actual logical canvas scale (1.0 is 100%, one-to-one).
`set_zoom_factor` accepts finite 0.1–8.0 scale, anchors the canvas center, and cancels
view/author interaction candidates without a Project Command. `fit_canvas` centers
the host-sized root or fixed viewing frame; a small fit may be below 10%. Explicit
zoom persists through subsequent layout and resize; only an explicit fit changes it.
All these choices are per-document view state and do not enter author serialization,
revision, save format or history.
