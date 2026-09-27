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
