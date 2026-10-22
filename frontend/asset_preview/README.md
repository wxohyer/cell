# Asset Preview frontend

Owns Image, Model, Gaussian, Material, Effect, Prefab and RenderRecipe document views, their document
toolbars, the transient Material parameter Inspector, image decoding, and the derived thumbnail generator/cache protocol. `PreviewProjectPort`
is a narrow request/read boundary; the Cell Editor host retains its one ProjectSession,
author commands and GPU submission. Scene editing and Prefab preview reuse `scene_view`;
CPU content and static GPU representations reuse `editor_resources` and DeviceResources.
No cached thumbnail is author state or a permission token. Validate with
`cargo test --locked -p asset_preview`, Cell Editor integration tests and the M4 browser
acceptance paths in `docs/development/cell-editor-modularization-m4-2026-09-25.md`.
`thumbnail_interest` owns bounded visible/raw interests, context memoization,
source kind/version projection and exact key visibility checks. The Host passes
Catalog-authorized metadata and still verifies each actual read, GPU completion
and cache write against its one ProjectSession. `thumbnail_policy` owns the
16 MiB/128-entry hidden-first memory LRU, exact dependency reauthorization,
bounded transient retry and raster validation. The Host retains the in-flight
read/GPU/write task runners and supplies only identity-checked completions.
`thumbnail_jobs` holds disposable read→GPU identities and ready snapshot handoff;
project reset clears display authority but leaves unconsumed job keys until the
Host drains their receipts. Session queries, actual GPU work and disk writes
remain in the Host.
`thumbnail_coordinator` now composes interest, memory policy and job identities
as the single read-only presentation state. It also tracks exact derived-cache
misses for the visible source, so idle generation skips a second disk probe and
scope changes retire old probe identities. Host authorization and task admission
are unchanged; a cached image is still never a permission token.
`thumbnail_write_queue` keeps at most 32 already-authorized GPU results for
best-effort derived-cache writes, replacing duplicate exact identities and
preserving a later result while an earlier write is in flight. Cache I/O and
its failure logs remain in the Host; writes do not block thumbnail reads.
The coordinator exposes cumulative derived-cache hit/miss and read/write-error
counts plus a bounded last error; a failed cache lookup remains eligible for
authorized source generation and is logged by the Host.
`model_request` owns the disposable Model/Gaussian/Prefab/Effect preview interest,
exact generation key and bounded Busy retry policy. The Host retains the one
ProjectSession, task runner, cancellation token and all authorized reads; an old
project or switched-model completion cannot replace current preview data.
`material_request` applies the same exact-result rule to the material plus its
optional preview-model version, while preserving its existing terminal-error
behavior. Both use `preview_read` for normalized read failures.
`image_request` owns Image/Texture visible and pinned interest, the bounded CPU
raster cache, full-preview demotion, and transient retry state. The Host still
reads the authorized exact resource version and checks late read receipts before
installing disposable pixels.
Image pixels survive a complete, verified unrelated-author revision bridge only
after Catalog and dependency checks; unknown changes retain the full reread path.
Thumbnail reauthorization includes both visible interests and bounded resident
entries, so temporarily hidden pixels remain eligible for LRU reuse.
`PreviewDocument` is the registered lifecycle facade for the generic Image/Asset view
and four 3D preview kinds. `AssetDocument` owns image canvas navigation, the toolbar
and its reflow; the host supplies authorized pixels through `PreviewProjectPort`.
Repeated Image/Texture document sync compares the current Host projection before a mutable
Scene visit. Identical pixel identity, dimensions and metadata, or identical loading/error
messages, leave the retained mesh clean. A new Host source, metadata change or permission
retirement still updates the canvas; the comparison grants no resource authority.
`EffectPreview` reuses only its most recent successful sample of the complete `TimeSample`
(tick, fraction and request generation). Installing a different authorized source or author
program, and clearing preview resources, retires that sample. Evaluation remains a pure
projection with the default Effect instance; failures never become cached successes.
`registration` contributes asset routing descriptors to the Shell.
Canonical HDR Texture display uses the shared pure `image_decode` helper with a
fixed Reinhard/EV policy, Host-declared residency admission and finite half checks.
The original Texture remains linear half data; only the disposable raster is RGBA8.
See [HDR display](docs/hdr-texture-display.md) for the exact memory/identity and
cancellation boundaries. Ordinary file images and RGBA8 retain their existing path.

## RenderRecipe author form

Recipe controls compare projected text, options, values and enabled state before mutable
Scene access. Identical frames keep the UI mesh and layout clean; source changes and
rejected local values still reconcile against the Host-supplied frame. Image document
reflow changes its reserved toolbar height only when the measured height changes.

`render_recipe_inspector` retains one complete disposable Definition Draft and emits one
`render_recipe.definition_set` request. It edits authorized source/environment choices, fixed
camera, environment strength/rotation, output and eight Stage/Studio presets while preserving
all five shared settings groups. Its Frame comes from the Host's existing authorized session;
read versions, permissions, source options and view leases retire stale Widget actions.
`render_recipe_document` supplies independent chrome/source feedback and the existing static-renderer
[Recipe Raster preview](docs/render-recipe-preview.md). The Host supplies a frozen Model and prepared HDR
source with a complete author/candidate/baseline key; no saved snapshot or GPU completion is fabricated.
Unsupported Stage/Studio and trace-only settings have explicit capability feedback.
With the optional `pathtrace` feature, the [Trace Recipe producer](docs/trace-recipe-preview.md)
accepts one trusted frozen CPU handoff, encodes finite batches in the Host's shared frame,
and keeps raw working, pending publication and displayed-source identities separate.
The existing document toolbar selects 光栅 (default) or 光追, with pause/resume and cancel;
these choices are disposable view state. The [document contract](docs/trace-recipe-document.md)
describes full-source qualification, shared CPU admission, bounded Interactive batches and
hidden-job retirement. Native/Web rendering and application-wide acceptance remain separate checks.
[Recipe frontend contract](docs/render-recipe-authoring.md) describes the API, full candidate,
receipt/cancellation and actual Host rendering/GUI acceptance still required.

## Complete Material author form

`MaterialDefinitionInspector` edits base PBR, IOR/specular, clearcoat, anisotropy strength
and rotation in radians, cloth sheen, subsurface parameters, thin/solid transmission, volume absorption, Alpha, double-sided and seven
texture roles in one bounded Definition Draft. The Host selects this form or the existing
base Inspector as its one mounted row owner. An authorized cached baseline binds cursor,
read fingerprint, saved/dirty state and view lease; pixels are optional for author editing.
One Apply builds `material.definition_set`, and Unknown preserves the submitted request
until the original Host can verify it. The existing scalar consumer previews base-only Drafts;
its other fields keep the accepted Author image until Apply. Hosts can use
`definition_preview_candidate` with sealed Anchor/dependency owners for the separate
[complete Draft preview](docs/material-draft-preview.md). See the
[complete Material form contract](docs/material-definition-inspector.md).
Anisotropy controls retain rotation while strength is zero and use the same Draft/Apply/Cancel
boundary. The [anisotropy author contract](../../editor/scene/docs/material-anisotropy-authoring.md)
defines strict numeric ranges, the independent headless command and the initial pure-metal
rendering admission limits. Authoring support does not establish GPU or GUI acceptance.
CPU/wasm form checks do not prove actual Host, Native/Web input or new Texture Draft pixels.

The complete Material form opts its retained root VBox into viewport paint culling. Only flow rows
intersecting the current scroll clip plus 32 logical pixels generate shapes, text and glyph quads;
initial measurement, full geometry, Widget IDs, focus, edit leases and Draft values remain retained.
Scrolling reuses that geometry. Detached Select popups and complete Widget mesh exports keep their
existing paths; this is bounded visible-row painting, not unmounting or recycling author controls.

## Material parameter Inspector

`material_inspector` contributes the `material` Workbench Inspector tab. The Host creates
`MaterialInspector` from the Shell's shared `BuildOutput`, passes a currently authorized
`ProjectAuthorDocument` through `MaterialInspectorFrame`, and handles `MaterialInspectorDecision`.
The Inspector retains only the eleven f64 scalar channels of six basic PBR fields, their
read baseline, transient candidates and input leases. Its weak source-byte pointer is a
decode-cache hint; it neither retains an author body nor grants permission.

Numeric Begin/Update/Confirm actions adjust a temporary form Draft. The **应用参数** button
freezes one `MaterialApplyRequest`; **取消草稿** discards it. The request carries the complete
Project/Asset/root SemanticRef and both project and author revisions. The Host can use its
`semantic_request` or `prepare` method, which reuses
`ThreeDResourceAdapter::prepare_material_action` against the already open `ProjectSessionPort`.
The Host applies the prepared command, drains its receipt and calls `complete` for presentation.
No new Session, WorkingCopy, persistence or Undo/Redo authority is introduced. An unchanged Apply
uses the backend's same no-change contract and creates no transaction.

Color channels remain linear f64, including emissive values greater than one; no eight-bit
picker or normalized RGBA conversion replaces stored values. Texture bindings, alpha and
double-sided values are preserved by the shared parameter action. Texture author controls and
advanced PBR groups are subsequent stages. Non-PBR resources have an explicit read-only explanation.
Changed targets, read versions, permission or busy gates retire dynamic Widget IDs and unconfirmed
Drafts; stale actions cannot edit the replacement resource. A late Applied receipt is still consumed
by the Host even when the visible Inspector has moved elsewhere. The Host includes `outputs_mut`
in Workbench theme updates.

`material_data::MaterialPreviewSource` distinguishes Saved, sealed AuthorParameters roots,
complete sealed Author and sealed Draft origins. `MaterialPreviewInput` combines an origin
with a same-ProjectRevision Model. `AuthorParameters` holds the real `AuthorMaterialAnchor`
and shows its strictly GPU-representable basic PBR parameters while complete textures are
being prepared. Its separate render-only slot preserves actual Alpha and double-sided values,
uses neutral advanced groups and has no project texture access. The original author metadata
and bindings stay intact; no partial snapshot is labelled FULL or Saved. The status explicitly
says “作者基础参数 · 贴图准备中”. A later complete Author source restores all original bindings
even when the root metadata Arc is shared, while retaining the studio geometry.
The Host owns root authorization, exact key/current lease checks, task retry/wake and retirement;
it supplies the matching `Ok(None)` overlay until a complete candidate is qualified. Reuse one
current Anchor Arc rather than deriving a new owner on every frame. Busy waits do not grant
fresh root permission or an automatic Saved fallback.
The existing Saved DTO remains supported. `QualifiedMaterialAuthor::from_author_snapshot` consumes
already parsed, bounded Author metadata, complete source key, whole proof owner and Host lease;
its Saved constructor retains the narrower same-binding checks. Author Alpha, double-sided and
texture bindings use the proof's real dependency closure. The Host must reauthorize that closure
and capture its complete key at Draft Begin; `overlay_author` cannot replace a stale Draft key
with the latest key. No author body or hash is rebuilt on each scalar update.
The complete Draft pipeline uses `QualifiedMaterialDraft` and its own verified dependency path;
the scalar overlay does not qualify new bindings. Non-representable GPU f32 values remain explicit errors
while author f64 values stay intact.

`MaterialDocument::set_material_source` selects Saved/AuthorParameters/Author/Draft/Unavailable explicitly; an error
clears output eligibility and never falls back to Saved. `MaterialPreview::encode_source` checks
the whole source owner and live lease, even without a scalar overlay. Existing Saved encode
is retained for current callers. A real factory-backed 192-square Metal regression verifies
changed Author texture pixels, Draft/Cancel recovery and owner/lease retirement; it does not
prove App GUI routing or isolated alpha/back-face visual behavior.
Unavailable source/lease images are unregistered at the next document encode even while hidden;
the Host must keep retired documents in that cleanup pass or explicitly retire their image IDs.

`MaterialDocument::set_material_overlay` receives the Host's explicit Saved/qualified overlay/
Unavailable choice. `preview_source_status` reports source eligibility separately from actual
GPU completion. Streamed GPU preparation transitions publish one status refresh, including completion
without further input; an unchanged ready frame does not sustain a feedback redraw loop.
The Inspector's `preview_candidate` distinguishes Author, Draft and Submitted; after Applied it waits
for the fresh author snapshot rather than relabelling old values Author.
Cancel returns to the accepted Author. `MaterialPreview` retains an independent studio geometry,
floor, projection and verified primitive cache; continuous parameter edits change a private
transient material slot and reuse the original immutable texture/mip sources. These transient
identities are internal to the studio and never enter Catalog, Blob storage or persistence.
The neutral floor remains independent of the subject material.

CPU form/reducer/source/cache tests are not native-window or rendered-image
acceptance. Run the focused tests with `cargo test --locked -p asset_preview material_inspector --lib`;
actual Cell Editor installation, permission/task routing and Native/Web interaction are Host gates.
The ignored `gpu_material_overlay_saved_draft_cancel_dirty_author_and_retirement` test requires
exclusive real GPU execution and `CELL_MATERIAL_OVERLAY_OUTPUT` pointing to the task artifact
directory. It checks actual Draft pixels, Cancel recovery, dirty Author retention, fixed-pin
texture and geometry reuse, invalid-source clearing and a clean device validation scope.

Derived thumbnail indices and pixel-object headers require distinct
`cell.thumbnail_index` / `cell.thumbnail_object` identities and format version 1.
The current storage namespace is `thumbnails/v1`, with separate `index` and `objects`
directories. Generator/profile versions retain algorithm semantics. Invalid headers are read-only cache misses; warm-hit
authorization, hash, dependency, capacity and reopen checks still apply.

## Effect author form

Effect documents include a transient volume parameter form with basic and advanced controls.
The Host reads the authorized current author document and confirms `effect.replace_document`
on the same ProjectSession with the original cursor, author revision, hash and view lease.
Draft updates only recompile a disposable preview candidate on the same authorized resource
closure; Apply confirms once and Save publishes. Unknown results retain their original command
and can be explicitly verified without replay. See [Effect authoring](docs/effect-authoring.md)
for the field scope, identity contract and regression entrypoints.

Project-enabled paused Model tracing reuses `RecipeTraceView` and its original producer, CPU peak
admission, fair GPU permits and retirement protocol. The Host supplies authorized project settings
and frozen Model input through `PreviewProjectPort`; ModelDocument only owns the orbit camera and
transient request parameters. No authored RenderRecipe or Scene is generated. See
[Model viewer](../../docs/development/model-previewer.md#项目光追选项).

A node-animated Model may trace its selected clip at the current paused time. Playback uses Raster
and withdraws Trace work; pausing requests a new immutable pose. The Host validates clip provenance
and samples through the same canonical `AnimationClip::apply_model_pose` used by Raster; only
descriptors are derived, with geometry/texture proofs shared. Skinning remains explicitly unsupported.
