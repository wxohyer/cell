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
and cache write against its one ProjectSession. Retry and in-memory LRU policy
remain in the Host pending the next P6a slice.
`PreviewDocument` is the registered lifecycle facade for the generic Image/Asset view
and four 3D preview kinds. `AssetDocument` owns image canvas navigation, the toolbar
and its reflow; the host supplies authorized pixels through `PreviewProjectPort`.
`registration` contributes asset routing descriptors to the Shell.
