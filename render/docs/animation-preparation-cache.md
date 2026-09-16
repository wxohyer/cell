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

The optional native test `current_main_scene_animation_prepare_cache` opens the existing engine
project read-only, samples 60 animated projections over the clip duration in runtime time, and interleaves owned and borrowed
sources in one debug binary. Device creation and projection sampling are outside measured
intervals. It measures pending CPU preparation without uploads, command submission or GUI
presentation; it cannot establish an end-to-end frame rate or first-visible-frame time.

## Measured Engine result

On the 199-draw Engine project, the same debug binary's interleaved 60-sample CPU comparison
measured owned preparation at p50 **30.836 ms**, p95 **47.222 ms**, versus the borrowed compatibility
path at p50 **250.967 ms**, p95 **334.916 ms**. The owned warm samples added zero metadata
validations, geometry fingerprints or decoded source queries. Initial preparation remained about
236 ms. The remaining approximately 31 ms median is still a performance cost; these are pending
CPU preparation times, not GUI/GPU frame times or project-opening times. See the
[full evidence and limitations](../../docs/development/evidence/render-pipeline/animation-prepare-performance.md).
