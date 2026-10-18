# Cell Resources

`cell_resources` owns the single shared implementation of bounded immutable CPU
resource caching, canonical sealed preparations, Effect residency validation and
managed source admission. It has no ProjectSession, editor, frontend, UI or GPU
dependency. `cell_3d` remains the owner of canonical domain decoders and does not
depend on this crate.

`read_port::ResourceReadPort` accepts complete Project/Asset/Revision source keys,
roles and byte bounds. `read_exact` checks cancellation, bounds the provider
context and rejects mismatched identities or oversized responses. The source
implements current authorization and freshness; the port does not serialize
permissions or grant access from a content hash. The editor
[`ProjectResourceReadPort`](../editor/resources/src/project_read_port.rs) is used
by Scene reads and preserves the existing ProjectSession resource authorization.
Release sources will implement the same narrow port during P4.

`ResourceError` preserves category, operation and provider message independently
of the source. Project adapters translate errors at the editor boundary.

The existing algorithms and regression tests moved here without changing cache
limits, single-flight cancellation, content proofs or retained-owner accounting.
`editor_resources` temporarily re-exports these exact types until the P3 runtime
callers depend directly on this crate.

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

Validate with `cargo test --locked -p cell_resources` and the workspace dependency
checker. Scene-specific document traversal, SceneLoadPlan and Snapshot statistics
remain under `editor/scene` (planned for P3b) until their neutral boundaries are separated.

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

## Managed source admission foundation

`managed_source_admission` provides one checked domain for caller-declared managed
CPU layout. Its safe cloned handle aliases the same numerical authority. The
actual Arc header, state and Mutex value layout is reserved before creating the
domain; snapshots are Copy values and expose no mutable state or raw Arc/Weak.
The caller supplies its existing limit; this API creates no larger default.

`reserve` returns a unique, non-Clone receipt. `cover_owned` atomically replaces
same-domain, active, distinct receipts with one envelope whose amount is at least
their original sum. Unrelated reservations and the control reserve stay charged.
Limit, arithmetic, identity, duplicate or consumed-owner failures leave all old
receipts unchanged; success consumes them so later Drop cannot refund twice.
`cover_refs` uses the same algorithm with a fixed array of borrowed receipts,
so distinct cache/Host owners can transfer reservations without a temporary Vec.
No allocator, callback or covered-owner destruction runs under the domain mutex.

Receipts cover only the declared amount. The real cache, source and Host owners
must retain them until actual retirement, including cancellation and failure.
Receipt values, caller containers/keeper allocations and unproven nested heaps
require their own layout admission. Allocator/platform runtime storage is not
process RSS coverage. This foundation does not change cache defaults, payload
ownership, Project permission/history or any renderer Missing condition; loader,
public escaped Arc and callback lifetimes still need their actual integration.

## Neutral runtime inputs

`scene::SceneRuntimeSnapshot` provides immutable Scene/Prefab runtime data without
author revisions or ProjectSession authority. `scene_picking` and `scene_effects`
provide reusable pure queries; `scene_budget::SceneSourceBudget` charges exact
retained source identities across a run. Cache and source admission remain separate
from process or GPU memory measurements.

`runtime_source` defines the strict `cell.raw_runtime_source` v1 ordered-part
envelope. It validates lengths, per-part and whole-content hashes and bounded JSON
before domain decoding. `scene_release` prepares checked Scene/Prefab descriptors
and exact payloads through the shared CPU cache. These checks do not grant execution
permission. Caller migration and actual platform evidence are tracked in the
[implementation record](../docs/development/cell-player-implementation-progress.md).
