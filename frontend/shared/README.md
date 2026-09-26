# Shared frontend contracts

Owns presentation-level editor identities, compile-time frontend registrations,
device-independent pointer/wheel/key intents, descriptors, immutable parsed
`ParsedTemplate` values and per-view `TemplateInstance` metadata. Instances build
against the Workbench's active theme and keep command/binding metadata after their
roots mount into its one UiScene. Scene document/tool/display templates use this
path; Blueprint and UI editor chrome still await adoption. The implementation sequence is in
[`cell-editor-modularization-implementation-plan-2026-09-26.md`](../../docs/development/cell-editor-modularization-implementation-plan-2026-09-26.md).
It does not own ProjectSession, author documents, rendering or business rules. Its
only public entry point is `src/lib.rs`; validate with
`cargo test --locked -p editor_ui_shared` and the workspace dependency checker.
`field_rows` coordinates keyed dynamic Inspector rows in the shared UiScene. Frontends
must supply full target identities; author revisions and selection generations stay
in edit leases. Its infrastructure is not yet connected to production domain fields.
`hierarchy_intent::HierarchyPlacement` is the shared tree drop position used by
domain frontends without exposing a platform pointer event or Project controller.
`hierarchy_tree` owns the reusable retained TreeView input/selection/rename/drop
presentation and only emits identity-bound intents. Domain roots and drop planning
stay in their three frontends; the Cell Editor Host retains the one command path.
