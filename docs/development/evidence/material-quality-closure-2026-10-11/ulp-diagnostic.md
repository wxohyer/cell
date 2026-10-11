# GPU diagnostic conclusion

Production baseline `3df964ac`; all scripts/shader derivatives/binary/output generated in this ulp-audit directory only. No production shader, history fixture or raw gate modified. Apple Metal adapter details and all Validation/OOM/Internal scope results are preserved per output directory. Standalone runner links already-built wgpu 30/pollster artifacts directly through rustc; no Cargo build was performed.

## Inputs and execution

Both versions use actual captured case-0 Compact4 scene buffers and first-wave uniform from `clearcoat-render/neutral-legacy32/material-quality-closure-wave-01`. Historical execution uses its captured exact Material30 replacement buffer and Uniform30; current execution uses the exact captured Material32 buffer and current uniform. Initial original Pixel output is zero bytes, as in the real test. The added 12 KiB diagnostic buffer records only pixel 79/125/136, at most 8 depths and 32 vec4 slots per depth. This is a diagnostic scope, not a fixture-specific production condition.

## Reliable location

`old-terms-01`, `current-terms-01`, `old-weight-01`, `current-weight-01`, `old-finaleval-01`, and `current-finaleval-01` all reproduce their untouched first-wave Pixel80 output with **zero differing words across every 256 pixel**, not just the three selected pixels. Three GPU error scopes are None for each run.

The primary ray, hit, Surface position/normal/geometric/base/factors, complete prepared BsdfState, direct-light sample, direct-light evaluate value and PDF, continuation direction and PDF, continuation cosine/PDF factor, and blocked state all match bitwise. The first observed divergence is depth-0 **continuation evaluation value before final sample weight conversion**:

| Pixel/channel | Historical evaluation bits | Current evaluation bits |
| --- | --- | --- |
| 79 G | `0x3e897077` | `0x3e897076` |
| 125 B | `0x3e109df7` | `0x3e109df6` |
| 136 G | `0x3eafe2c2` | `0x3eafe2c3` |

Recording final value immediately after the MS addition also preserves zero disturbance and observes the same three differences. Thus the divergence precedes evaluation return, not a later wrapper or Pixel accumulation. Its weight, throughput, and environment endpoint differences are downstream consequences. `weight-differences.json` and `finaleval-differences.json` contain exact floats/words.

## Diagnostic limits

Recording the intermediate value immediately after SS accumulation (before MS addition) changes 58 raw words in each version. The recorded stages at the three selected pixels are mutually equal; the complete perturbed Old/current arrays still differ by one word at pixel 77 R. They **cannot be treated as the untouched pipeline's intermediate values**. Recording only final post-MS value causes no disturbance. Recording additional intermediate inputs also disturbs 107 words in Old; that direction was stopped before Current. All outputs/errors are retained, and no disturbed run is used as a successful historical gate.

This places compiler sensitivity around the SS/MS value accumulation arithmetic graph. It is consistent with contraction/reassociation or function optimization changes, but the actual final GPU instruction responsible is not captured. The WGSL ordinary algebra and normalized offline evaluation AIR remain the same; stating a particular FMA as the proven cause would overstate the evidence.

## Recommended production experiments

Narrow the experiment to ordinary evaluate's SS/MS accumulation arithmetic. A mathematically explicit summand/FMA structure may stabilize it but must pass the unchanged entire historical raw gate. Do not alter historical reference words or accept ULP tolerance.

A second principled experiment is capability specialization of the current shared shader through the existing frozen scene material-model mask: override constants gate Aniso and Sheen dispatch, preparation and surface tails; absent closures become compile-time unreachable. This consumes the current mathematical implementation, not an old shader fallback, and has independent branch/compiler-budget benefits. Constants must enter pipeline identity/cache keys and all mixed advanced scenes must retain correct capabilities. Historical exactness remains a separate full raw gate.

GPU queue released back to root after these diagnostics.
