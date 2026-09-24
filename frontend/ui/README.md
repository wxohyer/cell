# UI frontend

Owns the UI editor's view registration. M3 will move author canvas, widget palette,
UI hierarchy, tool UI and layout Inspector out of `app/cell_editor` while retaining the
current running UI. UI author document and Project Adapter remain in `editor/ui`;
ProjectSession and GPU submission remain in the shell/host. The public entry point is
`DESCRIPTOR`; validate with `cargo test --locked -p ui_editor_frontend`.
