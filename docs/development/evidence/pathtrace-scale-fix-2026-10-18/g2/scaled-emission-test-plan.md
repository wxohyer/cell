# Scale-expression geometry / emitter validation

Owned source: `render/tests/pathtrace_scaled_emission.rs` only. No production shader or example edits.

## Test layers

1. `tiny_nonemissive_geometry_retains_direct_light_and_surface_normals_two_abis`
   - Actual PreparedScene / RenderJob, exact Compact4 and Extended8 devices.
   - Non-emissive triangle, no authored normals, directional light and black environment.
   - Local expression 1, 2^-50, 1e-15 with reciprocal instance; Beauty plus surface-normal debug; 32x32/8SPP/seed137.
   - Nonempty lit reference, primary normal guide coverage, finite/invalid0/diagnostic0; per-pixel max3e-4 and relative L1 3e-4.

2. `tiny_mesh_emitters_preserve_nee_and_bsdf_hit_mis_two_abis`
   - Actual fixed ordinary Lambert receiver at z0, emitter square at z1 behind primary eye z0.5, black environment and no other lights.
   - Only emitter geometry changes its local expression. Two emitter triangles remain world-area4 in total (half-width1, height1; corner cosine1/sqrt(3)).
   - 32x32/64SPP/seed137, primary footprint half-height0.001.
   - Depth1 is mesh emitter NEE only; depth2 adds non-delta BSDF-hit emission and production MIS.
   - Both estimators must be positive and within 2% +2e-4 of independent f64 center Lambert square-area integral; quadrature convergence <1e-5.
   - Depth1/depth2 actual pixel estimators must differ in over half the image; each variant compares to same-depth ordinary control.
   - The source/path construction and reference radiometry require positive continuation contribution for the broad emitter, but no per-event transport counter is claimed.

3. `production_emissive_pdf_and_positive_bsdf_mis_weight_ignore_local_scale_two_abis`
   - Actual GPU numerical probe, explicitly distinct from Job/ABI packing evidence.
   - Extract production emissive_pdf, production power_heuristic and existing geometry helpers verbatim from each ABI source.
   - Fixture adapters supply immutable Instance/Material/Light and selected-light probability1.
   - Fixed world-area2, distance1, cosine1: exact expected PDF0.5 and independently calculated f64 MIS weight from BSDF PDF1/PI. Both must be finite and within2e-6 for all three scales.
   - Old tiny normal expression produces missing PDF or wrong positive endpoint weight; cannot pass from an empty image.

4. `scaled_emissive_pdf_probe_parses_actual_production_functions_for_both_abis`
   - Non-GPU Naga parse/validation of the generated numerical probe.

## Execution

Root requested serial ownership of all GPU runs. This agent ran the CPU parser once successfully before receiving the no-further-tests message. It then changed the probe from inline weight arithmetic to extracted production power_heuristic; final version should be parsed again by Root. No GPU test has been run by this agent.

```sh
CARGO_TARGET_DIR=/Volumes/App/codex/cell/build-cache \
cargo test --locked --offline -p render --features pathtrace \
  --test pathtrace_scaled_emission -- --nocapture

CELL_PATHTRACE_SCALE_FIX_CAPTURE_DIR=/Volumes/App/codex/Cell-pathtrace-scale-fix-2026-10-18/before-emitter \
CARGO_TARGET_DIR=/Volumes/App/codex/cell/build-cache \
cargo test --locked --offline -p render --features pathtrace \
  --test pathtrace_scaled_emission -- --ignored --nocapture --test-threads=1
```

Tests save raw RGBA32F, actual per-pixel sample counts, available albedo/normal guides, formal tone-map PNG and capture.txt. Each test collects candidate failures and asserts after captures. Probe additionally saves exact generated shader source. Runtime/harness failures remain hard failures, never skips or synthetic completions.

Known scope: finite uniform reciprocal scale1/2^-50/1e-15; one native backend per recorded run. Does not cover mixed closed-medium specialization, nonuniform/reflected transforms, UV/filter footprints, extreme2^-80/2^30 or complete physical renderer accuracy; Root owns those separate tests.

## Broad-angle fixture qualification

The first half-width2 trial is preserved unchanged in `emission-before.log` and `gpu/emission-before/`. Its ordinary reference exposes a suspected existing NEE normal-offset/light-endpoint self-occlusion boundary; see `emission-fixture-diagnosis.md`. This is analytically explained but has not been independently confirmed over more geometry or fixed in this task. The accepted fixture now uses half-width1, matching established IOR/specular Job tests, and the f64 integral changes to the same[-1,1]^2 domain. All 2%/per-pixel thresholds are unchanged. The scalar production emissive_pdf probe retains world-area2 for its single triangular fixture.
