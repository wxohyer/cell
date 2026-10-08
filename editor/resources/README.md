# Editor Resources

Owns the shared immutable CPU cache and sealed prepared geometry/texture values.
Every load remains authorized against its current ProjectSession descriptor; a cache
hit is never permission. The shell injects one `Arc<ResourceCache>` into Scene,
Model, Material, Effect and thumbnail consumers. This crate has no UI, GPU, author
session or history state. Public API: `resource_cache` and `PreparedResources`.
The same cache also deduplicates bounded, validated Gaussian decodes by the
exact content digest and source format. Scene and model preview still authorize
each asset/version and prove source bytes before they can reuse that cloud;
cache identity alone never grants access. Source reads remain separate until
the neutral loader boundary is complete.
Gaussian admission uses the source parser's bounded point-count preflight instead
of reserving the maximum cloud for every PLY/KSPLAT. The cache still checks decoded
point count and actual retained byte capacity before accepting a producer result.

Validate with `cargo test --locked -p editor_resources` and the workspace dependency
checker. Scene-specific document traversal, SceneLoadPlan and Snapshot statistics
remain under `editor/scene` until their neutral boundaries are separated.

Canonical mip preparation is format driven: RGBA8 and finite linear RGBA16F
share the existing sealed proof and cache. Actual payload capacity and decoded
mip headers are charged; the original raw/decoded/scratch/total limits remain.
Format changes alter the descriptor fingerprint, so the same blob cannot alias
an incompatible decoded layout. This CPU readiness does not imply a consumer
supports HDR material/FX roles or project environment references.

`ResourceCache::settled_residency_upper_bytes` additionally forecasts the retained
cache's managed ready-map nodes, both potentially retained empty map roots,
inline owners and conservative Arc/proof controls.
It uses the locked Rust B=6 node layout and checked arithmetic. Active flights or
reserved preparation/scratch return Busy; executor/waker heaps are outside this
settled-only query. It does not change payload admission limits, detach accounting
owners, predict future preparation or estimate allocator/driver/process RSS.
One-shot Hosts may add the entire bound to their source budget conservatively,
even when snapshots share payloads; a cache alias never creates free allowance.
