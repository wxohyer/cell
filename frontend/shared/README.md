# Shared frontend contracts

Owns presentation-level editor identities, compile-time frontend registrations,
device-independent pointer/wheel/key intents, descriptors, immutable parsed
`ParsedTemplate` values and per-view `TemplateInstance` metadata. Instances build
against the Workbench's active theme and keep command/binding metadata after their
roots mount into its one UiScene. Production document frontends have not adopted
the new parsed-template path yet. The approved implementation sequence is in
[`cell-editor-modularization-implementation-plan-2026-09-26.md`](../../docs/development/cell-editor-modularization-implementation-plan-2026-09-26.md).
It does not own ProjectSession, author documents, rendering or business rules. Its
only public entry point is `src/lib.rs`; validate with
`cargo test --locked -p editor_ui_shared` and the workspace dependency checker.
