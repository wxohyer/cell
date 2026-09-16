# R17-R22 app integration acceptance

Date: 2026-09-16. Baseline is `e813a43` plus the app integration working tree described by
the source commit which adds this file. Commands used locked Cargo dependencies and Rust 1.90.0.

## Display settings

- Scene display controls and constrained scrolling: 3 CPU tests passed.
- Per-Scene display/playback clock isolation: 1 test passed.
- Real read-only CellEditor UI: 1 test passed. Create, place, delete and save remained disabled;
  view-only display controls remained enabled. Changing Studio lighting and exposure did not change
  ProjectRevision, author revision, author dirty state or history.
- Documentation, scoped formatting and diff checks passed. Raw logs:
  `/private/tmp/cell-r17-freeze-{build,controls,clock,readonly,docs}.txt`.

## Runtime and lifecycle

- SceneExecutionSession: 14 CPU tests passed.
- Runtime source authority: 2 tests passed.
- RuntimeView: 2 CPU tests passed and 1 Apple M4 / Metal integration test passed in 6.73 s.
- The Metal test covers an explicit normal initialization frame, low-budget streaming, paused
  unchanged-frame upload suppression, paused camera redraw, same-size target replacement, temporary
  frame-budget exhaustion and recovery, and 20 Run/Stop cycles.
- After 20 cycles the device ledger returned to the same 291,497 physical bytes, 17 physical
  resources and 2 consumers; reserved/submitted work was zero and author state was unchanged.
- A real old editor read receipt regression verifies that Runtime stays Preparing until the old
  Session read is consumed, then starts and reaches Running without changing author revision/history.
- Raw logs: `/private/tmp/cell-runtime-acceptance-final-{build,session,authority,view-cpu,view-gpu}.txt`.

## Progressive read batch

The same frozen binary and CPU cache compared 4 versus 64 objects per batch. Both warm runs had
zero raw payload IO, zero new preparations and 643 cache hits. The 4-object path took 245 steps and
30.706 s; 64 objects took 34 steps and 4.066 s. Repeated authorization bytes fell from 71,553,451
to 5,794,473. A fresh 64-object run took 8.928 s and produced all 199 mechanical draws while
preserving ProjectRevision 93, author revision 7 and dirty=true. Each batch remains limited to
16 MiB and keeps per-blob yield/cancellation checks. Raw log:
`/private/tmp/cell-runtime-read-64-compare.txt`.

## Web and native visual checks

`trunk build --features scene-demo` completed with locked dependencies. Chrome loaded the generated
Wasm, initialized WebGPU without a visible shader error, created the saved two-cube Scene and showed
the new display panel. The canvas accessibility bridge did not expose Run/Pause/Stop as semantic
controls, so Web run-control interaction is not claimed.

The native read-only petrol-engine project displayed the complete PBR mechanism and courseware FX.
Run covered the editor below the title bar; Pause froze logic while camera orbit still worked; Stop
restored the same Scene tab, project panel and edit camera. This earlier native observation preceded
the final batching and preparation-cache performance changes; the final source must be rebuilt and
replayed once more before delivery.

These are debug-build CPU and functional measurements, not release GPU frame-time claims.
