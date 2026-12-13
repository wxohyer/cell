# Animated scene preparation identity

An animation sample changes transforms and skin palettes while normally retaining the same
immutable model documents. `StaticSceneRenderer` retains a strong `SourceModelOwner` for the
current and pending model versions, validates each new owner, and computes each primitive's
physical geometry identity once for that owner. `SceneRenderSource::model_owner` is optional:
borrowed/procedural sources retain the original validation path.

A version identifier alone is insufficient. Cache reuse requires that the current authorized
source still returns the model and that its borrowed document belongs to the exact retained
`Arc` allocation. A replacement allocation (including `Arc::make_mut`) must validate again.
`Versioned` owners also require the exact requested version. The renderer seals this identity;
the public owner API does not claim the document has already been verified.

Pending updates reuse their existing sealed decoded primitive only when the strong owner and
physical geometry identity match. This does not introduce a second persistent decoded cache.
GPU geometry stores the maximum referenced joint index; reuse verifies that it remains valid in
the current skeleton context, because primitive fingerprints do not encode skeleton joint count.

Entries are pruned to the union of candidate, accepted and pending model versions at each
preparation. Replacing a version replaces its owner; dropping the renderer releases all retained
owners. The cache does not authorize source access or extend GPU resource leases.

`preparation_stats()` reports cumulative metadata validations, fingerprints, immutable-owner
hits, decoded source queries and pending decoded reuses. These are CPU preparation work counts,
not GPU frame times. Regression coverage is in
[`streamed_static/preparation.rs`](../tests/streamed_static/preparation.rs).

For rigid model preview animation, the caller can keep the committed resource snapshot
and update only the draw transforms with `try_update_rigid_model_transforms`.
The caller must verify that the same authorized immutable snapshot and display resources
are still in use. The method checks the entire ordered projection against the active model
draws before writing any transforms. A pending update, a skin, a zero determinant, or a
different draw identity returns `false` and requires normal preparation. Non-finite
transforms are rejected. The resource statistics and generation still describe the last
resource update. See [model batching](static-scene-preview.md#模型预览中的刚体合批) for command reuse.

The optional native test `current_main_scene_animation_prepare_cache` opens the existing engine
project read-only, samples 60 animated projections over the clip duration in runtime time, and interleaves owned and borrowed
sources in one debug binary. Device creation and projection sampling are outside measured
intervals. It measures pending CPU preparation without uploads, command submission or GUI
presentation; it cannot establish an end-to-end frame rate or first-visible-frame time.

## Material and texture owners

`SourceMaterialOwner` and `SourceTextureOwner` extend the same optional strong-owner contract.
A cache hit still requires a current source document borrow belonging to the retained immutable
allocation; `Versioned` owners additionally match the entire requested `ResourceVersion`.
A token supplied for another document is rejected. Sources that only supply borrowed documents
retain descriptor validation and physical identity computation on every preparation.

Material CPU preparation also qualifies the seven supported texture roles against the current
snapshot on every call. Its cache matches the exact resolved versions and `ResourceDemand`;
changing a floating texture head cannot keep the previous binding. Texture entries retain the
validated descriptor's physical fingerprint. The physical material signature is reused only
when complete current texture and sampler physical keys, uniform bytes, demand and blend /
double-sided flags match. A texture replacement under the same version is revalidated and its
new physical identity participates in that comparison.

These entries are pruned to the candidate, accepted and pending material/texture versions at
preparation, just like models. Replacing an owner replaces its entry. A failed candidate may
retain bounded immutable metadata proofs; it does not publish GPU resources or scene readiness.
Current source presence, dynamic transforms and section planes, palette budgets and current
skeleton joint context, primitive UV qualification, device limits and resource admission still
run through their existing checks. This cache owns no project session, file path or authorization.

`material_metadata_validations`, `material_owner_hits`, `texture_owner_hits` and
`material_signature_hits` report actual CPU preparation work / hits. Texture descriptor and
fingerprint counts, and `material_signature_bytes`, only increase when that work is performed;
these counts are not GPU timings. The streamed preparation tests compare actual rendered pixels
across warm hits, same-version replacements, floating-head changes and failed candidates, and
check owner retirement and the borrowed-source fallback.

## Measured Engine result

On the 199-draw Engine project, the same debug binary's interleaved 60-sample CPU comparison
measured owned preparation at p50 **30.836 ms**, p95 **47.222 ms**, versus the borrowed compatibility
path at p50 **250.967 ms**, p95 **334.916 ms**. The owned warm samples added zero metadata
validations, geometry fingerprints or decoded source queries. Initial preparation remained about
236 ms. The remaining approximately 31 ms median is still a performance cost; these are pending
CPU preparation times, not GUI/GPU frame times or project-opening times. See the
[full evidence and limitations](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/evidence/render-pipeline/animation-prepare-performance.md).
