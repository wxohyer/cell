# Shared frontend contracts

Owns presentation-level editor identities, compile-time frontend registrations,
device-independent pointer/wheel/key intents, descriptors, immutable parsed
`ParsedTemplate` values and per-view `TemplateInstance` metadata. Instances build
against the Workbench's active theme and keep command/binding metadata after their
roots mount into its one UiScene. Scene, Blueprint and UI document chrome use this
path. Each compile-time registration contributes its Inspector XML/CSS and,
where applicable, hierarchy/library mount markup. The Shell composes these
fragments without copying domain markup. The implementation sequence is in
[`cell-editor-modularization-implementation-plan-2026-09-26.md`](../../docs/development/cell-editor-modularization-implementation-plan-2026-09-26.md).
It does not own ProjectSession, author documents, rendering or business rules. Its
only public entry point is `src/lib.rs`; validate with
`cargo test --locked -p editor_ui_shared` and the workspace dependency checker.
`field_rows` coordinates keyed dynamic Inspector rows in the shared UiScene. Frontends
must supply full target identities; author revisions and selection generations stay
in edit leases. Scene material, Blueprint and UI Inspector fields use it in production.
`hierarchy_intent::HierarchyPlacement` is the shared tree drop position used by
domain frontends without exposing a platform pointer event or Project controller.
`hierarchy_tree` owns the reusable retained TreeView input/selection/rename/drop
presentation and only emits identity-bound intents. Domain roots and drop planning
stay in their three frontends; the Cell Editor Host retains the one command path.
Duplicate-menu affordances compare the complete source context and disabled reasons
before mutable access; unchanged or stale observations keep the Scene clean, while
an open menu immediately reflects real availability changes.

Hierarchy root comparison borrows `None`, `IconRef` and `Glyph` values without
formatting temporary Debug strings. SVG/Stroke and other combinations retain
their existing Debug comparison, including float semantics. This only changes
the presentation predicate; context/revision, selection, writable state and drag
retirement still pass through the same synchronization path. Compatibility and
Native/Web allocation evidence are recorded in
[the hierarchy allocation record](../../docs/development/hierarchy-allocation-optimizations-2026-10-25.md).

`hierarchy_tree` 的控件引用意图冻结来源资产/作者版本和目标图/画布租约。树内拖动仍使用原
层级重排；跨区拖放和菜单只输出语义请求，实际身份、授权、坐标和事务由 App / Domain 校验。

`color_editor` provides one presentation-only normalized RGBA candidate controller and retained
ColorPicker/channel synchronization. Frontends retain their target/revision lease and accept a
color only through their existing Project Command. CSS mode keeps HEX/token/none and established
8-bit encoding; Blueprint mode preserves its existing float4 author values. Drag completion is
not confirmation. Focused text/IME and an unchanged picker's HSV hue are retained.

`EditorKind::RenderRecipe` identifies the asset-preview frontend contribution; registration and
author forms stay in that frontend, while App owns session integration and actual rendering.
