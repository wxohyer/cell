# Scene frontend

Owns Scene view registration, Gizmo geometry and Draft, anchored tools, static viewport,
animation/Effect frame composition, execution session and runtime rendering. It retains
the M0 current running UI. Scene/Prefab author semantics and Adapter remain in
`editor/scene`; ProjectSession, accepted commands, and GPU submission remain in the
shell/host. `scene_ui` now owns Inspector presentation, material-choice state and
Transform Draft; the app file is a narrow authorized-frame/command adapter.
Document routing and ProjectController still need Shell slimming. Public modules include `scene_gizmo`,
`scene_interaction`, `scene_tools`, `scene_document_view`, `scene_display`, `scene_preview`, `scene_effects`, `scene_execution`
and `scene_execution_view`. Validate with `cargo test --locked -p scene_editor_frontend`
and the Cell Editor integration/visual tests.
The live Scene main toolbar is declared in [`ui/toolbar.eui.xml`](ui/toolbar.eui.xml)
with its [`CSS`](ui/toolbar.eui.css). Its parsed template is reused per UI thread,
while each open document keeps its own widget IDs and command metadata.
[`ui/document.eui.xml`](ui/document.eui.xml) declares the live ViewportTools
content and AnchorPanel tool layer. Scene viewport/GPU image identity and toolbar
are typed leaves. The transform/view strips, navigation and display region have
their current sizes, anchors and order declared in that one tool layer.
The transform and view strips now declare each `SceneTool` button's title,
icon, size and command in the same XML. Selection follows semantic command
identity, so reordering the declarations does not select a different tool.
`scene_document_view::sync_scene_document_view` now owns the retained Scene
snapshot projection, Clip button label and transform-tool interaction lease.
The Host supplies only the authorized frame and keeps ProjectSession/Tab routing;
`SceneDocumentView::new_with_theme` groups those per-document fields behind one
typed frontend factory. It owns toolbar command matching and cancels only the
view interaction when the Host closes, prunes or switches projects; a submitted
Project Command remains owned and drained by the Host.
Scene Inspector follows the [component grouping rule](docs/inspector.md): one Collapse
per actual component instance, titled with its component name. `inspector_components`
mounts stable declarative groups and an independent material-slot presentation per
renderer/Prefab component; resource snapshots and catalog choices remain shared.
Point, Sun, Spot, Area and Camera expose typed parameters in their owning group;
each parameter action is checked against the selected component and author revision
before the Host submits one Project Command. Parametric Plane, Cube, Circle, UV Sphere,
Cylinder, Cone, Torus, Grid and Bézier/NURBS components expose their shape, subdivision,
output and surface parameters in the same retained component groups. Curve point selection
is disposable view state keyed by persistent point ID; its local position, Bézier offsets/mode
and NURBS weight/degree edits use explicit pure domain solvers. Circle conversion and
endpoint closure are discrete Project Commands because they allocate persistent point IDs.
Generated surfaces reuse the formal material selector through a single `surface` target,
without fabricating a Model asset. Statistics read actual generated vertices, triangles or line segments from the accepted
projection; candidates and unavailable geometry show a bounded estimate labelled as preview
or pending generation. Candidate validation does not synchronously regenerate large geometry. Invalid numeric candidates remain in
the field and do not mutate the document. Transform keeps its dedicated Draft;
absent components never produce empty panels.
The Scene Inspector's declarative Transform and material layout lives in
[`ui/inspector.eui.xml`](ui/inspector.eui.xml) with its
[`CSS`](ui/inspector.eui.css); the app injects its field values and
routes input through the existing Scene adapter.
Transform is a collapsible component with three compact XYZ rows. Axis labels stay
inside the numeric fields, rotation has a display-only degree suffix, and values
use up to two decimal places without reducing stored precision. The chain button
toggles a presentation preference for proportional scale; updates use the gesture's
initial ratio and confirm as one existing transform command. The header menu resets
position, rotation, scale or the whole transform through that same command path.
Inspector disclosures use a 10px, 1px-stroke chevron with the normal click target.
The current Scene display settings form is declared in
[`ui/display.eui.xml`](ui/display.eui.xml) and its
[`CSS`](ui/display.eui.css); the frontend retains its field IDs and validates
disposable view preferences independently of Project author state.
The Inspector's local XYZ/quaternion Draft and its per-view interaction lifecycle
live in `inspector_transform`; they are presentation-only and keep the ProjectSession's
author transform as their baseline. The app adapter still checks the authorized
target/version and submits the single Project Command.
`inspector_widgets` owns the current Scene Inspector Widget IDs, nine-axis value
projection, toolbar availability and viewport draft display; the app supplies a
read-only `SceneInspectorWidgetState` from its authorized project snapshot.
`scene_ui::SceneUi` composes those frontend pieces from one `SceneUiFrame`; the Host
checks the final target/revision and performs the only Project Command. A submitted
transform is retained until its write result is consumed, including across tab changes.
`hierarchy_intent` plans Scene drops from an immutable document into a typed
parent/index request; the Host still performs the authorized Project Command.
`hierarchy::roots` projects the authorized Scene entity tree, preserving author
order and stable keys for the shared TreeView. Point/Sun/Spot/Area/Camera icons
follow component identity; mixed entities retain the generic icon with a
component tooltip, independent of their display name.
The Workbench hierarchy mount point is declared in
[`ui/hierarchy.eui.xml`](ui/hierarchy.eui.xml) and contributed through this
frontend's `REGISTRATION`; the entity tree remains a specialized retained control.
`inspector_material` owns transient displayed slot keys, inherited/overridden values
and pin choice projection. Its `MaterialEditState` also owns the per-view option
cache, target selection, presentation generation and same-frame gesture lease.
The Shell supplies authorized material choices and performs the Project Command;
these view models never publish author data themselves. Material UI actions now
resolve to typed `MaterialDecision` values inside the frontend; the Shell passes
the current authorization/version gate and submits any resulting author command.
Material labels and inherited/effective/pin status text are projected by
`MaterialTextSummary` in this frontend from authorized input supplied by the Shell.
The read-only per-component summary cache follows the authorized Scene and residency
version in `inspector_components`; `inspector` projects only one component at a time.
The material Widget synchronization now lives in `inspector_material::sync_widgets`;
the app supplies authorized read/status values and retains the one command submitter.
`MaterialWidgetIds` also owns the current declarative IDs for its Tab, slot,
material, pin and upgrade controls.
`MaterialBindingRows` mounts the selected slot's material selector, pin control,
status and inherited/effective labels from
[`ui/material_binding.eui.xml`](ui/material_binding.eui.xml) with
`KeyedFieldRows`. The key contains the full Scene material target and mounted
sidebar identity; a value or revision update retains the widgets, while a slot,
entity or project change retires the previous row. Within one Scene, keyboard
focus follows the replacement selector after a target switch; the existing
generation and gesture gate rejects a late input from the removed row.
The Effect binding dialog's fixed header, field mount, status and buttons are
declared in [`ui/effect_binding.eui.xml`](ui/effect_binding.eui.xml). The app
supplies a narrow `EffectBindingHost` with authorized Scene/Effect reads and the
one Project Command submitter. `effect_binding_dialog` now owns the disposable
anchor/Clip Draft, frozen-baseline comparison, dynamic form and confirmation
presentation in this frontend. Its mounted template participates in Workbench
theme changes. Component/Effect selectors and the draft's enable, seed, phase,
intensity and tint fields are declared in
[`ui/effect_binding_form_empty.eui.xml`](ui/effect_binding_form_empty.eui.xml) and
[`ui/effect_binding_form_edit.eui.xml`](ui/effect_binding_form_edit.eui.xml),
with their current visual state preserved. Dynamic anchor/Clip rows use shared
keyed templates; numeric Offset and Clip ticks rows use the parsed
[`ui/effect_binding_number_row.eui.xml`](ui/effect_binding_number_row.eui.xml)
template. Anchor and clock choice rows use
[`ui/effect_binding_choice_row.eui.xml`](ui/effect_binding_choice_row.eui.xml).
The dynamic explanation, anchor, clock and Clip rows now use stable field keys
within the open dialog. Changing the clock reconciles only rows whose membership
changes, retaining the other widgets and their edit buffers. Switching the
component or resource establishes a new draft and remounts the form; broader
multi-target edit leases and real-window IME acceptance remain to be verified.
Clip row identity includes the complete Animator target and pinned Clip version.
Switching between Animators that share a Clip retires the old inputs, clears their
displayed ticks with the draft, and rejects late actions from removed controls.

## Read-only application runtime rendering

`SceneExecutionSession` is a compatibility facade over one
`scene_view::runtime_overrides::RuntimeSceneState`: animation phases, the Scene clock,
Effect frames and the complete runtime projection are not duplicated. Resource reads
retain their existing cancellation lifetime; Stop does not cancel author commands.
The state samples CPU simulation once; the renderer never advances it.

`SceneRenderSource::render_snapshot` supplies the immutable projection, Effect inputs,
logical TimeSample, a runtime sample epoch, the primary frozen resource snapshot and
additional frozen resource layers. `RuntimeSceneRenderSource` adapts a borrowed state
without owning another evaluator. The opaque `SceneRunId` is a transient rendering token;
the application associates it with the real Run/Owner/generation. The free Orbit
observer remains view state. All schema versions share `RunCameraPlan`: valid author main
Camera wins; absent main Camera requires an explicit frozen `EditorViewSnapshot`, even if
ordinary Camera components exist. An invalid explicit main reference remains an error.
Scene preview checks eligibility before freezing and again before installing the runtime body.
The initial author check follows entity/ancestor activity even while a render cache is catching up;
runtime rendering follows the current projection's activity overrides. The fallback keeps the
last displayed editor pose, roll, projection optics and clip range; initialization never fits it.
`SceneExecutionView::set_camera_plan` installs the plan before `encode_source`; Stop separately
clears the plan. The retained `encode(session)` entry treats its explicit start observer as a
headless seed. A source without a plan cannot fall back to an accidental default observer.
Draw failures retain the first diagnostic on the runtime surface and in
output, pause the run, and wait for explicit resume instead of retrying every frame.
`SceneExecutionView::encode_source` reuses the original static, Effect and Gaussian renderer
within the Host's shared GPU frame budget. Existing `encode(session)` callers remain supported.

The runtime sample epoch includes Transform/Active/Animator changes even while paused.
Camera/redraw and resource residency updates do not reset animation or FX clocks.
Each resource layer retains its exact Project/source provenance and residency cache key.
Layers must belong to one Project, with at most 256 additional sources. Model owners,
prepared primitives/mips, material/texture, blobs, readiness and Gaussian data resolve across
the frozen layers by exact version; conflicting floating references fail explicitly.
Projection/FX composition and instance namespaces are supplied by the Scene Host; no author
Scene is synthesized by the renderer. Runtime active Gaussian transforms invalidate their
cached cloud just as Mesh projections do. GPU submission pins keep in-flight payloads alive
through retirement, and incomplete candidates retain the previous complete image.

## Current Camera controller Inspector

The current `cell-baseline-1` Inspector provides an entity-level **添加组件** menu and
one retained group per actual Orbit, PlanarMove or Fly controller. Its Add/Replace/Remove
choices consume the Scene domain adapter's current authoring affordances; the menu never
infers dependency or exclusivity rules from component names. Supported immediate Add choices
are Camera and the three complete controller configurations. Components requiring an external
resource still use their existing resource-authoring entry points, so the menu does not create
incomplete renderers or behavior resources.

Controller fields include enable, movement/rotation/zoom, pitch and distance limits, world-up,
smoothing, orbit inertia and orthographic bounds. Numeric input builds a complete validated
candidate in `inspector_camera_controller::apply_intent`; invalid input preserves the previous
legal Draft. The Host confirms that Draft through the existing single Project Command path.
Structural actions carry the exact project, document, entity, component and author revision.
Menu generations reject stale popup choices; replacement retires the previous component's
widgets and identities. Camera removal is labelled **移除相机及控制器** when it has a controller.
Transform retains its required group and has no removal operation. Read-only inspection keeps
values visible and disables author actions. Current materials have one direct binding path;
there is no format-upgrade tab or compatibility state.

The retained `SceneExecutionView::encode(session)` service distinguishes its automatically
selected camera plan from an explicitly installed Host plan. Automatic selection is bound to
the exact `SceneRunId`, so reusing one view across authored-camera and editor-fallback Runs
selects the new source correctly. Device/target `clear()` retains the current frozen seed;
`clear_camera_plan()` retires both plan and owner. Resize or redraw within one Run does not
capture a new initial view. This lifecycle is covered with repeated real execution-session
start/stop and current projection pose resolution; GPU rendering is a separate gate.


Scene 参数编辑消费通用控件的 `EditStarted/EditConfirmed/EditCancelled`，绑定完整来源、
组件身份及读取版本；数值与连续颜色 Update 仅改变 Draft，未经 Begin 的数值事件被拒绝。
确认立即提交一次正式 Project Command，失效或无变化退役租约；无效确认保留冻结目标以便
Escape 取消或继续修正。参数提交不读取整帧 pointer-down 或 cancel 聚合值，因此同一批
输入的先确认、后取消不会丢掉之前已确认的作品事务。
