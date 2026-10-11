# Cell WebGPU async compute pipeline patch

Upstream base: crates.io `wgpu` **30.0.1**. This package retains that version and
its original dependency declarations. Cell owns the workspace patch selection and
lockfile. Upstream MIT/Apache-2.0 licenses remain in the vendored package.

## Changed files

- `README.md`: replaces three packaged relative links to upstream examples/docs
  with full official repository HTTPS links pinned to the package VCS commit
  `40f4a34ebaf56f9a046231f54125ad046239d3f3`. No upstream assets are added.
  Four upstream Markdown hard breaks use HTML breaks to pass staged whitespace checks.
- `src/api/device.rs`: adds `Device::create_compute_pipeline_async` under the
  existing `webgpu` cfg, returning `Result<ComputePipeline, Error>`.
- `src/backend/webgpu.rs`: shares the existing compute descriptor mapping between
  both constructors, awaits the native async constructor, and wraps its result as
  the normal `WebComputePipeline` with the normal unique identifier.

The async WebGPU path calls `GPUDevice.createComputePipelineAsync` once and uses
that returned pipeline directly. It does not prewarm another pipeline, replace a
renderer, monkey-patch JavaScript methods, or call the synchronous constructor
again after the Promise resolves. Source, explicit/automatic layout, entry point,
constants and label use the existing mapper. No WGSL, numerical algorithm,
parameter/buffer layout or storage permission changes are part of this patch.

Native construction is unchanged. Where this cfg is present but the actual
backend is not BrowserWebGpu, the added API delegates to the existing synchronous
constructor and its usual error scopes. This fallback does not grant missing
compute capabilities; callers retain their normal device qualification.

## Failure and cancellation

The browser rejects async pipeline construction with `GPUPipelineError`, which
is different from the `GPUValidationError` understood by the old error decoder.
The new decoder safely reads `reason` and `message`: validation maps to the
existing `Error::Validation`; internal or unfamiliar rejections map to
`Error::Internal`. Throwing/missing JS properties and primitive rejection values
do not take the old unknown-error panic branch. Device loss remains the existing
Device callback/invalid-domain contract.

Dropping a Rust future does not cancel already-started native compilation. A
caller with resource admission must retain its producer reservation and handle
owners until the Promise settles, or until confirmed terminal device loss permits
cleanup. It must dispose failed/unwanted GPU candidates before releasing physical
accounting. Neither a pool mutex nor an allocation transaction may be held across
this await. The Cell integration is responsible for generation/key checks,
readiness, bounded pending work, lease retention, and publication.

The future does not add an unsafe Send promise. Cell's browser path should use its
local async preparation owner; unrelated Native constructors remain synchronous.

## Validation responsibilities

This local patch was source-reviewed and formatted; its author did not run Cargo,
GPU or browser validation. Cell's integration validation must cover:

- locked Native and wasm builds, with no dependency version upgrade;
- actual same-source cold BrowserWebGpu construction and a formal wgpu dispatch;
- validation/internal Promise rejection without panic;
- pending cancellation, source replacement and terminal device loss cleanup;
- same-key cache reuse and unchanged layout/constants/source identity;
- original 64/128 size, quality and zero-ULP historical gates.

When updating wgpu later, remove this patch if an equivalent upstream public API
exists; otherwise port only this documented boundary and rerun these checks.
