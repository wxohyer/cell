# Cell HarfRust 0.12.0 budget adapter

Source package: <https://static.crates.io/crates/harfrust/harfrust-0.12.0.crate>.
Package SHA-256: `c03d949a14aa089bbb282f7dd76a498a7f684428e4257202efc119ec010376f9`.
The original extracted package is retained outside the repository in the F1 task's `upstream/harfrust-0.12.0`.
License: upstream MIT and HarfBuzz Old MIT notices remain in LICENSE and source headers.
This patch does not alter shaping tables, substitutions, positioning, or font parsing.

## Original gap and changes

The original public GlyphBuffer does not expose `hb_buffer_t.successful`. It can return
partial results after an internal operation/output limit is exhausted, and callers cannot
reliably distinguish that from valid shaping by checking cluster coverage.
Original enter computes an output bound from input length × 256, at least 65536, and an
operation budget from input length × 4096, at least 65536; an outer glyph-count check is late.

Only `src/hb/buffer.rs` and `src/hb/face.rs` contain implementation changes:

- UnicodeBuffer adds `set_shaping_limits(max_glyphs, max_operations) -> bool` and `successful()`.
- GlyphBuffer adds `successful()`. Failed results must be discarded, even if their glyphs look valid.
- A private optional caller limit tightens existing enter bounds by minimum, never enlarges them.
- Input admission observes explicit caller caps, including when existing storage has room for
  more glyphs. Without a setter the original preallocated-storage behavior is preserved.
- Setter validation rejects limits above built-in maxima or a glyph cap below current input length
  without mutating previous limits. Zero operations is valid and rejects nonempty shaping.
- `enter` records whether original input was nonempty; before `leave` resets counters it latches
  `max_ops <= 0` as failure. This covers upstream contextual GSUB/GPOS, kerning and AAT
  paths that break/return without setting the original success bit. Exactly zero is
  conservatively rejected even if it happened to be the final operation; empty input
  with zero budget remains valid. All counter debits are monotone during shaping.
- `leave` consumes the one-shot bounds; `clear` resets bounds and success. Reused buffers must
  explicitly set each new budget. Allocated Vec capacity is retained exactly as upstream.
- `shape_with_plan` skips nonempty shaping already marked unsuccessful by admission/enter.
- Unit regressions exercise substitution output growth with reused storage, nonzero operation
  exhaustion, direct early-return/exact-zero failure latching, original-input emptiness,
  invalid parameters, clear/reuse, and unchanged default bounds/storage behavior.
  Cell real-font tests also exercise positive low-operation rejection and clean warm reuse.

The operation counter measures the same internal operations already counted upstream. It
does not count every CPU instruction, and this adapter does not promise wall-clock or heap bounds.
An OOM in an upstream infallible Vec allocation remains Rust's process allocation behavior.

## Maintenance

The packaged README has two relative links replaced with official URLs pinned to the package
VCS revision. Its missing `docs/backporting.md` reference is documented as unavailable instead
of retaining a broken local link. These are documentation-only packaging adjustments.
Closing whitespace validation also removed trailing spaces from an original documentation
comment in `face.rs` and an extra final blank line in the uncompiled packaged `src/hb/p` file.
The corresponding before/after hashes are retained in the Cell F1 evidence.

Keep this package at 0.12.0 and the workspace patch explicit until upstream exposes equivalent
fallible shaping bounds/status. Do not silently remove the patch while backend code relies on it.
For an upgrade, compare the pristine new package with this two-file delta, preserve licenses,
reapply or replace the public contract, run upstream budget tests plus Cell real-font failure/reuse
regressions, review Native/wasm features, and update this source/hash note. No algorithms may be
forked as part of routine rebasing.

The coding agent wrote these regressions but did not execute builds or tests; the independent
test agent owns all execution and the final report records the actual results.
