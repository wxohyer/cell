# Scene frontend

Owns the Scene editor's view registration. M3 will move viewport presentation,
Gizmo, anchored tools, hierarchy and Scene Inspector out of `app/cell_editor` while
retaining the current running UI. Scene/Prefab author semantics and Adapter remain in
`editor/scene`; ProjectSession and GPU submission remain in the shell/host. The public
entry point is `DESCRIPTOR`; validate with `cargo test --locked -p scene_editor_frontend`.
