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
Workbench UiScene. The template declares the retained canvas leaf, three-layer
tool structure and local save/undo/redo/fit toolbar, and keeps command metadata per
document. Runtime controls and status are presented by the Shell's TitleBar.
The Shell passes read-only capability/status values and keeps the sole
ProjectSession and author command path.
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
