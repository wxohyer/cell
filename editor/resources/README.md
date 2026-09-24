# Editor Resources

Owns the shared immutable CPU cache and sealed prepared geometry/texture values.
Every load remains authorized against its current ProjectSession descriptor; a cache
hit is never permission. The shell injects one `Arc<ResourceCache>` into Scene,
Model, Material, Effect and thumbnail consumers. This crate has no UI, GPU, author
session or history state. Public API: `resource_cache` and `PreparedResources`.

Validate with `cargo test --locked -p editor_resources` and the workspace dependency
checker. Scene-specific document traversal, SceneLoadPlan and Snapshot statistics
remain under `editor/scene` until their neutral boundaries are separated.
