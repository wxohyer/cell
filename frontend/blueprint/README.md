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
