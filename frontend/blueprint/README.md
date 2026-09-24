# Blueprint frontend

Owns the Blueprint editor's registration, author intents, canvas, palette, node and Pin
painting, interaction Draft, GPU pan projection, runtime status and messages. It preserves
the M0 current running UI. Author graph and Project Adapter remain in `editor/blueprint`;
ProjectSession, accepted commands and GPU submission remain in the shell/host. The
public modules are `blueprint_actions`, `blueprint_surface`, `blueprint_palette`,
`blueprint_runtime` and `blueprint_messages`; internal paint/cache modules are public
only where the host's existing integration tests require geometry inspection. Validate
with `cargo test --locked -p blueprint_editor_frontend` and Cell Editor host tests.
The Workbench Inspector slot is declared in
[`ui/inspector.eui.xml`](ui/inspector.eui.xml); node-family fields remain in the
retained Blueprint view with the existing revision-bound edit path.
