# Blueprint frontend

Owns the Blueprint editor's registration, author intents, canvas, palette, node and Pin
painting, interaction Draft, GPU pan projection, runtime status and messages. It preserves
the M0 current running UI. Author graph and Project Adapter remain in `editor/blueprint`;
ProjectSession, accepted commands and GPU submission remain in the shell/host. The
public modules are `blueprint_actions`, `blueprint_surface`, `blueprint_palette`,
`blueprint_runtime`, `blueprint_messages` and `inspector_rows`; internal paint/cache modules are public
only where the host's existing integration tests require geometry inspection. Validate
with `cargo test --locked -p blueprint_editor_frontend` and Cell Editor host tests.
`document` mounts [`ui/document.eui.xml`](ui/document.eui.xml) into the existing
Workbench UiScene. The document root is the retained canvas leaf.
Document commands, view navigation controls and runtime status are presented by
the Shell's TitleBar; the canvas has no duplicate floating toolbar.
The Shell passes read-only capability/status values and keeps the sole
ProjectSession and author command path.
`BlueprintViews::zoom_factor` reports the last presented logical-pixel scale
(1 means 100%, a 1:1 view). `set_zoom_factor` and `zoom_by` queue view navigation
for the canvas's next input/frame, centered on the current canvas and limited to
10%–800%; `requested_zoom_factor` distinguishes that pending intent from the
presented value. After an accepted request the Host calls `invalidate_changed_views`
on the retained scene; it projects navigation before any immediate render, while
pending navigation also requests a frame until consumed. Pointer drafts are cancelled before navigation; accepted author
commands and history remain owned by ProjectSession. Device zoom shares the same
actual-scale limits. `fit_canvas` retains automatic fitting and may report less
than 10% for a large graph.
`blueprint_actions` re-exports the core `BlueprintEditKind` intent; the semantic
target/argument mapping now lives in `editor/blueprint::author_commands` rather
than the application controller. Canvas/palette still own the interaction Draft.
`hierarchy::roots` projects the author graph into stable keyed TreeNode rows for
the shared hierarchy Widget without holding a second graph copy.
The live Workbench hierarchy and node-library mount points are owned by
[`ui/hierarchy.eui.xml`](ui/hierarchy.eui.xml) and
[`ui/palette.eui.xml`](ui/palette.eui.xml), contributed through `REGISTRATION`.
The tree rows and searchable node cards remain specialized retained controls.
The Workbench Inspector slot is declared in
[`ui/inspector.eui.xml`](ui/inspector.eui.xml). The core
`editor/blueprint::inspector_schema` projects typed node-family fields and parses their
values into one author intent. `inspector_rows` mounts retained TextInput, Checkbox and
Select templates by project/asset/node/field/editor identity; an ordinary author
revision changes values without rebuilding the widgets or overwriting an active
input/IME buffer. The old Inspector field painting and click handler are removed.
Canvas inline edits still use their existing Draft and the same command queue.
Disconnect mode paints only the registered icon on a transparent background.
Compatible Pin wire fusion has a narrow bright rim and bounded colored glow;
its SDF geometry and GPU paint share the same radii, while hit testing and
command submission remain independent.

## Graph identity

The Host supplies `BlueprintEditContext.graph: GraphTarget` and the matching
`BlueprintRunTarget.graph`. `LegacyMain` is the explicit old-document target;
`Definition { definition, graph }` identifies a specific definition graph.
Canvas, Inspector rows, palette drops, pending edits and delayed execution retain
that complete identity. A same-asset graph switch retires old input, geometry,
zoom requests and presentation receipts; already dispatched Project results remain
owned and consumed by the Host.

`BlueprintEditContext::view_key()` exposes the project/asset/graph navigation key.
Canvas pan/zoom preferences are locally retained per key (bounded to 128 entries),
without author Revision or history changes. Host user-state persistence can use
the same key. No graph switch creates or rewrites an author definition.

## Runtime node author presentation

The node palette preserves the original 17 templates and groups. New templates follow
`NodeTemplate::ALL` and the shared category registry; all 37 templates have canvas and
hierarchy presentation. `Handle` and `Resource` Pin colors distinguish typed runtime
values from the legacy `Object` string. Dynamic Pins come from the authored
`dynamic_pins` signature, including owned labels, data types and `PortId`; the frontend
never fills a node with a fixed set of `Any` ports. Declaration rebinding, stable Pin
identity, connected-port rejection and node height belong to the shared author helper.

`inspector_metadata::BlueprintInspectorMetadata::new` validates a read-only
`Arc<BlueprintDefinition>` and actual `HostOperationSpec` catalog for the full
`BlueprintEditContext`. The composition root obtains them from the authorized owner
image, then calls `BlueprintViews::set_author_metadata` after synchronizing the author
snapshot and edit context. Metadata does not hold a second author document or history.
Delayed metadata for another asset, definition, graph or revision cannot provide choices.
Legacy graphs display a migration requirement for the new templates and cannot start a
palette drop for them; their existing 17 nodes remain available.

Reference, host operation/version, conversion and comparison fields use the shared
`inspector_schema` projection. Missing declaration metadata makes these fields read-only.
Declaration selectors display names and map opaque keys to exact typed values. Keys
include the metadata lease, node and field; stale keys and UUID text cannot create an
edit. Derived Host versions stay read-only. A valid choice goes through
`parse_typed_field` and the existing `BlueprintEditKind` queue / `BlueprintAuthorPlan`
into the Host's Project Command. Selecting the existing value does not submit a write. The shared `未绑定` option clears a
reference through a typed Null command; removing connected ports still requires an
explicit rebind.
The canvas inline editor remains for its scalar fields; runtime references use the
retained Inspector instead of a UUID text popover.

The legacy graph-trial runner remains compatible. Project `RunSession`, frozen input
resolution and runtime instances are owned by the composition root and runtime crates;
the frontend does not read a Widget to resolve execution state.

Public-interface nodes (`PublicCall`, `GetPublicProperty`, `SetPublicProperty`,
`SubscribePublicSignal`) use the owning definition's validated imports as typed
Inspector choices. The subscriber's receiving event is constrained by the import
signature; UUID text is not an authoring input. Their palette and painting share
the existing function/property/event visual groups (41 runtime templates).
