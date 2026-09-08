# Cell ufbx D1 evaluation — 2026-09-08

This is an isolated experiment, not an implementation of Cell normative resources. No repository source, Cargo.lock, system tools, Blender or user assets were modified.

## Source and license

- Official fixed source tag: https://github.com/ufbx/ufbx/tree/v0.23.0
- Archive: https://codeload.github.com/ufbx/ufbx/tar.gz/refs/tags/v0.23.0
- Archive PAX commit: `fcc5d6ba444cfd3eb80677dba5e37e493941abe5`
- Header and linked source versions both print `23000` (0.23.0).
- Archive is 11,760,589 bytes; SHA-256 `efaed6c51f9c202e35255775775e3929d0c6978ddbb5cb888299f14d36c3c365`.
- License: choose MIT or Unlicense, verified in fixed-tag `LICENSE`. For integration, select MIT and preserve copyright/permission text in third-party notices.
- Exact source and fixture checksums: `checksums.json`.
- No GitHub Release artifact was assumed: the reproducible source is the fixed tag archive.

## Build and run

Host: macOS arm64; Apple clang 21.0.0, clang-2100.1.1.101. No Emscripten or wasm-ld found; the installed clang reports no wasm target.

To reproduce, extract the fixed official archive above in a temporary directory, verify the source/fixture hashes in `checksums.json`, copy this `probe.c` beside `ufbx.c` and `ufbx.h`, and run from that directory (the `data` directory comes from the archive):

```sh
clang -std=c99 -O1 -g -fsanitize=address,undefined -fno-omit-frame-pointer -Wall -Wextra -Werror probe.c ufbx.c -lm -o probe
./probe data/maya_cube_7500_ascii.fbx data/blender_279_nested_meshes_7400_binary.fbx data/blender_279_sausage_7400_binary.fbx data/maya_anim_linear_7700_ascii.fbx
```

After review, the probe now explicitly rejects baked/direct differences above the following fixture-only thresholds: translation `1e-6` meters, scale `1e-6`, quaternion `1 - abs(dot)` `1e-8`, in addition to rejecting non-finite results. These are acceptance limits for the selected official fixtures, not a production FBX quality policy.

The updated strict compiler and sanitizer run completed successfully. The probe ends with `PASS official_static_hierarchy_units_animations_and_key_references`; ASan/UBSan emitted no diagnostic. This is correctness evidence on these fixtures, not production performance or complete FBX conformance. The first probe draft had strict-warning initializer braces errors in our temporary code; these were corrected before the recorded successful build. ufbx source was not patched.

`build-native.txt` is the successful empty compiler log; `probe-results.txt` is the full run.

## Actual results

| Official fixed-tag fixture | Observed results |
| --- | --- |
| `data/maya_cube_7500_ascii.fbx` | ASCII FBX 7500, 2 nodes/1 mesh; source centimeters. Bounds +/-0.5 convert to +/-0.005 meters; diagonal conversion error 7.50e-19. Contains an empty default take: zero baked nodes/keys, so merely counting animation stacks is insufficient. |
| `data/blender_279_nested_meshes_7400_binary.fbx` | Binary FBX 7400, 5 nodes/4 meshes, hierarchy depth 3; source centimeters; meter/axis conversion diagonal error 7.35e-16. |
| `data/blender_279_sausage_7400_binary.fbx` | Binary FBX 7400, 7 nodes/1 mesh/1 skin/3 clips; source meters. Full hierarchy depth 5, including non-mesh ancestors. Base/Spin/Wiggle bake to 24/324/324 TRS keys; 25 times per clip compare baked values against direct node evaluation, maximum positional error 2.23e-16, quaternion 1-abs(dot) error 1.12e-16, scale error 1.12e-16. |
| `data/maya_anim_linear_7700_ascii.fbx` | ASCII FBX 7700, 1 animated node, 11 baked TRS keys. Official reference translation values at 0, 2/24, 8/24, 12/24 seconds match exactly: (0,0,0), (0.5,2,0), (2,0,0), (2,0,2). |
| `data/maya_pivots_7500_ascii.fbx` | The transformed pCube1 origin matches the reference in upstream test/test_transform.h: error 1.50e-7, tolerance 1e-6. |

Every evaluated scene's complete parent chain reaches the root. With helper-node normalization enabled, composing parent node-to-world and node-to-parent matches the node-to-world matrix within 1e-8. Scene evaluation at the clip midpoint was also performed and the evaluated hierarchy checked. The probe loads skin definitions but does not compare final deformed vertex positions, inverse bind matrices or rendered pixels.

## Import entries and constraints

- Prefer `ufbx_load_memory` / `ufbx_load_stream` with an explicit dependency resolver at the actual tools boundary. The local probe alone uses `ufbx_load_file` for downloaded fixture files.
- Disable implicit external file access (`load_external_files=false`), set node depth and independent temp/result allocator limits, preserve warnings. The probe uses 256 levels and 64 MiB per allocator, not a claimed whole-process 128 MiB cap.
- Normalize explicitly to right-handed Y-up and meters using `target_axes`, `target_unit_meters`, and a recorded `space_conversion` policy. This experiment uses ADJUST_TRANSFORMS plus geometry/inherit helper nodes. Different policies must not silently change on reimport.
- Traverse all scene nodes, including transform-only ancestors and helper nodes. `node_to_world` differs in purpose from `geometry_to_world`; geometric transforms do not propagate to children. Never reconstruct a skeleton from bone-only parent edges.
- Use `ufbx_anim_stack.anim` for each take, `ufbx_bake_anim` for simpler TRS tracks, `ufbx_evaluate_transform` for node checks, and `ufbx_evaluate_scene` for broader reference checks. Do not manually replay Euler/pivot/layer curves as Cell TRS.
- `typed_id` and `element_id` are local mappings into the loaded scene, not automatically persistent Cell identities. D5 must specify deterministic source mapping and reimport stability.
- Bake options, resampling rates, key reduction, step flags/times, layer selection and warnings must be recorded in ImportRecipe. Adjacent-double step markers must not be collapsed by blindly converting key times to f32. This probe checks exact direct-evaluation keys but is not an exhaustive bake/step discontinuity suite.

## Native/Web risk and observed failures

1. C core has no non-libc dependency in the default build; native arm64 succeeds with sanitizer instrumentation. Rust official binding uses a `cc` build script that compiles ufbx.c; it therefore still requires a compatible C toolchain. The Rust FFI integration itself was not built in this spike.
2. Bare Web compile attempted:

```sh
clang --target=wasm32-unknown-unknown -std=c99 -ffreestanding -DUFBX_NO_LIBC -DUFBX_NO_STDIO -c ufbx.c -o ufbx-wasm.o
```

Observed: `No available targets are compatible with triple "wasm32-unknown-unknown"`. No wasm object or Web runtime was produced. `build-wasm-external-allocator.txt` preserves the original error. Upstream's WASI CI claim is not proof of Cell browser wasm32-unknown-unknown integration.
3. A separate upstream v0.23.0 configuration defect reproduced even on native C:

```sh
clang -std=c99 -DUFBX_NO_MALLOC -fsyntax-only ufbx.c
```

Observed two errors at ufbx.c:3683 and :3730: assigning `void` to `void *`. The macro definitions at :376-377 cast NULL to void. This is not the reason for the default native success/failure; default allocation does not enable it. For a future freestanding build, prefer externally supplied allocator hooks, or a separately reviewed upstream fix; do not silently patch vendored source. Log: `build-no-malloc-native.txt`. The earlier combined freestanding/no-malloc attempt reproduced the same two errors and is redundant for the minimal evidence set.
4. Download obstacles were resolved via the official codeload archive: sandbox DNS failed, GitHub API returned 403, raw.githubusercontent.com could not connect. These are environment results, not ufbx compatibility failures.

## D5 recommendation and remaining gates

Recommend ufbx as the preferred candidate for the native FBX tools worker, gated by a pinned version/configuration and a dedicated fixture matrix. Do not yet add it to cell_3d runtime or the default Web dependency closure. No SDK installation is required by this candidate.

Still required: Rust FFI ownership/lifetime/error/cancellation tests; native Windows and actual browser build/run; representative Maya/Blender/Unity/UE exporter versions; full axis/handedness/negative scale/shear and inherited-scale fixtures; multiple animation layers, constraints, non-TRS behavior, step/discontinuity baking and error tolerances; skin deformed vertices and morphs; material/UV/sampler/embedded/external texture fidelity; hostile size/depth/budget/cancel behavior; reimport source identity; performance and peak working set without sanitizers; visual comparison to exporter/reference renders. These checks decide the supported FBX profile instead of promising all FBX files.

## Primary sources

- https://github.com/ufbx/ufbx/blob/v0.23.0/LICENSE
- https://github.com/ufbx/ufbx/blob/v0.23.0/misc/changelog.md
- https://github.com/ufbx/ufbx/blob/v0.23.0/ufbx.h
- https://github.com/ufbx/ufbx/blob/v0.23.0/ufbx.c
- https://github.com/ufbx/ufbx/tree/v0.23.0/data
- https://github.com/ufbx/ufbx/blob/v0.23.0/test/test_transform.h
- https://github.com/ufbx/ufbx/blob/v0.23.0/test/test_animation.h
- https://ufbx.github.io/elements/nodes/
- https://ufbx.github.io/elements/animation/
- https://ufbx.github.io/advanced/build-options/
- https://github.com/ufbx/ufbx-rust/blob/main/build.rs

## Minimal repository evidence set

Copy only these seven small files into the repository evidence directory: `README.md`, `probe.c`, `probe-results.txt`, `checksums.json`, `build-native.txt`, `build-wasm-external-allocator.txt`, `build-no-malloc-native.txt`. The native build log is intentionally empty because the strict build emitted no warnings/errors; the command and successful result are recorded above. Do not copy the downloaded archive, ufbx.c/h, LICENSE, fixture files, upstream test sources, compiled probe, sanitizer symbols or other binaries. The fixed archive URL, commit, SHA-256 and per-file checksums provide source reconstruction information.
