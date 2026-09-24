# Shared frontend contracts

Owns presentation-level editor identities, compile-time frontend registrations,
device-independent pointer/wheel/key intents, descriptors and a retained declarative
`TemplateInstance` used by the application shell and domain frontends. The template
keeps command and binding metadata after its root mounts into the shell's one UiScene.
It does not own ProjectSession, author documents, rendering or business rules. Its
only public entry point is `src/lib.rs`; validate with
`cargo test --locked -p editor_ui_shared` and the workspace dependency checker.
