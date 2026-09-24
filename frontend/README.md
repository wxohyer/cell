# Cell Editor frontends

These are presentation modules, separate from the author domains under `editor/`.
`cell_editor` remains the single ProjectSession, Workbench and platform host. The current
running UI captured in `docs/development/cell-editor-modularization-m0-baseline-2026-09-25.md`
is the appearance and interaction baseline; historical mockups do not override it.

M1 establishes `shared`, `blueprint`, `ui` and `scene` registration boundaries. M3 migrates
their canvases, hierarchy, tools and Inspectors from `app/cell_editor`. M4 adds
`asset_preview`; M5 adds `resource_browser`. Until each migration lands, app-owned
implementations remain the only live path. Frontends may produce device-independent
edit intents but may not own project author state, persistence, undo history or GPU submission.

`effect_runtime` is a small CPU-only resource-binding module shared by Scene and Effect
asset preview; it never queries a project or owns a GPU device. `scene_view` is a shared
read-only 3D viewport used by Scene editing and Prefab preview; high-level frontends
remain independent of one another.
