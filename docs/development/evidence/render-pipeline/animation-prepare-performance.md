# Engine animation preparation identity evidence

The real Engine's 199 draws no longer repeat immutable model metadata validation and geometry
fingerprinting on every animated sample. This is a CPU preparation improvement, not a GPU frame
rate, GUI responsiveness or first-visible-frame result. Warm preparation still takes about
31 ms at the median in this debug build and remains a performance cost.

## Final comparison

- Date: 2026-09-16; Apple M4, Metal; unoptimized debug test binary.
- Existing project opened **ReadOnly**:
  `/Volumes/App/Cell Projects/Effects_Reference_Flow_Soft_2026-09-15/projects/Petrol_Engine_Effects.cell`.
- Project revision 93, author revision 7, dirty = true. Catalog and project revision assertions
  passed; the benchmark issues no Project Command, save or discard.
- The FULL-demand snapshot and 60 animated projections use the production adapters and
  `SceneEffects` sampling. Projection sampling, device creation and initial snapshot loading are
  outside each measured interval. Runtime samples span the clip duration and preserve authored
  animation speed.
- Two renderers in the **same binary** receive identical sampled projections; lane order alternates
  each sample. The owned lane uses the production `SnapshotSource::model_owner`; the borrowed
  compatibility lane omits only that optional method. This is not a checkout of the pre-fix app.
- Each renderer uses the native Scene production limits: 768 MiB decoded CPU and texture budgets.
  Only pending-resource CPU preparation is measured: no geometry/texture upload, GPU submission,
  shader execution, readback or window presentation occurs in the measured calls.
- Team Cargo, Trunk/bindgen and other test loads had finished before this run. OS caches were not
  purged; this is not a cold-storage comparison.

| CPU preparation | Owned immutable documents | Borrowed compatibility path |
| --- | ---: | ---: |
| Initial prepare | 235.850 ms | 233.127 ms |
| Warm samples | 60 | 60 |
| p50 | 30.836 ms | 250.967 ms |
| p95 | 47.222 ms | 334.916 ms |
| p99 | 52.294 ms | 433.658 ms |
| Mean | 32.907 ms | 261.114 ms |

Median CPU preparation is approximately **8.14 times faster** in this comparison. The initial
prepare is essentially unchanged. Percentiles use nearest rank; all raw samples are in the
[final log](animation-prepare-engine-final.txt).

| Cumulative work over initial + 60 samples | Owned | Borrowed |
| --- | ---: | ---: |
| Preparation calls | 61 | 61 |
| Model metadata validations | 1 | 61 |
| Renderer geometry fingerprints | 199 | 12,139 |
| Decoded primitive source queries | 199 | 12,139 |
| Pending decoded reuses | 11,940 | 0 |

The benchmark asserts that all 60 warm owned samples add **zero** model metadata validations,
geometry fingerprints or decoded primitive source queries. These counters establish removal of
the repeated work independently of timing noise. Texture/material preparation and scheduler
bookkeeping remain in the measured work; their individual costs were not isolated here.

## Reproduction and provenance

Frozen binary: `/private/tmp/cell-animation-prepare-editor-final`.
SHA-256: `44c54e7f708e5eac7ea6ee422b75c2ef387e195431d5b09e550307db9de4a14e`.

```sh
CELL_FX_PROJECT='/Volumes/App/Cell Projects/Effects_Reference_Flow_Soft_2026-09-15/projects/Petrol_Engine_Effects.cell' \
  /private/tmp/cell-animation-prepare-editor-final \
  effect_performance_tests::current_main_scene_animation_prepare_cache \
  --ignored --exact --nocapture --test-threads=1
```

The run passed in 27.01 s including loading and both lanes. Its renderer sources were subsequently
committed by the integration owner as `e813a43`. The
[source hash manifest](animation-prepare-render-source.sha256) records the frozen renderer source
content; no renderer source file changed after the tested binaries were built.

An earlier benchmark attempt mistakenly retained the renderer's 128 MiB generic decode limit and
was rejected with `Static(Budget("CPU decoded resources"))` before collecting samples. The final
fixture matches the actual native Scene limit. No timing conclusion uses that failed attempt.

## Regression coverage

- Complete Static Metal suite: **38/38 passed**, 61.30 s;
  [raw log](animation-prepare-static-metal.txt).
- Complete streamed Static Metal suite, including GPU-gated tests: **6/6 passed**, 6.49 s;
  [raw log](animation-prepare-streamed-metal.txt).
- New regressions cover 60 transform changes without repeated preparation, source removal,
  replacement immutable allocations, invalid replacement metadata, mismatched ownership, borrowed
  fallback validation, released old owners, and skeleton joint-range changes with an unchanged
  primitive fingerprint.
- `cargo check --locked -p render --test streamed_static_gpu --target wasm32-unknown-unknown`
  passed. This compiles the shared test bodies; it is not a browser execution result.

Whole-app runtime responsiveness, complete GPU-frame cost and visual acceptance remain separate
integration checks. These measurements do not establish Blender-equivalent import speed or a
0.1-second project opening time.
