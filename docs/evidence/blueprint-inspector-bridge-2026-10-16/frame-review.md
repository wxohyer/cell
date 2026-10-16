# Inspector Bridge frame-fix follow-up audit

Read-only review against HEAD 680ecc8689405c35f59394528584b879f558c20c plus the frozen uncommitted changes. Exact file hashes are in frame-fix-review.json. No Cargo, source edits or UI actions were performed by this auditor.

## Result

No remaining blocking source finding in the submitted minimal frame scheduling fix. Both previously reported P1 gaps are closed by the actual code, without adding direct Host update loops or a second selection dispatch. This is a static conclusion; final Native/Web runtime verification remains with the root agent.

## Observe first normal frame

`ui/automation_host.rs` no longer classifies EditorUi staging as observation-only. Successful `EditorUi { intent: Observe }` therefore sets view_changed through the existing pump callback and returns concrete UI frame demand to service_host_work. The Native Host performs its original advance_frame path on the completion notification. EditorUiPoll and EditorUiReadback remain observation-only, so routine result polling cannot create an unbounded input/redraw loop. The actual initial capture still occurs only after normal before_input/update/process_frame, never in the socket callback.

The socket test helper now accumulates service_host_work return values from initial request through real metadata completion and asserts frame demand before yielding a staged request. This specifically tests the production boundary that was previously absent. Its accumulator is not a full OS scheduler simulation and cannot prove every platform wake/event delivery; live background-window acceptance is still necessary.

## Select same normal frame completion

`editor_ui_after_frame` consumes the readonly ProjectController selection exactly once, refreshes the ordinary Inspector, and returns changed. Its old Selected else-if completion branch has been removed. `ui.rs` continues using the already present apply_bindings + runtime.render and now immediately invokes `editor_ui_after_selection_render`. The dedicated function acts only on Selected, validates the original Source, parses the full typed node reference, and resolves current actual Inspector scope/node before recording the selected receipt. It does not invoke blueprint_select_node or process EUI tickets again. The existing Queued/Retiring completion remains tied to frame.contains_semantics_dispatch(ticket) in the original after_frame; it has not been moved to the new completion hook.

The select helper now asserts Finished after one complete update/process_frame and before any second frame, then reads the original operation result and checks author authority equality. This assertion would reject the previous two-frame implementation. Parent reports a matching pre-fix red run; this auditor did not inspect or execute that log.

## Guards and consumed facts

The new dedicated guard regression separates consuming selection from its post-render delivery check, then changes InspectorOwner or retires the original Source. Both are required to fail stale_observation, while leaving the already selected node and original author state unchanged. That preserves the distinction between consumed view input and authorized result delivery, without compensation or replay.

The new hook calls validate_before_dispatch, retaining original context, generation/session pointer, author cursor/published revision, deadline, current asset.view and current pending-author gates; editor_ui_scope additionally checks current active document, Inspector binding identity/root, readonly LibraryCall scope, actual Workbench active view/group, and bounded canvas interaction blocking. No source refresh or new author authority is introduced.

## Busy delta

The earlier Busy classification/readback conclusion remains unchanged: typed Busy can be retried only as an original-operation read; non-Busy authorization errors stay private and fail closed; stored Completed receipts and input lanes are not rewritten by read failure. No additional Busy changes were observed in this follow-up.

## Remaining limits and acceptance work

- A render exceeding the original 5-second input deadline can still fail delivery after selection has consumed. This is bounded failure with retry_safe:false and no author change, not successful-delivery evidence. The ordinary missing-second-frame cause is removed.
- The guard regression tests Inspector owner change and explicit source retirement; it does not independently simulate every context/revision switch at this particular post-render point. Their shared source/scope code remains in use.
- Socket helper plus one-frame assertion verifies Host frame-demand and completion logic, not macOS background event delivery or final accessibility/visual presentation.
- Current Cargo run results, full App suite, new product binaries, Native cold reopen, Web build and real browser acceptance were not executed by this auditor. No final green claim is made here.
