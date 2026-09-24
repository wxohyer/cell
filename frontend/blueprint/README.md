# Blueprint frontend

Owns the Blueprint editor's view registration. M3 will move canvas, hierarchy, palette,
interaction Draft, tool UI and Inspector out of `app/cell_editor` while retaining the
current running UI. Author graph and Project Adapter remain in `editor/blueprint`;
ProjectSession and GPU submission remain in the shell/host. The public entry point is
`DESCRIPTOR`; validate with `cargo test --locked -p blueprint_editor_frontend`.
