# Canonical HDR Texture display

`image_decode::preview_from_rgba16f` and the typed `preview_from_texture_mip`
create disposable `ImagePreview` values. They have no Project, filesystem,
permission or author-session access. Host-supplied Asset/Revision information is
a display label, not an authorization attestation; the Host verifies exact
identity, read permissions and late receipts before installing the result.

The fixed display profile is `reinhard-srgb-v1`: finite linear RGB → finite EV
in `[-24,24]` → Reinhard → sRGB bytes. Default is 0 EV. Negative RGB is clamped
to zero only in the derived display; straight alpha is linearly clamped to
`[0,1]`, without EV or gamma. Canonical little-endian half data remains unchanged.
Any NaN/Infinity channel, including alpha, is rejected before display allocation.
There is no full input-sized RGB32 intermediary: each half pixel goes directly
into one RGBA display Vec. Thumbnail/preview are the existing byte-space image
projection, not a linear HDR resample or a saved replacement Texture.

## Admission

Before pixel reads, call `estimate_rgba16f_preview` with descriptor dimensions and
planned `HdrPreviewResidency`. Recheck actual resident capacities before display.
The conservative peak is source residency + canonical decoded residency + full
RGBA display + twice preview/thumbnail bytes + 64 KiB helper metadata/scratch.
The original 256 MiB / 64M pixel / edge limits are not raised; the combined HDR
peak deliberately admits fewer pixels. A zero source declaration, undersized
decoded declaration, arithmetic overflow or invalid EV is rejected.

`source_blocks_bytes` and `decoded_capacity_bytes` are Host-declared resident
allocations. Account for retained block Vec/Arc capacities, their headers/maps,
decoded/proof headers and dynamic strings in these values or a separate Host
reservation. The fixed 64 KiB covers this helper's bounded metadata/scratch only;
it is not a bound for arbitrary Host heap, allocator overhead or process RSS.
The helper cannot inspect all caller owners or validate an underdeclared value.
`admitted_peak` is a caller allowance, not a new global budget or permission token.

RGBA8 typed input uses the existing bytes at EV0 and rejects an HDR EV request.
The existing ordinary image decoder, including its older file-HDR 0EV display
and nonfinite fallback semantics, keeps its byte behavior. The canonical HDR
entry is stricter and never routes bad half data through that fallback.

Cancellation is checked before work, every 1024 validation/display pixels, and
before/after existing thumbnail/Arc conversion work. The image library's opaque
thumbnail call has no row-level cancellation; cancellation detected afterward
discards all intermediate output and returns no projection. Rendering and
browser acceptance are separate from these pure CPU tests.
