# Resource Browser frontend

Owns resource action routing to a narrow `BrowserProjectPort`, validated directory
projection, versioned Browser view state, and visible thumbnail interest. The Cell
Editor host implements the port with its one ProjectSession and executes every
`ProjectCommand`; the Browser never writes assets or storage. The actual tree/tile
Widget remains `eui_components::ProjectBrowser`, and catalog presentation comes from
`eui_project`. Host-only file pickers, docking and preview tab activation stay in
Cell Editor. Validate with `cargo test --locked -p resource_browser` and the
Cell Editor Browser/document integration tests.
