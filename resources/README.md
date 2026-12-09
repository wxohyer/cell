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
Published inputs use the release reader's checked resource/chunk index and the
[`scene_release`](src/scene_release.rs) assembly boundary; they do not construct a
ProjectSession or reuse an author read lease.

`ResourceError` preserves category, operation and provider message independently
of the source. Project adapters translate errors at the editor boundary.

The existing algorithms and regression tests moved here without changing cache
limits, single-flight cancellation, content proofs or retained-owner accounting.
`editor_resources` supplies Project error/authority adapters and re-exports these
same types for editor callers. Player and release preparation consume the neutral
implementation directly; no cache or runtime algorithm is copied into an editor.

Each source owns its admission policy. Editor loads authorize the current
ProjectSession descriptor; published loads validate the exact release index and
host execution policy. A cache hit is never permission. Editor composition can
inject one `Arc<ResourceCache>` into Scene, Model, Material, Effect and thumbnail
consumers; release preparation shares one cache across a run's Scene/Prefab inputs. This crate has no UI, GPU, author
session or history state. Cache entry points are `resource_cache` and `PreparedResources`.
The same cache also deduplicates bounded, validated Gaussian decodes by the
exact content digest and source format. Scene and model preview still authorize
each asset/version and prove source bytes before they can reuse that cloud;
cache identity alone never grants access. Project and package adapters keep their
own source protocols while sharing canonical immutable CPU preparation.
Gaussian admission uses the source parser's bounded point-count preflight instead
of reserving the maximum cloud for every PLY/KSPLAT. The cache still checks decoded
point count and actual retained byte capacity before accepting a producer result.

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
ownership, Project permission/history or any renderer Missing condition. Each
loader retains its actual receipt/owner chain; an escaped public Arc, callback
or executor heap is not automatically covered by this numerical foundation.

## Runtime Scene data

`scene::SceneRuntimeSnapshot` owns the reusable, immutable Scene data: domain
Scene/Prefab projections, exact resource maps, raw audio, sealed CPU preparations,
readiness and residency generation. `SceneRootKind` retains the semantic
Scene/standalone-Prefab distinction. Pure version resolution and readiness
filtering use this single implementation.

`scene_editor::SceneResourceSnapshot` retains Project revision, author revision,
dirty/provenance and preparation statistics in a wrapper. It owns an Arc to the
neutral data, so a frozen runtime view shares payloads while later author
projection changes use copy-on-write. `freeze_runtime_source` derives an identity
stamp from the complete author/dependency provenance after app admission.
`with_published_source` provides the release/direct-source identity binding.
Neither method grants permission; the source adapter and Player admission gate
continue to enforce current resource/function policy.

Author/catalog traversal, Project-bound progressive `SceneLoadPlan`, preparation
statistics and Effect author-version alias proof remain in `scene_editor` because
they carry current author/session policy. Pure reference discovery lives in
`cell_3d::document::resource_refs`; published inputs use the neutral assembly below.
The one runtime Scene Host, camera/animation execution and presentation adapters
live in [`cell_player`](../player/docs/scene-runtime.md), with no Project or
scene_editor input types. App composes their platform/window policy.

The snapshot is an in-memory input contract. Persisted Scene/Prefab execution data
uses [`cell_3d::runtime::scene_data`](../three_d/README.md#发布运行描述), whose codec
strips author behavior definitions and is consumed by the publisher and package
loader. A snapshot is never serialized as an author or release document.

`scene_effects::SceneSnapshotView` and `scene::IntoSceneRuntimeSource` are neutral
read/conversion contracts. The editor implements them for its own local wrapper;
Player can consume its Arc without depending on Project or editor types.
`SceneEffectView` performs the single Effect/Animator expansion over a borrowed
view. The editor keeps author-version alias proof; only successfully proven exact
aliases enter a frozen runtime source. `scene_picking::SnapshotPickGeometry` and
`scene::extend_gaussian_bounds` likewise retain one pure shared implementation.

## Published Scene assembly

`scene_release::prepare_release_scene` accepts already indexed exact release sources and reconstructs
Scene/Prefab CPU snapshots with the canonical domain DTO, asset, verified blob, geometry, texture and
projection APIs. It never creates a Project catalog or author attachment. Missing dependencies, wrong
kind/source, malformed blobs and unsupported profiles fail before installation. Source identity is bound
only after the full preparation succeeds; byte identity is not execution authorization.

`scene_release::prepare_release_scene` prepares a root-specific exact transitive
closure. Referenced Prefab selections merge with the root's frozen selections;
other Scenes or dynamic sets in the same package cannot overwrite a Model by
AssetId. Distinct exact versions remain distinct payload/proxy keys. If one render
closure requires conflicting floating selections for the same AssetId, the current
single-selection projection representation returns Unsupported rather than choosing
by package order. This does not expand the existing non-nested Prefab render profile.

Exact Scene/Prefab descriptor dependencies also establish Model/Prefab/Gaussian
projection selections when there is no floating entry. This restriction applies
to AssetId-indexed projection inputs, not every kind: explicit Audio, Material,
Texture and Animation pins continue to coexist in ResourceVersion maps. Static
Effect proxy Model pins likewise stay in the exact `effect_models` map. Conflicting
floating selections still fail because the current snapshot has one global
`current_versions` lookup; they cannot be silently collapsed across Prefab owners.

Gaussian PLY/SPLAT/KSplat use the single bounded `cell_3d::gaussian_decode` implementation, shared with
source import tools. Decode startup cost remains measurable; the loader does not pull in glTF importers.

## Opaque release sources

`runtime_source::RawRuntimeSource` is the common descriptor for small and large
opaque Gaussian/media/font/image/binary sources (`cell.raw_runtime_source`, v1).
It records an explicit format, ordered parts and per-part/whole-source SHA-256.
Defaults cap one part at 16 MiB, the source at 128 MiB, the descriptor at 64 KiB
and parts at 128; callers may only tighten these limits. JSON preflight reuses
the same bounded/duplicate-rejecting 3D utility.

`assemble_parts` validates ordering, lengths, hashes and cancellation. Its caller
still admits all retained part buffers, the assembly allocation and domain decode
work together; the source limit does not enlarge a Reader chunk allowance or the
shared CPU budget. Publication keeps opaque-source, author-document and complete
closure limits distinct. A 128 MiB source ceiling does not guarantee that much
remaining room when other closure resources are already retained.

## Aggregate released Scene preparation

`scene_release::prepare_release_scene_with_cache` accepts one caller-owned
`Arc<ResourceCache>` for a complete run. Sibling Scene/Prefab snapshots reuse the
same canonical geometry, mip and Gaussian cache; content and source-format proofs
remain mandatory before a cache hit. The convenience `prepare_release_scene`
constructs a private cache and is intended for isolated preparation.

`scene_budget::SceneSourceBudget` is the single retained-source measurement used
by the Player Host and release preparation. It counts immutable snapshot data,
projection vectors, raw audio/blob allocations and sealed decoded values, using
actual allocation identity to count a shared Arc once. Equal bytes in independently
allocated buffers are charged independently. Limits may only be tightened from
512 MiB and 256 source snapshots; a rejected candidate budget cannot be reused.
All measured allocations must remain alive while the observer is reused.

Release preparation additionally calls `cache` for its own per-run cache. The
existing settled-residency query supplies a conservative bound, including payload
overlap with source accounting. Repeated observations charge only growth of the
same cache high-water mark. The dynamic Host keeps its original source-set
accounting; it does not charge an editor-global cache containing unrelated work.

This final retained Scene-source/cache gate is distinct from loader admission
credits and the raw Reader lease. It does not reserve managed-source receipts,
replace decoder/source/scratch bounds, or describe a hard process RSS limit.
The prepared input retains its immutable sources and per-run accounting guard
through their actual lifetime; pruning a Host overlay cannot refund those sources.

## Validation and acceptance boundary

Run the affected resource tests and dependency boundary checks with the locked
workspace toolchain, for example `cargo test --locked -p cell_resources`; shared
changes also require the affected Player/editor callers and wasm checks.
Tests cover immutable cache/proof behavior, exact Scene closures, explicit pins,
aggregate accounting and malformed/cancelled input rejection. These are CPU and
contract checks, not whole-application acceptance.

Native window/render/audio behavior, real browser execution, standalone executable
packaging and startup/size/performance measurements have separate evidence gates.
A successful codec roundtrip, Cargo build or HTTP asset response does not establish
those results. Current phase status and remaining platform acceptance are tracked
in the [implementation record](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-player-implementation-progress.md);
this README does not declare P4 complete.
