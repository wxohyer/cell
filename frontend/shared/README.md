# Shared frontend contracts

Owns presentation-level editor identities, compile-time frontend registrations,
device-independent pointer/wheel/key intents, descriptors and a retained declarative
`TemplateInstance`. The template can keep command and binding metadata after its root
mounts into the shell's one UiScene; production document frontends have not adopted
it yet. The approved implementation sequence is in
[`cell-editor-modularization-implementation-plan-2026-09-26.md`](../../docs/development/cell-editor-modularization-implementation-plan-2026-09-26.md).
It does not own ProjectSession, author documents, rendering or business rules. Its
only public entry point is `src/lib.rs`; validate with
`cargo test --locked -p editor_ui_shared` and the workspace dependency checker.
