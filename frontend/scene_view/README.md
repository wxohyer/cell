# Shared Scene view

Owns the immutable snapshot-to-view projection, Gizmo Draft, Effect frame sampling and
ScenePreview renderer used by Scene editing and read-only Prefab previews. The caller
supplies one authorized SceneResourceSnapshot and the Host's GPU frame; no project
command, document storage, history or queue submission is owned here. This is a
low-level reusable view package, not another editor. Validate with
`cargo test --locked -p scene_view` and Cell Editor Scene/Prefab integration tests.
