# Native late application-work wake repair

## Source-backed failure mechanism

Cell Host shares PendingApplicationWork with Native and Web: one AboutToWait snapshot is allowed per NewEvents platform turn. notify returns true if that snapshot was already taken. Before this change, Native single-window and multi-window UserEvent handlers discarded that return value, while Web requested a deferred platform turn. A late Native proxy notification can therefore leave work in the queue with an already-taken snapshot and idle ControlFlow::Wait.

The locked winit0.30.13 macOS implementation establishes why setting ControlFlow only inside UserEvent would still be insufficient: app_state.rs cleared() dispatches proxy events, queued redraws, AboutToWait and finally arms the timer from the resulting control flow; event_loop.rs map_user_event drains the mpsc receiver. NewEvents is emitted by the separate after-wait wakeup callback. Thus a repeated before-wait callback in one platform turn can notify after the fair snapshot, then AboutToWait takes nothing and overwrites the deferred flow with idle Wait.

Observed Nativev3 Query operation37a0793e-2d0b-4e7e-a402-276e39925c0c had two read timeouts while the sampled main thread was idle in CFRunLoop. Reading the same original operation while the user-authorized CUA window Raise occurred returned completed, without resubmitting any query or author input. Evidence native-v3-original-query-read-during-raise.clock.json spans2026-10-16T04:21:01.976094Z to04:21:08.493562Z; response contains the same operation ID. This supports the missed continuation model; it does not prove that every transport timeout has this cause.

## Minimal repair and ownership

Only eui_winit/src/lib.rs and eui_winit/src/application_work_tests.rs are modified. Native single/multi window UserEvent callbacks now respect notify=true by selecting the existing zero-duration WaitUntil platform yield. Native final AboutToWait flow also passes through preserve_queued_turn: an unprocessed queue retains one deferred platform turn instead of sleeping. Existing Poll and earlier GPU/render deadlines are preserved through the original merge_control_flow helper. Empty queues return the original scheduler flow. Closing a window forgets its queued work as before. Web flow and its existing fair notification handling are unchanged.

No direct service callback, application update, simulation advance, forced window focus, polling loop or guessed sleep is added. The current platform turn still cannot service twice. A self-continuation can only populate the next turn's queue.

## Deterministic regression

The new Native test models: NewEvents; first empty fair snapshot; late owner notification; repeated same-turn before-wait callbacks which must not call App; final flow must still request next turn; next NewEvents services the owner exactly once; App self-wake remains deferred; closed owner returns idle Wait. Existing self-continuation and all-window snapshot tests remain intact. SelfWakingApp runtime access and process_frame panic, so this model cannot hide UI/simulation stepping. Native-only preserve_queued_turn and its new test are correctly cfg-gated; the deferred flow constructor is now shared with Native production.

## Limitations

This regression is a deterministic model of the locked platform ordering; it does not create an AppKit window or exercise kernel proxy delivery. Root must rebuild the Native product and run repeated original-receipt reads in a cold/background window. No Source, authorization, original-operation ID, input expiry or author command protection was relaxed. Final gate results are recorded separately in native-wake-host-full.json and native-wake-wasm-alltargets.json.

## Completed verification

- cargo test --locked --offline -p eui_winit --lib: exit0;51passed,0failed,5ignored. Test body27.02seconds; total69.960seconds. Source hashes unchanged throughout. Existing self-continuation and all-window snapshot fairness tests passed alongside the new repeated-before-wait model. The five ignored real-GPU tests remain explicitly unexecuted.
- cargo check --locked --offline -p eui_winit --target wasm32-unknown-unknown --all-targets: exit0;36.068seconds; source hashes unchanged. Existing DeferredSurfaceConfiguration::pending dead_code warning remains at lib.rs:2119 (lib plus lib-test duplicate); no claim of warning-free validation.
- rustfmt --check --edition2024 --config skip_children=true eui_winit/src/lib.rs and rustfmt on the dedicated test file passed; git diff --check for eui_winit passed.
- rust-toolchain.toml remains1.99.0; Cargo.lock SHA256ad225acde77fd6deced32b74555bf1767cefa68c44f21f6ed444bc6309448744. No toolchain/dependency update.

The narrow existing eui_winit README background-work paragraph is synchronized. Actual Nativev4 cold/background response-loop acceptance remains pending with the root agent.
