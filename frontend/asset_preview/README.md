# Asset Preview frontend

Owns read-only Image, Model, Gaussian, Material, Effect and Prefab views, their document
toolbars, image decoding, and the derived thumbnail generator/cache protocol. `PreviewProjectPort`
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
`registration` contributes asset routing descriptors to the Shell.

Derived thumbnail indices and pixel-object headers require `cell-baseline-1`, distinct
`cell.thumbnail_index` / `cell.thumbnail_object` identities and format version 1.
The `thumbnails/cell-baseline-1/v1` namespace isolates previous caches. Generator/profile
versions retain algorithm semantics. Invalid headers are read-only cache misses; warm-hit
authorization, hash, dependency, capacity and reopen checks still apply.
