# Open Image Denoise dependency

The optional native snapshot denoiser uses the Open Image Denoise 2 C API.
It accepts linear HDR RGB and preserves the renderer's coverage and sample metadata.
It does not filter the interaction preview or normal/depth diagnostic output.

Run `../scripts/setup-denoise.sh` from this directory, or run
`arena/raytrace/scripts/setup-denoise.sh` from the Cell root. The script caches the
official **2.5.1 macOS arm64** archive only in `arena/raytrace/target/oidn/`.
It does not install system files. The complete distribution, including its license
and third-party notices, stays together in the cache. Generated binaries are not
committed or redistributed by this experiment.

- [Official release](https://github.com/RenderKit/oidn/releases/tag/v2.5.1)
- [Official archive](https://github.com/RenderKit/oidn/releases/download/v2.5.1/oidn-2.5.1.arm64.macos.tar.gz)
- [Official SHA256 and 49 MB download size](https://github.com/RenderKit/oidn/releases/expanded_assets/v2.5.1)
- SHA256: `98e0aca8e7ab69e9f4f0191582a500fd8b0d9085d68662f18ab6469e934a6efd`
- [Apache 2.0 license](https://github.com/RenderKit/oidn/blob/v2.5.1/LICENSE.txt)
- [API documentation](https://www.openimagedenoise.org/documentation.html)

Runtime search order is `RAYTRACE_OIDN_LIBRARY` (an explicit override is
authoritative), the pinned cache above, then the read-only OIDN library bundled
with `/Applications/Blender.app` on macOS. The Blender fallback's installed
version may differ; it is identified by its path, and no installed application
is modified. Missing libraries produce an actionable error and do not prevent
the path tracer from running. Restart after changing the library configuration.

Only native CPU filtering is currently wired. The worker limits OIDN to at most
eight CPU threads, reuses the device/filter for unchanged dimensions, and supports
best-effort cancellation. Color-only filtering may remove fine details; optional
normal/albedo guide buffers are a future improvement. OIDN RT is not temporally
stable, so the host should publish only matching, completed snapshots while the
camera is at rest. Premultiplied foreground RGB is unpremultiplied for filtering
and multiplied by the original coverage afterwards; edge quality still requires
visual acceptance on each representative asset/background.
